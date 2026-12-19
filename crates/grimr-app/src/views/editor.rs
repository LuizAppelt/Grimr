use std::path::PathBuf;

use rune::color::hex;
use rune::{
    Color, Cursor, Drag, DragOutcome, El, Key, ScrollSpec, Tx, col, el, row, text,
};
use rune_kit::{CodeEditor, Markdown};
use vault_core::{CanvasDocument, CanvasNode, NoteId};

use crate::i18n::strings;
use crate::state::{
    AppState, EditorMode, TabState, editor_extra_spans, prepare_preview_markdown_with_vault,
};
use crate::theme::ForgeTheme;

pub fn center_workspace(s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);
    let Some(tab) = s.active_tab() else {
        return col()
            .key("empty-workspace")
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .center()
            .gap(8.0)
            .fill(t.editor_bg)
            .child(
                text(if s.vault.is_none() {
                    tr.empty_vault_title
                } else {
                    tr.no_open_note
                })
                .font(t.ui(16.0, 600.0))
                .color(t.text),
            )
            .child(
                text(if s.vault.is_none() {
                    tr.empty_vault_hint
                } else {
                    tr.pick_note_hint
                })
                .font(t.ui(12.5, 400.0))
                .color(t.text_muted),
            );
    };

    let breadcrumb_path = tab.id.as_str().replace('/', "  ›  ");
    let kind_badge = if tab.is_canvas { "JSON CANVAS" } else { "UTF-8 · LF · MD" };
    let tasks_done = tab.parsed.tasks.iter().filter(|tk| tk.checked).count();
    let tasks_total = tab.parsed.tasks.len();

    let breadcrumbs = row()
        .key("breadcrumbs-bar")
        .w_full()
        .h(28.0)
        .px(12.0)
        .center_y()
        .justify_between()
        .fill(t.editor_bg)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    text(breadcrumb_path)
                        .font(t.mono(11.0, 500.0))
                        .color(t.text_muted),
                )
                .child(if tab.dirty {
                    text("●").font(t.mono(10.0, 700.0)).color(t.warn)
                } else {
                    el()
                }),
        )
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(if tasks_total > 0 {
                    el().px(6.0).py(1.5)
                        .radius(3.0)
                        .fill(t.accent_soft)
                        .child(
                            text(format!("✓ {tasks_done}/{tasks_total}"))
                                .font(t.mono(10.0, 600.0))
                                .color(t.accent),
                        )
                } else {
                    el()
                })
                .child(
                    text(kind_badge)
                        .font(t.mono(10.5, 400.0))
                        .color(t.text_faint),
                ),
        );

    let panes = match s.editor_mode {
        EditorMode::Source => source_pane(s, tab, s.active_tab, 1.0, t, tr.editor_placeholder),
        EditorMode::Reading => preview_pane(tab, s, 1.0, t),
        EditorMode::Split => {
            let split_handle = el()
                .key("resize-split-divider")
                .w(4.0)
                .h_full()
                .cursor(Cursor::ResizeColumn)
                .fill(t.border)
                .hover_fill(t.accent.alpha(0.65))
                .on_drag(|s: &mut AppState, drag: &mut Drag, _| {
                    // Normalize horizontal drag delta across a typical 900px split width
                    s.split_ratio = (s.split_ratio + drag.dx / 900.0).clamp(0.20, 0.80);
                })
                .on_drag_end(|s: &mut AppState, _outcome: DragOutcome, _| {
                    s.persist_session_now();
                });
            row()
                .key("split-panes")
                .grow(1.0)
                .min_h(0.0)
                .min_w(0.0)
                .w_full()
                .child(source_pane(
                    s,
                    tab,
                    s.active_tab,
                    s.split_ratio,
                    t,
                    tr.editor_placeholder,
                ))
                .child(split_handle)
                .child(preview_pane(tab, s, 1.0 - s.split_ratio, t))
        }
    };

    col()
        .key("center-workspace")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(t.editor_bg)
        .child(breadcrumbs)
        .child(el().w_full().h(1.0).fill(t.border))
        .child(panes)
}

