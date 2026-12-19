//! Hybrid Live Preview span generator: hides Markdown syntax delimiters off the active cursor line
//! and reveals raw syntax automatically when the caret enters a line.

use rune::{Color, Span};
use vault_core::split_frontmatter;

use crate::theme::ForgeTheme;

/// Computes `Span` decorations for hybrid Live Preview mode over raw Markdown `text`.
/// Lines containing `caret` are left unhidden so the user sees and edits raw Markdown cleanly.
pub fn live_preview_spans(text: &str, caret: usize, theme: &ForgeTheme) -> Vec<Span> {
    let mut spans = Vec::new();
    let caret = caret.min(text.len());
    let (_, _, body_offset) = split_frontmatter(text);

    // Determine active line byte range around `caret`
    let active_start = text[..caret].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let active_end = text[caret..]
        .find('\n')
        .map(|i| caret + i + 1)
        .unwrap_or(text.len());

    let hide_color = Color::TRANSPARENT;
    let mut in_fence = false;
    let mut cursor = 0usize;

    for line_with_nl in text.split_inclusive('\n') {
        let line_start = cursor;
        let line_end = cursor + line_with_nl.len();
        cursor = line_end;

        if line_start < body_offset {
            continue;
        }

        let line = line_with_nl.trim_end_matches(&['\r', '\n'][..]);
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }

        // Reveal full raw Markdown syntax on the active cursor line
        if line_start == active_start && line_end == active_end {
            continue;
        }

        // 1. Headings: hide `# ` prefix and scale/bold the heading title
        if let Some((hashes, title_rel)) = parse_heading_prefix(line) {
            let prefix_end = line_start + title_rel;
            let content_end = line_start + line.len();
            spans.push(Span::new(line_start, prefix_end).color(hide_color).size(1.0));
            if content_end > prefix_end {
                let heading_size = match hashes {
                    1 => 21.0,
                    2 => 17.5,
                    3 => 15.0,
                    _ => 13.5,
                };
                spans.push(
                    Span::new(prefix_end, content_end)
                        .size(heading_size)
                        .bold()
                        .color(theme.text),
                );
            }
            continue;
        }

        // 2. Task checkboxes (`- [x] ` dimmed as done, `- [ ] ` accented)
        let lead_ws = line.len() - trimmed.len();
        if trimmed.starts_with("- [x] ") || trimmed.starts_with("- [X] ") {
            let marker_start = line_start + lead_ws;
            let marker_end = marker_start + 5;
            spans.push(Span::new(marker_start, marker_end).color(theme.accent).bold());
            let rest_start = marker_end + 1;
            let content_end = line_start + line.len();
            if content_end > rest_start {
                spans.push(Span::new(rest_start, content_end).color(theme.text_faint));
            }
        } else if trimmed.starts_with("- [ ] ") {
            let marker_start = line_start + lead_ws;
            let marker_end = marker_start + 5;
            spans.push(Span::new(marker_start, marker_end).color(theme.tag_text).bold());
        }

        // 3. Inline syntax on inactive lines: `code`, `[[wikilinks]]`, `**bold**`, `*italic*`
        scan_inline_live_spans(line, line_start, hide_color, theme, &mut spans);
    }

    spans
}

fn parse_heading_prefix(line: &str) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut hashes = 0usize;
    while hashes < bytes.len() && hashes < 6 && bytes[hashes] == b'#' {
        hashes += 1;
    }
    if hashes > 0 && bytes.get(hashes) == Some(&b' ') {
        Some((hashes, hashes + 1))
    } else {
        None
    }
}

