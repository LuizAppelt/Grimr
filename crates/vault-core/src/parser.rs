use std::collections::HashSet;
use std::path::PathBuf;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::document::{CodeBlock, Heading, NoteId, ParsedNote, TaskItem, WikiLink};

/// Splits a leading YAML frontmatter block (`--- ... ---`) from the Markdown body.
/// Returns `(frontmatter_json, body_slice, body_byte_offset)`.
/// Malformed YAML safely degrades to `serde_json::Value::Null` while still stripping the block.
pub fn split_frontmatter(source: &str) -> (serde_json::Value, &str, usize) {
    let first_line_end = if let Some(rest) = source.strip_prefix("---\r\n") {
        let _ = rest;
        5usize
    } else if let Some(rest) = source.strip_prefix("---\n") {
        let _ = rest;
        4usize
    } else {
        return (serde_json::Value::Null, source, 0);
    };

    let after_open = &source[first_line_end..];
    let mut offset = 0usize;
    for line in after_open.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed == "---" || trimmed == "..." {
            let yaml_str = &after_open[..offset];
            let body_start = first_line_end + offset + line.len();
            let value = serde_yaml::from_str::<serde_json::Value>(yaml_str)
                .unwrap_or(serde_json::Value::Null);
            return (value, &source[body_start..], body_start);
        }
        offset += line.len();
    }

    (serde_json::Value::Null, source, 0)
}

/// Deterministic 64-bit FNV-1a hash of note contents for fast incremental change checks.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Parses a Markdown note into structured metadata compatible with Obsidian conventions.
pub fn parse_note(
    id: NoteId,
    abs_path: PathBuf,
    modified_unix_ms: i64,
    raw: &str,
) -> ParsedNote {
    let (frontmatter, body, body_offset) = split_frontmatter(raw);

    let title = frontmatter
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| id.title_from_filename());

    let mut headings = Vec::new();
    let mut code_blocks = Vec::new();
    let mut code_ranges: Vec<(usize, usize)> = Vec::new();

    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);

    let mut active_heading: Option<(u8, usize, String)> = None;
    let mut active_code: Option<(String, usize, String)> = None;

    for (event, range) in Parser::new_ext(body, opts).into_offset_iter() {
        let abs_start = body_offset + range.start;
        let abs_end = body_offset + range.end;
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let lvl = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                };
                active_heading = Some((lvl, abs_start, String::new()));
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, byte_offset, text)) = active_heading.take() {
                    headings.push(Heading {
                        level,
                        text: text.trim().to_string(),
                        byte_offset,
                    });
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                code_ranges.push((abs_start, abs_end));
                active_code = Some((lang, abs_start, String::new()));
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((language, start, content)) = active_code.take() {
                    code_blocks.push(CodeBlock {
                        language,
                        content,
                        byte_range: (start, abs_end),
                    });
                }
            }
            Event::Code(inline) => {
                code_ranges.push((abs_start, abs_end));
                if let Some((_, _, buf)) = &mut active_heading {
                    buf.push_str(&inline);
                }
            }
            Event::Text(t) => {
                if let Some((_, _, buf)) = &mut active_heading {
                    buf.push_str(&t);
                }
                if let Some((_, _, buf)) = &mut active_code {
                    buf.push_str(&t);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, _, buf)) = &mut active_heading {
                    buf.push(' ');
                }
            }
            _ => {}
        }
    }

    let wikilinks = scan_wikilinks(raw, body_offset, &code_ranges);

    let mut seen_tags = HashSet::new();
    let mut tags = Vec::new();
    let mut push_tag = |raw_tag: &str| {
        let clean = raw_tag.trim().trim_start_matches('#');
        if !clean.is_empty() && seen_tags.insert(clean.to_string()) {
            tags.push(clean.to_string());
        }
    };

    // Merge tags from YAML frontmatter (`tags: [a, b]` or `tags: "a, b"` or `tag: a`)
    for key in ["tags", "tag"] {
        if let Some(val) = frontmatter.get(key) {
            match val {
                serde_json::Value::Array(arr) => {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            push_tag(s);
                        }
                    }
                }
                serde_json::Value::String(s) => {
                    for part in s.split(|c: char| c == ',' || c.is_whitespace()) {
                        push_tag(part);
                    }
                }
                _ => {}
            }
        }
    }

    for tag in scan_tags(raw, body_offset, &code_ranges) {
        push_tag(&tag);
    }

    let tasks = scan_tasks(raw, body_offset, &code_ranges);

    ParsedNote {
        id,
        abs_path,
        title,
        content_hash: fnv1a_64(raw.as_bytes()),
        modified_unix_ms,
        frontmatter,
        tags,
        wikilinks,
        headings,
        tasks,
        code_blocks,
    }
}