fn source_pane(
    s: &AppState,
    tab: &TabState,
    tab_idx: usize,
    grow_weight: f32,
    t: &ForgeTheme,
    placeholder: &str,
) -> El {
    let lang = if tab.is_canvas { "json" } else { "markdown" };
    let extra = editor_extra_spans(&tab.parsed, &tab.editor.text, t);
    let completion = s.active_completion();
    let tr = strings(s.locale);

    let editor = CodeEditor::new(&tab.editor)
        .language(lang)
        .line_numbers(true)
        .highlight_active_line(true)
        .highlight_matching_brackets(true)
        .wrap(true)
        .plain()
        .scroll_bar(true)
        .placeholder(placeholder)
        .label(tab.id.as_str())
        .style(t.mono(12.5, 400.0))
        .spans(extra)
        .caret_color(t.accent)
        .selection_color(t.accent.alpha(0.24))
        .on_edit(move |s: &mut AppState| &mut s.tabs[tab_idx].editor)
        .on_change(|s: &mut AppState, tx: &mut Tx| s.mark_active_dirty(tx))
        .on_key(|s: &mut AppState, ev, tx| {
            if matches!(ev.key, Key::Tab) && s.active_completion().is_some() {
                return s.apply_completion(0, tx);
            }
            false
        })
        .on_input_press(move |s: &mut AppState, p, _| {
            if !p.mods().cmd {
                return false;
            }
            let Some(offset) = p.glyph_offset() else {
                return false;
            };
            let target = s.tabs.get(tab_idx).and_then(|t| {
                t.parsed
                    .wikilinks
                    .iter()
                    .find(|link| offset >= link.byte_range.0 && offset < link.byte_range.1)
                    .map(|link| link.target.clone())
            });
            if let Some(target) = target {
                s.open_wikilink(&target);
                return true;
            }
            false
        })
        .build(&t.kit)
        .key(format!("code-editor:{}", tab.id.as_str()))
        .grow(1.0)
        .min_h(0.0)
        .w_full();

    let mut pane = col()
        .key("source-pane")
        .grow(grow_weight)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .fill(t.editor_bg)
        .child(editor);

    if let Some((_, items)) = completion {
        let mut bar = row()
            .key("inline-autocomplete")
            .w_full()
            .px(10.0)
            .py(6.0)
            .gaps(5.0, 6.0)
            .center_y()
            .flex_wrap()
            .fill(t.sidebar_bg)
            .child(
                text(tr.autocomplete_hint)
                    .font(t.mono(9.5, 500.0))
                    .color(t.text_faint),
            );
        for (idx, item) in items.into_iter().enumerate() {
            bar = bar.child(
                el().key(format!("ac-item-{idx}"))
                    .role("button")
                    .label(item.label.clone())
                    .px(7.0)
                    .py(3.0)
                    .radius(3.0)
                    .cursor(Cursor::Pointer)
                    .fill(if idx == 0 { t.accent_soft } else { t.surface })
                    .hover_fill(t.surface_hover)
                    .border(1.0, if idx == 0 { t.accent } else { t.border })
                    .child(
                        row()
                            .gap(5.0)
                            .center_y()
                            .child(
                                text(item.label)
                                    .font(t.mono(10.5, 600.0))
                                    .color(if idx == 0 { t.accent } else { t.text }),
                            )
                            .child(
                                text(item.detail)
                                    .font(t.mono(9.5, 400.0))
                                    .color(t.text_faint),
                            ),
                    )
                    .on_press_tx(move |s: &mut AppState, tx| {
                        s.apply_completion(idx, tx);
                    }),
            );
        }
        pane = pane
            .child(el().w_full().h(1.0).fill(t.border))
            .child(bar);
    }

    pane
}

