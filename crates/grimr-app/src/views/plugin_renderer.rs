//! Translates declarative `plugin_api::PluginUiNode` trees into native Forge Mono `rune::El` views.

use plugin_api::{PluginUiNode, UiSlot};
use rune::{Color, Cursor, El, ScrollSpec, col, el, row, text};
use vault_core::NoteId;

use crate::i18n::strings;
use crate::state::AppState;
use crate::theme::ForgeTheme;

/// Renders a single declarative [`PluginUiNode`] tree for `plugin_id`.
pub fn render_plugin_node(
    plugin_id: &str,
    key_prefix: &str,
    node: &PluginUiNode,
    t: &ForgeTheme,
) -> El {
    match node {
        PluginUiNode::Column { gap, children } => {
            let mut c = col().w_full().gap(gap.max(0.0));
            for (idx, child) in children.iter().enumerate() {
                let child_key = format!("{key_prefix}-c{idx}");
                c = c.child(render_plugin_node(plugin_id, &child_key, child, t));
            }
            c
        }
        PluginUiNode::Row { gap, children } => {
            let mut r = row().gap(gap.max(0.0)).center_y().flex_wrap();
            for (idx, child) in children.iter().enumerate() {
                let child_key = format!("{key_prefix}-r{idx}");
                r = r.child(render_plugin_node(plugin_id, &child_key, child, t));
            }
            r
        }
        PluginUiNode::Text { value, tone } => {
            let color = tone_color(tone.as_deref(), t);
            text(value.clone())
                .wrap()
                .font(t.ui(11.5, 400.0))
                .color(color)
        }
        PluginUiNode::Button {
            label,
            action_id,
            payload,
        } => {
            let pid = plugin_id.to_string();
            let aid = action_id.clone();
            let pl = payload.clone();
            el().key(format!("{key_prefix}-btn-{action_id}"))
                .role("button")
                .label(label.clone())
                .px(8.0)
                .py(4.0)
                .radius(3.0)
                .fill(t.surface)
                .border(1.0, t.border)
                .hover_fill(t.surface_hover)
                .cursor(Cursor::Pointer)
                .child(
                    text(label.clone())
                        .font(t.mono(10.5, 500.0))
                        .color(t.text),
                )
                .on_press(move |s: &mut AppState| {
                    s.trigger_plugin_ui_action(&pid, &aid, pl.clone());
                })
        }
        PluginUiNode::Checkbox {
            label,
            checked,
            action_id,
            payload,
        } => {
            let pid = plugin_id.to_string();
            let aid = action_id.clone();
            let pl = payload.clone();
            let is_checked = *checked;
            row()
                .key(format!("{key_prefix}-chk-{action_id}"))
                .role("checkbox")
                .label(label.clone())
                .gap(6.0)
                .py(2.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .child(
                    el().size(13.0, 13.0)
                        .radius(2.0)
                        .center()
                        .fill(if is_checked { t.accent } else { t.surface })
                        .border(1.0, if is_checked { t.accent } else { t.border })
                        .child(if is_checked {
                            text("✓").font(t.mono(9.5, 700.0)).color(t.rail_bg)
                        } else {
                            el()
                        }),
                )
                .child(
                    text(label.clone())
                        .font(t.ui(11.5, 400.0))
                        .color(if is_checked { t.text_muted } else { t.text }),
                )
                .on_press(move |s: &mut AppState| {
                    s.trigger_plugin_ui_action(&pid, &aid, pl.clone());
                })
        }
        PluginUiNode::Table { headers, rows } => {
            let mut table = col()
                .key(format!("{key_prefix}-table"))
                .w_full()
                .radius(3.0)
                .border(1.0, t.border)
                .fill(t.editor_bg);

            if !headers.is_empty() {
                let mut hdr = row()
                    .w_full()
                    .px(6.0)
                    .py(4.0)
                    .gap(6.0)
                    .fill(t.surface);
                for h in headers {
                    hdr = hdr.child(
                        text(h.clone())
                            .grow(1.0)
                            .min_w(0.0)
                            .font(t.mono(10.0, 600.0))
                            .color(t.text_muted),
                    );
                }
                table = table.child(hdr).child(el().w_full().h(1.0).fill(t.border));
            }

            for (r_idx, data_row) in rows.iter().enumerate() {
                if r_idx > 0 {
                    table = table.child(el().w_full().h(1.0).fill(t.border));
                }
                let mut r = row().w_full().px(6.0).py(4.0).gap(6.0);
                for cell in data_row {
                    r = r.child(
                        text(cell.clone())
                            .grow(1.0)
                            .min_w(0.0)
                            .font(t.mono(10.5, 400.0))
                            .color(t.text),
                    );
                }
                table = table.child(r);
            }
            table
        }
        PluginUiNode::NoteLink { note_id, label } => {
            let nid = note_id.clone();
            el().key(format!("{key_prefix}-link-{note_id}"))
                .role("button")
                .label(label.clone())
                .px(4.0)
                .py(2.0)
                .radius(3.0)
                .cursor(Cursor::Pointer)
                .hover_fill(t.surface_hover)
                .child(
                    text(format!("↗ {label}"))
                        .font(t.ui(11.5, 500.0))
                        .color(t.accent),
                )
                .on_press(move |s: &mut AppState| {
                    let direct = NoteId(nid.clone());
                    if !s.open_note(&direct) {
                        s.open_wikilink(&nid);
                    }
                })
        }
        PluginUiNode::Badge { text: badge_text } => el()
            .key(format!("{key_prefix}-badge"))
            .px(6.0)
            .py(2.0)
            .radius(3.0)
            .fill(t.accent_soft)
            .child(
                text(badge_text.clone())
                    .font(t.mono(10.0, 600.0))
                    .color(t.accent),
            ),
    }
}

/// Renders all mounted `UiSlot::StatusBar` items sorted by priority.
pub fn render_status_bar_slots(s: &AppState, t: &ForgeTheme) -> Vec<El> {
    let mut items: Vec<(i32, &str, &str, &PluginUiNode)> = s
        .plugin_slots
        .iter()
        .filter_map(|mounted| match &mounted.slot {
            UiSlot::StatusBar { item_id, priority } => Some((
                *priority,
                mounted.plugin_id.as_str(),
                item_id.as_str(),
                &mounted.root,
            )),
            _ => None,
        })
        .collect();
    items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)).then_with(|| a.2.cmp(b.2)));

    items
        .into_iter()
        .map(|(_, pid, item_id, root)| {
            let key_prefix = format!("pstatus-{pid}-{item_id}");
            el().key(key_prefix.clone())
                .child(render_plugin_node(pid, &key_prefix, root, t))
        })
        .collect()
}