fn scan_inline_live_spans(
    line: &str,
    base: usize,
    hide_color: Color,
    theme: &ForgeTheme,
    out: &mut Vec<Span>,
) {
    let bytes = line.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        // Inline code: `...`
        if bytes[i] == b'`' {
            if let Some(rel_end) = line[i + 1..].find('`') {
                let close = i + 1 + rel_end;
                out.push(Span::new(base + i, base + i + 1).color(hide_color).size(1.0));
                if close > i + 1 {
                    out.push(
                        Span::new(base + i + 1, base + close)
                            .mono()
                            .color(theme.tag_text),
                    );
                }
                out.push(Span::new(base + close, base + close + 1).color(hide_color).size(1.0));
                i = close + 1;
                continue;
            }
        }

        // Wikilink / Embed: [[target|alias]]
        let is_embed = bytes[i] == b'!'
            && i + 2 < bytes.len()
            && bytes[i + 1] == b'['
            && bytes[i + 2] == b'[';
        let is_link = bytes[i] == b'[' && i + 1 < bytes.len() && bytes[i + 1] == b'[';
        if is_embed || is_link {
            let content_start = if is_embed { i + 3 } else { i + 2 };
            if let Some(rel_end) = line[content_start..].find("]]") {
                let close = content_start + rel_end;
                let inner = &line[content_start..close];
                if !inner.is_empty() && !inner.contains('[') {
                    if let Some(pipe_rel) = inner.find('|') {
                        // Hide `[[target|` and `]]`, show alias in accent
                        out.push(
                            Span::new(base + i, base + content_start + pipe_rel + 1)
                                .color(hide_color)
                                .size(1.0),
                        );
                        out.push(
                            Span::new(base + content_start + pipe_rel + 1, base + close)
                                .color(theme.accent)
                                .bold(),
                        );
                    } else {
                        out.push(
                            Span::new(base + i, base + content_start)
                                .color(hide_color)
                                .size(1.0),
                        );
                        out.push(
                            Span::new(base + content_start, base + close)
                                .color(theme.accent)
                                .bold(),
                        );
                    }
                    out.push(Span::new(base + close, base + close + 2).color(hide_color).size(1.0));
                    i = close + 2;
                    continue;
                }
            }
        }

        // Bold: **...**
        if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            if let Some(rel_end) = line[i + 2..].find("**") {
                let close = i + 2 + rel_end;
                if close > i + 2 {
                    out.push(Span::new(base + i, base + i + 2).color(hide_color).size(1.0));
                    out.push(Span::new(base + i + 2, base + close).bold().color(theme.text));
                    out.push(Span::new(base + close, base + close + 2).color(hide_color).size(1.0));
                    i = close + 2;
                    continue;
                }
            }
        }

        // Italic: *...*
        if bytes[i] == b'*' && (i + 1 >= bytes.len() || bytes[i + 1] != b'*') {
            if let Some(rel_end) = line[i + 1..].find('*') {
                let close = i + 1 + rel_end;
                if close > i + 1 && !line[i + 1..close].starts_with(' ') {
                    out.push(Span::new(base + i, base + i + 1).color(hide_color).size(1.0));
                    out.push(Span::new(base + i + 1, base + close).italic());
                    out.push(Span::new(base + close, base + close + 1).color(hide_color).size(1.0));
                    i = close + 1;
                    continue;
                }
            }
        }

        let ch = line[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_syntax_off_cursor_line_and_reveals_on_active_line() {
        let theme = ForgeTheme::build(true);
        let md = "# Heading One\nSee **bold** and [[Target|Alias]]\n";

        // Caret on line 1 -> line 1 revealed, line 2 formatted/hidden
        let spans_l1 = live_preview_spans(md, 3, &theme);
        assert!(
            !spans_l1.iter().any(|s| s.start == 0 && s.end == 2),
            "active heading line must reveal raw `# `"
        );
        assert!(
            spans_l1.iter().any(|s| s.weight == Some(600.0)),
            "inactive bold/wikilink line must produce styled spans"
        );

        // Caret on line 2 -> line 1 heading prefix `# ` hidden, line 2 revealed
        let line2_start = md.find("See").unwrap();
        let spans_l2 = live_preview_spans(md, line2_start + 5, &theme);
        assert!(
            spans_l2.iter().any(|s| s.start == 0 && s.end == 2 && s.color == Some(Color::TRANSPARENT)),
            "inactive heading line must hide `# ` delimiter"
        );
        assert!(
            !spans_l2.iter().any(|s| (s.start as usize) >= line2_start),
            "active line 2 must reveal raw `**` and `[[...]]`"
        );
    }
}
