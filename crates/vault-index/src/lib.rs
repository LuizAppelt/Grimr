#![forbid(unsafe_code)]

//! SQLite FTS5 full-text search index, Obsidian wikilink resolver, watcher sync, and in-memory link graph.

pub mod graph;
pub mod resolve;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use rayon::prelude::*;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use thiserror::Error;
use vault_core::parser::fnv1a_64;
use vault_core::{NoteId, ParsedNote, Vault, VaultError, VaultFsEvent, parse_note, split_frontmatter};

pub use graph::{FilteredGraphView, GraphEdge, GraphFilter, GraphNode, GraphSnapshot};
use resolve::{ghost_key, ghost_label};
pub use resolve::{WikilinkResolver, normalize_wikilink_target, resolve_wikilink};

const SCHEMA_SQL: &str = include_str!("schema.sql");

#[derive(Debug, Error)]
pub enum IndexError {
    #[error("vault error: {0}")]
    Vault(#[from] VaultError),
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexStats {
    pub indexed_notes: usize,
    pub updated_notes: usize,
    pub removed_notes: usize,
    pub skipped_notes: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub id: NoteId,
    pub title: String,
    pub snippet: String,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickSwitchItem {
    pub id: NoteId,
    pub title: String,
    pub path_display: String,
    pub score: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacklinkEntry {
    pub source_id: NoteId,
    pub source_title: String,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingLinkEntry {
    pub target_raw: String,
    pub subpath: Option<String>,
    pub alias: Option<String>,
    pub resolved_target_id: Option<NoteId>,
    pub is_embed: bool,
}

pub struct VaultIndex {
    conn: Connection,
}

struct PreparedNote {
    parsed: ParsedNote,
    body: String,
    tags_text: String,
    frontmatter_json: String,
    link_snippets: Vec<String>,
}

enum RebuildOutcome {
    Skip,
    TouchModified { id: NoteId, modified_ms: i64 },
    Upsert(Box<PreparedNote>),
}

impl VaultIndex {
    /// Opens (or creates) the persistent SQLite index at `<vault_root>/.grimr/cache.db`.
    /// Automatically deletes and recreates a corrupted or schema-incompatible cache file.
    pub fn open(vault_root: &Path) -> Result<Self, IndexError> {
        let grimr_dir = vault_root.join(".grimr");
        fs::create_dir_all(&grimr_dir)?;
        let db_path = grimr_dir.join("cache.db");

        match open_and_init_file(&db_path) {
            Ok(conn) => Ok(Self { conn }),
            Err(err) => {
                tracing::warn!(
                    path = %db_path.display(),
                    error = %err,
                    "recreating corrupt or incompatible vault index cache"
                );
                remove_sqlite_files(&db_path)?;
                let conn = open_and_init_file(&db_path)?;
                Ok(Self { conn })
            }
        }
    }

    /// Opens an isolated in-memory SQLite index (for tests and benchmarks).
    pub fn open_in_memory() -> Result<Self, IndexError> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")?;
        conn.execute_batch(SCHEMA_SQL)?;
        Ok(Self { conn })
    }

    /// Performs a full vault scan using `rayon` in parallel, skipping unchanged files
    /// and committing all deletions, upserts, and link resolutions in a single SQLite transaction.
    pub fn rebuild_full(&mut self, vault: &Vault) -> Result<IndexStats, IndexError> {
        let note_ids = vault.list_markdown_notes()?;
        let existing = load_existing_notes(&self.conn)?;

        let disk_set: HashSet<&str> = note_ids.iter().map(|id| id.as_str()).collect();
        let removed_ids: Vec<String> = existing
            .keys()
            .filter(|id| !disk_set.contains(id.as_str()))
            .cloned()
            .collect();
        let added_any = note_ids
            .iter()
            .any(|id| !existing.contains_key(id.as_str()));
        let had_existing = !existing.is_empty();
        let note_set_changed = added_any || !removed_ids.is_empty();

        let outcomes: Vec<Result<RebuildOutcome, IndexError>> = note_ids
            .par_iter()
            .map(|id| {
                let abs = vault.resolve_path(id)?;
                let modified_ms = file_modified_ms(&abs);
                if let Some(&(prev_mod, prev_hash)) = existing.get(id.as_str()) {
                    if prev_mod == modified_ms && modified_ms != 0 {
                        return Ok(RebuildOutcome::Skip);
                    }
                    let raw = fs::read_to_string(&abs)?;
                    let hash = fnv1a_64(raw.as_bytes());
                    if hash == prev_hash {
                        return Ok(RebuildOutcome::TouchModified {
                            id: id.clone(),
                            modified_ms,
                        });
                    }
                    let prepared = prepare_note(id.clone(), abs, modified_ms, &raw)?;
                    return Ok(RebuildOutcome::Upsert(Box::new(prepared)));
                }
                let raw = fs::read_to_string(&abs)?;
                let prepared = prepare_note(id.clone(), abs, modified_ms, &raw)?;
                Ok(RebuildOutcome::Upsert(Box::new(prepared)))
            })
            .collect();

        let mut to_touch = Vec::new();
        let mut to_upsert = Vec::new();
        let mut skipped_notes = 0usize;

        for outcome in outcomes {
            match outcome? {
                RebuildOutcome::Skip => skipped_notes += 1,
                RebuildOutcome::TouchModified { id, modified_ms } => {
                    skipped_notes += 1;
                    to_touch.push((id, modified_ms));
                }
                RebuildOutcome::Upsert(prep) => to_upsert.push(*prep),
            }
        }

        let resolver = WikilinkResolver::new(&note_ids);
        let tx = self.conn.transaction()?;

        for id in &removed_ids {
            delete_note_rows(&tx, id)?;
        }

        if !to_touch.is_empty() {
            let mut stmt = tx.prepare_cached("UPDATE notes SET modified_ms = ?1 WHERE id = ?2")?;
            for (id, modified_ms) in &to_touch {
                stmt.execute(params![modified_ms, id.as_str()])?;
            }
        }

        for prep in &to_upsert {
            let is_existing = existing.contains_key(prep.parsed.id.as_str());
            upsert_prepared_note(&tx, prep, is_existing, &resolver)?;
        }

        if had_existing && note_set_changed {
            re_resolve_all_links(&tx, &resolver)?;
        }

        tx.commit()?;

        Ok(IndexStats {
            indexed_notes: note_ids.len(),
            updated_notes: to_upsert.len(),
            removed_notes: removed_ids.len(),
            skipped_notes,
        })
    }

    /// Incrementally applies deduplicated `VaultWatcher` events, handling Windows `\\?\`
    /// prefixes, case differences, deleted files, and ghost <-> real link transitions.
    pub fn apply_fs_events(
        &mut self,
        vault: &Vault,
        events: &[VaultFsEvent],
    ) -> Result<IndexStats, IndexError> {
        let norm_root = strip_verbatim_prefix(vault.root());
        let mut changed_ids = BTreeSet::new();
        for ev in events {
            let VaultFsEvent::Changed(path) = ev;
            if let Some(id) = path_to_note_id(&norm_root, path) {
                changed_ids.insert(id);
            }
        }

        if changed_ids.is_empty() {
            let indexed_notes = count_notes(&self.conn)?;
            return Ok(IndexStats {
                indexed_notes,
                updated_notes: 0,
                removed_notes: 0,
                skipped_notes: 0,
            });
        }

        let existing = load_existing_notes(&self.conn)?;
        let mut to_delete: Vec<NoteId> = Vec::new();
        let mut to_upsert: Vec<PreparedNote> = Vec::new();
        let mut to_touch: Vec<(NoteId, i64)> = Vec::new();
        let mut skipped_notes = 0usize;
        let mut added_any = false;

        for id in changed_ids {
            let abs = vault.resolve_path(&id)?;
            if abs.is_file() {
                let modified_ms = file_modified_ms(&abs);
                let raw = fs::read_to_string(&abs)?;
                let hash = fnv1a_64(raw.as_bytes());
                if let Some(&(prev_mod, prev_hash)) = existing.get(id.as_str()) {
                    if hash == prev_hash {
                        skipped_notes += 1;
                        if prev_mod != modified_ms {
                            to_touch.push((id, modified_ms));
                        }
                        continue;
                    }
                } else {
                    added_any = true;
                }
                to_upsert.push(prepare_note(id, abs, modified_ms, &raw)?);
            } else if !abs.exists() && existing.contains_key(id.as_str()) {
                to_delete.push(id);
            }
        }

        let had_existing = !existing.is_empty();
        let note_set_changed = added_any || !to_delete.is_empty();
        let removed_notes = to_delete.len();
        let updated_notes = to_upsert.len();

        let tx = self.conn.transaction()?;

        for id in &to_delete {
            delete_note_rows(&tx, id.as_str())?;
        }

        if !to_touch.is_empty() {
            let mut stmt = tx.prepare_cached("UPDATE notes SET modified_ms = ?1 WHERE id = ?2")?;
            for (id, modified_ms) in &to_touch {
                stmt.execute(params![modified_ms, id.as_str()])?;
            }
        }

        // Ensure `notes` reflects the new note set before building `WikilinkResolver`.
        let mut upserted_rows = Vec::with_capacity(to_upsert.len());
        for prep in &to_upsert {
            let rowid = upsert_note_header(&tx, prep)?;
            let is_existing = existing.contains_key(prep.parsed.id.as_str());
            upserted_rows.push((prep, rowid, is_existing));
        }

        let all_note_ids = load_all_note_ids(&tx)?;
        let resolver = WikilinkResolver::new(&all_note_ids);

        for (prep, rowid, is_existing) in upserted_rows {
            replace_note_details(&tx, prep, rowid, is_existing, &resolver)?;
        }

        if had_existing && note_set_changed {
            re_resolve_all_links(&tx, &resolver)?;
        }

        tx.commit()?;

        Ok(IndexStats {
            indexed_notes: all_note_ids.len(),
            updated_notes,
            removed_notes,
            skipped_notes,
        })
    }

    /// Full-text search over title, body, and tags using SQLite FTS5 `bm25` + `snippet`.
    /// Safely sanitizes arbitrary punctuation queries and falls back to `LIKE` when punctuation-only.
    pub fn search_full_text(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, IndexError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        let limit_i64 = limit.min(i64::MAX as usize) as i64;
        if let Some(fts_query) = build_fts_query(trimmed) {
            let mut stmt = self.conn.prepare_cached(
                "SELECT n.id, n.title, snippet(notes_fts, 2, '«', '»', '…', 18),
                        bm25(notes_fts, 0.0, 10.0, 1.0, 2.0) AS rank
                 FROM notes_fts
                 JOIN notes n ON n.id = notes_fts.id
                 WHERE notes_fts MATCH ?1
                 ORDER BY rank ASC, n.title ASC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![fts_query, limit_i64], |row| {
                let id: String = row.get(0)?;
                let title: String = row.get(1)?;
                let snippet: String = row.get(2)?;
                let rank: f64 = row.get(3)?;
                Ok(SearchHit {
                    id: NoteId(id),
                    title,
                    snippet,
                    score: -rank,
                })
            })?;
            let mut hits = Vec::new();
            for row in rows {
                hits.push(row?);
            }
            Ok(hits)
        } else {
            let escaped = escape_like_pattern(trimmed);
            let like_pat = format!("%{escaped}%");
            let mut stmt = self.conn.prepare_cached(
                "SELECT f.id, f.title, substr(f.body, 1, 140)
                 FROM notes_fts f
                 WHERE f.title LIKE ?1 ESCAPE '\\'
                    OR f.body LIKE ?1 ESCAPE '\\'
                    OR f.tags LIKE ?1 ESCAPE '\\'
                 ORDER BY f.title ASC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![like_pat, limit_i64], |row| {
                let id: String = row.get(0)?;
                let title: String = row.get(1)?;
                let body_head: String = row.get(2)?;
                Ok(SearchHit {
                    id: NoteId(id),
                    title,
                    snippet: body_head.trim().to_string(),
                    score: 0.0,
                })
            })?;
            let mut hits = Vec::new();
            for row in rows {
                hits.push(row?);
            }
            Ok(hits)
        }
    }

    /// Fuzzy/subsequence + substring quick-switcher ranking over indexed notes.
    /// When `query` is empty, returns notes sorted by `modified_ms DESC, title ASC`.
    pub fn quick_switch(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<QuickSwitchItem>, IndexError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let q = query.trim();
        if q.is_empty() {
            let limit_i64 = limit.min(i64::MAX as usize) as i64;
            let mut stmt = self.conn.prepare_cached(
                "SELECT id, title FROM notes ORDER BY modified_ms DESC, title ASC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit_i64], |row| {
                let id: String = row.get(0)?;
                let title: String = row.get(1)?;
                Ok(QuickSwitchItem {
                    path_display: id.clone(),
                    id: NoteId(id),
                    title,
                    score: 0,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            return Ok(out);
        }

        let q_lower = q.to_lowercase();
        let mut stmt = self.conn.prepare_cached("SELECT id, title FROM notes")?;
        let rows = stmt.query_map([], |row| {
            let id: String = row.get(0)?;
            let title: String = row.get(1)?;
            Ok((id, title))
        })?;

        let mut scored = Vec::new();
        for row in rows {
            let (id, title) = row?;
            if let Some(score) = score_quick_switch(&id, &title, &q_lower) {
                scored.push(QuickSwitchItem {
                    path_display: id.clone(),
                    id: NoteId(id),
                    title,
                    score,
                });
            }
        }

        scored.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.path_display.cmp(&b.path_display))
        });
        scored.truncate(limit);
        Ok(scored)
    }

    /// Returns deduplicated backlinks pointing to `target_id` with pre-extracted snippets.
    pub fn backlinks_of(&self, target_id: &NoteId) -> Result<Vec<BacklinkEntry>, IndexError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT l.source_id, n.title, l.snippet
             FROM links l
             JOIN notes n ON n.id = l.source_id
             WHERE l.resolved_target_id = ?1
             ORDER BY n.title ASC, l.source_id ASC, l.byte_start ASC",
        )?;
        let rows = stmt.query_map(params![target_id.as_str()], |row| {
            let source_id: String = row.get(0)?;
            let source_title: String = row.get(1)?;
            let snippet: String = row.get(2)?;
            Ok(BacklinkEntry {
                source_id: NoteId(source_id),
                source_title,
                snippet,
            })
        })?;

        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for row in rows {
            let entry = row?;
            if seen.insert(entry.source_id.clone()) {
                out.push(entry);
            }
        }
        Ok(out)
    }

    /// Returns all outgoing wikilinks from `source_id` in document order.
    pub fn outgoing_links_of(
        &self,
        source_id: &NoteId,
    ) -> Result<Vec<OutgoingLinkEntry>, IndexError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT target_raw, subpath, alias, resolved_target_id, is_embed
             FROM links
             WHERE source_id = ?1
             ORDER BY byte_start ASC",
        )?;
        let rows = stmt.query_map(params![source_id.as_str()], |row| {
            let target_raw: String = row.get(0)?;
            let subpath: Option<String> = row.get(1)?;
            let alias: Option<String> = row.get(2)?;
            let resolved: Option<String> = row.get(3)?;
            let is_embed: i64 = row.get(4)?;
            Ok(OutgoingLinkEntry {
                target_raw,
                subpath,
                alias,
                resolved_target_id: resolved.map(NoteId),
                is_embed: is_embed != 0,
            })
        })?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Extracts an in-memory graph snapshot containing all real notes, unresolved ghost nodes,
    /// deduplicated non-self edges, tags, and connection degrees.
    pub fn graph_snapshot(&self) -> Result<GraphSnapshot, IndexError> {
        let mut tags_by_note: HashMap<String, Vec<String>> = HashMap::new();
        {
            let mut stmt = self
                .conn
                .prepare_cached("SELECT note_id, tag FROM tags ORDER BY note_id ASC, tag ASC")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (note_id, tag) = row?;
                tags_by_note.entry(note_id).or_default().push(tag);
            }
        }

        let mut nodes = Vec::new();
        let mut real_idx: HashMap<String, usize> = HashMap::new();
        {
            let mut stmt = self
                .conn
                .prepare_cached("SELECT id, title FROM notes ORDER BY id ASC")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, title) = row?;
                let idx = nodes.len();
                let tags = tags_by_note.remove(&id).unwrap_or_default();
                real_idx.insert(id.clone(), idx);
                nodes.push(GraphNode {
                    key: id.clone(),
                    note_id: Some(NoteId(id.clone())),
                    label: title,
                    create_target: id,
                    is_ghost: false,
                    degree: 0,
                    tags,
                });
            }
        }

        let mut ghost_idx: HashMap<String, usize> = HashMap::new();
        let mut edges = Vec::new();
        let mut seen_edges: HashSet<(usize, usize)> = HashSet::new();

        {
            let mut stmt = self.conn.prepare_cached(
                "SELECT source_id, target_raw, resolved_target_id
                 FROM links
                 ORDER BY source_id ASC, byte_start ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })?;

            for row in rows {
                let (source_id, target_raw, resolved_target_id) = row?;
                let Some(&src_i) = real_idx.get(&source_id) else {
                    continue;
                };

                let dst_i = if let Some(target_id) =
                    resolved_target_id.filter(|id| real_idx.contains_key(id))
                {
                    real_idx[&target_id]
                } else {
                    let norm = normalize_wikilink_target(&target_raw);
                    if norm.is_empty() {
                        continue;
                    }
                    let gkey = ghost_key(&norm);
                    if let Some(&idx) = ghost_idx.get(&gkey) {
                        idx
                    } else {
                        let idx = nodes.len();
                        let label = ghost_label(&norm);
                        ghost_idx.insert(gkey.clone(), idx);
                        nodes.push(GraphNode {
                            key: gkey,
                            note_id: None,
                            label,
                            create_target: norm,
                            is_ghost: true,
                            degree: 0,
                            tags: Vec::new(),
                        });
                        idx
                    }
                };

                if src_i == dst_i {
                    continue;
                }
                let pair = (src_i.min(dst_i), src_i.max(dst_i));
                if seen_edges.insert(pair) {
                    edges.push(GraphEdge {
                        source: src_i,
                        target: dst_i,
                    });
                    nodes[src_i].degree += 1;
                    nodes[dst_i].degree += 1;
                }
            }
        }

        Ok(GraphSnapshot { nodes, edges })
    }
}