/// Renders the first active `UiSlot::Modal` if any plugin mounted one.
pub fn render_plugin_modal(s: &AppState, t: &ForgeTheme) -> Option<El> {
    let mounted = s
        .plugin_slots
        .iter()
        .find(|m| matches!(m.slot, UiSlot::Modal { .. }))?;
    let UiSlot::Modal { modal_id, title } = &mounted.slot else {
        return None;
    };

    let tr = strings(s.locale);
    let pid = mounted.plugin_id.clone();
    let mid = modal_id.clone();
    let key_prefix = format!("pmodal-{pid}-{mid}");

    let pid_close = pid.clone();
    let mid_close = mid.clone();
    let pid_bg = pid.clone();
    let mid_bg = mid.clone();

    let card = col()
        .key(key_prefix.clone())
        .w(480.0)
        .max_h(520.0)
        .radius(6.0)
        .fill(t.sidebar_bg)
        .border(1.0, t.border)
        .modal(true, move |s: &mut AppState| {
            s.dismiss_plugin_modal(&pid_bg, &mid_bg);
        })
        .child(
            row()
                .w_full()
                .px(12.0)
                .py(8.0)
                .center_y()
                .justify_between()
                .child(
                    text(title.clone())
                        .font(t.ui(13.0, 600.0))
                        .color(t.text),
                )
                .child(
                    el().key(format!("{key_prefix}-close"))
                        .role("button")
                        .label(tr.plugin_close_modal)
                        .px(7.0)
                        .py(3.0)
                        .radius(3.0)
                        .fill(t.surface)
                        .hover_fill(t.surface_hover)
                        .cursor(Cursor::Pointer)
                        .child(
                            text(tr.plugin_close_modal)
                                .font(t.mono(10.0, 500.0))
                                .color(t.text_muted),
                        )
                        .on_press(move |s: &mut AppState| {
                            s.dismiss_plugin_modal(&pid_close, &mid_close);
                        }),
                ),
        )
        .child(el().w_full().h(1.0).fill(t.border))
        .child(
            col()
                .w_full()
                .padding(12.0)
                .scroll(ScrollSpec::default())
                .child(render_plugin_node(&pid, &key_prefix, &mounted.root, t)),
        );

    let scrim = el()
        .key("plugin-modal-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(Color::BLACK.alpha(if s.dark { 0.48 } else { 0.24 }))
        .a11y_hidden();

    let layer = col()
        .key("plugin-modal-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .child(card);

    Some(
        el().key("plugin-modal-backdrop")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(scrim)
            .child(layer),
    )
}

fn tone_color(tone: Option<&str>, t: &ForgeTheme) -> Color {
    match tone {
        Some("muted") => t.text_muted,
        Some("faint") => t.text_faint,
        Some("accent") => t.accent,
        Some("warn" | "warning" | "error" | "danger") => t.warn,
        _ => t.text,
    }
}
