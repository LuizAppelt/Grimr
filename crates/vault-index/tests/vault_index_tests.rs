use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tempfile::TempDir;
use vault_core::{NoteId, Vault, VaultFsEvent, VaultWatcher};
use vault_index::{GraphFilter, VaultIndex, normalize_wikilink_target, resolve_wikilink};

fn sample_vault_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/sample-vault")
}

fn write_note(root: &Path, rel: &str, content: &str) -> PathBuf {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, content).unwrap();
    path
}

fn wait_for_watcher_events(
    watcher: &VaultWatcher,
    expected_suffix: &str,
    timeout: Duration,
) -> Vec<VaultFsEvent> {
    let deadline = Instant::now() + timeout;
    let mut collected = Vec::new();
    let expected_norm = expected_suffix.replace('\\', "/");

    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match watcher
            .receiver()
            .recv_timeout(remaining.min(Duration::from_millis(250)))
        {
            Ok(ev) => {
                collected.push(ev);
                // Drain any immediately queued events from the same debounced batch.
                while let Ok(more) = watcher.receiver().try_recv() {
                    collected.push(more);
                }
                let matched = collected.iter().any(|VaultFsEvent::Changed(p)| {
                    p.to_string_lossy()
                        .replace('\\', "/")
                        .ends_with(&expected_norm)
                });
                if matched {
                    return collected;
                }
            }
            Err(_) => {}
        }
    }
    collected
}

#[test]
fn fts5_search_ranks_bm25_highlights_snippets_supports_diacritics_and_special_chars() {
    let sample_vault = Vault::open(&sample_vault_path()).unwrap();
    let mut sample_idx = VaultIndex::open_in_memory().unwrap();
    let sample_stats = sample_idx.rebuild_full(&sample_vault).unwrap();
    assert_eq!(sample_stats.indexed_notes, 5);

    // Code block contents like [[NotALink]] or #fake-tags must not leak as links/tags.
    let plugin_out = sample_idx
        .outgoing_links_of(&NoteId("specs/Plugins and API.md".into()))
        .unwrap();
    assert!(
        plugin_out.iter().all(|l| l.target_raw != "NotALink"),
        "fenced code blocks must not produce wikilinks"
    );

    // Temp vault for controlled BM25 ranking, Portuguese diacritics, and special chars.
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    write_note(
        root,
        "Constelacao.md",
        "---\ntitle: Constelação Forge\ntags: [constelação, gráfico]\n---\n\nA visualização da constelação permite navegação rápida e automação local.\n",
    );
    write_note(
        root,
        "Outro.md",
        "---\ntitle: Notas Gerais\ntags: [geral]\n---\n\nTexto curto mencionando constelação apenas uma vez no corpo.\n",
    );
    write_note(
        root,
        "EdgeSyntax.md",
        "---\ntitle: C++ & FTS5-Edge\ntags: [rust_v2]\n---\n\nHandling edge tokens: plugin-api: \"quoted\" (v2)* [[Bracketed]] ---.\n",
    );

    let vault = Vault::open(root).unwrap();
    let mut idx = VaultIndex::open(root).unwrap();
    let stats = idx.rebuild_full(&vault).unwrap();
    assert_eq!(stats.indexed_notes, 3);

    // Diacritic-folded query ("constelacao") matches "Constelação" via unicode61 remove_diacritics 2,
    // and title+tag+body match ranks above body-only match via BM25 weights.
    let hits = idx.search_full_text("constelacao", 10).unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].id, NoteId("Constelacao.md".into()));
    assert!(hits[0].score >= hits[1].score);
    assert!(
        hits[0].snippet.contains('«') && hits[0].snippet.contains('»'),
        "expected FTS5 highlight markers in snippet, got {:?}",
        hits[0].snippet
    );

    // Tag-only query still returns the tagged note.
    let tag_hits = idx.search_full_text("rust_v2", 10).unwrap();
    assert_eq!(tag_hits.len(), 1);
    assert_eq!(tag_hits[0].id, NoteId("EdgeSyntax.md".into()));

    // Special characters and malformed FTS5 syntax must never error.
    let special_queries = [
        "",
        "   \t\n  ",
        "-",
        ":",
        "*",
        "\"",
        "(",
        ")",
        "[[",
        "]]",
        "--- () :*\" [[]]",
        "plugin-api: \"quoted\" (v2)*",
        "[[Bracketed]]",
        "100% _under\\slash",
    ];
    for q in special_queries {
        let res = idx.search_full_text(q, 10);
        assert!(res.is_ok(), "query {q:?} failed: {res:?}");
    }

    let edge_hits = idx
        .search_full_text("plugin-api: \"quoted\" (v2)*", 10)
        .unwrap();
    assert_eq!(edge_hits.len(), 1);
    assert_eq!(edge_hits[0].id, NoteId("EdgeSyntax.md".into()));
    assert!(edge_hits[0].snippet.contains('«'));

    // Punctuation-only query uses safe LIKE fallback.
    let dash_hits = idx.search_full_text("---", 10).unwrap();
    assert_eq!(dash_hits.len(), 1);
    assert_eq!(dash_hits[0].id, NoteId("EdgeSyntax.md".into()));
}

