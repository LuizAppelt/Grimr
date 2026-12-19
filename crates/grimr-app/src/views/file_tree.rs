use std::borrow::Cow;
use std::collections::HashSet;
use std::rc::Rc;

use rune::{Cursor, El, GrowthSpec, ScrollSpec, col, el, icon, row, text};
use rune_kit::TextInput;
use vault_core::{NoteId, VaultTreeNode};

use crate::i18n::strings;
use crate::state::AppState;
use crate::theme::{
    ForgeTheme, ICON_CANVAS, ICON_CHEVRON_DOWN, ICON_CHEVRON_RIGHT, ICON_NOTE,
};

pub const ROW_HEIGHT: f32 = 25.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlatTreeRow {
    Folder {
        key: String,
        name: String,
        rel_path: String,
        depth: usize,
        collapsed: bool,
    },
    File {
        key: String,
        id: NoteId,
        name: String,
        depth: usize,
        is_canvas: bool,
    },
}

impl FlatTreeRow {
    pub fn key(&self) -> &str {
        match self {
            Self::Folder { key, .. } | Self::File { key, .. } => key,
        }
    }
}

pub struct FileTreeCache {
    tree_version: u64,
    filter: String,
    rows_version: u64,
    rows: Rc<Vec<FlatTreeRow>>,
}

impl Default for FileTreeCache {
    fn default() -> Self {
        Self {
            tree_version: u64::MAX,
            filter: String::new(),
            rows_version: 0,
            rows: Rc::new(Vec::new()),
        }
    }
}

impl FileTreeCache {
    pub fn get(
        &mut self,
        tree: &[VaultTreeNode],
        tree_version: u64,
        filter: &str,
        collapsed: &HashSet<String>,
    ) -> (Rc<Vec<FlatTreeRow>>, u64) {
        if self.tree_version != tree_version || self.filter != filter {
            self.rows = Rc::new(flatten_tree(tree, filter, collapsed));
            self.tree_version = tree_version;
            self.filter.clear();
            self.filter.push_str(filter);
            self.rows_version = self.rows_version.wrapping_add(1);
        }
        (Rc::clone(&self.rows), self.rows_version)
    }
}

pub fn flatten_tree(
    nodes: &[VaultTreeNode],
    filter: &str,
    collapsed: &HashSet<String>,
) -> Vec<FlatTreeRow> {
    let mut out = Vec::new();
    flatten_nodes(nodes, 0, filter, collapsed, &mut out);
    out
}

fn flatten_nodes(
    nodes: &[VaultTreeNode],
    depth: usize,
    filter: &str,
    collapsed: &HashSet<String>,
    out: &mut Vec<FlatTreeRow>,
) {
    for node in nodes {
        match node {
            VaultTreeNode::Folder {
                name,
                rel_path,
                children,
            } => {
                let is_collapsed = filter.is_empty() && collapsed.contains(rel_path);
                let start = out.len();
                out.push(FlatTreeRow::Folder {
                    key: format!("folder:{rel_path}"),
                    name: name.clone(),
                    rel_path: rel_path.clone(),
                    depth,
                    collapsed: is_collapsed,
                });
                if !is_collapsed {
                    flatten_nodes(children, depth + 1, filter, collapsed, out);
                }
                if !filter.is_empty() && out.len() == start + 1 {
                    out.pop();
                }
            }
            VaultTreeNode::File {
                id,
                name,
                is_canvas,
                ..
            } => {
                if !filter.is_empty() && !id.as_str().to_ascii_lowercase().contains(filter) {
                    continue;
                }
                out.push(FlatTreeRow::File {
                    key: format!("file:{}", id.as_str()),
                    id: id.clone(),
                    name: name.clone(),
                    depth,
                    is_canvas: *is_canvas,
                });
            }
        }
    }
}