fn open_and_init_file(db_path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(db_path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;",
    )?;
    conn.execute_batch(SCHEMA_SQL)?;
    conn.execute_batch(
        "SELECT id, title, content_hash, modified_ms, frontmatter_json FROM notes LIMIT 0;
         SELECT source_id, target_raw, subpath, alias, resolved_target_id, is_embed, byte_start, snippet FROM links LIMIT 0;
         SELECT note_id, tag FROM tags LIMIT 0;
         SELECT note_id, line_num, checked, text FROM tasks LIMIT 0;
         SELECT id, title, body, tags FROM notes_fts LIMIT 0;",
    )?;
    Ok(conn)
}

fn remove_sqlite_files(db_path: &Path) -> Result<(), std::io::Error> {
    let wal = PathBuf::from(format!("{}-wal", db_path.display()));
    let shm = PathBuf::from(format!("{}-shm", db_path.display()));
    for path in [db_path, wal.as_path(), shm.as_path()] {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn file_modified_ms(abs: &Path) -> i64 {
    fs::metadata(abs)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn prepare_note(
    id: NoteId,
    abs_path: PathBuf,
    modified_ms: i64,
    raw: &str,
) -> Result<PreparedNote, IndexError> {
    let parsed = parse_note(id, abs_path, modified_ms, raw);
    let (_, body_slice, _) = split_frontmatter(raw);
    let body = body_slice.to_string();
    let tags_text = parsed.tags.join(" ");
    let frontmatter_json = serde_json::to_string(&parsed.frontmatter)?;
    let link_snippets = parsed
        .wikilinks
        .iter()
        .map(|link| extract_line_snippet(raw, link.byte_range.0))
        .collect();
    Ok(PreparedNote {
        parsed,
        body,
        tags_text,
        frontmatter_json,
        link_snippets,
    })
}

fn extract_line_snippet(raw: &str, byte_pos: usize) -> String {
    let mut clamped = byte_pos.min(raw.len());
    while clamped > 0 && !raw.is_char_boundary(clamped) {
        clamped -= 1;
    }
    let start = raw[..clamped].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let end = raw[clamped..]
        .find('\n')
        .map(|i| clamped + i)
        .unwrap_or(raw.len());
    let line = raw[start..end].trim();
    if line.chars().count() > 88 {
        let clipped: String = line.chars().take(85).collect();
        format!("{clipped}...")
    } else {
        line.to_string()
    }
}

fn load_existing_notes(conn: &Connection) -> Result<HashMap<String, (i64, u64)>, IndexError> {
    let mut stmt = conn.prepare_cached("SELECT id, modified_ms, content_hash FROM notes")?;
    let rows = stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let modified_ms: i64 = row.get(1)?;
        let hash_i64: i64 = row.get(2)?;
        Ok((id, (modified_ms, hash_i64 as u64)))
    })?;
    let mut map = HashMap::new();
    for row in rows {
        let (id, meta) = row?;
        map.insert(id, meta);
    }
    Ok(map)
}

fn load_all_note_ids(tx: &Transaction<'_>) -> Result<Vec<NoteId>, IndexError> {
    let mut stmt = tx.prepare_cached("SELECT id FROM notes ORDER BY id ASC")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(NoteId(row?));
    }
    Ok(ids)
}