fn preview_pane(tab: &TabState, s: &AppState, grow_weight: f32, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);

    if tab.is_canvas {
        return canvas_preview_pane(tab.canvas.as_ref(), grow_weight, tr, t);
    }

    let rendered_md = prepare_preview_markdown_with_vault(
        &tab.editor.text,
        s.vault.as_ref(),
        &s.indexed_note_ids,
        0,
    );
    let mut header_bar = row()
        .key("preview-properties-bar")
        .w_full()
        .px(18.0)
        .py(8.0)
        .gaps(5.0, 6.0)
        .center_y()
        .flex_wrap();

    let has_tags = !tab.parsed.tags.is_empty();
    let status_val = tab
        .parsed
        .frontmatter
        .get("status")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);

    if has_tags || status_val.is_some() {
        header_bar = header_bar.child(
            text(tr.properties.to_ascii_uppercase())
                .font(t.mono(10.0, 600.0))
                .color(t.text_faint),
        );
        if let Some(st) = status_val {
            header_bar = header_bar.child(
                el().px(7.0).py(2.0)
                    .radius(3.0)
                    .fill(t.surface)
                    .child(text(st).font(t.mono(10.5, 500.0)).color(t.text_muted)),
            );
        }
        for tag in &tab.parsed.tags {
            header_bar = header_bar.child(
                el().px(7.0).py(2.0)
                    .radius(3.0)
                    .fill(t.tag_bg)
                    .child(
                        text(format!("#{tag}"))
                            .font(t.mono(10.5, 500.0))
                            .color(t.tag_text),
                    ),
            );
        }
    }

    let images = s.images.clone();
    let vault_for_images = s.vault.clone();
    let note_parent_rel = PathBuf::from(tab.id.as_str())
        .parent()
        .map(PathBuf::from)
        .unwrap_or_default();

    let callout_accent = t.accent;
    let callout_info = t.tag_text;
    let callout_warn = t.warn;
    let callout_danger = hex("#F87171").unwrap_or(t.warn);
    let callout_border = t.border;
    let callout_surface = t.surface;

    let md_view = Markdown::new(rendered_md)
        .style(t.markdown_style())
        .selectable(true)
        .images(move |src| {
            let vault = vault_for_images.as_ref()?;
            let rel_str = src
                .strip_prefix("grimr-asset://")
                .unwrap_or(src)
                .replace("%20", " ");
            if rel_str.starts_with("http://") || rel_str.starts_with("https://") {
                return None;
            }
            // Try vault-root relative first, then relative to current note's parent folder
            let direct = vault.resolve_path(&NoteId(rel_str.clone())).ok();
            let resolved = direct.filter(|p| p.is_file()).or_else(|| {
                let joined = note_parent_rel.join(&rel_str);
                let id = NoteId::from_rel_path(&joined);
                vault.resolve_path(&id).ok().filter(|p| p.is_file())
            })?;
            Some(images.file(resolved, 720.0, 2.0))
        })
        .quote_frame(move |inner, qf| {
            let trimmed = qf.text.trim_start();
            let semantic: Option<Color> = if trimmed.starts_with("[TIP]")
                || trimmed.starts_with("[SUCCESS]")
                || trimmed.starts_with("[CHECK]")
            {
                Some(callout_accent)
            } else if trimmed.starts_with("[NOTE]")
                || trimmed.starts_with("[INFO]")
                || trimmed.starts_with("[EMBED]")
                || trimmed.starts_with("[EXAMPLE]")
            {
                Some(callout_info)
            } else if trimmed.starts_with("[WARNING]")
                || trimmed.starts_with("[CAUTION]")
                || trimmed.starts_with("[IMPORTANT]")
            {
                Some(callout_warn)
            } else if trimmed.starts_with("[DANGER]")
                || trimmed.starts_with("[BUG]")
                || trimmed.starts_with("[ERROR]")
                || trimmed.starts_with("[FAILURE]")
            {
                Some(callout_danger)
            } else {
                None
            };

            if let Some(stripe) = semantic {
                row()
                    .w_full()
                    .radius(4.0)
                    .fill(stripe.alpha(0.08))
                    .border(1.0, stripe.alpha(0.28))
                    .child(el().w(3.0).h_full().fill(stripe))
                    .child(
                        el().grow(1.0)
                            .min_w(0.0)
                            .px(10.0)
                            .py(6.0)
                            .child(inner),
                    )
            } else {
                row()
                    .w_full()
                    .radius(3.0)
                    .fill(callout_surface.alpha(0.45))
                    .border(1.0, callout_border)
                    .child(el().grow(1.0).min_w(0.0).px(8.0).py(4.0).child(inner))
            }
        })
        .on_task_tx(|s: &mut AppState, _key, item, checked, tx| {
            s.toggle_preview_task(item, checked, tx);
        })
        .on_link_tx(|s: &mut AppState, url, tx| {
            if let Some(target) = url.strip_prefix("grimr-note://") {
                let decoded = target.replace("%20", " ");
                s.open_wikilink(&decoded);
            } else if url.starts_with("http://") || url.starts_with("https://") {
                let _ = tx.open_url(url);
            }
        })
        .build(&t.kit)
        .key(format!("md-preview:{}", tab.id.as_str()))
        .w_full();

    let content = col()
        .w_full()
        .px(22.0).py(16.0)
        .gap(12.0)
        .child(md_view);

    let mut pane = col()
        .key("preview-pane")
        .grow(grow_weight)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .fill(t.preview_bg);

    if has_tags || tab.parsed.frontmatter.get("status").is_some() {
        pane = pane
            .child(header_bar)
            .child(el().w_full().h(1.0).fill(t.border));
    }

    pane.child(
        col()
            .key("preview-scroll")
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .scroll(ScrollSpec::default())
            .child(content),
    )
}