pub fn file_tree_sidebar(s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);

    let header = row()
        .key("sidebar-header")
        .w_full()
        .h(34.0)
        .px(10.0)
        .center_y()
        .justify_between()
        .child(
            text(if s.vault_name.is_empty() {
                tr.files
            } else {
                &s.vault_name
            })
            .font(t.mono(11.5, 600.0))
            .color(t.text),
        )
        .child(
            el()
                .px(6.0).py(2.0)
                .radius(3.0)
                .fill(t.surface)
                .child(
                    text(format!("{} .md", s.total_notes))
                        .font(t.mono(10.0, 500.0))
                        .color(t.text_muted),
                ),
        );

    let filter_box = el()
        .key("sidebar-filter")
        .w_full()
        .px(8.0).py(6.0)
        .child(
            TextInput::new(&s.filter_query)
                .placeholder(tr.filter_files)
                .label(tr.filter_files)
                .width(None)
                .on_edit(|s: &mut AppState| &mut s.filter_query)
                .build(&t.kit),
        );

    let list = if s.tree.is_empty() {
        col()
            .key("file-tree-list")
            .w_full()
            .px(6.0)
            .py(4.0)
            .gap(1.0)
            .child(
                el().padding(10.0).child(
                    text(tr.empty_vault_title)
                        .font(t.ui(12.0, 400.0))
                        .color(t.text_faint),
                ),
            )
    } else {
        let (rows, rows_version) = s.flat_tree_rows();
        let row_count = rows.len();
        let rows_for_key = Rc::clone(&rows);
        let rows_for_build = rows;
        let theme = t.clone();

        col()
            .key("file-tree-list")
            .w_full()
            .px(6.0)
            .py(4.0)
            .gap(1.0)
            .growth(GrowthSpec::default())
            .virtual_rows(
                row_count,
                ROW_HEIGHT,
                move |_s: &AppState, i: usize| Cow::Owned(rows_for_key[i].key().to_owned()),
                move |s: &AppState, i: usize| render_flat_row(&rows_for_build[i], s, &theme),
            )
            .virtual_rows_version(rows_version)
            .virtual_overscan(1.0, 0.5)
    };

    let action_btn = |key: &'static str,
                      label: &'static str,
                      glyph: &'static str,
                      on_press: fn(&mut AppState)| {
        el().key(key)
            .role("button")
            .label(label)
            .px(5.0)
            .py(2.0)
            .radius(3.0)
            .cursor(Cursor::Pointer)
            .fill(t.surface)
            .hover_fill(t.surface_hover)
            .child(text(glyph).font(t.mono(10.0, 600.0)).color(t.text_muted))
            .on_press(on_press)
    };

    let files_bar = row()
        .w_full()
        .px(10.0)
        .py(4.0)
        .center_y()
        .justify_between()
        .child(text(tr.files).font(t.mono(10.0, 600.0)).color(t.text_faint))
        .child(
            row()
                .gap(4.0)
                .child(action_btn("tree-new-note", tr.new_note, "+", |s| {
                    s.create_new_note()
                }))
                .child(action_btn("tree-new-folder", tr.new_folder_title, "+/", |s| {
                    s.open_new_folder()
                }))
                .child(action_btn("tree-rename-note", tr.rename_title, "F2", |s| {
                    s.open_rename_note()
                }))
                .child(action_btn("tree-delete-note", tr.delete_title, "×", |s| {
                    s.open_delete_note()
                })),
        );

    col()
        .key("left-sidebar")
        .w(s.left_sidebar_width)
        .h_full()
        .fill(t.sidebar_bg)
        .child(header)
        .child(el().w_full().h(1.0).fill(t.border))
        .child(filter_box)
        .child(files_bar)
        .child(
            col()
                .key("file-tree-scroll")
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .scroll(ScrollSpec::default())
                .child(list),
        )
}

