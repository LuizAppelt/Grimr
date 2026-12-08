use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{CodeEditor, Markdown};
use vault_core::{CanvasDocument, CanvasNode};

use crate::i18n::strings;
use crate::state::{AppState, EditorMode, TabState, editor_extra_spans, prepare_preview_markdown};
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
        EditorMode::Source => source_pane(tab, s.active_tab, t, tr.editor_placeholder),
        EditorMode::Reading => preview_pane(tab, s, t),
        EditorMode::Split => row()
            .key("split-panes")
            .grow(1.0)
            .min_h(0.0)
            .min_w(0.0)
            .w_full()
            .child(source_pane(tab, s.active_tab, t, tr.editor_placeholder))
            .child(el().w(1.0).h_full().fill(t.border))
            .child(preview_pane(tab, s, t)),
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

fn source_pane(tab: &TabState, tab_idx: usize, t: &ForgeTheme, placeholder: &str) -> El {
    let lang = if tab.is_canvas { "json" } else { "markdown" };
    let extra = editor_extra_spans(&tab.parsed, &tab.editor.text, t);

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

    col()
        .key("source-pane")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .fill(t.editor_bg)
        .child(editor)
}

fn preview_pane(tab: &TabState, s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);

    if tab.is_canvas {
        return canvas_preview_pane(tab.canvas.as_ref(), tr, t);
    }

    let rendered_md = prepare_preview_markdown(&tab.editor.text);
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

    let md_view = Markdown::new(rendered_md)
        .style(t.markdown_style())
        .selectable(true)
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
        .grow(1.0)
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
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .fill(t.preview_bg)
        .scroll(ScrollSpec::default())
        .child(body)
}