fn canvas_preview_pane(
    doc: Option<&CanvasDocument>,
    grow_weight: f32,
    tr: &crate::i18n::Strings,
    t: &ForgeTheme,
) -> El {
    let mut body = col()
        .w_full()
        .padding(20.0)
        .gap(10.0)
        .child(
            text(tr.canvas_preview_title)
                .font(t.mono(14.0, 700.0))
                .color(t.accent),
        );

    if let Some(canvas) = doc {
        body = body.child(
            text(format!(
                "{} {} · {} {}",
                canvas.nodes.len(),
                tr.canvas_nodes,
                canvas.edges.len(),
                tr.canvas_edges
            ))
            .font(t.mono(11.0, 500.0))
            .color(t.text_muted),
        );

        for node in &canvas.nodes {
            let card = match node {
                CanvasNode::Text { id, text: body_txt, .. } => col()
                    .key(format!("canvas-node:{id}"))
                    .w_full()
                    .padding(10.0)
                    .gap(4.0)
                    .radius(4.0)
                    .fill(t.surface)
                    .border(1.0, t.border)
                    .child(text(format!("TEXT · {id}")).font(t.mono(10.0, 600.0)).color(t.accent))
                    .child(text(body_txt.clone()).font(t.ui(12.0, 400.0)).color(t.text)),
                CanvasNode::File { id, file, .. } => {
                    let target = file.clone();
                    col()
                        .key(format!("canvas-node:{id}"))
                        .w_full()
                        .padding(10.0)
                        .gap(4.0)
                        .radius(4.0)
                        .fill(t.surface)
                        .border(1.0, t.border)
                        .cursor(Cursor::Pointer)
                        .hover_fill(t.surface_hover)
                        .child(text(format!("FILE · {id}")).font(t.mono(10.0, 600.0)).color(t.tag_text))
                        .child(text(file.clone()).font(t.mono(12.0, 500.0)).color(t.text))
                        .on_press(move |s: &mut AppState| {
                            s.open_wikilink(&target);
                        })
                }
                CanvasNode::Link { id, url, .. } => col()
                    .key(format!("canvas-node:{id}"))
                    .w_full()
                    .padding(10.0)
                    .gap(4.0)
                    .radius(4.0)
                    .fill(t.surface)
                    .border(1.0, t.border)
                    .child(text(format!("LINK · {id}")).font(t.mono(10.0, 600.0)).color(t.accent))
                    .child(text(url.clone()).font(t.mono(11.5, 400.0)).color(t.text_muted)),
                CanvasNode::Group { id, label, .. } => col()
                    .key(format!("canvas-node:{id}"))
                    .w_full()
                    .padding(10.0)
                    .gap(4.0)
                    .radius(4.0)
                    .fill(t.surface)
                    .border(1.0, t.border)
                    .child(
                        text(format!("GROUP · {}", label.as_deref().unwrap_or(id)))
                            .font(t.mono(11.0, 600.0))
                            .color(t.text_muted),
                    ),
            };
            body = body.child(card);
        }
    }

    col()
        .key("canvas-preview-pane")
        .grow(grow_weight)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .fill(t.preview_bg)
        .scroll(ScrollSpec::default())
        .child(body)
}