fn in_ranges(pos: usize, ranges: &[(usize, usize)]) -> bool {
    ranges.iter().any(|&(s, e)| pos >= s && pos < e)
}

fn scan_wikilinks(raw: &str, body_offset: usize, code_ranges: &[(usize, usize)]) -> Vec<WikiLink> {
    let mut links = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = body_offset;

    while i + 1 < bytes.len() {
        if in_ranges(i, code_ranges) {
            i += 1;
            continue;
        }
        let is_embed = bytes[i] == b'!' && i + 2 < bytes.len() && bytes[i + 1] == b'[' && bytes[i + 2] == b'[';
        let is_link = bytes[i] == b'[' && bytes[i + 1] == b'[';
        if is_embed || is_link {
            let start = i;
            let content_start = if is_embed { i + 3 } else { i + 2 };
            if let Some(rel_end) = raw[content_start..].find("]]") {
                let inner = &raw[content_start..content_start + rel_end];
                if !inner.is_empty() && !inner.contains('\n') && !inner.contains('[') {
                    let (target_part, alias) = match inner.split_once('|') {
                        Some((lhs, rhs)) => (lhs.trim(), Some(rhs.trim().to_string()).filter(|a| !a.is_empty())),
                        None => (inner.trim(), None),
                    };
                    let (target, subpath) = match target_part.find('#') {
                        Some(idx) => (
                            target_part[..idx].trim().to_string(),
                            Some(target_part[idx..].trim().to_string()),
                        ),
                        None => (target_part.to_string(), None),
                    };
                    let end = content_start + rel_end + 2;
                    links.push(WikiLink {
                        target,
                        subpath,
                        alias,
                        is_embed,
                        byte_range: (start, end),
                    });
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }

    links
}

fn is_tag_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '/')
}

fn scan_tags(raw: &str, body_offset: usize, code_ranges: &[(usize, usize)]) -> Vec<String> {
    let mut out = Vec::new();
    let slice = &raw[body_offset..];
    let mut chars = slice.char_indices().peekable();

    while let Some((rel_idx, ch)) = chars.next() {
        let abs_idx = body_offset + rel_idx;
        if ch != '#' || in_ranges(abs_idx, code_ranges) {
            continue;
        }
        // Must be preceded by start-of-body or whitespace/opening punctuation (not URLs or words)
        let prev_ok = if rel_idx == 0 {
            true
        } else {
            slice[..rel_idx]
                .chars()
                .next_back()
                .is_some_and(|p| p.is_whitespace() || matches!(p, '(' | '[' | '{' | ',' | ';'))
        };
        if !prev_ok {
            continue;
        }

        let tag_start = rel_idx + 1;
        let mut tag_end = tag_start;
        let mut has_non_digit = false;
        while let Some(&(next_idx, next_ch)) = chars.peek() {
            if is_tag_char(next_ch) {
                if !next_ch.is_ascii_digit() {
                    has_non_digit = true;
                }
                tag_end = next_idx + next_ch.len_utf8();
                chars.next();
            } else {
                break;
            }
        }

        if tag_end > tag_start && has_non_digit {
            let candidate = slice[tag_start..tag_end].trim_end_matches('/');
            if !candidate.is_empty() {
                out.push(candidate.to_string());
            }
        }
    }

    out
}

fn scan_tasks(raw: &str, body_offset: usize, code_ranges: &[(usize, usize)]) -> Vec<TaskItem> {
    let mut tasks = Vec::new();
    let mut byte_cursor = 0usize;

    for (idx, line_with_ending) in raw.split_inclusive('\n').enumerate() {
        let line_start = byte_cursor;
        byte_cursor += line_with_ending.len();
        if line_start < body_offset || in_ranges(line_start, code_ranges) {
            continue;
        }
        let line = line_with_ending.trim_end_matches(&['\r', '\n'][..]);
        let trimmed = line.trim_start();
        let rest = if let Some(r) = trimmed.strip_prefix("- ") {
            r
        } else if let Some(r) = trimmed.strip_prefix("* ") {
            r
        } else if let Some(r) = trimmed.strip_prefix("+ ") {
            r
        } else {
            continue;
        };

        let (checked, text) = if let Some(t) = rest.strip_prefix("[ ] ") {
            (false, t)
        } else if let Some(t) = rest.strip_prefix("[x] ").or_else(|| rest.strip_prefix("[X] ")) {
            (true, t)
        } else {
            continue;
        };

        let tags = scan_tags(text, 0, &[]);
        tasks.push(TaskItem {
            line: idx + 1,
            checked,
            text: text.trim().to_string(),
            tags,
        });
    }

    tasks
}

/// Toggles a GFM task checkbox (`- [ ]` <-> `- [x]`) on a 1-based line number,
/// preserving all surrounding formatting, line endings, and YAML frontmatter byte-for-byte.
pub fn toggle_task_at_line(raw: &str, line_1based: usize, checked: bool) -> Option<String> {
    if line_1based == 0 {
        return None;
    }
    let mut byte_cursor = 0usize;
    for (idx, line_with_ending) in raw.split_inclusive('\n').enumerate() {
        let line_start = byte_cursor;
        byte_cursor += line_with_ending.len();
        if idx + 1 != line_1based {
            continue;
        }
        let leading_ws = line_with_ending.len() - line_with_ending.trim_start().len();
        let after_ws = &line_with_ending[leading_ws..];
        let marker_len = if after_ws.starts_with("- [")
            || after_ws.starts_with("* [")
            || after_ws.starts_with("+ [")
        {
            2usize
        } else {
            return None;
        };
        let box_slice = after_ws.get(marker_len..marker_len + 3)?;
        if !matches!(box_slice, "[ ]" | "[x]" | "[X]") {
            return None;
        }
        let char_pos = line_start + leading_ws + marker_len + 1;
        let replacement = if checked { "x" } else { " " };
        let mut out = String::with_capacity(raw.len());
        out.push_str(&raw[..char_pos]);
        out.push_str(replacement);
        out.push_str(&raw[char_pos + 1..]);
        return Some(out);
    }
    None
}

/// Rewrites `[[wikilinks]]` and `![[embeds]]` outside code blocks that referenced `old_id`
/// to point to `new_id`, preserving `#subpath` and `|alias` byte-for-byte.
/// Returns `None` if no links in `raw` were affected.
pub fn rewrite_wikilinks_on_rename(raw: &str, old_id: &NoteId, new_id: &NoteId) -> Option<String> {
    let old_full = old_id.as_str().trim_end_matches(".md");
    let old_short = old_id.title_from_filename();
    let new_full = new_id.as_str().trim_end_matches(".md");
    let new_short = new_id.title_from_filename();

    let parsed = parse_note(old_id.clone(), PathBuf::new(), 0, raw);
    let mut replacements: Vec<(usize, usize, String)> = Vec::new();

    for link in &parsed.wikilinks {
        let target_clean = link.target.trim().trim_end_matches(".md");
        if target_clean.is_empty() {
            continue;
        }
        let matches_full = target_clean.eq_ignore_ascii_case(old_full);
        let matches_short = target_clean.eq_ignore_ascii_case(&old_short);
        if !matches_full && !matches_short {
            continue;
        }

        let new_target = if target_clean.contains('/') {
            new_full
        } else {
            new_short.as_str()
        };
        let mut rebuilt = String::new();
        if link.is_embed {
            rebuilt.push('!');
        }
        rebuilt.push_str("[[");
        rebuilt.push_str(new_target);
        if let Some(sub) = &link.subpath {
            rebuilt.push_str(sub);
        }
        if let Some(alias) = &link.alias {
            rebuilt.push('|');
            rebuilt.push_str(alias);
        }
        rebuilt.push_str("]]");

        if &raw[link.byte_range.0..link.byte_range.1] != rebuilt {
            replacements.push((link.byte_range.0, link.byte_range.1, rebuilt));
        }
    }

    if replacements.is_empty() {
        return None;
    }

    let mut out = String::with_capacity(raw.len() + 32);
    let mut cursor = 0usize;
    for (start, end, rep) in replacements {
        out.push_str(&raw[cursor..start]);
        out.push_str(&rep);
        cursor = end;
    }
    out.push_str(&raw[cursor..]);
    Some(out)
}

/// Extracts either the whole Markdown body (without frontmatter) when `heading` is `None`,
/// or the slice under the first heading matching `heading` (case-insensitive) up to the next
/// heading of equal or higher level.
pub fn extract_heading_section(raw: &str, heading: Option<&str>) -> Option<String> {
    let (_, body, body_offset) = split_frontmatter(raw);
    let Some(target_heading) = heading.map(|h| h.trim().trim_start_matches('#').trim()) else {
        return Some(body.trim().to_string());
    };
    if target_heading.is_empty() {
        return Some(body.trim().to_string());
    }

    let parsed = parse_note(NoteId("embed.md".into()), PathBuf::new(), 0, raw);
    let idx = parsed
        .headings
        .iter()
        .position(|h| h.text.eq_ignore_ascii_case(target_heading))?;
    let start_level = parsed.headings[idx].level;
    let start_byte = parsed.headings[idx].byte_offset.max(body_offset);
    let end_byte = parsed.headings[idx + 1..]
        .iter()
        .find(|h| h.level <= start_level)
        .map(|h| h.byte_offset)
        .unwrap_or(raw.len());
    raw.get(start_byte..end_byte).map(|s| s.trim().to_string())
}