fn count_notes(conn: &Connection) -> Result<usize, IndexError> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM notes", [], |r| r.get(0))?;
    Ok(count.max(0) as usize)
}

fn delete_note_rows(tx: &Transaction<'_>, id: &str) -> Result<(), IndexError> {
    let rowid: Option<i64> = tx
        .prepare_cached("SELECT rowid FROM notes WHERE id = ?1")?
        .query_row(params![id], |row| row.get(0))
        .optional()?;
    if let Some(rowid) = rowid {
        tx.prepare_cached("DELETE FROM notes WHERE rowid = ?1")?
            .execute(params![rowid])?;
        tx.prepare_cached("DELETE FROM notes_fts WHERE rowid = ?1")?
            .execute(params![rowid])?;
    }
    Ok(())
}

fn upsert_note_header(tx: &Transaction<'_>, prep: &PreparedNote) -> Result<i64, IndexError> {
    let rowid: i64 = tx
        .prepare_cached(
            "INSERT INTO notes (id, title, content_hash, modified_ms, frontmatter_json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                 title = excluded.title,
                 content_hash = excluded.content_hash,
                 modified_ms = excluded.modified_ms,
                 frontmatter_json = excluded.frontmatter_json
             RETURNING rowid",
        )?
        .query_row(
            params![
                prep.parsed.id.as_str(),
                &prep.parsed.title,
                prep.parsed.content_hash as i64,
                prep.parsed.modified_unix_ms,
                &prep.frontmatter_json,
            ],
            |row| row.get(0),
        )?;
    Ok(rowid)
}

