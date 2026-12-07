//! Central reactive application state and off-UI-thread atomic save / file watcher orchestration.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use rune::{Span, TextEdit, Tx, Waker};
use vault_core::{
    CanvasDocument, NoteId, ParsedNote, Vault, VaultTreeNode, VaultWatcher, parse_note,
    split_frontmatter, toggle_task_at_line,
};

use crate::i18n::Locale;
use crate::theme::ForgeTheme;

pub const AUTOSAVE_DEBOUNCE_SECS: f64 = 0.30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorMode {
    Source,
    #[default]
    Split,
    Reading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RightPanelTab {
    #[default]
    Outline,
    Properties,
    Links,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveStatus {
    Saved,
    Dirty,
    Saving,
    SyncedExternal,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct BacklinkRef {
    pub source_id: NoteId,
    pub source_title: String,
    pub snippet: String,
}

pub struct TabState {
    pub id: NoteId,
    pub is_canvas: bool,
    pub editor: TextEdit,
    pub parsed: ParsedNote,
    pub canvas: Option<CanvasDocument>,
    pub dirty: bool,
    pub dirty_since: Option<f64>,
    pub word_count: usize,
    pub line_count: usize,
}

impl TabState {
    fn from_raw(vault: &Vault, id: NoteId, raw: String) -> Self {
        let abs = vault.resolve_path(&id).unwrap_or_else(|_| PathBuf::from(&id.0));
        let is_canvas = id.as_str().to_ascii_lowercase().ends_with(".canvas");
        let canvas = if is_canvas {
            CanvasDocument::from_json_str(&raw).ok()
        } else {
            None
        };
        let parsed = parse_note(id.clone(), abs, 0, &raw);
        let word_count = count_words(&raw);
        let line_count = raw.lines().count().max(1);
        let mut editor = TextEdit::new(&raw);
        editor.set_caret(0);

        Self {
            id,
            is_canvas,
            editor,
            parsed,
            canvas,
            dirty: false,
            dirty_since: None,
            word_count,
            line_count,
        }
    }

    pub fn reparse(&mut self, vault: &Vault) {
        let raw = self.editor.text.as_str();
        let abs = vault
            .resolve_path(&self.id)
            .unwrap_or_else(|_| PathBuf::from(&self.id.0));
        self.parsed = parse_note(self.id.clone(), abs, 0, raw);
        if self.is_canvas {
            self.canvas = CanvasDocument::from_json_str(raw).ok();
        }
        self.word_count = count_words(raw);
        self.line_count = raw.lines().count().max(1);
    }
}

enum WorkerCmd {
    SaveNote {
        vault: Vault,
        id: NoteId,
        content: String,
    },
}

enum WorkerMsg {
    Saved { result: Result<(), String> },
    ExternalFsChange,
}

pub struct AppState {
    pub vault: Option<Vault>,
    pub vault_name: String,
    pub tree: Vec<VaultTreeNode>,
    pub total_notes: usize,
    pub collapsed_folders: HashSet<String>,
    pub filter_query: TextEdit,
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    pub editor_mode: EditorMode,
    pub right_panel: RightPanelTab,
    pub left_sidebar_open: bool,
    pub right_sidebar_open: bool,
    pub dark: bool,
    pub locale: Locale,
    pub save_status: SaveStatus,
    pub backlinks_cache: HashMap<NoteId, Vec<BacklinkRef>>,
    worker_tx: Sender<WorkerCmd>,
    worker_rx: Receiver<WorkerMsg>,
    msg_tx: Sender<WorkerMsg>,
    waker_slot: Arc<Mutex<Option<Waker>>>,
    _watcher: Option<VaultWatcher>,
}

impl AppState {
    pub fn init_from_args() -> Self {
        let waker_slot: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
        let (cmd_tx, cmd_rx) = unbounded::<WorkerCmd>();
        let (msg_tx, msg_rx) = unbounded::<WorkerMsg>();

        // Background persistence worker — disk writes never block the GPU UI thread.
        let waker_for_save = Arc::clone(&waker_slot);
        let msg_tx_save = msg_tx.clone();
        std::thread::Builder::new()
            .name("grimr-io-worker".into())
            .spawn(move || {
                while let Ok(cmd) = cmd_rx.recv() {
                    match cmd {
                        WorkerCmd::SaveNote { vault, id, content } => {
                            let result = vault
                                .write_note_atomic(&id, &content)
                                .map_err(|e| e.to_string());
                            let _ = msg_tx_save.send(WorkerMsg::Saved { result });
                            if let Ok(guard) = waker_for_save.lock() {
                                if let Some(waker) = guard.as_ref() {
                                    waker();
                                }
                            }
                        }
                    }
                }
            })
            .ok();

        let mut state = Self {
            vault: None,
            vault_name: String::new(),
            tree: Vec::new(),
            total_notes: 0,
            collapsed_folders: HashSet::new(),
            filter_query: TextEdit::new(""),
            tabs: Vec::new(),
            active_tab: 0,
            editor_mode: EditorMode::Split,
            right_panel: RightPanelTab::Outline,
            left_sidebar_open: true,
            right_sidebar_open: true,
            dark: true,
            locale: Locale::En,
            save_status: SaveStatus::Saved,
            backlinks_cache: HashMap::new(),
            worker_tx: cmd_tx,
            worker_rx: msg_rx,
            msg_tx,
            waker_slot,
            _watcher: None,
        };

        if let Some(vault_path) = resolve_initial_vault_path() {
            state.open_vault(&vault_path);
        }
        state
    }

    pub fn install_waker(&mut self, waker: Waker) {
        if let Ok(mut guard) = self.waker_slot.lock() {
            *guard = Some(waker);
        }
    }

    pub fn open_vault(&mut self, path: &Path) {
        let Ok(vault) = Vault::open(path) else {
            return;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());

        self.vault_name = name;
        self.tree = vault.scan_tree().unwrap_or_default();
        self.total_notes = vault.list_markdown_notes().map(|n| n.len()).unwrap_or(0);
        self.tabs.clear();
        self.active_tab = 0;
        self.collapsed_folders.clear();
        self.save_status = SaveStatus::Saved;
        self.backlinks_cache = build_backlinks_map(&vault);

        // Start live filesystem watcher (bridged to UI via Waker)
        if let Ok(watcher) = VaultWatcher::start(vault.root(), Duration::from_millis(250)) {
            let rx = watcher.receiver().clone();
            let waker_slot = Arc::clone(&self.waker_slot);
            let tx = self.msg_tx.clone();
            std::thread::Builder::new()
                .name("grimr-watcher-bridge".into())
                .spawn(move || {
                    while rx.recv().is_ok() {
                        if tx.send(WorkerMsg::ExternalFsChange).is_err() {
                            break;
                        }
                        if let Ok(guard) = waker_slot.lock() {
                            if let Some(waker) = guard.as_ref() {
                                waker();
                            }
                        }
                    }
                })
                .ok();
            self._watcher = Some(watcher);
        }

        self.vault = Some(vault);

        // Open a compelling default landing note if present
        let preferred = [
            "projects/Grimr Architecture.md",
            "Welcome.md",
            "README.md",
        ];
        let mut opened = false;
        for candidate in preferred {
            let id = NoteId(candidate.into());
            if self.open_note(&id) {
                opened = true;
                break;
            }
        }
        if !opened {
            if let Some(first) = self
                .vault
                .as_ref()
                .and_then(|v| v.list_markdown_notes().ok())
                .and_then(|mut list| list.drain(..).next())
            {
                self.open_note(&first);
            }
        }
    }

    pub fn active_tab(&self) -> Option<&TabState> {
        self.tabs.get(self.active_tab)
    }

    pub fn open_note(&mut self, id: &NoteId) -> bool {
        if let Some(idx) = self.tabs.iter().position(|t| &t.id == id) {
            self.active_tab = idx;
            return true;
        }
        let Some(vault) = self.vault.as_ref() else {
            return false;
        };
        let Ok(raw) = vault.read_note_raw(id) else {
            return false;
        };
        let tab = TabState::from_raw(vault, id.clone(), raw);
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
        true
    }

    pub fn open_wikilink(&mut self, target: &str) -> bool {
        let clean = target
            .trim()
            .split('#')
            .next()
            .unwrap_or("")
            .trim()
            .trim_end_matches(".md");
        if clean.is_empty() {
            return false;
        }
        let Some(vault) = self.vault.as_ref() else {
            return false;
        };
        let notes = vault.list_markdown_notes().unwrap_or_default();
        let needle_lower = clean.to_ascii_lowercase();

        // 1. Exact relative path match (with or without .md)
        if let Some(found) = notes.iter().find(|n| {
            let s = n.as_str().trim_end_matches(".md").to_ascii_lowercase();
            s == needle_lower
        }) {
            return self.open_note(found);
        }

        // 2. Unique/first filename stem match (Obsidian shortest-path resolution)
        if let Some(found) = notes.iter().find(|n| {
            n.title_from_filename().to_ascii_lowercase() == needle_lower
        }) {
            return self.open_note(found);
        }

        false
    }

    pub fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        self.flush_tab_now(idx);
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.active_tab = 0;
        } else if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        }
    }

    pub fn create_new_note(&mut self) {
        let Some(vault) = self.vault.as_ref() else {
            return;
        };
        let mut candidate = "Untitled.md".to_string();
        let mut counter = 2usize;
        while vault
            .resolve_path(&NoteId(candidate.clone()))
            .is_ok_and(|p| p.exists())
        {
            candidate = format!("Untitled {counter}.md");
            counter += 1;
        }
        let title = candidate.strip_suffix(".md").unwrap_or(&candidate);
        let initial = format!("---\ntitle: {title}\ntags: [draft]\n---\n\n# {title}\n\n");
        if let Ok(id) = vault.create_note(&candidate, &initial) {
            self.tree = vault.scan_tree().unwrap_or_default();
            self.total_notes = vault.list_markdown_notes().map(|n| n.len()).unwrap_or(0);
            self.open_note(&id);
        }
    }

    pub fn toggle_folder(&mut self, rel_path: &str) {
        if !self.collapsed_folders.remove(rel_path) {
            self.collapsed_folders.insert(rel_path.to_string());
        }
    }

    pub fn mark_active_dirty(&mut self, tx: &mut Tx) {
        let now = tx.clock();
        if let Some(vault) = self.vault.clone() {
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                tab.dirty = true;
                tab.dirty_since = Some(now);
                tab.reparse(&vault);
                self.save_status = SaveStatus::Dirty;
                tx.wake_after(Duration::from_millis(320));
            }
        }
    }

    pub fn save_active_now(&mut self) {
        let idx = self.active_tab;
        self.flush_tab_now(idx);
    }

    fn flush_tab_now(&mut self, idx: usize) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        if !tab.dirty {
            return;
        }
        tab.dirty = false;
        tab.dirty_since = None;
        self.save_status = SaveStatus::Saving;
        let _ = self.worker_tx.send(WorkerCmd::SaveNote {
            vault,
            id: tab.id.clone(),
            content: tab.editor.text.clone(),
        });
    }

    pub fn toggle_preview_task(&mut self, task_index: usize, checked: bool, tx: &mut Tx) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let Some(task) = tab.parsed.tasks.get(task_index) else {
            return;
        };
        let line_1based = task.line;
        if let Some(updated) = toggle_task_at_line(&tab.editor.text, line_1based, checked) {
            tab.editor.text = updated;
            self.mark_active_dirty(tx);
        }
    }

    pub fn poll(&mut self, clock: f64) -> bool {
        let mut changed = false;

        // 1. Check debounced autosaves
        if let Some(vault) = self.vault.clone() {
            for tab in &mut self.tabs {
                if tab.dirty {
                    if let Some(since) = tab.dirty_since {
                        if clock - since >= AUTOSAVE_DEBOUNCE_SECS {
                            tab.dirty = false;
                            tab.dirty_since = None;
                            self.save_status = SaveStatus::Saving;
                            let _ = self.worker_tx.send(WorkerCmd::SaveNote {
                                vault: vault.clone(),
                                id: tab.id.clone(),
                                content: tab.editor.text.clone(),
                            });
                            changed = true;
                        }
                    }
                }
            }
        }

        // 2. Drain worker completions & external watcher updates
        while let Ok(msg) = self.worker_rx.try_recv() {
            changed = true;
            match msg {
                WorkerMsg::Saved { result } => match result {
                    Ok(()) => {
                        self.save_status = SaveStatus::Saved;
                        if let Some(vault) = self.vault.as_ref() {
                            self.backlinks_cache = build_backlinks_map(vault);
                        }
                    }
                    Err(e) => {
                        self.save_status = SaveStatus::Error(e);
                    }
                },
                WorkerMsg::ExternalFsChange => {
                    if let Some(vault) = self.vault.clone() {
                        self.tree = vault.scan_tree().unwrap_or_default();
                        self.total_notes =
                            vault.list_markdown_notes().map(|n| n.len()).unwrap_or(0);
                        self.backlinks_cache = build_backlinks_map(&vault);
                        for tab in &mut self.tabs {
                            if !tab.dirty {
                                if let Ok(disk_raw) = vault.read_note_raw(&tab.id) {
                                    if disk_raw != tab.editor.text {
                                        tab.editor = TextEdit::new(&disk_raw);
                                        tab.reparse(&vault);
                                        self.save_status = SaveStatus::SyncedExternal;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        changed
    }

    pub fn backlinks_for(&self, id: &NoteId) -> &[BacklinkRef] {
        self.backlinks_cache
            .get(id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

fn resolve_initial_vault_path() -> Option<PathBuf> {
    let args = rune::extra_args();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--vault" {
            if let Some(p) = iter.next() {
                return Some(PathBuf::from(p));
            }
        } else if let Some(rest) = arg.strip_prefix("--vault=") {
            return Some(PathBuf::from(rest));
        }
    }

    // Default to bundled sample vault when running from workspace root
    let sample = PathBuf::from("tests/fixtures/sample-vault");
    if sample.is_dir() {
        return Some(sample);
    }
    None
}

fn count_words(s: &str) -> usize {
    let (_, body, _) = split_frontmatter(s);
    body.split_whitespace().count()
}

fn build_backlinks_map(vault: &Vault) -> HashMap<NoteId, Vec<BacklinkRef>> {
    let mut map: HashMap<NoteId, Vec<BacklinkRef>> = HashMap::new();
    let notes = vault.list_markdown_notes().unwrap_or_default();

    let mut stem_index: HashMap<String, NoteId> = HashMap::new();
    for id in &notes {
        stem_index
            .entry(id.title_from_filename().to_ascii_lowercase())
            .or_insert_with(|| id.clone());
        stem_index.insert(
            id.as_str().trim_end_matches(".md").to_ascii_lowercase(),
            id.clone(),
        );
    }

    for src_id in &notes {
        let Ok(raw) = vault.read_note_raw(src_id) else {
            continue;
        };
        let Ok(parsed) = vault.read_and_parse_note(src_id) else {
            continue;
        };
        let mut added_targets = HashSet::new();
        for link in &parsed.wikilinks {
            let key = link
                .target
                .trim()
                .trim_end_matches(".md")
                .to_ascii_lowercase();
            if let Some(target_id) = stem_index.get(&key) {
                if target_id != src_id && added_targets.insert(target_id.clone()) {
                    let snippet = extract_line_snippet(&raw, link.byte_range.0);
                    map.entry(target_id.clone()).or_default().push(BacklinkRef {
                        source_id: src_id.clone(),
                        source_title: parsed.title.clone(),
                        snippet,
                    });
                }
            }
        }
    }
    map
}

fn extract_line_snippet(raw: &str, byte_pos: usize) -> String {
    let start = raw[..byte_pos.min(raw.len())]
        .rfind('\n')
        .map(|i| i + 1)
        .unwrap_or(0);
    let end = raw[byte_pos.min(raw.len())..]
        .find('\n')
        .map(|i| byte_pos + i)
        .unwrap_or(raw.len());
    let line = raw[start..end].trim();
    if line.chars().count() > 88 {
        let clipped: String = line.chars().take(85).collect();
        format!("{clipped}...")
    } else {
        line.to_string()
    }
}

/// Converts Obsidian `[[wikilinks]]` outside code fences into standard Markdown links
/// pointing to `grimr-note://<target>` so `rune_kit::Markdown::on_link` makes them clickable,
/// and strips YAML frontmatter (rendered cleanly in our Properties header bar).
pub fn prepare_preview_markdown(raw: &str) -> String {
    let (_, body, _) = split_frontmatter(raw);
    let mut out = String::with_capacity(body.len() + 64);
    let mut in_fence = false;

    for line in body.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
            continue;
        }
        // Rewrite Obsidian callout header `> [!tip] Title` into bold label inside blockquote
        if let Some(rest) = trimmed.strip_prefix("> [!") {
            if let Some(close) = rest.find(']') {
                let kind = rest[..close].to_ascii_uppercase();
                let title = rest[close + 1..].trim();
                if title.is_empty() {
                    out.push_str(&format!("> **[{kind}]**\n"));
                } else {
                    out.push_str(&format!("> **[{kind}] {title}**\n"));
                }
                continue;
            }
        }
        out.push_str(&rewrite_wikilinks_in_line(line));
    }

    out
}

fn rewrite_wikilinks_in_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut in_inline_code = false;

    while i < bytes.len() {
        if bytes[i] == b'`' {
            in_inline_code = !in_inline_code;
            out.push('`');
            i += 1;
            continue;
        }
        if !in_inline_code {
            let is_embed = bytes[i] == b'!'
                && i + 2 < bytes.len()
                && bytes[i + 1] == b'['
                && bytes[i + 2] == b'[';
            let is_link = bytes[i] == b'[' && i + 1 < bytes.len() && bytes[i + 1] == b'[';
            if is_embed || is_link {
                let content_start = if is_embed { i + 3 } else { i + 2 };
                if let Some(rel_end) = line[content_start..].find("]]") {
                    let inner = &line[content_start..content_start + rel_end];
                    if !inner.is_empty() && !inner.contains('[') {
                        let (target_part, alias) = match inner.split_once('|') {
                            Some((t, a)) => (t.trim(), Some(a.trim())),
                            None => (inner.trim(), None),
                        };
                        let display = alias.unwrap_or(target_part);
                        let encoded = target_part.replace(' ', "%20");
                        if is_embed {
                            out.push_str(&format!("[↗ {display}](grimr-note://{encoded})"));
                        } else {
                            out.push_str(&format!("[{display}](grimr-note://{encoded})"));
                        }
                        i = content_start + rel_end + 2;
                        continue;
                    }
                }
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Computes extra syntax highlight spans for `[[wikilinks]]`, `![[embeds]]`, and `#tags`
/// inside the `CodeEditor` source view.
pub fn editor_extra_spans(parsed: &ParsedNote, raw: &str, theme: &ForgeTheme) -> Vec<Span> {
    let mut spans = Vec::new();
    for link in &parsed.wikilinks {
        if link.byte_range.1 <= raw.len() {
            spans.push(
                Span::new(link.byte_range.0, link.byte_range.1)
                    .color(theme.accent)
                    .bold(),
            );
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_wikilinks_for_preview_and_skips_code_blocks() {
        let md = "---\ntitle: X\n---\n\nSee [[Target|Alias]] and `[[Code]]`.\n```rust\n// [[Fence]]\n```\n";
        let rendered = prepare_preview_markdown(md);
        assert!(rendered.contains("[Alias](grimr-note://Target)"));
        assert!(rendered.contains("`[[Code]]`"));
        assert!(rendered.contains("// [[Fence]]"));
        assert!(!rendered.contains("title: X"));
    }
}
