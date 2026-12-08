//! Central reactive application state and off-UI-thread atomic save, index, and watcher orchestration.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use rune::{FileDialogOptions, Span, TextEdit, Tx, Waker};
use vault_core::{
    CanvasDocument, NoteId, ParsedNote, Vault, VaultError, VaultFsEvent, VaultTreeNode,
    VaultWatcher, parse_note, split_frontmatter, toggle_task_at_line,
};
use vault_index::{
    BacklinkEntry, GraphSnapshot, QuickSwitchItem, SearchHit, VaultIndex, normalize_wikilink_target,
    resolve_wikilink,
};

use crate::graph::GraphViewState;
use crate::i18n::{Locale, strings};
use crate::theme::ForgeTheme;

pub const AUTOSAVE_DEBOUNCE_SECS: f64 = 0.30;
const OVERLAY_RESULT_LIMIT: usize = 30;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveOverlay {
    #[default]
    None,
    QuickSwitcher,
    CommandPalette,
    GlobalSearch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandId {
    QuickSwitcher,
    GlobalSearch,
    ToggleGraph,
    ToggleGraphFocus,
    NewNote,
    SaveNote,
    ToggleTheme,
    ToggleLocale,
    ToggleSidebar,
    ToggleInspector,
    ModeSource,
    ModeSplit,
    ModeReading,
    OpenVault,
}

#[derive(Debug, Clone, Copy)]
pub struct PaletteCommand {
    pub id: CommandId,
    pub label: &'static str,
    pub shortcut: &'static str,
}

#[derive(Debug, Clone)]
pub struct BacklinkRef {
    pub source_id: NoteId,
    pub source_title: String,
    pub snippet: String,
}

impl From<BacklinkEntry> for BacklinkRef {
    fn from(entry: BacklinkEntry) -> Self {
        Self {
            source_id: entry.source_id,
            source_title: entry.source_title,
            snippet: entry.snippet,
        }
    }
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
    Saved {
        id: NoteId,
        result: Result<(), String>,
    },
    ExternalFsChange(Vec<VaultFsEvent>),
}

pub enum IndexCmd {
    OpenVault {
        vault: Vault,
        active_id: Option<NoteId>,
    },
    NoteSaved {
        id: NoteId,
        active_id: Option<NoteId>,
    },
    FsEvents {
        events: Vec<VaultFsEvent>,
        active_id: Option<NoteId>,
    },
    QueryQuickSwitch {
        seq: u64,
        query: String,
        limit: usize,
    },
    QueryGlobalSearch {
        seq: u64,
        query: String,
        limit: usize,
    },
    RequestBacklinks {
        id: NoteId,
    },
    RequestGraphSnapshot,
}

pub enum IndexMsg {
    VaultIndexed {
        total_notes: usize,
        note_ids: Vec<NoteId>,
        tree: Option<Vec<VaultTreeNode>>,
        snapshot: GraphSnapshot,
        active_id: Option<NoteId>,
        active_backlinks: Vec<BacklinkRef>,
    },
    QuickSwitchResults {
        seq: u64,
        items: Vec<QuickSwitchItem>,
    },
    GlobalSearchResults {
        seq: u64,
        hits: Vec<SearchHit>,
    },
    BacklinksLoaded {
        id: NoteId,
        backlinks: Vec<BacklinkRef>,
    },
    GraphUpdated {
        total_notes: usize,
        note_ids: Vec<NoteId>,
        tree: Option<Vec<VaultTreeNode>>,
        snapshot: GraphSnapshot,
    },
}

pub struct AppState {
    pub vault: Option<Vault>,
    pub vault_name: String,
    pub tree: Vec<VaultTreeNode>,
    pub total_notes: usize,
    pub indexed_note_ids: Vec<NoteId>,
    pub graph_snapshot: GraphSnapshot,
    pub graph: GraphViewState,
    pub graph_view_open: bool,
    prev_sidebars: Option<(bool, bool)>,
    last_poll_clock: Option<f64>,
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
    pub overlay: ActiveOverlay,
    pub overlay_query: TextEdit,
    pub overlay_selected: usize,
    pub qs_seq: u64,
    pub gs_seq: u64,
    pub qs_results: Vec<QuickSwitchItem>,
    pub gs_results: Vec<SearchHit>,
    worker_tx: Sender<WorkerCmd>,
    worker_rx: Receiver<WorkerMsg>,
    msg_tx: Sender<WorkerMsg>,
    pub index_tx: Sender<IndexCmd>,
    index_rx: Receiver<IndexMsg>,
    waker_slot: Arc<Mutex<Option<Waker>>>,
    _watcher: Option<VaultWatcher>,
}

impl AppState {
    pub fn init_from_args() -> Self {
        let waker_slot: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
        let (cmd_tx, cmd_rx) = unbounded::<WorkerCmd>();
        let (msg_tx, msg_rx) = unbounded::<WorkerMsg>();
        let (index_tx, index_cmd_rx) = unbounded::<IndexCmd>();
        let (index_msg_tx, index_rx) = unbounded::<IndexMsg>();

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
                            let _ = msg_tx_save.send(WorkerMsg::Saved { id, result });
                            wake_ui(&waker_for_save);
                        }
                    }
                }
            })
            .ok();

        // Dedicated SQLite FTS5 + graph indexing worker — all index/tree scans stay off-thread.
        let waker_for_index = Arc::clone(&waker_slot);
        std::thread::Builder::new()
            .name("grimr-index-worker".into())
            .spawn(move || {
                run_index_worker(index_cmd_rx, index_msg_tx, waker_for_index);
            })
            .ok();

        let mut state = Self {
            vault: None,
            vault_name: String::new(),
            tree: Vec::new(),
            total_notes: 0,
            indexed_note_ids: Vec::new(),
            graph_snapshot: GraphSnapshot::default(),
            graph: GraphViewState::default(),
            graph_view_open: false,
            prev_sidebars: None,
            last_poll_clock: None,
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
            overlay: ActiveOverlay::None,
            overlay_query: TextEdit::new(""),
            overlay_selected: 0,
            qs_seq: 0,
            gs_seq: 0,
            qs_results: Vec::new(),
            gs_results: Vec::new(),
            worker_tx: cmd_tx,
            worker_rx: msg_rx,
            msg_tx,
            index_tx,
            index_rx,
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
        self.indexed_note_ids.clear();
        collect_md_from_tree(&self.tree, &mut self.indexed_note_ids);
        self.total_notes = self.indexed_note_ids.len();
        self.tabs.clear();
        self.active_tab = 0;
        self.collapsed_folders.clear();
        self.save_status = SaveStatus::Saved;
        self.backlinks_cache.clear();
        self.graph_snapshot = GraphSnapshot::default();
        self.graph = GraphViewState::default();
        self.qs_results.clear();
        self.gs_results.clear();
        self.overlay = ActiveOverlay::None;

        // Start live filesystem watcher (bridged to UI via Waker, preserving changed paths)
        if let Ok(watcher) = VaultWatcher::start(vault.root(), Duration::from_millis(250)) {
            let rx = watcher.receiver().clone();
            let waker_slot = Arc::clone(&self.waker_slot);
            let tx = self.msg_tx.clone();
            std::thread::Builder::new()
                .name("grimr-watcher-bridge".into())
                .spawn(move || {
                    while let Ok(first) = rx.recv() {
                        let mut batch = vec![first];
                        batch.extend(rx.try_iter());
                        if tx.send(WorkerMsg::ExternalFsChange(batch)).is_err() {
                            break;
                        }
                        wake_ui(&waker_slot);
                    }
                })
                .ok();
            self._watcher = Some(watcher);
        }

        self.vault = Some(vault.clone());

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
            if let Some(first) = self.indexed_note_ids.first().cloned() {
                self.open_note(&first);
            }
        }

        let active_id = self.active_tab().map(|t| t.id.clone());
        let _ = self.index_tx.send(IndexCmd::OpenVault { vault, active_id });
    }

    pub fn active_tab(&self) -> Option<&TabState> {
        self.tabs.get(self.active_tab)
    }

    pub fn open_note(&mut self, id: &NoteId) -> bool {
        if let Some(idx) = self.tabs.iter().position(|t| &t.id == id) {
            self.active_tab = idx;
            self.exit_graph_view();
            if !self.backlinks_cache.contains_key(id) {
                let _ = self.index_tx.send(IndexCmd::RequestBacklinks { id: id.clone() });
            }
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
        self.exit_graph_view();
        if !self.backlinks_cache.contains_key(id) {
            let _ = self.index_tx.send(IndexCmd::RequestBacklinks { id: id.clone() });
        }
        true
    }

    pub fn open_wikilink(&mut self, target: &str) -> bool {
        let clean = normalize_wikilink_target(target);
        if clean.is_empty() {
            return false;
        }
        let Some(vault) = self.vault.clone() else {
            return false;
        };

        // Resolve against cached note IDs (falling back to disk scan only if cache is empty).
        let resolved = if !self.indexed_note_ids.is_empty() {
            resolve_wikilink(&clean, &self.indexed_note_ids)
        } else {
            let notes = vault.list_markdown_notes().unwrap_or_default();
            resolve_wikilink(&clean, &notes)
        };

        if let Some(found) = resolved {
            return self.open_note(&found);
        }

        // Unresolved wikilink -> create <clean>.md with Forge Mono YAML frontmatter.
        let rel_path = format!("{clean}.md");
        let title = clean.rsplit('/').next().unwrap_or(&clean);
        let initial = format!("---\ntitle: {title}\n---\n\n# {title}\n\n");
        match vault.create_note(&rel_path, &initial) {
            Ok(id) => {
                if !self.indexed_note_ids.contains(&id) {
                    self.indexed_note_ids.push(id.clone());
                    self.indexed_note_ids.sort_by(|a, b| a.0.cmp(&b.0));
                }
                self.total_notes = self.indexed_note_ids.len();
                self.tree = vault.scan_tree().unwrap_or_default();
                let opened = self.open_note(&id);
                let _ = self.index_tx.send(IndexCmd::NoteSaved {
                    id: id.clone(),
                    active_id: Some(id),
                });
                opened
            }
            Err(VaultError::AlreadyExists(existing)) => self.open_note(&NoteId(existing)),
            Err(_) => false,
        }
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
            if !self.indexed_note_ids.contains(&id) {
                self.indexed_note_ids.push(id.clone());
                self.indexed_note_ids.sort_by(|a, b| a.0.cmp(&b.0));
            }
            self.tree = vault.scan_tree().unwrap_or_default();
            self.total_notes = self.indexed_note_ids.len();
            self.open_note(&id);
            let _ = self.index_tx.send(IndexCmd::NoteSaved {
                id: id.clone(),
                active_id: Some(id),
            });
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

    // ── Graph view hooks (Constelação Forge) ───────────────────────────────────────────────────

    pub fn toggle_graph_view(&mut self) {
        if self.graph_view_open {
            self.exit_graph_view();
        } else {
            self.graph_view_open = true;
            if self.graph.sim.nodes.is_empty() && !self.graph_snapshot.nodes.is_empty() {
                self.graph.sync_snapshot(&self.graph_snapshot);
            }
            let _ = self.index_tx.send(IndexCmd::RequestGraphSnapshot);
        }
    }

    pub fn exit_graph_view(&mut self) {
        if self.graph.focus_mode {
            self.restore_focus_sidebars();
        }
        self.graph_view_open = false;
    }

    pub fn toggle_graph_focus(&mut self) {
        if !self.graph_view_open {
            self.graph_view_open = true;
            if self.graph.sim.nodes.is_empty() && !self.graph_snapshot.nodes.is_empty() {
                self.graph.sync_snapshot(&self.graph_snapshot);
            }
            let _ = self.index_tx.send(IndexCmd::RequestGraphSnapshot);
        }
        if self.graph.focus_mode {
            self.restore_focus_sidebars();
        } else {
            self.prev_sidebars = Some((self.left_sidebar_open, self.right_sidebar_open));
            self.graph.focus_mode = true;
            self.left_sidebar_open = false;
            self.right_sidebar_open = false;
        }
    }

    fn restore_focus_sidebars(&mut self) {
        self.graph.focus_mode = false;
        if let Some((left, right)) = self.prev_sidebars.take() {
            self.left_sidebar_open = left;
            self.right_sidebar_open = right;
        }
    }

    pub fn open_graph_node(&mut self, idx: usize) -> bool {
        let Some(node) = self.graph.sim.nodes.get(idx).cloned() else {
            return false;
        };
        self.exit_graph_view();
        if let Some(note_id) = node.note_id {
            self.open_note(&note_id)
        } else {
            self.open_wikilink(&node.create_target)
        }
    }

    /// Blocks briefly for initial off-thread snapshot & settles layout for deterministic `--scene` captures.
    pub fn prepare_graph_scene(&mut self, focus: bool, dark: bool) {
        self.dark = dark;
        self.graph_view_open = true;
        if focus && !self.graph.focus_mode {
            self.toggle_graph_focus();
        }
        if self.graph_snapshot.nodes.is_empty() {
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while std::time::Instant::now() < deadline {
                if let Ok(msg) = self.index_rx.recv_timeout(Duration::from_millis(50)) {
                    self.apply_index_msg(msg);
                    if !self.graph_snapshot.nodes.is_empty() {
                        break;
                    }
                }
            }
        }
        if self.graph.sim.nodes.is_empty() && !self.graph_snapshot.nodes.is_empty() {
            self.graph.sync_snapshot(&self.graph_snapshot);
        }
        let filter = self.graph.filter();
        for _ in 0..90 {
            if self.graph.sim.is_sleeping() {
                break;
            }
            self.graph.sim.step(1.0 / 60.0, &filter);
        }
        // Highlight the highest-degree hub node so captures showcase focus + 1-hop neighborhood.
        if let Some((hub_idx, _)) = self
            .graph
            .sim
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| !n.is_ghost)
            .max_by_key(|(_, n)| n.degree)
        {
            self.graph.selected_node = Some(hub_idx);
        }
    }

    // ── Forge Mono overlays (Quick Switcher, Command Palette, Global Search) ───────────────────

    pub fn open_quick_switcher(&mut self) {
        self.overlay = ActiveOverlay::QuickSwitcher;
        self.overlay_query = TextEdit::new("");
        self.overlay_selected = 0;
        self.dispatch_quick_switch_query();
    }

    pub fn open_command_palette(&mut self) {
        self.overlay = ActiveOverlay::CommandPalette;
        self.overlay_query = TextEdit::new("");
        self.overlay_selected = 0;
    }

    pub fn open_global_search(&mut self) {
        self.overlay = ActiveOverlay::GlobalSearch;
        self.overlay_query = TextEdit::new("");
        self.overlay_selected = 0;
        self.gs_seq += 1;
        self.gs_results.clear();
    }

    pub fn close_overlay(&mut self) {
        self.overlay = ActiveOverlay::None;
        self.overlay_selected = 0;
    }

    pub fn overlay_on_query_change(&mut self) {
        self.overlay_selected = 0;
        match self.overlay {
            ActiveOverlay::None => {}
            ActiveOverlay::QuickSwitcher => self.dispatch_quick_switch_query(),
            ActiveOverlay::CommandPalette => self.clamp_overlay_selection(),
            ActiveOverlay::GlobalSearch => self.dispatch_global_search_query(),
        }
    }

    fn dispatch_quick_switch_query(&mut self) {
        self.qs_seq += 1;
        let _ = self.index_tx.send(IndexCmd::QueryQuickSwitch {
            seq: self.qs_seq,
            query: self.overlay_query.text.clone(),
            limit: OVERLAY_RESULT_LIMIT,
        });
    }

    fn dispatch_global_search_query(&mut self) {
        self.gs_seq += 1;
        let query = self.overlay_query.text.trim().to_string();
        if query.is_empty() {
            self.gs_results.clear();
            return;
        }
        let _ = self.index_tx.send(IndexCmd::QueryGlobalSearch {
            seq: self.gs_seq,
            query,
            limit: OVERLAY_RESULT_LIMIT,
        });
    }

    pub fn quick_switcher_create_target(&self) -> Option<String> {
        if self.overlay != ActiveOverlay::QuickSwitcher {
            return None;
        }
        let clean = normalize_wikilink_target(&self.overlay_query.text);
        if clean.is_empty() {
            return None;
        }
        let exists = self.indexed_note_ids.iter().any(|id| {
            let s = id.as_str();
            let stem = s.strip_suffix(".md").unwrap_or(s);
            stem.eq_ignore_ascii_case(&clean)
        });
        (!exists).then_some(clean)
    }

    pub fn filtered_commands(&self) -> Vec<PaletteCommand> {
        let tr = strings(self.locale);
        let all = [
            PaletteCommand { id: CommandId::QuickSwitcher, label: tr.cmd_quick_switcher, shortcut: "Ctrl+O" },
            PaletteCommand { id: CommandId::GlobalSearch, label: tr.cmd_global_search, shortcut: "Ctrl+Shift+F" },
            PaletteCommand { id: CommandId::ToggleGraph, label: tr.cmd_toggle_graph, shortcut: "Ctrl+G" },
            PaletteCommand { id: CommandId::ToggleGraphFocus, label: tr.cmd_toggle_graph_focus, shortcut: "F11" },
            PaletteCommand { id: CommandId::NewNote, label: tr.cmd_new_note, shortcut: "Ctrl+N" },
            PaletteCommand { id: CommandId::SaveNote, label: tr.cmd_save_note, shortcut: "Ctrl+S" },
            PaletteCommand { id: CommandId::ToggleTheme, label: tr.cmd_toggle_theme, shortcut: "Ctrl+Shift+T" },
            PaletteCommand { id: CommandId::ToggleLocale, label: tr.cmd_toggle_locale, shortcut: "" },
            PaletteCommand { id: CommandId::ToggleSidebar, label: tr.cmd_toggle_sidebar, shortcut: "Ctrl+B" },
            PaletteCommand { id: CommandId::ToggleInspector, label: tr.cmd_toggle_inspector, shortcut: "" },
            PaletteCommand { id: CommandId::ModeSource, label: tr.cmd_mode_source, shortcut: "Ctrl+1" },
            PaletteCommand { id: CommandId::ModeSplit, label: tr.cmd_mode_split, shortcut: "Ctrl+2" },
            PaletteCommand { id: CommandId::ModeReading, label: tr.cmd_mode_reading, shortcut: "Ctrl+3" },
            PaletteCommand { id: CommandId::OpenVault, label: tr.cmd_open_vault, shortcut: "" },
        ];
        let q = self.overlay_query.text.trim().to_ascii_lowercase();
        if q.is_empty() {
            return all.to_vec();
        }
        all.into_iter()
            .filter(|cmd| {
                cmd.label.to_ascii_lowercase().contains(&q)
                    || cmd.shortcut.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn overlay_item_count(&self) -> usize {
        match self.overlay {
            ActiveOverlay::None => 0,
            ActiveOverlay::QuickSwitcher => {
                self.qs_results.len() + usize::from(self.quick_switcher_create_target().is_some())
            }
            ActiveOverlay::CommandPalette => self.filtered_commands().len(),
            ActiveOverlay::GlobalSearch => self.gs_results.len(),
        }
    }

    fn clamp_overlay_selection(&mut self) {
        let len = self.overlay_item_count();
        if len == 0 {
            self.overlay_selected = 0;
        } else if self.overlay_selected >= len {
            self.overlay_selected = len - 1;
        }
    }

    pub fn overlay_move_selection(&mut self, delta: isize) {
        let len = self.overlay_item_count();
        if len == 0 {
            self.overlay_selected = 0;
            return;
        }
        let cur = self.overlay_selected.min(len - 1) as isize;
        self.overlay_selected = (cur + delta).clamp(0, (len - 1) as isize) as usize;
    }

    pub fn overlay_submit(&mut self, tx: &mut Tx) {
        self.clamp_overlay_selection();
        self.overlay_activate_index(self.overlay_selected, tx);
    }

    pub fn overlay_activate_index(&mut self, idx: usize, tx: &mut Tx) {
        match self.overlay {
            ActiveOverlay::None => {}
            ActiveOverlay::QuickSwitcher => {
                if let Some(item) = self.qs_results.get(idx).cloned() {
                    self.close_overlay();
                    self.open_note(&item.id);
                } else if idx == self.qs_results.len() {
                    if let Some(target) = self.quick_switcher_create_target() {
                        self.close_overlay();
                        self.open_wikilink(&target);
                    }
                }
            }
            ActiveOverlay::CommandPalette => {
                let cmds = self.filtered_commands();
                if let Some(cmd) = cmds.get(idx).copied() {
                    self.run_command(cmd.id, tx);
                }
            }
            ActiveOverlay::GlobalSearch => {
                if let Some(hit) = self.gs_results.get(idx).cloned() {
                    self.close_overlay();
                    self.open_note(&hit.id);
                }
            }
        }
    }

    pub fn run_command(&mut self, cmd: CommandId, tx: &mut Tx) {
        match cmd {
            CommandId::QuickSwitcher => self.open_quick_switcher(),
            CommandId::GlobalSearch => self.open_global_search(),
            CommandId::ToggleGraph => {
                self.close_overlay();
                self.toggle_graph_view();
            }
            CommandId::ToggleGraphFocus => {
                self.close_overlay();
                self.toggle_graph_focus();
            }
            CommandId::NewNote => {
                self.close_overlay();
                self.create_new_note();
            }
            CommandId::SaveNote => {
                self.close_overlay();
                self.save_active_now();
            }
            CommandId::ToggleTheme => {
                self.close_overlay();
                self.dark = !self.dark;
            }
            CommandId::ToggleLocale => {
                self.close_overlay();
                self.locale = self.locale.toggle();
            }
            CommandId::ToggleSidebar => {
                self.close_overlay();
                self.left_sidebar_open = !self.left_sidebar_open;
            }
            CommandId::ToggleInspector => {
                self.close_overlay();
                self.right_sidebar_open = !self.right_sidebar_open;
            }
            CommandId::ModeSource => {
                self.close_overlay();
                self.exit_graph_view();
                self.editor_mode = EditorMode::Source;
            }
            CommandId::ModeSplit => {
                self.close_overlay();
                self.exit_graph_view();
                self.editor_mode = EditorMode::Split;
            }
            CommandId::ModeReading => {
                self.close_overlay();
                self.exit_graph_view();
                self.editor_mode = EditorMode::Reading;
            }
            CommandId::OpenVault => {
                self.close_overlay();
                let opts = FileDialogOptions {
                    title: strings(self.locale).open_vault.to_string(),
                    directory: self.vault.as_ref().map(|v| v.root().to_path_buf()),
                    ..FileDialogOptions::default()
                };
                tx.open_folder(opts, |s: &mut AppState, res, _| {
                    if let Ok(Some(path)) = res {
                        s.open_vault(&path);
                    }
                });
            }
        }
    }

    pub fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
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

        // 2. Drain IO persistence & watcher bridge completions
        while let Ok(msg) = self.worker_rx.try_recv() {
            changed = true;
            match msg {
                WorkerMsg::Saved { id, result } => match result {
                    Ok(()) => {
                        self.save_status = SaveStatus::Saved;
                        let active_id = self.active_tab().map(|t| t.id.clone());
                        let _ = self.index_tx.send(IndexCmd::NoteSaved { id, active_id });
                    }
                    Err(e) => {
                        self.save_status = SaveStatus::Error(e);
                    }
                },
                WorkerMsg::ExternalFsChange(events) => {
                    if let Some(vault) = self.vault.clone() {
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
                    let active_id = self.active_tab().map(|t| t.id.clone());
                    let _ = self.index_tx.send(IndexCmd::FsEvents { events, active_id });
                }
            }
        }

        // 3. Drain off-thread SQLite index & search replies
        while let Ok(msg) = self.index_rx.try_recv() {
            changed = true;
            self.apply_index_msg(msg);
        }

        // 4. Step GraphSimulation at display-link cadence ONLY while open and not sleeping (0% idle CPU)
        let dt = self
            .last_poll_clock
            .map(|prev| (clock - prev) as f32)
            .unwrap_or(1.0 / 60.0);
        self.last_poll_clock = Some(clock);

        if self.graph_view_open && !self.graph.sim.is_sleeping() {
            let filter = self.graph.filter();
            if self.graph.sim.step(dt, &filter) {
                changed = true;
            }
            if !self.graph.sim.is_sleeping() {
                tx.wake_after(Duration::ZERO);
            }
        }

        changed
    }

    fn apply_index_msg(&mut self, msg: IndexMsg) {
        match msg {
            IndexMsg::VaultIndexed {
                total_notes,
                note_ids,
                tree,
                snapshot,
                active_id,
                active_backlinks,
            } => {
                self.total_notes = total_notes;
                self.indexed_note_ids = note_ids;
                if let Some(t) = tree {
                    self.tree = t;
                }
                self.graph_snapshot = snapshot;
                self.graph.sync_snapshot(&self.graph_snapshot);
                if let Some(aid) = active_id {
                    self.backlinks_cache.insert(aid, active_backlinks);
                }
                if self.overlay == ActiveOverlay::QuickSwitcher {
                    self.dispatch_quick_switch_query();
                }
            }
            IndexMsg::QuickSwitchResults { seq, items } => {
                if seq == self.qs_seq {
                    self.qs_results = items;
                    self.clamp_overlay_selection();
                }
            }
            IndexMsg::GlobalSearchResults { seq, hits } => {
                if seq == self.gs_seq {
                    self.gs_results = hits;
                    self.clamp_overlay_selection();
                }
            }
            IndexMsg::BacklinksLoaded { id, backlinks } => {
                self.backlinks_cache.insert(id, backlinks);
            }
            IndexMsg::GraphUpdated {
                total_notes,
                note_ids,
                tree,
                snapshot,
            } => {
                self.total_notes = total_notes;
                self.indexed_note_ids = note_ids;
                if let Some(t) = tree {
                    self.tree = t;
                }
                self.graph_snapshot = snapshot;
                self.graph.sync_snapshot(&self.graph_snapshot);
                if self.overlay == ActiveOverlay::QuickSwitcher {
                    self.dispatch_quick_switch_query();
                }
            }
        }
    }

    pub fn backlinks_for(&self, id: &NoteId) -> &[BacklinkRef] {
        self.backlinks_cache
            .get(id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

fn wake_ui(slot: &Arc<Mutex<Option<Waker>>>) {
    if let Ok(guard) = slot.lock() {
        if let Some(waker) = guard.as_ref() {
            waker();
        }
    }
}

fn collect_md_from_tree(nodes: &[VaultTreeNode], out: &mut Vec<NoteId>) {
    for node in nodes {
        match node {
            VaultTreeNode::Folder { children, .. } => collect_md_from_tree(children, out),
            VaultTreeNode::File {
                id,
                is_markdown: true,
                ..
            } => out.push(id.clone()),
            _ => {}
        }
    }
}

fn note_ids_from_snapshot(snapshot: &GraphSnapshot) -> Vec<NoteId> {
    snapshot
        .nodes
        .iter()
        .filter_map(|n| n.note_id.clone())
        .collect()
}

fn open_vault_index(vault: &Vault) -> VaultIndex {
    match VaultIndex::open(vault.root()) {
        Ok(idx) => idx,
        Err(err) => {
            tracing::warn!(error = %err, "failed to open persistent vault cache, using in-memory index");
            VaultIndex::open_in_memory().expect("in-memory sqlite index must open")
        }
    }
}

fn run_index_worker(
    cmd_rx: Receiver<IndexCmd>,
    msg_tx: Sender<IndexMsg>,
    waker_slot: Arc<Mutex<Option<Waker>>>,
) {
    let mut current_vault: Option<Vault> = None;
    let mut current_index: Option<VaultIndex> = None;

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            IndexCmd::OpenVault { vault, active_id } => {
                let mut index = open_vault_index(&vault);
                if let Err(err) = index.rebuild_full(&vault) {
                    tracing::warn!(error = %err, "vault index rebuild_full failed");
                }
                let snapshot = index.graph_snapshot().unwrap_or_default();
                let note_ids = note_ids_from_snapshot(&snapshot);
                let tree = vault.scan_tree().ok();
                let active_backlinks = active_id
                    .as_ref()
                    .and_then(|id| index.backlinks_of(id).ok())
                    .unwrap_or_default()
                    .into_iter()
                    .map(BacklinkRef::from)
                    .collect();

                let _ = msg_tx.send(IndexMsg::VaultIndexed {
                    total_notes: note_ids.len(),
                    note_ids,
                    tree,
                    snapshot,
                    active_id,
                    active_backlinks,
                });
                current_vault = Some(vault);
                current_index = Some(index);
                wake_ui(&waker_slot);
            }
            IndexCmd::NoteSaved { id, active_id } => {
                if let (Some(vault), Some(index)) = (&current_vault, &mut current_index) {
                    if let Ok(abs) = vault.resolve_path(&id) {
                        let events = [VaultFsEvent::Changed(abs)];
                        if let Err(err) = index.apply_fs_events(vault, &events) {
                            tracing::warn!(error = %err, "incremental index update after save failed");
                        }
                    }
                    let snapshot = index.graph_snapshot().unwrap_or_default();
                    let note_ids = note_ids_from_snapshot(&snapshot);
                    let _ = msg_tx.send(IndexMsg::GraphUpdated {
                        total_notes: note_ids.len(),
                        note_ids,
                        tree: None,
                        snapshot,
                    });
                    if let Some(aid) = active_id {
                        let backlinks = index
                            .backlinks_of(&aid)
                            .unwrap_or_default()
                            .into_iter()
                            .map(BacklinkRef::from)
                            .collect();
                        let _ = msg_tx.send(IndexMsg::BacklinksLoaded { id: aid, backlinks });
                    }
                    wake_ui(&waker_slot);
                }
            }
            IndexCmd::FsEvents { events, active_id } => {
                if let (Some(vault), Some(index)) = (&current_vault, &mut current_index) {
                    if let Err(err) = index.apply_fs_events(vault, &events) {
                        tracing::warn!(error = %err, "incremental fs event index update failed");
                    }
                    let snapshot = index.graph_snapshot().unwrap_or_default();
                    let note_ids = note_ids_from_snapshot(&snapshot);
                    let tree = vault.scan_tree().ok();
                    let _ = msg_tx.send(IndexMsg::GraphUpdated {
                        total_notes: note_ids.len(),
                        note_ids,
                        tree,
                        snapshot,
                    });
                    if let Some(aid) = active_id {
                        let backlinks = index
                            .backlinks_of(&aid)
                            .unwrap_or_default()
                            .into_iter()
                            .map(BacklinkRef::from)
                            .collect();
                        let _ = msg_tx.send(IndexMsg::BacklinksLoaded { id: aid, backlinks });
                    }
                    wake_ui(&waker_slot);
                }
            }
            IndexCmd::QueryQuickSwitch { seq, query, limit } => {
                let items = current_index
                    .as_ref()
                    .and_then(|idx| idx.quick_switch(&query, limit).ok())
                    .unwrap_or_default();
                let _ = msg_tx.send(IndexMsg::QuickSwitchResults { seq, items });
                wake_ui(&waker_slot);
            }
            IndexCmd::QueryGlobalSearch { seq, query, limit } => {
                let hits = current_index
                    .as_ref()
                    .and_then(|idx| idx.search_full_text(&query, limit).ok())
                    .unwrap_or_default();
                let _ = msg_tx.send(IndexMsg::GlobalSearchResults { seq, hits });
                wake_ui(&waker_slot);
            }
            IndexCmd::RequestBacklinks { id } => {
                if let Some(index) = &current_index {
                    let backlinks = index
                        .backlinks_of(&id)
                        .unwrap_or_default()
                        .into_iter()
                        .map(BacklinkRef::from)
                        .collect();
                    let _ = msg_tx.send(IndexMsg::BacklinksLoaded { id, backlinks });
                    wake_ui(&waker_slot);
                }
            }
            IndexCmd::RequestGraphSnapshot => {
                if let Some(index) = &current_index {
                    let snapshot = index.graph_snapshot().unwrap_or_default();
                    let note_ids = note_ids_from_snapshot(&snapshot);
                    let _ = msg_tx.send(IndexMsg::GraphUpdated {
                        total_notes: note_ids.len(),
                        note_ids,
                        tree: None,
                        snapshot,
                    });
                    wake_ui(&waker_slot);
                }
            }
        }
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
