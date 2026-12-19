use rune::{
    Color, Cursor, Cx, Drag, DragOutcome, El, FileDialogOptions, Icon, Tx, col, el, icon, row,
    text,
};

use crate::i18n::strings;
use crate::state::{ActiveOverlay, AppState, EditorMode, SaveStatus};
use crate::theme::{
    ForgeTheme, ICON_FILES, ICON_GRAPH, ICON_INSPECTOR, ICON_MOON, ICON_OPEN_FOLDER, ICON_PLUS,
    ICON_SAVE, ICON_SEARCH, ICON_SPLIT, ICON_SUN,
};
use crate::views::{editor, file_tree, graph, inspector, overlays, plugin_renderer};

pub fn view(s: &AppState, _cx: &mut Cx<AppState>) -> El {
    let t = ForgeTheme::build(s.dark);

    let mut body = row()
        .key("workspace-body")
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .child(activity_rail(s, &t))
        .child(el().w(1.0).h_full().fill(t.border));

    if s.left_sidebar_open {
        let left_handle = el()
            .key("resize-left-sidebar")
            .w(4.0)
            .h_full()
            .cursor(Cursor::ResizeColumn)
            .fill(t.border)
            .hover_fill(t.accent.alpha(0.65))
            .on_drag(|s: &mut AppState, drag: &mut Drag, _| {
                s.left_sidebar_width = (s.left_sidebar_width + drag.dx).clamp(160.0, 440.0);
            })
            .on_drag_end(|s: &mut AppState, _outcome: DragOutcome, _| {
                s.persist_session_now();
            });
        body = body
            .child(file_tree::file_tree_sidebar(s, &t))
            .child(left_handle);
    }

    body = body.child(if s.graph_view_open {
        graph::graph_workspace(s, &t)
    } else {
        editor::center_workspace(s, &t)
    });

    if s.right_sidebar_open {
        let right_handle = el()
            .key("resize-right-sidebar")
            .w(4.0)
            .h_full()
            .cursor(Cursor::ResizeColumn)
            .fill(t.border)
            .hover_fill(t.accent.alpha(0.65))
            .on_drag(|s: &mut AppState, drag: &mut Drag, _| {
                s.right_sidebar_width = (s.right_sidebar_width - drag.dx).clamp(180.0, 440.0);
            })
            .on_drag_end(|s: &mut AppState, _outcome: DragOutcome, _| {
                s.persist_session_now();
            });
        body = body
            .child(right_handle)
            .child(inspector::right_inspector(s, &t));
    }

    let mut root = col()
        .key("grimr-root")
        .w_full()
        .h_full()
        .fill(t.editor_bg)
        .child(top_tab_bar(s, &t))
        .child(el().w_full().h(1.0).fill(t.border))
        .child(body)
        .child(el().w_full().h(1.0).fill(t.border))
        .child(status_bar(s, &t));

    if let Some(overlay) = overlays::render_overlay(s, &t) {
        root = root.child(overlay);
    } else if let Some(modal) = plugin_renderer::render_plugin_modal(s, &t) {
        root = root.child(modal);
    }

    root
}

