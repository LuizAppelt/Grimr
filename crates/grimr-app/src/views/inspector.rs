use plugin_api::UiSlot;
use plugin_host::PluginState;
use rune::{Cursor, El, ScrollSpec, col, el, row, text};

use crate::i18n::strings;
use crate::state::{AppState, RightPanelTab};
use crate::theme::ForgeTheme;
use crate::views::plugin_renderer;

pub fn right_inspector(s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);

    let tab_btn = |key: &'static str, label: &'static str, target: RightPanelTab| {
        let active = s.right_panel == target;
        el().key(key)
            .role("tab")
            .label(label)
            .grow(1.0)
            .h(26.0)
            .center()
            .radius(3.0)
            .cursor(Cursor::Pointer)
            .fill(if active { t.surface } else { rune::Color::TRANSPARENT })
            .hover_fill(t.surface)
            .child(
                text(label)
                    .font(t.ui(11.0, if active { 600.0 } else { 400.0 }))
                    .color(if active { t.text } else { t.text_muted }),
            )
            .on_press(move |s: &mut AppState| s.right_panel = target)
    };

    let tab_bar = row()
        .key("inspector-tabs")
        .w_full()
        .padding(4.0)
        .gap(3.0)
        .child(tab_btn("rtab-outline", tr.outline, RightPanelTab::Outline))
        .child(tab_btn("rtab-props", tr.properties, RightPanelTab::Properties))
        .child(tab_btn("rtab-links", tr.links, RightPanelTab::Links))
        .child(tab_btn("rtab-plugins", tr.plugins_tab, RightPanelTab::Plugins));

    let body = if s.right_panel == RightPanelTab::Plugins {
        plugins_view(s, tr, t)
    } else {
        match s.active_tab() {
            None => col()
                .padding(12.0)
                .child(text(tr.no_open_note).font(t.ui(12.0, 400.0)).color(t.text_faint)),
            Some(tab) => match s.right_panel {
                RightPanelTab::Outline => outline_view(tab, tr.no_headings, t),
                RightPanelTab::Properties => properties_view(tab, tr.no_properties, tr.tags_label, t),
                RightPanelTab::Links => links_view(s, tab, tr, t),
                RightPanelTab::Plugins => unreachable!(),
            },
        }
    };

    col()
        .key("right-inspector")
        .w(s.right_sidebar_width)
        .h_full()
        .fill(t.right_bg)
        .child(tab_bar)
        .child(el().w_full().h(1.0).fill(t.border))
        .child(
            col()
                .key("inspector-scroll")
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .scroll(ScrollSpec::default())
                .child(body),
        )
}

fn outline_view(tab: &crate::state::TabState, empty_msg: &str, t: &ForgeTheme) -> El {
    let mut list = col().w_full().padding(10.0).gap(4.0);
    if tab.parsed.headings.is_empty() {
        return list.child(text(empty_msg).font(t.ui(11.5, 400.0)).color(t.text_faint));
    }
    for (idx, h) in tab.parsed.headings.iter().enumerate() {
        let indent = (h.level.saturating_sub(1) as f32) * 10.0;
        let is_top = h.level == 1;
        let byte_offset = h.byte_offset;
        list = list.child(
            row()
                .key(format!("heading-{idx}"))
                .role("button")
                .label(h.text.clone())
                .w_full()
                .px(6.0).py(4.0)
                .gap(6.0)
                .center_y()
                .radius(3.0)
                .cursor(Cursor::Pointer)
                .fill(if is_top { t.surface } else { rune::Color::TRANSPARENT })
                .hover_fill(t.surface_hover)
                .child(el().w(indent))
                .child(
                    text(format!("H{}", h.level))
                        .font(t.mono(9.5, 600.0))
                        .color(if is_top { t.accent } else { t.text_faint }),
                )
                .child(
                    text(h.text.clone())
                        .font(t.ui(11.5, if is_top { 600.0 } else { 400.0 }))
                        .color(if is_top { t.text } else { t.text_muted }),
                )
                .on_press(move |s: &mut AppState| s.jump_to_heading(byte_offset)),
        );
    }
    list
}