fn replace_note_details(
    tx: &Transaction<'_>,
    prep: &PreparedNote,
    note_rowid: i64,
    is_existing: bool,
    resolver: &WikilinkResolver,
) -> Result<(), IndexError> {
    let id = prep.parsed.id.as_str();
    if is_existing {
        tx.prepare_cached("DELETE FROM links WHERE source_id = ?1")?
            .execute(params![id])?;
        tx.prepare_cached("DELETE FROM tags WHERE note_id = ?1")?
            .execute(params![id])?;
        tx.prepare_cached("DELETE FROM tasks WHERE note_id = ?1")?
            .execute(params![id])?;
        tx.prepare_cached("DELETE FROM notes_fts WHERE rowid = ?1")?
            .execute(params![note_rowid])?;
    }

    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO links
             (source_id, target_raw, subpath, alias, resolved_target_id, is_embed, byte_start, snippet)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        for (link, snippet) in prep.parsed.wikilinks.iter().zip(&prep.link_snippets) {
            let resolved = resolver.resolve(&link.target).map(NoteId::as_str);
            stmt.execute(params![
                id,
                &link.target,
                link.subpath.as_deref(),
                link.alias.as_deref(),
                resolved,
                i64::from(link.is_embed),
                link.byte_range.0 as i64,
                snippet,
            ])?;
        }
    }

    {
        let mut stmt = tx.prepare_cached("INSERT INTO tags (note_id, tag) VALUES (?1, ?2)")?;
        for tag in &prep.parsed.tags {
            stmt.execute(params![id, tag])?;
        }
    }

    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO tasks (note_id, line_num, checked, text) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for task in &prep.parsed.tasks {
            stmt.execute(params![
                id,
                task.line as i64,
                i64::from(task.checked),
                &task.text,
            ])?;
        }
    }

    tx.prepare_cached(
        "INSERT INTO notes_fts (rowid, id, title, body, tags) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![
        note_rowid,
        id,
        &prep.parsed.title,
        &prep.body,
        &prep.tags_text
    ])?;

    Ok(())
}