fn top_tab_bar(s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);

    let brand = row()
        .key("brand")
        .px(10.0)
        .gap(7.0)
        .center_y()
        .child(
            el().size(18.0, 18.0)
                .radius(3.0)
                .center()
                .fill(t.accent)
                .child(text("G").font(t.mono(11.0, 700.0)).color(t.rail_bg)),
        )
        .child(text("GRIMR").font(t.mono(11.5, 700.0)).color(t.text));

    let mut tab_strip = row()
        .key("tab-strip")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .center_y();

    for (idx, tab) in s.tabs.iter().enumerate() {
        let active = idx == s.active_tab;
        let name = tab.id.file_name().to_string();
        let tab_el = col()
            .key(format!("tab:{}", tab.id.as_str()))
            .h_full()
            .fill(if active { t.editor_bg } else { t.topbar_bg })
            .hover_fill(if active { t.editor_bg } else { t.surface })
            .child(el().w_full().h(2.0).fill(if active {
                t.accent
            } else {
                Color::TRANSPARENT
            }))
            .child(
                row()
                    .grow(1.0)
                    .px(10.0)
                    .gap(7.0)
                    .center_y()
                    .cursor(Cursor::Pointer)
                    .child(
                        text(name)
                            .font(t.mono(11.5, if active { 600.0 } else { 400.0 }))
                            .color(if active { t.text } else { t.text_muted }),
                    )
                    .child(if tab.dirty {
                        text("●").font(t.mono(9.0, 700.0)).color(t.warn)
                    } else {
                        el()
                    })
                    .child(
                        el().key(format!("tab-close-{idx}"))
                            .role("button")
                            .label(tr.close_tab)
                            .size(16.0, 16.0)
                            .center()
                            .radius(3.0)
                            .hover_fill(t.surface_hover)
                            .child(text("×").font(t.mono(12.0, 500.0)).color(t.text_faint))
                            .on_press(move |s: &mut AppState| s.close_tab(idx)),
                    )
                    .on_press(move |s: &mut AppState| s.active_tab = idx),
            );
        tab_strip = tab_strip
            .child(tab_el)
            .child(el().w(1.0).h_full().fill(t.border));
    }

    tab_strip = tab_strip.child(
        el().key("tab-new-note")
            .role("button")
            .label(tr.new_note)
            .size(28.0, 28.0)
            .center()
            .radius(3.0)
            .cursor(Cursor::Pointer)
            .hover_fill(t.surface)
            .child(icon(&ICON_PLUS, 13.0).color(t.text_muted))
            .on_press(|s: &mut AppState| s.create_new_note()),
    );

    let mode_btn = |key: &'static str, label: &'static str, mode: EditorMode| {
        let active = s.editor_mode == mode;
        el().key(key)
            .role("button")
            .label(label)
            .px(8.0).py(4.0)
            .radius(3.0)
            .cursor(Cursor::Pointer)
            .fill(if active { t.accent_soft } else { Color::TRANSPARENT })
            .hover_fill(if active { t.accent_soft } else { t.surface_hover })
            .child(
                text(label)
                    .font(t.mono(10.5, if active { 600.0 } else { 400.0 }))
                    .color(if active { t.accent } else { t.text_muted }),
            )
            .on_press(move |s: &mut AppState| s.editor_mode = mode)
    };

    let mode_group = row()
        .key("mode-switcher")
        .padding(2.0)
        .gap(2.0)
        .radius(4.0)
        .fill(t.surface)
        .border(1.0, t.border)
        .child(mode_btn("mode-source", tr.mode_source, EditorMode::Source))
        .child(mode_btn("mode-live", tr.mode_live, EditorMode::LivePreview))
        .child(mode_btn("mode-split", tr.mode_split, EditorMode::Split))
        .child(mode_btn("mode-reading", tr.mode_reading, EditorMode::Reading));

    let save_btn = el()
        .key("btn-save-now")
        .role("button")
        .label(tr.save_now)
        .px(7.0).py(4.0)
        .radius(3.0)
        .cursor(Cursor::Pointer)
        .hover_fill(t.surface)
        .child(
            row()
                .gap(4.0)
                .center_y()
                .child(icon(&ICON_SAVE, 13.0).color(t.text_muted))
                .child(text(tr.save_now).font(t.mono(10.5, 500.0)).color(t.text_muted)),
        )
        .on_press(|s: &mut AppState| s.save_active_now());

    let locale_btn = el()
        .key("btn-locale")
        .role("button")
        .label("Switch language")
        .px(7.0).py(4.0)
        .radius(3.0)
        .fill(t.surface)
        .border(1.0, t.border)
        .cursor(Cursor::Pointer)
        .hover_fill(t.surface_hover)
        .child(
            text(s.locale.code())
                .font(t.mono(10.5, 600.0))
                .color(t.text),
        )
        .on_press(|s: &mut AppState| s.locale = s.locale.toggle());

    let controls = row()
        .key("topbar-controls")
        .px(10.0)
        .gap(6.0)
        .center_y()
        .child(mode_group)
        .child(save_btn)
        .child(locale_btn);

    row()
        .key("top-tab-bar")
        .w_full()
        .h(38.0)
        .fill(t.topbar_bg)
        .center_y()
        .child(brand)
        .child(el().w(1.0).h_full().fill(t.border))
        .child(tab_strip)
        .child(controls)
}