fn render_flat_row(item: &FlatTreeRow, s: &AppState, t: &ForgeTheme) -> El {
    match item {
        FlatTreeRow::Folder {
            key,
            name,
            rel_path,
            depth,
            collapsed,
        } => {
            let rel_for_click = rel_path.clone();
            let indent = (*depth as f32) * 12.0;

            row()
                .key(key.clone())
                .role("treeitem")
                .label(name.clone())
                .w_full()
                .h(ROW_HEIGHT)
                .px(6.0)
                .center_y()
                .gap(5.0)
                .radius(3.0)
                .cursor(Cursor::Pointer)
                .hover_fill(t.surface)
                .child(el().w(indent))
                .child(
                    icon(
                        if *collapsed {
                            &ICON_CHEVRON_RIGHT
                        } else {
                            &ICON_CHEVRON_DOWN
                        },
                        12.0,
                    )
                    .color(t.text_faint),
                )
                .child(
                    text(name.clone())
                        .font(t.ui(12.0, 500.0))
                        .color(t.text_muted),
                )
                .on_press(move |s: &mut AppState| s.toggle_folder(&rel_for_click))
        }
        FlatTreeRow::File {
            key,
            id,
            name,
            depth,
            is_canvas,
        } => {
            let is_active = s.active_tab().is_some_and(|tab| &tab.id == id);
            let id_for_click = id.clone();
            let indent = (*depth as f32) * 12.0 + 10.0;

            row()
                .key(key.clone())
                .role("treeitem")
                .label(name.clone())
                .w_full()
                .h(ROW_HEIGHT)
                .px(6.0)
                .center_y()
                .gap(6.0)
                .radius(3.0)
                .cursor(Cursor::Pointer)
                .fill(if is_active {
                    t.accent_soft
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover_fill(if is_active { t.accent_soft } else { t.surface })
                .child(el().w(indent))
                .child(
                    icon(if *is_canvas { &ICON_CANVAS } else { &ICON_NOTE }, 13.0).color(
                        if is_active {
                            t.accent
                        } else if *is_canvas {
                            t.tag_text
                        } else {
                            t.text_faint
                        },
                    ),
                )
                .child(
                    text(name.clone())
                        .font(t.ui(12.0, if is_active { 600.0 } else { 400.0 }))
                        .color(if is_active { t.accent } else { t.text }),
                )
                .on_press(move |s: &mut AppState| {
                    s.open_note(&id_for_click);
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::time::Instant;

    use rune::{Env, Runtime};
    use vault_core::{NoteId, VaultTreeNode};

    use super::*;
    use crate::views::shell;

    fn synthetic_10k_tree(folders: usize, files_per_folder: usize) -> Vec<VaultTreeNode> {
        (0..folders)
            .map(|f| {
                let rel_path = format!("folder-{f:03}");
                let children = (0..files_per_folder)
                    .map(|n| {
                        let name = format!("note-{n:03}.md");
                        let rel = format!("{rel_path}/{name}");
                        VaultTreeNode::File {
                            id: NoteId(rel),
                            name,
                            is_markdown: true,
                            is_canvas: false,
                        }
                    })
                    .collect();
                VaultTreeNode::Folder {
                    name: rel_path.clone(),
                    rel_path,
                    children,
                }
            })
            .collect()
    }

    #[test]
    fn virtualized_file_tree_handles_10k_entries_fast_and_bounded() {
        let tree = synthetic_10k_tree(100, 100); // 100 folders + 10,000 files = 10,100 rows
        let collapsed = HashSet::new();

        let t0 = Instant::now();
        let flat = flatten_tree(&tree, "", &collapsed);
        let flatten_elapsed = t0.elapsed();
        assert_eq!(flat.len(), 10_100);
        assert!(
            flatten_elapsed.as_millis() < 250,
            "flattening 10,100 entries took {:?}",
            flatten_elapsed
        );

        let mut state = AppState::init_from_args();
        state.vault_name = "scale-10k".into();
        state.total_notes = 10_000;
        state.set_tree(tree);

        let mut rt = Runtime::new(state, shell::view, (1320.0, 820.0), Env::new(true, 1.0));
        let frame_t0 = Instant::now();
        rt.frame(0.0);
        let frame_elapsed = frame_t0.elapsed();

        // First visible folder & file are mounted, far-off entries are NOT built in the scene.
        assert!(rt.find("folder:folder-000").is_some());
        assert!(rt.find("file:folder-000/note-000.md").is_some());
        assert!(rt.find("file:folder-099/note-099.md").is_none());

        // Count mounted treeitem rows: strictly bounded well below 10,100.
        let mounted_rows = rt
            .elements()
            .into_iter()
            .filter(|el| el.role == "treeitem")
            .count();
        assert!(
            mounted_rows > 10 && mounted_rows < 200,
            "expected bounded mounted rows for 10,100-item tree, got {mounted_rows} (frame {:?})",
            frame_elapsed
        );

        // Clicking folder-000 collapses it via the real virtualized row handler.
        let (fx, fy) = rt
            .find("folder:folder-000")
            .expect("folder-000 should be mounted");
        rt.pointer_down(fx, fy);
        rt.pointer_up(fx, fy);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("file:folder-000/note-000.md").is_none());
        assert!(rt.find("folder:folder-001").is_some());
    }
}