fn properties_view(
    tab: &crate::state::TabState,
    empty_msg: &str,
    tags_label: &str,
    t: &ForgeTheme,
) -> El {
    let mut list = col().w_full().padding(10.0).gap(8.0);
    if let Some(obj) = tab.parsed.frontmatter.as_object() {
        if obj.is_empty() {
            list = list.child(text(empty_msg).font(t.ui(11.5, 400.0)).color(t.text_faint));
        } else {
            for (k, v) in obj {
                let val_str = match v {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Array(arr) => arr
                        .iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    other => other.to_string(),
                };
                list = list.child(
                    col()
                        .w_full()
                        .padding(7.0)
                        .gap(2.0)
                        .radius(3.0)
                        .fill(t.surface)
                        .border(1.0, t.border)
                        .child(text(k.clone()).font(t.mono(10.0, 600.0)).color(t.text_faint))
                        .child(text(val_str).w_full().wrap().font(t.mono(11.0, 400.0)).color(t.text)),
                );
            }
        }
    } else {
        list = list.child(text(empty_msg).font(t.ui(11.5, 400.0)).color(t.text_faint));
    }

    if !tab.parsed.tags.is_empty() {
        let mut tag_wrap = row().w_full().gaps(5.0, 5.0).flex_wrap();
        for tag in &tab.parsed.tags {
            tag_wrap = tag_wrap.child(
                el().px(6.0).py(2.0)
                    .radius(3.0)
                    .fill(t.tag_bg)
                    .child(text(format!("#{tag}")).font(t.mono(10.5, 500.0)).color(t.tag_text)),
            );
        }
        list = list
            .child(el().h(4.0))
            .child(text(tags_label).font(t.mono(10.0, 600.0)).color(t.text_faint))
            .child(tag_wrap);
    }

    list
}

fn links_view(
    s: &AppState,
    tab: &crate::state::TabState,
    tr: &crate::i18n::Strings,
    t: &ForgeTheme,
) -> El {
    let mut list = col().w_full().padding(10.0).gap(6.0);

    // Backlinks section
    let backlinks = s.backlinks_for(&tab.id);
    list = list.child(
        text(format!("{} ({})", tr.backlinks, backlinks.len()))
            .font(t.mono(10.0, 600.0))
            .color(t.text_faint),
    );
    if backlinks.is_empty() {
        list = list.child(
            text(tr.no_backlinks)
                .font(t.ui(11.5, 400.0))
                .color(t.text_faint),
        );
    } else {
        for (idx, bl) in backlinks.iter().enumerate() {
            let src_id = bl.source_id.clone();
            list = list.child(
                col()
                    .key(format!("backlink-{idx}"))
                    .w_full()
                    .padding(8.0)
                    .gap(3.0)
                    .radius(4.0)
                    .fill(t.surface)
                    .border(1.0, t.border)
                    .cursor(Cursor::Pointer)
                    .hover_fill(t.surface_hover)
                    .child(
                        text(bl.source_title.clone())
                            .font(t.ui(11.5, 600.0))
                            .color(t.accent),
                    )
                    .child(
                        text(bl.snippet.clone())
                            .w_full()
                            .wrap()
                            .font(t.mono(10.5, 400.0))
                            .color(t.text_muted),
                    )
                    .on_press(move |s: &mut AppState| {
                        s.open_note(&src_id);
                    }),
            );
        }
    }

    // Outgoing links section
    list = list.child(el().h(6.0)).child(
        text(format!("{} ({})", tr.outgoing_links, tab.parsed.wikilinks.len()))
            .font(t.mono(10.0, 600.0))
            .color(t.text_faint),
    );
    if tab.parsed.wikilinks.is_empty() {
        list = list.child(
            text(tr.no_links)
                .font(t.ui(11.5, 400.0))
                .color(t.text_faint),
        );
    } else {
        for (idx, link) in tab.parsed.wikilinks.iter().enumerate() {
            let target = link.target.clone();
            let label = link.alias.as_deref().unwrap_or(&link.target);
            let is_resolved =
                vault_index::resolve_wikilink(&link.target, &s.indexed_note_ids).is_some();
            let prefix = if !is_resolved {
                "+"
            } else if link.is_embed {
                "↗"
            } else {
                "→"
            };
            list = list.child(
                row()
                    .key(format!("outlink-{idx}"))
                    .w_full()
                    .px(8.0).py(5.0)
                    .gap(6.0)
                    .center_y()
                    .radius(3.0)
                    .fill(t.surface)
                    .cursor(Cursor::Pointer)
                    .hover_fill(t.surface_hover)
                    .child(
                        text(prefix)
                            .font(t.mono(11.0, 600.0))
                            .color(if is_resolved { t.accent } else { t.text_faint }),
                    )
                    .child(
                        text(label.to_string())
                            .font(t.ui(11.5, 500.0))
                            .color(if is_resolved { t.text } else { t.text_muted }),
                    )
                    .on_press(move |s: &mut AppState| {
                        s.open_wikilink(&target);
                    }),
            );
        }
    }

    list
}

