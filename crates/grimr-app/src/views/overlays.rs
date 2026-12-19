//! Forge Mono modal overlays: Quick Switcher (Ctrl+O), Command Palette (Ctrl+P),
//! and Global Search (Ctrl+Shift+F).

use rune::{Color, Cursor, El, Key, ScrollSpec, Span, Tx, col, el, icon, row, text};
use rune_kit::TextInput;

use crate::i18n::strings;
use crate::state::{ActiveOverlay, AppState};
use crate::theme::{ForgeTheme, ICON_NOTE, ICON_PLUS, ICON_SEARCH};

pub fn render_overlay(s: &AppState, t: &ForgeTheme) -> Option<El> {
    if s.overlay == ActiveOverlay::None {
        return None;
    }

    let tr = strings(s.locale);
    let (panel_key, input_key, title, placeholder) = match s.overlay {
        ActiveOverlay::None => return None,
        ActiveOverlay::QuickSwitcher => (
            "overlay-quick-switcher",
            "qs-input",
            tr.quick_switcher,
            tr.qs_placeholder,
        ),
        ActiveOverlay::CommandPalette => (
            "overlay-command-palette",
            "cp-input",
            tr.command_palette,
            tr.cp_placeholder,
        ),
        ActiveOverlay::GlobalSearch => (
            "overlay-global-search",
            "gs-input",
            tr.global_search,
            tr.gs_placeholder,
        ),
        ActiveOverlay::RenameNote => (
            "overlay-rename-note",
            "rename-input",
            tr.rename_title,
            tr.rename_placeholder,
        ),
        ActiveOverlay::NewFolder => (
            "overlay-new-folder",
            "new-folder-input",
            tr.new_folder_title,
            tr.new_folder_placeholder,
        ),
        ActiveOverlay::DeleteNote => (
            "overlay-delete-note",
            "delete-confirm-input",
            tr.delete_title,
            tr.delete_confirm_hint,
        ),
    };

    let input = TextInput::new(&s.overlay_query)
        .placeholder(placeholder)
        .label(title)
        .plain()
        .width(None)
        .autofocus()
        .text_style(t.ui(13.5, 400.0))
        .on_edit(|s: &mut AppState| &mut s.overlay_query)
        .on_change(|s: &mut AppState, _| s.overlay_on_query_change())
        .on_key(|s: &mut AppState, ev, _| match ev.key {
            Key::Up => {
                s.overlay_move_selection(-1);
                true
            }
            Key::Down => {
                s.overlay_move_selection(1);
                true
            }
            Key::Escape => {
                s.close_overlay();
                true
            }
            _ => false,
        })
        .on_submit(|s: &mut AppState, tx| s.overlay_submit(tx))
        .build(&t.kit)
        .key(input_key)
        .grow(1.0)
        .min_w(0.0);

    let mut header = row()
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .child(icon(&ICON_SEARCH, 15.0).color(t.accent))
        .child(input)
        .child(
            text(title.to_ascii_uppercase())
                .font(t.mono(9.5, 600.0))
                .color(t.text_faint),
        );

    if s.overlay == ActiveOverlay::GlobalSearch && !s.overlay_query.text.trim().is_empty() {
        header = header.child(
            el().px(6.0)
                .py(2.0)
                .radius(3.0)
                .fill(t.surface)
                .child(
                    text(format!("{} {}", s.gs_results.len(), tr.gs_results))
                        .font(t.mono(10.0, 500.0))
                        .color(t.text_muted),
                ),
        );
    }

    let list_body = match s.overlay {
        ActiveOverlay::None => col(),
        ActiveOverlay::QuickSwitcher => quick_switcher_list(s, t),
        ActiveOverlay::CommandPalette => command_palette_list(s, t),
        ActiveOverlay::GlobalSearch => global_search_list(s, t),
        ActiveOverlay::RenameNote => col().w_full().padding(14.0).gap(10.0).child(
            text(tr.rename_hint)
                .w_full()
                .wrap()
                .font(t.ui(12.0, 400.0))
                .color(t.text_muted),
        ),
        ActiveOverlay::NewFolder => col().w_full().padding(14.0).gap(10.0).child(
            text(tr.new_folder_hint)
                .w_full()
                .wrap()
                .font(t.ui(12.0, 400.0))
                .color(t.text_muted),
        ),
        ActiveOverlay::DeleteNote => {
            let target_name = s
                .active_tab()
                .map(|tab| tab.id.0.clone())
                .unwrap_or_default();
            col()
                .w_full()
                .padding(14.0)
                .gap(12.0)
                .child(
                    text(target_name)
                        .font(t.mono(12.5, 600.0))
                        .color(t.text),
                )
                .child(
                    text(tr.delete_confirm_hint)
                        .w_full()
                        .wrap()
                        .font(t.ui(12.0, 400.0))
                        .color(t.text_muted),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(
                            el().key("btn-confirm-delete")
                                .role("button")
                                .label(tr.delete_action)
                                .px(12.0)
                                .py(6.0)
                                .radius(4.0)
                                .cursor(Cursor::Pointer)
                                .fill(t.warn.alpha(0.20))
                                .border(1.0, t.warn)
                                .child(
                                    text(tr.delete_action)
                                        .font(t.mono(11.0, 600.0))
                                        .color(t.warn),
                                )
                                .on_press(|s: &mut AppState| s.confirm_delete_active_note()),
                        )
                        .child(
                            el().key("btn-cancel-delete")
                                .role("button")
                                .label(tr.cancel_action)
                                .px(12.0)
                                .py(6.0)
                                .radius(4.0)
                                .cursor(Cursor::Pointer)
                                .fill(t.surface)
                                .hover_fill(t.surface_hover)
                                .border(1.0, t.border)
                                .child(
                                    text(tr.cancel_action)
                                        .font(t.mono(11.0, 500.0))
                                        .color(t.text_muted),
                                )
                                .on_press(|s: &mut AppState| s.close_overlay()),
                        ),
                )
        }
    };

    let panel = col()
        .key(panel_key)
        .role("dialog")
        .label(title)
        .w(580.0)
        .max_w(580.0)
        .max_h(440.0)
        .radius(6.0)
        .fill(t.sidebar_bg)
        .border(1.0, t.border)
        .modal(true, |s: &mut AppState| s.close_overlay())
        .child(header)
        .child(el().w_full().h(1.0).fill(t.border))
        .child(
            col()
                .key("overlay-results-scroll")
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .scroll(ScrollSpec::default())
                .child(list_body),
        );

    let scrim = el()
        .key("overlay-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(Color::BLACK.alpha(if s.dark { 0.48 } else { 0.24 }))
        .a11y_hidden();

    let layer = col()
        .key("overlay-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .pt(76.0)
        .items_center()
        .child(panel);

    Some(
        el().key("overlay-host")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(scrim)
            .child(layer),
    )
}

fn quick_switcher_list(s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);
    let create_target = s.quick_switcher_create_target();
    let total = s.qs_results.len() + usize::from(create_target.is_some());

    let mut list = col().w_full().padding(6.0).gap(2.0);
    if total == 0 {
        return list.child(
            el().px(10.0)
                .py(12.0)
                .child(text(tr.qs_empty).font(t.ui(12.0, 400.0)).color(t.text_faint)),
        );
    }

    let selected = s.overlay_selected.min(total.saturating_sub(1));

    for (idx, item) in s.qs_results.iter().enumerate() {
        let is_selected = idx == selected;
        list = list.child(
            row()
                .key(format!("qs-item-{idx}"))
                .role("option")
                .label(item.title.clone())
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(8.0)
                .center_y()
                .justify_between()
                .radius(4.0)
                .cursor(Cursor::Pointer)
                .fill(if is_selected {
                    t.accent_soft
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(if is_selected { t.accent_soft } else { t.surface })
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(
                            icon(&ICON_NOTE, 13.0)
                                .color(if is_selected { t.accent } else { t.text_faint }),
                        )
                        .child(
                            text(item.title.clone())
                                .font(t.ui(12.5, if is_selected { 600.0 } else { 500.0 }))
                                .color(if is_selected { t.accent } else { t.text }),
                        ),
                )
                .child(
                    text(item.path_display.clone())
                        .font(t.mono(10.5, 400.0))
                        .color(t.text_faint),
                )
                .on_press_tx(move |s: &mut AppState, tx: &mut Tx| {
                    s.overlay_activate_index(idx, tx);
                }),
        );
    }

    if let Some(target) = create_target {
        let idx = s.qs_results.len();
        let is_selected = idx == selected;
        list = list.child(
            row()
                .key(format!("qs-item-{idx}"))
                .role("option")
                .label(format!("{} {target}.md", tr.qs_create_prefix))
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(8.0)
                .center_y()
                .radius(4.0)
                .cursor(Cursor::Pointer)
                .fill(if is_selected {
                    t.accent_soft
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(if is_selected { t.accent_soft } else { t.surface })
                .child(icon(&ICON_PLUS, 13.0).color(t.accent))
                .child(
                    text(format!("{} {target}.md", tr.qs_create_prefix))
                        .font(t.mono(12.0, 500.0))
                        .color(t.accent),
                )
                .on_press_tx(move |s: &mut AppState, tx: &mut Tx| {
                    s.overlay_activate_index(idx, tx);
                }),
        );
    }

    list
}

fn command_palette_list(s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);
    let cmds = s.filtered_commands();
    let mut list = col().w_full().padding(6.0).gap(2.0);
    if cmds.is_empty() {
        return list.child(
            el().px(10.0)
                .py(12.0)
                .child(text(tr.cp_empty).font(t.ui(12.0, 400.0)).color(t.text_faint)),
        );
    }

    let selected = s.overlay_selected.min(cmds.len().saturating_sub(1));

    for (idx, cmd) in cmds.iter().enumerate() {
        let is_selected = idx == selected;
        let mut r = row()
            .key(format!("cp-item-{idx}"))
            .role("option")
            .label(cmd.label.clone())
            .w_full()
            .px(10.0)
            .py(7.0)
            .gap(8.0)
            .center_y()
            .justify_between()
            .radius(4.0)
            .cursor(Cursor::Pointer)
            .fill(if is_selected {
                t.accent_soft
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(if is_selected { t.accent_soft } else { t.surface })
            .child(
                text(cmd.label.clone())
                    .font(t.ui(12.5, if is_selected { 600.0 } else { 400.0 }))
                    .color(if is_selected { t.accent } else { t.text }),
            )
            .on_press_tx(move |s: &mut AppState, tx: &mut Tx| {
                s.overlay_activate_index(idx, tx);
            });

        if !cmd.shortcut.is_empty() {
            r = r.child(
                el().px(6.0)
                    .py(2.0)
                    .radius(3.0)
                    .fill(t.surface)
                    .border(1.0, t.border)
                    .child(
                        text(cmd.shortcut.clone())
                            .font(t.mono(10.0, 500.0))
                            .color(t.text_muted),
                    ),
            );
        }

        list = list.child(r);
    }

    list
}

fn global_search_list(s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);
    let mut list = col().w_full().padding(6.0).gap(3.0);

    if s.overlay_query.text.trim().is_empty() {
        return list.child(
            el().px(10.0)
                .py(12.0)
                .child(text(tr.gs_prompt).font(t.ui(12.0, 400.0)).color(t.text_faint)),
        );
    }

    if s.gs_results.is_empty() {
        return list.child(
            el().px(10.0)
                .py(12.0)
                .child(text(tr.gs_empty).font(t.ui(12.0, 400.0)).color(t.text_faint)),
        );
    }

    let selected = s.overlay_selected.min(s.gs_results.len().saturating_sub(1));

    for (idx, hit) in s.gs_results.iter().enumerate() {
        let is_selected = idx == selected;
        let (snippet_text, snippet_spans) = parse_snippet_highlights(&hit.snippet, t);

        list = list.child(
            col()
                .key(format!("gs-item-{idx}"))
                .role("option")
                .label(hit.title.clone())
                .w_full()
                .px(10.0)
                .py(8.0)
                .gap(3.0)
                .radius(4.0)
                .cursor(Cursor::Pointer)
                .fill(if is_selected {
                    t.accent_soft
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(if is_selected { t.accent_soft } else { t.surface })
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(
                            text(hit.title.clone())
                                .font(t.ui(12.5, 600.0))
                                .color(if is_selected { t.accent } else { t.text }),
                        )
                        .child(
                            text(hit.id.as_str().to_string())
                                .font(t.mono(10.0, 400.0))
                                .color(t.text_faint),
                        ),
                )
                .child(
                    text(snippet_text)
                        .w_full()
                        .wrap()
                        .font(t.mono(11.0, 400.0))
                        .color(t.text_muted)
                        .spans(snippet_spans),
                )
                .on_press_tx(move |s: &mut AppState, tx: &mut Tx| {
                    s.overlay_activate_index(idx, tx);
                }),
        );
    }

    list
}

fn parse_snippet_highlights(snippet: &str, t: &ForgeTheme) -> (String, Vec<Span>) {
    let mut plain = String::with_capacity(snippet.len());
    let mut spans = Vec::new();
    let mut rest = snippet;

    while let Some(open) = rest.find('«') {
        plain.push_str(&rest[..open]);
        let after_open = &rest[open + '«'.len_utf8()..];
        if let Some(close) = after_open.find('»') {
            let start = plain.len();
            plain.push_str(&after_open[..close]);
            let end = plain.len();
            if end > start {
                spans.push(Span::new(start, end).color(t.accent).bold());
            }
            rest = &after_open[close + '»'.len_utf8()..];
        } else {
            plain.push_str(after_open);
            rest = "";
            break;
        }
    }
    plain.push_str(rest);
    (plain, spans)
}