fn activity_rail(s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);

    let rail_btn = |key: &'static str,
                    label: &'static str,
                    ic: &'static Icon,
                    active: bool,
                    on_press: fn(&mut AppState, &mut Tx)| {
        el().key(key)
            .role("button")
            .label(label)
            .size(28.0, 28.0)
            .center()
            .radius(4.0)
            .cursor(Cursor::Pointer)
            .fill(if active { t.accent_soft } else { Color::TRANSPARENT })
            .hover_fill(if active { t.accent_soft } else { t.surface })
            .child(icon(ic, 15.0).color(if active { t.accent } else { t.text_muted }))
            .on_press_tx(on_press)
    };

    col()
        .key("activity-rail")
        .w(38.0)
        .h_full()
        .py(8.0)
        .center_y()
        .justify_between()
        .fill(t.rail_bg)
        .child(
            col()
                .gap(6.0)
                .center_y()
                .child(rail_btn(
                    "rail-files",
                    tr.toggle_sidebar,
                    &ICON_FILES,
                    s.left_sidebar_open,
                    |s, _| s.left_sidebar_open = !s.left_sidebar_open,
                ))
                .child(rail_btn(
                    "rail-search",
                    tr.search_tooltip,
                    &ICON_SEARCH,
                    s.overlay == ActiveOverlay::GlobalSearch,
                    |s, _| s.open_global_search(),
                ))
                .child(rail_btn(
                    "rail-new-note",
                    tr.new_note,
                    &ICON_PLUS,
                    false,
                    |s, _| s.create_new_note(),
                ))
                .child(rail_btn(
                    "rail-split",
                    tr.mode_split,
                    &ICON_SPLIT,
                    s.editor_mode == EditorMode::Split,
                    |s, _| {
                        s.editor_mode = match s.editor_mode {
                            EditorMode::Source => EditorMode::LivePreview,
                            EditorMode::LivePreview => EditorMode::Split,
                            EditorMode::Split => EditorMode::Reading,
                            EditorMode::Reading => EditorMode::Source,
                        };
                        s.persist_session_now();
                    },
                ))
                .child(rail_btn(
                    "rail-graph",
                    tr.graph_tooltip,
                    &ICON_GRAPH,
                    s.graph_view_open,
                    |s, _| s.toggle_graph_view(),
                ))
                .child(rail_btn(
                    "rail-inspector",
                    tr.toggle_inspector,
                    &ICON_INSPECTOR,
                    s.right_sidebar_open,
                    |s, _| s.right_sidebar_open = !s.right_sidebar_open,
                )),
        )
        .child(
            col()
                .gap(6.0)
                .center_y()
                .child(rail_btn(
                    "rail-open-vault",
                    tr.open_vault,
                    &ICON_OPEN_FOLDER,
                    false,
                    |s, tx| {
                        let opts = FileDialogOptions {
                            title: strings(s.locale).open_vault.to_string(),
                            directory: s.vault.as_ref().map(|v| v.root().to_path_buf()),
                            ..FileDialogOptions::default()
                        };
                        tx.open_folder(opts, |s: &mut AppState, res, _| {
                            if let Ok(Some(path)) = res {
                                s.open_vault(&path);
                            }
                        });
                    },
                ))
                .child(rail_btn(
                    "rail-theme",
                    if s.dark { tr.theme_light } else { tr.theme_dark },
                    if s.dark { &ICON_SUN } else { &ICON_MOON },
                    false,
                    |s, _| {
                        s.dark = !s.dark;
                        s.persist_session_now();
                    },
                )),
        )
}

fn status_bar(s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);

    let (dot_color, status_text) = match &s.save_status {
        SaveStatus::Saved => (t.accent, tr.saved_atomically.to_string()),
        SaveStatus::Dirty => (t.warn, tr.unsaved_changes.to_string()),
        SaveStatus::Saving => (t.tag_text, tr.saving.to_string()),
        SaveStatus::SyncedExternal => (t.accent, tr.external_reload.to_string()),
        SaveStatus::Info(msg) => (t.accent, msg.clone()),
        SaveStatus::Error(err) => (t.warn, format!("Save error: {err}")),
    };

    let (words, lines) = s
        .active_tab()
        .map(|tab| (tab.word_count, tab.line_count))
        .unwrap_or((0, 0));

    let mut right_status = row().gap(12.0).center_y();
    for slot_el in plugin_renderer::render_status_bar_slots(s, t) {
        right_status = right_status.child(slot_el);
    }
    right_status = right_status
        .child(
            text(format!("{} {}", s.total_notes, tr.notes_count))
                .font(t.mono(10.5, 500.0))
                .color(t.accent),
        )
        .child(
            text("DX12 · wgpu · Rune")
                .font(t.mono(10.5, 400.0))
                .color(t.text_faint),
        )
        .child(
            el().key("status-locale")
                .cursor(Cursor::Pointer)
                .px(5.0)
                .py(1.0)
                .radius(2.0)
                .hover_fill(t.surface)
                .child(
                    text(s.locale.code())
                        .font(t.mono(10.5, 600.0))
                        .color(t.text_muted),
                )
                .on_press(|s: &mut AppState| {
                    s.locale = s.locale.toggle();
                    s.persist_session_now();
                }),
        );

    row()
        .key("status-bar")
        .w_full()
        .h(26.0)
        .px(12.0)
        .center_y()
        .justify_between()
        .fill(t.status_bg)
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(el().size(7.0, 7.0).radius(4.0).fill(dot_color))
                        .child(text(status_text).font(t.mono(10.5, 500.0)).color(t.text_muted)),
                )
                .child(text("·").font(t.mono(10.5, 400.0)).color(t.text_faint))
                .child(
                    text(format!("{words} {} · {lines} {}", tr.words, tr.lines))
                        .font(t.mono(10.5, 400.0))
                        .color(t.text_muted),
                ),
        )
        .child(right_status)
}
