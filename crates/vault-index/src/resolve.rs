use std::collections::HashMap;

use vault_core::NoteId;

/// Strips a trailing `.md` suffix ASCII case-insensitively.
pub(crate) fn strip_md_suffix(s: &str) -> &str {
    if s.len() >= 3 && s.as_bytes()[s.len() - 3..].eq_ignore_ascii_case(b".md") {
        &s[..s.len() - 3]
    } else {
        s
    }
}

/// Normalizes a raw `[[wikilink]]` target (stripping optional `|alias` / `#subpath`,
/// trimming whitespace, converting `\` to `/`, stripping leading `./` or `/`,
/// and stripping trailing `.md` case-insensitively).
pub fn normalize_wikilink_target(target: &str) -> String {
    let mut s = target.trim();
    if let Some((before_alias, _)) = s.split_once('|') {
        s = before_alias.trim();
    }
    if let Some((before_subpath, _)) = s.split_once('#') {
        s = before_subpath.trim();
    }
    let mut clean = s.replace('\\', "/");
    loop {
        if let Some(rest) = clean.strip_prefix("./") {
            clean = rest.to_string();
        } else if let Some(rest) = clean.strip_prefix('/') {
            clean = rest.to_string();
        } else {
            break;
        }
    }
    strip_md_suffix(clean.trim()).to_string()
}

/// Canonical ghost node key (`ghost:<lowercase normalized target>`).
pub fn ghost_key(normalized_target: &str) -> String {
    format!("ghost:{}", normalized_target.to_ascii_lowercase())
}

/// Short display label for a ghost node (the filename stem without folder prefix).
pub fn ghost_label(normalized_target: &str) -> String {
    normalized_target
        .rsplit('/')
        .next()
        .unwrap_or(normalized_target)
        .to_string()
}

#[inline]
fn path_rank(id: &NoteId) -> (usize, usize, &str) {
    let s = id.as_str();
    (s.matches('/').count(), s.len(), s)
}

/// Resolves an Obsidian-compatible `[[wikilink]]` target against a slice of vault `NoteId`s.
///
/// Pass 1: exact normalized relative path (exact case first, then ASCII case-insensitive).
/// Pass 2: unique shortest path / filename stem (`fewest '/'`, shortest length, lexicographical).
pub fn resolve_wikilink(target: &str, note_ids: &[NoteId]) -> Option<NoteId> {
    let normalized = normalize_wikilink_target(target);
    if normalized.is_empty() {
        return None;
    }

    // Pass 1a: exact case-sensitive relative stem path
    if let Some(found) = note_ids
        .iter()
        .filter(|id| strip_md_suffix(id.as_str()) == normalized)
        .min_by(|a, b| a.0.cmp(&b.0))
    {
        return Some(found.clone());
    }

    // Pass 1b: ASCII case-insensitive relative stem path
    if let Some(found) = note_ids
        .iter()
        .filter(|id| strip_md_suffix(id.as_str()).eq_ignore_ascii_case(&normalized))
        .min_by(|a, b| a.0.cmp(&b.0))
    {
        return Some(found.clone());
    }

    // Pass 2: shortest path matching filename stem or `/<target>` suffix
    if !normalized.contains('/') {
        note_ids
            .iter()
            .filter(|id| strip_md_suffix(id.file_name()).eq_ignore_ascii_case(&normalized))
            .min_by(|a, b| path_rank(a).cmp(&path_rank(b)))
            .cloned()
    } else {
        let suffix_lower = format!("/{}", normalized.to_ascii_lowercase());
        note_ids
            .iter()
            .filter(|id| {
                strip_md_suffix(id.as_str())
                    .to_ascii_lowercase()
                    .ends_with(&suffix_lower)
            })
            .min_by(|a, b| path_rank(a).cmp(&path_rank(b)))
            .cloned()
    }
}

/// Pre-indexed O(1) Obsidian wikilink resolver for batch indexing.
#[derive(Debug, Default)]
pub struct WikilinkResolver {
    exact_cs: HashMap<String, NoteId>,
    exact_ci: HashMap<String, NoteId>,
    suffix_ci: HashMap<String, NoteId>,
}

impl WikilinkResolver {
    pub fn new(note_ids: &[NoteId]) -> Self {
        let mut exact_cs: HashMap<String, NoteId> = HashMap::with_capacity(note_ids.len());
        let mut exact_ci: HashMap<String, NoteId> = HashMap::with_capacity(note_ids.len());
        let mut suffix_ci: HashMap<String, NoteId> = HashMap::with_capacity(note_ids.len() * 2);

        for id in note_ids {
            let stem_path = strip_md_suffix(id.as_str());

            exact_cs
                .entry(stem_path.to_string())
                .and_modify(|prev| {
                    if id.0 < prev.0 {
                        *prev = id.clone();
                    }
                })
                .or_insert_with(|| id.clone());

            let lower_path = stem_path.to_ascii_lowercase();
            exact_ci
                .entry(lower_path.clone())
                .and_modify(|prev| {
                    if id.0 < prev.0 {
                        *prev = id.clone();
                    }
                })
                .or_insert_with(|| id.clone());

            // Insert every `/`-delimited suffix (including the filename stem itself).
            insert_if_better(&mut suffix_ci, lower_path.as_str(), id);
            for (idx, _) in lower_path.match_indices('/') {
                insert_if_better(&mut suffix_ci, &lower_path[idx + 1..], id);
            }
        }

        Self {
            exact_cs,
            exact_ci,
            suffix_ci,
        }
    }

    pub fn resolve(&self, target: &str) -> Option<&NoteId> {
        let normalized = normalize_wikilink_target(target);
        if normalized.is_empty() {
            return None;
        }
        if let Some(found) = self.exact_cs.get(&normalized) {
            return Some(found);
        }
        let lower = normalized.to_ascii_lowercase();
        if let Some(found) = self.exact_ci.get(&lower) {
            return Some(found);
        }
        self.suffix_ci.get(&lower)
    }
}

fn insert_if_better(map: &mut HashMap<String, NoteId>, key: &str, candidate: &NoteId) {
    match map.get_mut(key) {
        Some(existing) => {
            if path_rank(candidate) < path_rank(existing) {
                *existing = candidate.clone();
            }
        }
        None => {
            map.insert(key.to_string(), candidate.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_resolver_matches_slice_resolver_across_edge_cases() {
        let notes = vec![
            NoteId("a/b/Target.md".into()),
            NoteId("a/Target.md".into()),
            NoteId("projects/Plugin API.md".into()),
            NoteId("sub/deep/Unique.MD".into()),
            NoteId("CaseNote.md".into()),
            NoteId("casenote.md".into()),
        ];
        let resolver = WikilinkResolver::new(&notes);
        let queries = [
            "",
            "#Heading",
            "Target",
            "target",
            "a/Target",
            "b/Target",
            "a/b/target.md",
            "./projects/Plugin API.md#Intro|API",
            "\\sub\\deep\\unique",
            "CaseNote",
            "casenote",
            "Missing/Ghost Note.md",
        ];

        for q in queries {
            assert_eq!(
                resolver.resolve(q).cloned(),
                resolve_wikilink(q, &notes),
                "mismatch for query {q:?}"
            );
        }

        assert_eq!(
            resolve_wikilink("Target", &notes),
            Some(NoteId("a/Target.md".into()))
        );
        assert_eq!(
            resolve_wikilink("#Heading", &notes),
            None
        );
        assert_eq!(
            normalize_wikilink_target("[[projects/Plugin API|API]]".trim_matches(&['[', ']'][..])),
            "projects/Plugin API"
        );
    }
}