fn upsert_prepared_note(
    tx: &Transaction<'_>,
    prep: &PreparedNote,
    is_existing: bool,
    resolver: &WikilinkResolver,
) -> Result<(), IndexError> {
    let rowid = upsert_note_header(tx, prep)?;
    replace_note_details(tx, prep, rowid, is_existing, resolver)
}

fn re_resolve_all_links(
    tx: &Transaction<'_>,
    resolver: &WikilinkResolver,
) -> Result<(), IndexError> {
    let mut updates: Vec<(i64, Option<String>)> = Vec::new();
    {
        let mut stmt =
            tx.prepare_cached("SELECT rowid, target_raw, resolved_target_id FROM links")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        for row in rows {
            let (rowid, target_raw, old_resolved) = row?;
            let new_resolved = resolver.resolve(&target_raw).map(|id| id.0.clone());
            if new_resolved != old_resolved {
                updates.push((rowid, new_resolved));
            }
        }
    }
    if !updates.is_empty() {
        let mut upd =
            tx.prepare_cached("UPDATE links SET resolved_target_id = ?1 WHERE rowid = ?2")?;
        for (rowid, resolved) in updates {
            upd.execute(params![resolved.as_deref(), rowid])?;
        }
    }
    Ok(())
}

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

fn canonicalize_existing_or_ancestor(path: &Path) -> PathBuf {
    if path.exists() {
        return strip_verbatim_prefix(&fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()));
    }
    let mut missing = Vec::new();
    let mut cur = path.to_path_buf();
    while !cur.exists() {
        let Some(name) = cur.file_name().map(|s| s.to_os_string()) else {
            return strip_verbatim_prefix(path);
        };
        missing.push(name);
        let Some(parent) = cur.parent() else {
            return strip_verbatim_prefix(path);
        };
        cur = parent.to_path_buf();
    }
    let mut base =
        strip_verbatim_prefix(&fs::canonicalize(&cur).unwrap_or(cur));
    for part in missing.into_iter().rev() {
        base.push(part);
    }
    base
}