#[test]
fn wikilink_resolution_backlinks_and_outgoing_links_follow_obsidian_rules() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    write_note(
        root,
        "Hub.md",
        "\
---
title: Central Hub
---
Links:
- [[folder/ExactNote]]
- [[folder/exactnote.md]]
- [[UniqueStem]]
- [[uniquestem#Section One|Alias Stem]]
- [[Shared]]
- [[a/b/c/Shared]]
- ![[folder/ExactNote#Embed Part|Embedded]]
- [[#Same Note Heading]]
- [[projects/Ghost Target#Sub|Ghost Alias]]
",
    );
    write_note(root, "folder/ExactNote.md", "# Exact Note\nBody.\n");
    write_note(root, "deep/sub/UniqueStem.md", "# Unique Stem\nBody.\n");
    write_note(root, "a/Shared.md", "# Short Shared\nBody.\n");
    write_note(root, "a/b/c/Shared.md", "# Deep Shared\nBody.\n");

    let vault = Vault::open(root).unwrap();
    let mut idx = VaultIndex::open_in_memory().unwrap();
    idx.rebuild_full(&vault).unwrap();

    // Direct slice resolver checks.
    let note_ids = vault.list_markdown_notes().unwrap();
    assert_eq!(
        resolve_wikilink("folder/ExactNote", &note_ids),
        Some(NoteId("folder/ExactNote.md".into()))
    );
    assert_eq!(
        resolve_wikilink("FOLDER/exactnote.MD", &note_ids),
        Some(NoteId("folder/ExactNote.md".into()))
    );
    assert_eq!(
        resolve_wikilink("UniqueStem", &note_ids),
        Some(NoteId("deep/sub/UniqueStem.md".into()))
    );
    // Ambiguous stem prefers shortest path (a/Shared.md over a/b/c/Shared.md).
    assert_eq!(
        resolve_wikilink("Shared", &note_ids),
        Some(NoteId("a/Shared.md".into()))
    );
    // Same-note heading link resolves to None and normalizes to empty.
    assert_eq!(resolve_wikilink("#Heading", &note_ids), None);
    assert_eq!(normalize_wikilink_target("#Heading"), "");

    // Outgoing links preserve order, subpath, alias, embed flag, and resolved target.
    let outgoing = idx.outgoing_links_of(&NoteId("Hub.md".into())).unwrap();
    assert_eq!(outgoing.len(), 9);

    assert_eq!(
        outgoing[0].resolved_target_id,
        Some(NoteId("folder/ExactNote.md".into()))
    );
    assert_eq!(
        outgoing[1].resolved_target_id,
        Some(NoteId("folder/ExactNote.md".into()))
    );
    assert_eq!(
        outgoing[2].resolved_target_id,
        Some(NoteId("deep/sub/UniqueStem.md".into()))
    );
    assert_eq!(
        outgoing[3].resolved_target_id,
        Some(NoteId("deep/sub/UniqueStem.md".into()))
    );
    assert_eq!(outgoing[3].subpath.as_deref(), Some("#Section One"));
    assert_eq!(outgoing[3].alias.as_deref(), Some("Alias Stem"));
    assert_eq!(
        outgoing[4].resolved_target_id,
        Some(NoteId("a/Shared.md".into()))
    );
    assert_eq!(
        outgoing[5].resolved_target_id,
        Some(NoteId("a/b/c/Shared.md".into()))
    );
    assert!(outgoing[6].is_embed);
    assert_eq!(
        outgoing[6].resolved_target_id,
        Some(NoteId("folder/ExactNote.md".into()))
    );
    assert_eq!(outgoing[6].subpath.as_deref(), Some("#Embed Part"));
    assert_eq!(outgoing[6].alias.as_deref(), Some("Embedded"));
    // [[#Same Note Heading]] has no cross-note target.
    assert_eq!(outgoing[7].resolved_target_id, None);
    // Unresolved ghost link.
    assert_eq!(outgoing[8].resolved_target_id, None);

    // Backlinks are deduplicated per source note (Hub links to ExactNote 3 times -> 1 backlink)
    // and include non-empty snippets.
    let bl_exact = idx
        .backlinks_of(&NoteId("folder/ExactNote.md".into()))
        .unwrap();
    assert_eq!(bl_exact.len(), 1);
    assert_eq!(bl_exact[0].source_id, NoteId("Hub.md".into()));
    assert_eq!(bl_exact[0].source_title, "Central Hub");
    assert!(!bl_exact[0].snippet.is_empty());

    let bl_unique = idx
        .backlinks_of(&NoteId("deep/sub/UniqueStem.md".into()))
        .unwrap();
    assert_eq!(bl_unique.len(), 1);
    assert_eq!(bl_unique[0].source_id, NoteId("Hub.md".into()));

    // Graph snapshot produces no edge or ghost node for same-note [[#Same Note Heading]].
    let snap = idx.graph_snapshot().unwrap();
    let ghosts: Vec<_> = snap.nodes.iter().filter(|n| n.is_ghost).collect();
    assert_eq!(ghosts.len(), 1);
    assert_eq!(ghosts[0].create_target, "projects/Ghost Target");
}

#[test]
fn incremental_watcher_updates_and_corrupt_cache_recovery() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    write_note(
        root,
        "Source.md",
        "# Source\nInitial token alpha_marker linking to [[projects/Target Note]].\n",
    );

    // 1. Corrupt .grimr/cache.db recovery.
    let grimr_dir = root.join(".grimr");
    fs::create_dir_all(&grimr_dir).unwrap();
    fs::write(grimr_dir.join("cache.db"), b"corrupt-sqlite-header-bytes").unwrap();
    fs::write(grimr_dir.join("cache.db-wal"), b"corrupt-wal").unwrap();

    let vault = Vault::open(root).unwrap();
    let mut idx = VaultIndex::open(root).unwrap();
    let stats = idx.rebuild_full(&vault).unwrap();
    assert_eq!(stats.indexed_notes, 1);

    // Initially, Target Note is a ghost node.
    let snap0 = idx.graph_snapshot().unwrap();
    assert_eq!(snap0.nodes.iter().filter(|n| n.is_ghost).count(), 1);
    assert_eq!(snap0.nodes.len(), 2);

    // Start real notify VaultWatcher.
    let watcher = VaultWatcher::start(root, Duration::from_millis(60)).unwrap();
    std::thread::sleep(Duration::from_millis(80));

    // 2. Create Target Note -> ghost transitions to real node.
    let target_rel = "projects/Target Note.md";
    write_note(root, target_rel, "# Target Note\nNow materialized on disk.\n");

    let create_events = wait_for_watcher_events(&watcher, target_rel, Duration::from_secs(5));
    assert!(
        !create_events.is_empty(),
        "expected VaultWatcher event for created note"
    );
    let create_stats = idx.apply_fs_events(&vault, &create_events).unwrap();
    assert_eq!(create_stats.indexed_notes, 2);

    let snap1 = idx.graph_snapshot().unwrap();
    assert_eq!(snap1.nodes.iter().filter(|n| n.is_ghost).count(), 0);
    assert_eq!(snap1.nodes.len(), 2);
    assert_eq!(snap1.edges.len(), 1);
    let bl = idx.backlinks_of(&NoteId(target_rel.into())).unwrap();
    assert_eq!(bl.len(), 1);
    assert_eq!(bl[0].source_id, NoteId("Source.md".into()));

    // 3. Modify Source.md -> updates FTS5 content and outgoing links.
    write_note(
        root,
        "Source.md",
        "# Source\nUpdated token beta_marker still referencing [[projects/Target Note]] and [[New Ghost]].\n",
    );
    let modify_events = wait_for_watcher_events(&watcher, "Source.md", Duration::from_secs(5));
    assert!(
        !modify_events.is_empty(),
        "expected VaultWatcher event for modified note"
    );
    idx.apply_fs_events(&vault, &modify_events).unwrap();

    assert!(idx.search_full_text("alpha_marker", 10).unwrap().is_empty());
    let beta_hits = idx.search_full_text("beta_marker", 10).unwrap();
    assert_eq!(beta_hits.len(), 1);
    assert_eq!(beta_hits[0].id, NoteId("Source.md".into()));
    assert_eq!(
        idx.outgoing_links_of(&NoteId("Source.md".into()))
            .unwrap()
            .len(),
        2
    );

    // 4. Delete Target Note.md -> real node transitions back to ghost node.
    let target_abs = root.join(target_rel);
    fs::remove_file(&target_abs).unwrap();
    let delete_events = wait_for_watcher_events(&watcher, target_rel, Duration::from_secs(5));
    assert!(
        !delete_events.is_empty(),
        "expected VaultWatcher event for deleted note"
    );
    let del_stats = idx.apply_fs_events(&vault, &delete_events).unwrap();
    assert_eq!(del_stats.indexed_notes, 1);
    assert_eq!(del_stats.removed_notes, 1);

    let snap2 = idx.graph_snapshot().unwrap();
    assert_eq!(snap2.nodes.iter().filter(|n| !n.is_ghost).count(), 1);
    assert_eq!(snap2.nodes.iter().filter(|n| n.is_ghost).count(), 2);
    assert!(
        idx.backlinks_of(&NoteId(target_rel.into()))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn graph_snapshot_deduplicates_edges_computes_degrees_and_filters() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    write_note(
        root,
        "A.md",
        "---\ntitle: Alpha\ntags: [rust, graph]\n---\n[[B]] [[B]] [[A]] [[#SelfHeading]] [[projects/Plugin API|API]]\n",
    );
    write_note(
        root,
        "B.md",
        "---\ntitle: Beta\ntags: [ui]\n---\nBack to [[A]] and [[projects/Plugin API]].\n",
    );
    write_note(
        root,
        "Orphan.md",
        "---\ntitle: Lonely Island\ntags: [rust]\n---\nNo links here.\n",
    );

    let vault = Vault::open(root).unwrap();
    let mut idx = VaultIndex::open_in_memory().unwrap();
    idx.rebuild_full(&vault).unwrap();

    let snap = idx.graph_snapshot().unwrap();
    // 3 real nodes (A, B, Orphan) + 1 ghost node (projects/Plugin API)
    assert_eq!(snap.nodes.len(), 4);
    // Deduplicated edges: (A, B), (A, ghost), (B, ghost) -> 3 edges, no self-loops.
    assert_eq!(snap.edges.len(), 3);
    assert!(snap.edges.iter().all(|e| e.source != e.target));

    let edge_pairs: HashSet<(usize, usize)> = snap
        .edges
        .iter()
        .map(|e| (e.source.min(e.target), e.source.max(e.target)))
        .collect();
    assert_eq!(edge_pairs.len(), 3);

    let node_a = snap.nodes.iter().find(|n| n.key == "A.md").unwrap();
    let node_b = snap.nodes.iter().find(|n| n.key == "B.md").unwrap();
    let node_orphan = snap.nodes.iter().find(|n| n.key == "Orphan.md").unwrap();
    let node_ghost = snap.nodes.iter().find(|n| n.is_ghost).unwrap();

    assert_eq!(node_a.degree, 2);
    assert_eq!(node_b.degree, 2);
    assert_eq!(node_orphan.degree, 0);
    assert_eq!(node_ghost.degree, 2);
    assert_eq!(node_ghost.note_id, None);
    assert_eq!(node_ghost.key, "ghost:projects/plugin api");
    assert_eq!(node_ghost.create_target, "projects/Plugin API");
    assert_eq!(node_ghost.label, "Plugin API");

    // show_orphans = false excludes degree-0 real nodes.
    let no_orphans = snap.filtered(&GraphFilter {
        query: String::new(),
        show_orphans: false,
        show_ghosts: true,
    });
    assert_eq!(no_orphans.visible_nodes.len(), 3);
    assert_eq!(no_orphans.visible_edges.len(), 3);
    let orphan_idx = snap
        .nodes
        .iter()
        .position(|n| n.key == "Orphan.md")
        .unwrap();
    assert!(!no_orphans.is_node_visible(orphan_idx));

    // show_ghosts = false excludes ghost nodes and their incident edges.
    let no_ghosts = snap.filtered(&GraphFilter {
        query: String::new(),
        show_orphans: true,
        show_ghosts: false,
    });
    assert_eq!(no_ghosts.visible_nodes.len(), 3);
    assert_eq!(no_ghosts.visible_edges.len(), 1);
    let ghost_idx = snap.nodes.iter().position(|n| n.is_ghost).unwrap();
    assert!(!no_ghosts.is_node_visible(ghost_idx));

    // Search query matches label/key/tags only among visible nodes.
    let filtered_tag = snap.filtered(&GraphFilter {
        query: "RUST".into(),
        show_orphans: false,
        show_ghosts: false,
    });
    assert_eq!(filtered_tag.visible_nodes.len(), 2); // A and B
    assert_eq!(filtered_tag.matched_nodes.len(), 1); // Only A (Orphan hidden)

    let filtered_ghost = snap.filtered(&GraphFilter {
        query: "projects/plugin".into(),
        show_orphans: true,
        show_ghosts: true,
    });
    assert!(filtered_ghost.matched_nodes.contains(&ghost_idx));
}

#[test]
#[ignore]
fn bench_10k_notes() {
    const TOTAL_NOTES: usize = 10_000;
    const FOLDERS: usize = 20;

    let dir = TempDir::new().unwrap();
    let root = dir.path();

    for f in 0..FOLDERS {
        fs::create_dir_all(root.join(format!("folder_{f:02}"))).unwrap();
    }

    for i in 0..TOTAL_NOTES {
        let folder = i % FOLDERS;
        let t1 = (i + 1) % TOTAL_NOTES;
        let t2 = (i + 7) % TOTAL_NOTES;
        let t3 = (i + 53) % TOTAL_NOTES;
        let t4 = (i + 313) % TOTAL_NOTES;

        let special_line = if i == 4242 {
            "Needle benchmark_constelacao_zenith for FTS5 latency verification.\n"
        } else {
            "Standard knowledge paragraph covering architecture, indexing, and incremental graph sync.\n"
        };

        let content = format!(
            "---\ntitle: Note {i:05}\ntags: [bench, cluster_{folder:02}, topic_{topic}]\n---\n\
             # Note {i:05}\n\n\
             {special_line}\
             References: [[Note_{t1:05}]], [[Note_{t2:05}]], [[Note_{t3:05}]], [[Note_{t4:05}]].\n\
             Additional inline tag #vault/perf and #note_{mod_tag}.\n",
            topic = i % 50,
            mod_tag = i % 25,
        );
        let path = root
            .join(format!("folder_{folder:02}"))
            .join(format!("Note_{i:05}.md"));
        fs::write(path, content).unwrap();
    }

    let vault = Vault::open(root).unwrap();
    let mut idx = VaultIndex::open(root).unwrap();

    let t_rebuild = Instant::now();
    let stats = idx.rebuild_full(&vault).unwrap();
    let rebuild_dur = t_rebuild.elapsed();
    assert_eq!(stats.indexed_notes, TOTAL_NOTES);
    assert_eq!(stats.updated_notes, TOTAL_NOTES);

    // Single-note incremental update via apply_fs_events
    let edited_path = root.join("folder_00").join("Note_00000.md");
    let edited_content = "---\ntitle: Note 00000\ntags: [bench, cluster_00, updated]\n---\n# Note 00000\n\nIncremental benchmark_incremental_probe edit.\nReferences: [[Note_00001]], [[Note_00007]], [[Note_00053]], [[Note_00313]].\n";
    fs::write(&edited_path, edited_content).unwrap();

    let t_inc = Instant::now();
    let inc_stats = idx
        .apply_fs_events(&vault, &[VaultFsEvent::Changed(edited_path)])
        .unwrap();
    let inc_dur = t_inc.elapsed();
    assert_eq!(inc_stats.indexed_notes, TOTAL_NOTES);
    assert_eq!(inc_stats.updated_notes, 1);

    let t_search = Instant::now();
    let hits = idx
        .search_full_text("benchmark_constelacao_zenith", 20)
        .unwrap();
    let search_dur = t_search.elapsed();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Note 04242");
    assert!(hits[0].snippet.contains('«'));

    let t_graph = Instant::now();
    let snap = idx.graph_snapshot().unwrap();
    let graph_dur = t_graph.elapsed();
    assert_eq!(snap.nodes.len(), TOTAL_NOTES);
    assert_eq!(snap.edges.len(), TOTAL_NOTES * 4);

    println!(
        "[bench_10k_notes] notes={} links={} | rebuild_full={:.2?} | incremental_apply={:.2?} | search_full_text={:.2?} | graph_snapshot={:.2?}",
        snap.nodes.len(),
        snap.edges.len(),
        rebuild_dur,
        inc_dur,
        search_dur,
        graph_dur,
    );
}
