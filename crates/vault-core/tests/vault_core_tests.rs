use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use tempfile::TempDir;
use vault_core::{
    CanvasDocument, NoteId, Vault, VaultError, VaultTreeNode, VaultWatcher,
    extract_heading_section, parse_note, rewrite_wikilinks_on_rename, split_frontmatter,
    toggle_task_at_line,
};

#[test]
fn parses_frontmatter_wikilinks_tags_headings_tasks_and_ignores_code() {
    let raw = "\
---
title: Custom Title
tags: [frontmatter-tag, rust]
status: active
---

# Top Heading

See [[Other Note]], [[Target#Sec|Display Alias]], and ![[Diagram.png]].
Inline `#not-a-tag` and `[[NotLink]]` plus https://example.com/#frag must be ignored.
Valid tags: #rust #dev/rune-ui #grimr_v1.

```rust
// #code-tag and [[CodeLink]] must NOT be extracted
let x = 1;
```

## Checklist

- [x] Ship atomic save #rust
- [ ] Wire live watcher #phase2
";

    let (fm, body, body_offset) = split_frontmatter(raw);
    assert_eq!(fm["title"], "Custom Title");
    assert_eq!(fm["status"], "active");
    assert!(body.starts_with("\n# Top Heading") || body.starts_with("# Top Heading"));
    assert!(body_offset > 0);

    let parsed = parse_note(
        NoteId("projects/test.md".into()),
        PathBuf::from("/vault/projects/test.md"),
        1_700_000_000_000,
        raw,
    );

    assert_eq!(parsed.title, "Custom Title");
    assert_eq!(parsed.headings.len(), 2);
    assert_eq!(parsed.headings[0].level, 1);
    assert_eq!(parsed.headings[0].text, "Top Heading");
    assert_eq!(parsed.headings[1].level, 2);
    assert_eq!(parsed.headings[1].text, "Checklist");

    // Wikilinks
    assert_eq!(parsed.wikilinks.len(), 3);
    assert_eq!(parsed.wikilinks[0].target, "Other Note");
    assert!(!parsed.wikilinks[0].is_embed);
    assert_eq!(parsed.wikilinks[1].target, "Target");
    assert_eq!(parsed.wikilinks[1].subpath.as_deref(), Some("#Sec"));
    assert_eq!(parsed.wikilinks[1].alias.as_deref(), Some("Display Alias"));
    assert!(parsed.wikilinks[2].is_embed);
    assert_eq!(parsed.wikilinks[2].target, "Diagram.png");

    // Tags (merged YAML + inline, deduplicated, no code/URL/heading leakage)
    assert!(parsed.tags.contains(&"frontmatter-tag".to_string()));
    assert!(parsed.tags.contains(&"rust".to_string()));
    assert!(parsed.tags.contains(&"dev/rune-ui".to_string()));
    assert!(parsed.tags.contains(&"grimr_v1".to_string()));
    assert!(parsed.tags.contains(&"phase2".to_string()));
    assert!(!parsed.tags.contains(&"not-a-tag".to_string()));
    assert!(!parsed.tags.contains(&"code-tag".to_string()));
    assert!(!parsed.tags.contains(&"frag".to_string()));
    assert_eq!(
        parsed.tags.iter().filter(|t| t.as_str() == "rust").count(),
        1,
        "tags should be deduplicated"
    );

    // Code blocks
    assert_eq!(parsed.code_blocks.len(), 1);
    assert_eq!(parsed.code_blocks[0].language, "rust");

    // Tasks
    assert_eq!(parsed.tasks.len(), 2);
    assert!(parsed.tasks[0].checked);
    assert_eq!(parsed.tasks[0].text, "Ship atomic save #rust");
    assert!(parsed.tasks[0].tags.contains(&"rust".to_string()));
    assert!(!parsed.tasks[1].checked);
    assert_eq!(parsed.tasks[1].text, "Wire live watcher #phase2");
}

#[test]
fn handles_crlf_and_malformed_frontmatter_gracefully() {
    let crlf = "---\r\ntitle: Win Note\r\n---\r\n\r\n# Heading\r\nBody";
    let (fm, body, _) = split_frontmatter(crlf);
    assert_eq!(fm["title"], "Win Note");
    assert!(body.contains("# Heading"));

    let bad_yaml = "---\n: : invalid: [yaml\n---\n# Still Parses\n";
    let (fm_bad, body_bad, _) = split_frontmatter(bad_yaml);
    assert!(fm_bad.is_null());
    assert!(body_bad.contains("# Still Parses"));
}

#[test]
fn toggles_task_checkbox_preserving_exact_content() {
    let raw = "---\ntitle: Keep Me\n---\n\n- [ ] First task\n- [x] Second task\n";
    let toggled = toggle_task_at_line(raw, 5, true).expect("line 5 is a task");
    assert_eq!(
        toggled,
        "---\ntitle: Keep Me\n---\n\n- [x] First task\n- [x] Second task\n"
    );
    let untoggled = toggle_task_at_line(&toggled, 6, false).expect("line 6 is a task");
    assert_eq!(
        untoggled,
        "---\ntitle: Keep Me\n---\n\n- [x] First task\n- [ ] Second task\n"
    );
    assert!(toggle_task_at_line(raw, 2, true).is_none());
}

#[test]
fn vault_scans_tree_skips_hidden_and_writes_atomically() {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    fs::create_dir_all(dir.path().join(".grimr")).unwrap();
    fs::create_dir_all(dir.path().join("projects")).unwrap();
    fs::write(dir.path().join(".git/HEAD"), "ref: refs/heads/main").unwrap();
    fs::write(dir.path().join(".grimr/cache.db"), "ignored").unwrap();
    fs::write(dir.path().join("Welcome.md"), "# Welcome\n").unwrap();
    fs::write(dir.path().join("projects/Note.md"), "# Note\n").unwrap();

    let vault = Vault::open(dir.path()).unwrap();
    let tree = vault.scan_tree().unwrap();

    // Folder "projects" first, then "Welcome.md"; hidden dirs excluded.
    assert_eq!(tree.len(), 2);
    assert!(matches!(&tree[0], VaultTreeNode::Folder { name, .. } if name == "projects"));
    assert!(matches!(&tree[1], VaultTreeNode::File { name, is_markdown: true, .. } if name == "Welcome.md"));

    // Atomic overwrite preserves exact bytes and leaves no leftover temp files.
    let id = NoteId("projects/Note.md".into());
    vault.write_note_atomic(&id, "# Updated Atomically\n").unwrap();
    assert_eq!(vault.read_note_raw(&id).unwrap(), "# Updated Atomically\n");

    let leftover_tmps: Vec<_> = fs::read_dir(dir.path().join("projects"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".grimr-tmp"))
        .collect();
    assert!(leftover_tmps.is_empty());

    // Create note & reject duplicate / path traversal
    let created = vault.create_note("daily/today.md", "# Today\n").unwrap();
    assert_eq!(created, NoteId("daily/today.md".into()));
    assert!(matches!(
        vault.create_note("daily/today.md", "# Dup\n"),
        Err(VaultError::AlreadyExists(_))
    ));
    assert!(matches!(
        vault.read_note_raw(&NoteId("../escape.md".into())),
        Err(VaultError::PathTraversal(_))
    ));
}

#[test]
fn parses_sample_vault_canvas_fixture() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let canvas_path = manifest_dir.join("../../tests/fixtures/sample-vault/boards/roadmap.canvas");
    let raw = fs::read_to_string(&canvas_path).expect("sample roadmap.canvas exists");
    let doc = CanvasDocument::from_json_str(&raw).expect("valid JSON Canvas 1.0");
    assert_eq!(doc.nodes.len(), 3);
    assert_eq!(doc.edges.len(), 2);
    let roundtrip = CanvasDocument::from_json_str(&doc.to_json_pretty().unwrap()).unwrap();
    assert_eq!(doc, roundtrip);
}

#[test]
fn watcher_emits_event_for_markdown_edit_and_ignores_grimr_dir() {
    let dir = TempDir::new().unwrap();
    let note_path = dir.path().join("watch-me.md");
    fs::write(&note_path, "# Initial\n").unwrap();
    fs::create_dir_all(dir.path().join(".grimr")).unwrap();

    let watcher = VaultWatcher::start(dir.path(), Duration::from_millis(80)).unwrap();

    // Write inside hidden .grimr/ should be ignored
    fs::write(dir.path().join(".grimr/state.json"), "{}").unwrap();
    // Write real markdown note should trigger event
    std::thread::sleep(Duration::from_millis(40));
    fs::write(&note_path, "# Modified\n").unwrap();

    let ev = watcher
        .receiver()
        .recv_timeout(Duration::from_secs(3))
        .expect("should receive watcher event for watch-me.md");
    match ev {
        vault_core::VaultFsEvent::Changed(p) => {
            assert!(
                p.ends_with("watch-me.md"),
                "expected watch-me.md event, got {:?}",
                p
            );
        }
    }
}

#[test]
fn rename_note_rewrites_wikilinks_preserving_aliases_subpaths_and_code_blocks() {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("projects")).unwrap();
    fs::write(dir.path().join("projects/Old Name.md"), "# Old Name\nBody\n").unwrap();
    fs::write(
        dir.path().join("Index.md"),
        "\
See [[Old Name]], [[projects/Old Name#Sec|My Alias]], and ![[Old Name#Intro]].
Ignore `[[Old Name]]` inline and fenced:
```md
[[Old Name]]
```
",
    )
    .unwrap();

    let vault = Vault::open(dir.path()).unwrap();
    let (new_id, updated) = vault
        .rename_note_and_update_links(&NoteId("projects/Old Name.md".into()), "projects/New Name")
        .unwrap();
    assert_eq!(new_id, NoteId("projects/New Name.md".into()));
    assert_eq!(updated, 1);
    assert!(!dir.path().join("projects/Old Name.md").exists());
    assert!(dir.path().join("projects/New Name.md").exists());

    let idx_raw = vault.read_note_raw(&NoteId("Index.md".into())).unwrap();
    assert!(idx_raw.contains("[[New Name]]"));
    assert!(idx_raw.contains("[[projects/New Name#Sec|My Alias]]"));
    assert!(idx_raw.contains("![[New Name#Intro]]"));
    assert!(idx_raw.contains("`[[Old Name]]`"));
    assert!(idx_raw.contains("```md\n[[Old Name]]\n```"));

    // Create folder + delete note + reject traversal
    assert_eq!(vault.create_folder("notes/sub").unwrap(), "notes/sub");
    assert!(dir.path().join("notes/sub").is_dir());
    vault.delete_note(&new_id).unwrap();
    assert!(!dir.path().join("projects/New Name.md").exists());
    assert!(matches!(
        vault.delete_note(&NoteId("../outside.md".into())),
        Err(VaultError::PathTraversal(_))
    ));
}

#[test]
fn extracts_heading_section_for_transclusion_and_noop_rewrite() {
    let md = "---\ntitle: Doc\n---\n# Intro\nHello\n## Architecture\nLine 1\n### Sub\nLine 2\n## Next\nOther\n";
    let sec = extract_heading_section(md, Some("#Architecture")).expect("section exists");
    assert!(sec.contains("## Architecture"));
    assert!(sec.contains("### Sub"));
    assert!(sec.contains("Line 2"));
    assert!(!sec.contains("## Next"));
    assert!(
        rewrite_wikilinks_on_rename(
            md,
            &NoteId("Unrelated.md".into()),
            &NoteId("Renamed.md".into())
        )
        .is_none()
    );
}
