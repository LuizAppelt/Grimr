use rune::{Cursor, El, ScrollSpec, col, el, icon, row, text};
use rune_kit::TextInput;
use vault_core::{NoteId, VaultTreeNode};

use crate::i18n::strings;
use crate::state::AppState;
use crate::theme::{
    ForgeTheme, ICON_CANVAS, ICON_CHEVRON_DOWN, ICON_CHEVRON_RIGHT, ICON_NOTE,
};

pub fn file_tree_sidebar(s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);
    let active_id = s.active_tab().map(|tab| tab.id.clone());
    let filter = s.filter_query.text.trim().to_ascii_lowercase();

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

    let mut list = col()
        .key("file-tree-list")
        .w_full()
        .px(6.0).py(4.0)
        .gap(1.0);

    if s.tree.is_empty() {
        list = list.child(
            el().padding(10.0).child(
                text(tr.empty_vault_title)
                    .font(t.ui(12.0, 400.0))
                    .color(t.text_faint),
            ),
        );
    } else {
        let mut rows = Vec::new();
        render_nodes(
            &s.tree,
            0,
            &active_id,
            &filter,
            &s.collapsed_folders,
            t,
            &mut rows,
        );
        for item in rows {
            list = list.child(item);
        }
    }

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

fn render_nodes(
    nodes: &[VaultTreeNode],
    depth: usize,
    active_id: &Option<NoteId>,
    filter: &str,
    collapsed: &std::collections::HashSet<String>,
    t: &ForgeTheme,
    out: &mut Vec<El>,
) {
    for node in nodes {
        match node {
            VaultTreeNode::Folder {
                name,
                rel_path,
                children,
            } => {
                if !filter.is_empty() && !folder_matches_filter(children, filter) {
                    continue;
                }
                let is_collapsed = filter.is_empty() && collapsed.contains(rel_path);
                let rel_for_click = rel_path.clone();
                let indent = (depth as f32) * 12.0;

                let folder_row = row()
                    .key(format!("folder:{rel_path}"))
                    .role("treeitem")
                    .label(name.clone())
                    .w_full()
                    .h(25.0)
                    .px(6.0)
                    .center_y()
                    .gap(5.0)
                    .radius(3.0)
                    .cursor(Cursor::Pointer)
                    .hover_fill(t.surface)
                    .child(el().w(indent))
                    .child(
                        icon(
                            if is_collapsed {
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
                    .on_press(move |s: &mut AppState| s.toggle_folder(&rel_for_click));

                out.push(folder_row);

                if !is_collapsed {
                    render_nodes(children, depth + 1, active_id, filter, collapsed, t, out);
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
                let is_active = active_id.as_ref() == Some(id);
                let id_for_click = id.clone();
                let indent = (depth as f32) * 12.0 + 10.0;

                let file_row = row()
                    .key(format!("file:{}", id.as_str()))
                    .role("treeitem")
                    .label(name.clone())
                    .w_full()
                    .h(25.0)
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
                    });

                out.push(file_row);
            }
        }
    }
}

fn folder_matches_filter(children: &[VaultTreeNode], filter: &str) -> bool {
    children.iter().any(|child| match child {
        VaultTreeNode::Folder { children, .. } => folder_matches_filter(children, filter),
        VaultTreeNode::File { id, .. } => id.as_str().to_ascii_lowercase().contains(filter),
    })
}