fn component_eq(a: &Component<'_>, b: &Component<'_>) -> bool {
    if cfg!(windows) {
        a.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
    } else {
        a == b
    }
}

fn path_to_note_id(norm_root: &Path, event_path: &Path) -> Option<NoteId> {
    let norm_event = canonicalize_existing_or_ancestor(event_path);
    let root_comps: Vec<Component<'_>> = norm_root.components().collect();
    let event_comps: Vec<Component<'_>> = norm_event.components().collect();

    if event_comps.len() <= root_comps.len() {
        return None;
    }
    for (rc, ec) in root_comps.iter().zip(event_comps.iter()) {
        if !component_eq(rc, ec) {
            return None;
        }
    }

    let mut rel = PathBuf::new();
    for comp in &event_comps[root_comps.len()..] {
        if let Component::Normal(os) = comp {
            let name = os.to_string_lossy();
            if name.starts_with('.') || name == "node_modules" || name == "target" {
                return None;
            }
            rel.push(os);
        }
    }

    let id = NoteId::from_rel_path(&rel);
    if id.as_str().len() > 3
        && id.as_str().as_bytes()[id.as_str().len() - 3..].eq_ignore_ascii_case(b".md")
    {
        Some(id)
    } else {
        None
    }
}

fn build_fts_query(query: &str) -> Option<String> {
    let mut tokens = Vec::new();
    let mut start: Option<usize> = None;

    for (idx, ch) in query.char_indices() {
        if ch.is_alphanumeric() || ch == '_' {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(s) = start.take() {
            tokens.push(&query[s..idx]);
        }
    }
    if let Some(s) = start {
        tokens.push(&query[s..]);
    }

    if tokens.is_empty() {
        None
    } else {
        Some(
            tokens
                .into_iter()
                .map(|t| format!("\"{t}\"*"))
                .collect::<Vec<_>>()
                .join(" "),
        )
    }
}

fn escape_like_pattern(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn score_quick_switch(id: &str, title: &str, q_lower: &str) -> Option<i32> {
    let title_lower = title.to_lowercase();
    let id_lower = id.to_lowercase();
    let stem_lower = resolve::strip_md_suffix(&id_lower);
    let file_stem_lower = stem_lower.rsplit('/').next().unwrap_or(stem_lower);

    let mut best: Option<i32> = None;
    let mut consider = |score: i32| {
        best = Some(best.map_or(score, |prev| prev.max(score)));
    };

    if title_lower == q_lower || file_stem_lower == q_lower || stem_lower == q_lower {
        consider(10_000);
    } else if title_lower.starts_with(q_lower) || file_stem_lower.starts_with(q_lower) {
        consider(8_000);
    } else if stem_lower.starts_with(q_lower) {
        consider(7_500);
    }

    if is_word_boundary_prefix(&title_lower, q_lower)
        || is_word_boundary_prefix(stem_lower, q_lower)
    {
        consider(6_000);
    }

    if let Some(pos) = title_lower.find(q_lower) {
        consider(4_500 - pos.min(500) as i32);
    }
    if let Some(pos) = stem_lower.find(q_lower) {
        consider(4_000 - pos.min(500) as i32);
    }

    if let Some(sub_score) = subsequence_score(&title_lower, q_lower) {
        consider(1_500 + sub_score);
    }
    if let Some(sub_score) = subsequence_score(stem_lower, q_lower) {
        consider(1_000 + sub_score);
    }

    best.map(|s| s - (id.len().min(300) as i32))
}

fn is_word_boundary_prefix(haystack: &str, needle: &str) -> bool {
    let mut prev_sep = true;
    for (idx, ch) in haystack.char_indices() {
        if prev_sep && haystack[idx..].starts_with(needle) {
            return true;
        }
        prev_sep = !ch.is_alphanumeric();
    }
    false
}

fn subsequence_score(haystack: &str, needle: &str) -> Option<i32> {
    let mut n_chars = needle.chars();
    let mut target = n_chars.next()?;
    let mut score = 0i32;
    let mut prev_match_idx: Option<usize> = None;
    let mut prev_sep = true;

    for (char_idx, ch) in haystack.char_indices() {
        if ch == target {
            if prev_sep {
                score += 20;
            }
            if let Some(prev) = prev_match_idx {
                if char_idx == prev + ch.len_utf8() {
                    score += 15;
                } else {
                    score -= 1;
                }
            }
            prev_match_idx = Some(char_idx);
            match n_chars.next() {
                Some(next_ch) => target = next_ch,
                None => return Some(score),
            }
        }
        prev_sep = !ch.is_alphanumeric();
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn open_recovers_from_corrupt_cache_db() {
        let dir = TempDir::new().unwrap();
        let grimr = dir.path().join(".grimr");
        fs::create_dir_all(&grimr).unwrap();
        fs::write(grimr.join("cache.db"), b"not a valid sqlite db").unwrap();

        let idx = VaultIndex::open(dir.path()).unwrap();
        assert_eq!(count_notes(&idx.conn).unwrap(), 0);
    }

    #[test]
    fn fts_query_sanitizer_handles_special_chars() {
        assert_eq!(
            build_fts_query("plugin-api: \"test\" (v2)*"),
            Some("\"plugin\"* \"api\"* \"test\"* \"v2\"*".to_string())
        );
        assert_eq!(build_fts_query("--- () :*\""), None);
    }

    #[test]
    fn windows_verbatim_and_deleted_paths_map_to_note_id() {
        let dir = TempDir::new().unwrap();
        let sub = dir.path().join("projects");
        fs::create_dir_all(&sub).unwrap();
        let existing_file = sub.join("Alpha.md");
        fs::write(&existing_file, "# Alpha").unwrap();

        let vault = Vault::open(dir.path()).unwrap();
        let norm_root = strip_verbatim_prefix(vault.root());

        assert_eq!(
            path_to_note_id(&norm_root, &existing_file),
            Some(NoteId("projects/Alpha.md".into()))
        );

        let deleted_file = sub.join("Deleted.md");
        assert_eq!(
            path_to_note_id(&norm_root, &deleted_file),
            Some(NoteId("projects/Deleted.md".into()))
        );

        let ignored = dir.path().join(".grimr").join("cache.md");
        assert_eq!(path_to_note_id(&norm_root, &ignored), None);

        let non_md = sub.join("diagram.canvas");
        assert_eq!(path_to_note_id(&norm_root, &non_md), None);
    }

    #[test]
    fn roundtrip_index_queries_incremental_and_graph_filter() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        fs::write(
            root.join("Alpha.md"),
            "---\ntitle: Alpha Hub\ntags: [rust, core]\n---\nSee [[Beta]] and [[projects/Missing Note|Missing]] and [[#Local]].\n",
        )
        .unwrap();
        fs::write(root.join("Beta.md"), "# Beta\nContent about fts5-search and C++.\n").unwrap();
        fs::write(root.join("Orphan.md"), "Lonely --- note.\n").unwrap();

        let vault = Vault::open(root).unwrap();
        let mut idx = VaultIndex::open(root).unwrap();
        let stats = idx.rebuild_full(&vault).unwrap();
        assert_eq!(stats.indexed_notes, 3);
        assert_eq!(stats.updated_notes, 3);

        // Second rebuild skips unchanged files
        let stats2 = idx.rebuild_full(&vault).unwrap();
        assert_eq!(stats2.skipped_notes, 3);
        assert_eq!(stats2.updated_notes, 0);

        // FTS5 search with bm25 + snippet + punctuation-only fallback
        let hits = idx.search_full_text("fts5-search", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, NoteId("Beta.md".into()));
        assert!(hits[0].snippet.contains('«'));

        let punct_hits = idx.search_full_text("---", 10).unwrap();
        assert_eq!(punct_hits.len(), 1);
        assert_eq!(punct_hits[0].id, NoteId("Orphan.md".into()));

        // Quick switch empty + fuzzy
        let qs_all = idx.quick_switch("", 10).unwrap();
        assert_eq!(qs_all.len(), 3);
        let qs_alpha = idx.quick_switch("ahub", 10).unwrap();
        assert_eq!(qs_alpha[0].id, NoteId("Alpha.md".into()));

        // Backlinks & outgoing
        let bl = idx.backlinks_of(&NoteId("Beta.md".into())).unwrap();
        assert_eq!(bl.len(), 1);
        assert_eq!(bl[0].source_id, NoteId("Alpha.md".into()));
        let out = idx.outgoing_links_of(&NoteId("Alpha.md".into())).unwrap();
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].resolved_target_id, Some(NoteId("Beta.md".into())));
        assert_eq!(out[1].resolved_target_id, None);

        // Graph snapshot & filter
        let snap = idx.graph_snapshot().unwrap();
        assert_eq!(snap.nodes.len(), 4); // 3 real + 1 ghost
        assert_eq!(snap.edges.len(), 2); // Alpha-Beta, Alpha-ghost
        let view = snap.filtered(&GraphFilter {
            query: "rust".into(),
            show_orphans: false,
            show_ghosts: false,
        });
        assert_eq!(view.visible_nodes.len(), 2); // Alpha + Beta
        assert_eq!(view.visible_edges.len(), 1);
        assert_eq!(view.matched_nodes.len(), 1);

        // Incremental create of ghost target turns ghost -> real
        let missing_abs = root.join("projects").join("Missing Note.md");
        fs::create_dir_all(missing_abs.parent().unwrap()).unwrap();
        fs::write(&missing_abs, "# Missing Note\nNow real!\n").unwrap();
        let ev_stats = idx
            .apply_fs_events(&vault, &[VaultFsEvent::Changed(missing_abs.clone())])
            .unwrap();
        assert_eq!(ev_stats.indexed_notes, 4);
        assert_eq!(ev_stats.updated_notes, 1);

        let snap2 = idx.graph_snapshot().unwrap();
        assert!(snap2.nodes.iter().all(|n| !n.is_ghost));

        // Delete Missing Note.md turns it back into ghost
        fs::remove_file(&missing_abs).unwrap();
        let del_stats = idx
            .apply_fs_events(&vault, &[VaultFsEvent::Changed(missing_abs)])
            .unwrap();
        assert_eq!(del_stats.removed_notes, 1);
        assert_eq!(del_stats.indexed_notes, 3);
        let snap3 = idx.graph_snapshot().unwrap();
        assert_eq!(snap3.nodes.iter().filter(|n| n.is_ghost).count(), 1);
    }
}