fn plugins_view(s: &AppState, tr: &crate::i18n::Strings, t: &ForgeTheme) -> El {
    let mut list = col().key("inspector-plugins").w_full().padding(10.0).gap(8.0);
    let plugins = s.plugin_host.list_plugins();

    if plugins.is_empty() {
        list = list.child(
            text(tr.plugins_empty)
                .w_full()
                .wrap()
                .font(t.ui(11.5, 400.0))
                .color(t.text_faint),
        );
    } else {
        for info in plugins {
            let pid = info.manifest.id.clone();
            let pid_toggle = pid.clone();
            let pid_reload = pid.clone();
            let enabled = info.enabled;
            let (badge_text, badge_color) = match &info.state {
                PluginState::Enabled => (tr.plugin_enabled, t.accent),
                PluginState::Disabled => (tr.plugin_disabled, t.text_faint),
                PluginState::Failed(_) => ("ERR", t.warn),
            };
            let toggle_label = if enabled {
                tr.plugin_disable
            } else {
                tr.plugin_enable
            };
            let tel = &info.telemetry;
            let metrics = format!(
                "start {:.1}ms · avg {:.1}ms · {} calls · {} to",
                tel.startup_ms, tel.avg_call_ms, tel.calls, tel.timeouts
            );

            let mut card = col()
                .key(format!("plugin-card-{pid}"))
                .w_full()
                .padding(8.0)
                .gap(5.0)
                .radius(4.0)
                .fill(t.surface)
                .border(1.0, t.border)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .justify_between()
                        .gap(6.0)
                        .child(
                            text(format!("{} v{}", info.manifest.name, info.manifest.version))
                                .font(t.ui(11.5, 600.0))
                                .color(t.text),
                        )
                        .child(
                            el().px(5.0)
                                .py(1.0)
                                .radius(3.0)
                                .fill(t.editor_bg)
                                .child(
                                    text(badge_text)
                                        .font(t.mono(9.5, 600.0))
                                        .color(badge_color),
                                ),
                        ),
                )
                .child(
                    text(metrics)
                        .w_full()
                        .wrap()
                        .font(t.mono(9.5, 400.0))
                        .color(t.text_muted),
                )
                .child(
                    row()
                        .gap(6.0)
                        .child(
                            el().key(format!("plugin-toggle-{pid}"))
                                .role("button")
                                .label(toggle_label)
                                .px(7.0)
                                .py(3.0)
                                .radius(3.0)
                                .fill(t.editor_bg)
                                .border(1.0, t.border)
                                .hover_fill(t.surface_hover)
                                .cursor(Cursor::Pointer)
                                .child(
                                    text(toggle_label)
                                        .font(t.mono(10.0, 500.0))
                                        .color(if enabled { t.warn } else { t.accent }),
                                )
                                .on_press(move |s: &mut AppState| {
                                    if enabled {
                                        s.disable_plugin(&pid_toggle);
                                    } else {
                                        s.enable_plugin(&pid_toggle);
                                    }
                                }),
                        )
                        .child(
                            el().key(format!("plugin-reload-{pid}"))
                                .role("button")
                                .label(tr.plugin_reload)
                                .px(7.0)
                                .py(3.0)
                                .radius(3.0)
                                .fill(t.editor_bg)
                                .border(1.0, t.border)
                                .hover_fill(t.surface_hover)
                                .cursor(Cursor::Pointer)
                                .child(
                                    text(tr.plugin_reload)
                                        .font(t.mono(10.0, 500.0))
                                        .color(t.text_muted),
                                )
                                .on_press(move |s: &mut AppState| {
                                    s.reload_plugin(&pid_reload);
                                }),
                        ),
                );

            if let Some(err) = &tel.last_error {
                card = card.child(
                    text(err.clone())
                        .w_full()
                        .wrap()
                        .font(t.mono(9.5, 400.0))
                        .color(t.warn),
                );
            }

            list = list.child(card);
        }
    }

    let sidebar_slots: Vec<_> = s
        .plugin_slots
        .iter()
        .filter_map(|m| match &m.slot {
            UiSlot::RightSidebar {
                panel_id, title, ..
            }
            | UiSlot::LeftSidebar {
                panel_id, title, ..
            } => Some((m.plugin_id.as_str(), panel_id.as_str(), title.as_str(), &m.root)),
            _ => None,
        })
        .collect();

    if !sidebar_slots.is_empty() {
        list = list.child(el().h(4.0)).child(
            text(tr.plugin_slots_heading)
                .font(t.mono(10.0, 600.0))
                .color(t.text_faint),
        );
        for (pid, panel_id, title, root) in sidebar_slots {
            let key_prefix = format!("pslot-{pid}-{panel_id}");
            list = list.child(
                col()
                    .key(key_prefix.clone())
                    .w_full()
                    .padding(8.0)
                    .gap(6.0)
                    .radius(4.0)
                    .fill(t.surface)
                    .border(1.0, t.border)
                    .child(
                        text(title.to_string())
                            .font(t.ui(11.5, 600.0))
                            .color(t.accent),
                    )
                    .child(plugin_renderer::render_plugin_node(
                        pid, &key_prefix, root, t,
                    )),
            );
        }
    }

    list
}
