//! 2D GPU interactive JSON Canvas 1.0 viewer and editor using `rune::canvas_with`.

use std::collections::HashMap;
use std::f32::consts::TAU;

use rune::color::hex;
use rune::{
    Color, Cursor, Drag, DragOutcome, El, LineCap, Path, PointerEvent, Shape, WheelEvent,
    canvas_with, col, el, icon, row, text,
};
use vault_core::{CanvasDocument, CanvasNode};

use crate::graph::GraphCamera;
use crate::i18n::strings;
use crate::state::AppState;
use crate::theme::{ForgeTheme, ICON_PLUS, ICON_RECENTER};

#[derive(Debug, Clone, Default)]
pub struct CanvasViewState {
    pub camera: GraphCamera,
    pub selected_node_id: Option<String>,
    pub dragging_node_id: Option<String>,
    pub panning: bool,
    pub last_pointer: [f32; 2],
}

impl CanvasViewState {
    pub fn recenter(&mut self) {
        self.camera.reset();
    }

    pub fn fit_document(&mut self, doc: &CanvasDocument) {
        if doc.nodes.is_empty() {
            self.camera.reset();
            return;
        }
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for node in &doc.nodes {
            let (x, y, w, h) = match node {
                CanvasNode::Text { x, y, width, height, .. }
                | CanvasNode::File { x, y, width, height, .. }
                | CanvasNode::Link { x, y, width, height, .. }
                | CanvasNode::Group { x, y, width, height, .. } => {
                    (*x as f32, *y as f32, *width as f32, *height as f32)
                }
            };
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x + w);
            max_y = max_y.max(y + h);
        }
        let bw = (max_x - min_x).max(1.0);
        let bh = (max_y - min_y).max(1.0);
        let cx = (min_x + max_x) * 0.5;
        let cy = (min_y + max_y) * 0.5;
        let vp = self.camera.viewport;
        let fit_x = ((vp[0] - 96.0).max(120.0)) / bw;
        let fit_y = ((vp[1] - 120.0).max(120.0)) / bh;
        self.camera.zoom = fit_x.min(fit_y).clamp(0.45, 1.0);
        self.camera.pan = [-cx, -cy];
    }
}

pub fn canvas_2d_workspace(
    doc: Option<&CanvasDocument>,
    s: &AppState,
    grow_weight: f32,
    t: &ForgeTheme,
) -> El {
    let tr = strings(s.locale);
    let cam = s.canvas_view.camera;
    let selected_id = s.canvas_view.selected_node_id.clone();

    let Some(canvas_doc) = doc else {
        return col()
            .key("canvas-preview-pane")
            .grow(grow_weight)
            .min_w(0.0)
            .min_h(0.0)
            .h_full()
            .center()
            .fill(t.preview_bg)
            .child(
                text("Invalid JSON Canvas file")
                    .font(t.mono(12.0, 500.0))
                    .color(t.text_faint),
            );
    };

    // Index node bounding rects for edge anchor calculation
    let mut rects: HashMap<String, [f32; 4]> = HashMap::with_capacity(canvas_doc.nodes.len());
    let mut groups: Vec<([f32; 4], Option<String>, Color)> = Vec::new();
    for node in &canvas_doc.nodes {
        match node {
            CanvasNode::Text {
                id,
                x,
                y,
                width,
                height,
                ..
            }
            | CanvasNode::File {
                id,
                x,
                y,
                width,
                height,
                ..
            }
            | CanvasNode::Link {
                id,
                x,
                y,
                width,
                height,
                ..
            } => {
                rects.insert(
                    id.clone(),
                    [*x as f32, *y as f32, *width as f32, *height as f32],
                );
            }
            CanvasNode::Group {
                id,
                x,
                y,
                width,
                height,
                color,
                label,
            } => {
                let r = [*x as f32, *y as f32, *width as f32, *height as f32];
                rects.insert(id.clone(), r);
                groups.push((r, label.clone(), canvas_color(color.as_deref(), t)));
            }
        }
    }

    let mut edges_draw: Vec<([f32; 2], [f32; 2], Color, Option<String>)> =
        Vec::with_capacity(canvas_doc.edges.len());
    for edge in &canvas_doc.edges {
        if let (Some(&ra), Some(&rb)) = (rects.get(&edge.from_node), rects.get(&edge.to_node)) {
            let p0 = side_anchor(ra, edge.from_side.as_deref(), rb);
            let p1 = side_anchor(rb, edge.to_side.as_deref(), ra);
            let col = edge
                .color
                .as_deref()
                .map(|c| canvas_color(Some(c), t))
                .unwrap_or(t.accent.alpha(0.75));
            edges_draw.push((p0, p1, col, edge.label.clone()));
        }
    }

    let bg_color = t.preview_bg;
    let dot_color = t.border.alpha(0.75);
    let edges_for_gpu = edges_draw.clone();
    let groups_for_gpu = groups.clone();

    let gpu_canvas = canvas_with(move |size, _scale| {
        let mut shape = Shape::new();
        let center = [size[0] * 0.5, size[1] * 0.5];

        // 1. Dotted Forge Mono grid
        let spacing: f32 = (28.0 * cam.zoom).clamp(16.0, 56.0);
        let ox = ((cam.pan[0] * cam.zoom + center[0]) % spacing + spacing) % spacing;
        let oy = ((cam.pan[1] * cam.zoom + center[1]) % spacing + spacing) % spacing;
        let mut y = oy;
        while y < size[1] {
            let mut x = ox;
            while x < size[0] {
                shape = shape.fill_path(&dot_path([x, y], 1.0), dot_color);
                x += spacing;
            }
            y += spacing;
        }

        // 2. Group background boxes
        for (rect, _, col) in &groups_for_gpu {
            let tl = cam.world_to_screen_in([rect[0], rect[1]], size);
            let br = cam.world_to_screen_in([rect[0] + rect[2], rect[1] + rect[3]], size);
            let box_path = rect_path(tl, br);
            shape = shape.fill_path(&box_path, col.alpha(0.08));
            shape = shape.stroke_path(&box_path, 1.4, LineCap::Round, col.alpha(0.45));
        }

        // 3. Edges with arrowheads
        for (p0_w, p1_w, col, _) in &edges_for_gpu {
            let a = cam.world_to_screen_in(*p0_w, size);
            let b = cam.world_to_screen_in(*p1_w, size);
            shape = shape.line(a, b, 1.6, LineCap::Round, *col);

            // Directional arrowhead at `b`
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = (dx * dx + dy * dy).sqrt().max(1.0);
            let ux = dx / len;
            let uy = dy / len;
            let head = 8.0 * cam.zoom.clamp(0.7, 1.3);
            let left = [b[0] - ux * head - uy * head * 0.45, b[1] - uy * head + ux * head * 0.45];
            let right = [b[0] - ux * head + uy * head * 0.45, b[1] - uy * head - ux * head * 0.45];
            shape = shape.line(b, left, 1.6, LineCap::Round, *col);
            shape = shape.line(b, right, 1.6, LineCap::Round, *col);
        }

        shape
    })
    .key("json-canvas-gpu")
    .w_full()
    .h_full()
    .fill(bg_color)
    .on_layout(|s: &mut AppState, r| {
        s.canvas_view.camera.viewport = [r[2].max(1.0), r[3].max(1.0)];
    })
    .on_pointer_move_local(|s: &mut AppState, ev: PointerEvent, _tx| {
        s.canvas_view.last_pointer = [ev.x, ev.y];
    })
    .on_drag(|s: &mut AppState, drag: &mut Drag, _| {
        s.canvas_view.panning = true;
        let z = s.canvas_view.camera.zoom.max(0.2);
        s.canvas_view.camera.pan[0] += drag.dx / z;
        s.canvas_view.camera.pan[1] += drag.dy / z;
    })
    .on_drag_end(|s: &mut AppState, _o: DragOutcome, _| {
        s.canvas_view.panning = false;
    })
    .on_wheel(|s: &mut AppState, ev: WheelEvent, _tx| {
        let factor = if ev.dy > 0.0 { 1.12 } else { 1.0 / 1.12 };
        s.canvas_view.camera.zoom_at(factor, [ev.x, ev.y]);
        true
    });

    // Interactive draggable node cards layer + Edge labels on top
    let mut cards_layer = el()
        .key("json-canvas-cards")
        .w_full()
        .h_full()
        .absolute(0.0, 0.0);

    for node in &canvas_doc.nodes {
        let (id, x, y, w, h, accent, kind_tag, body_text, open_file_target) = match node {
            CanvasNode::Text {
                id,
                x,
                y,
                width,
                height,
                color,
                text: txt,
            } => (
                id.clone(),
                *x as f32,
                *y as f32,
                *width as f32,
                *height as f32,
                canvas_color(color.as_deref(), t),
                "TEXT",
                txt.clone(),
                None,
            ),
            CanvasNode::File {
                id,
                x,
                y,
                width,
                height,
                color,
                file,
                ..
            } => (
                id.clone(),
                *x as f32,
                *y as f32,
                *width as f32,
                *height as f32,
                color
                    .as_deref()
                    .map(|c| canvas_color(Some(c), t))
                    .unwrap_or(t.tag_text),
                "FILE",
                file.clone(),
                Some(file.clone()),
            ),
            CanvasNode::Link {
                id,
                x,
                y,
                width,
                height,
                color,
                url,
            } => (
                id.clone(),
                *x as f32,
                *y as f32,
                *width as f32,
                *height as f32,
                canvas_color(color.as_deref(), t),
                "LINK",
                url.clone(),
                None,
            ),
            CanvasNode::Group { .. } => continue,
        };

        let tl = cam.world_to_screen([x, y]);
        let sw = (w * cam.zoom).max(90.0);
        let sh = (h * cam.zoom).max(52.0);
        let is_selected = selected_id.as_deref() == Some(id.as_str());
        let id_drag = id.clone();
        let id_select = id.clone();

        let mut card = col()
            .key(format!("canvas-node:{id}"))
            .absolute(tl[0], tl[1])
            .size(sw, sh)
            .radius(5.0)
            .fill(t.sidebar_bg.alpha(0.95))
            .border(if is_selected { 1.6 } else { 1.0 }, if is_selected { t.accent } else { accent.alpha(0.55) })
            .cursor(Cursor::Pointer)
            .child(el().w_full().h(3.0).fill(accent))
            .child(
                col()
                    .grow(1.0)
                    .min_h(0.0)
                    .padding(8.0)
                    .gap(4.0)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .center_y()
                            .child(
                                text(format!("{kind_tag} · {id}"))
                                    .font(t.mono(9.5, 600.0))
                                    .color(accent),
                            ),
                    )
                    .child(
                        text(body_text)
                            .w_full()
                            .wrap()
                            .font(t.ui((11.5 * cam.zoom).clamp(9.0, 14.0), 400.0))
                            .color(t.text),
                    ),
            )
            .on_press(move |s: &mut AppState| {
                s.canvas_view.selected_node_id = Some(id_select.clone());
            })
            .on_drag(move |s: &mut AppState, drag: &mut Drag, tx| {
                s.canvas_view.dragging_node_id = Some(id_drag.clone());
                s.canvas_view.selected_node_id = Some(id_drag.clone());
                let z = s.canvas_view.camera.zoom.max(0.2);
                s.move_active_canvas_node(&id_drag, (drag.dx / z) as f64, (drag.dy / z) as f64, tx);
            })
            .on_drag_end(|s: &mut AppState, _o: DragOutcome, _| {
                s.canvas_view.dragging_node_id = None;
            });

        if let Some(target_file) = open_file_target {
            card = card.on_double_press(move |s: &mut AppState| {
                s.open_wikilink(&target_file);
            });
        }

        cards_layer = cards_layer.child(card);
    }

    for (i, (p0_w, p1_w, _, label_opt)) in edges_draw.iter().enumerate() {
        if let Some(lbl) = label_opt {
            let mid_w = [(p0_w[0] + p1_w[0]) * 0.5, (p0_w[1] + p1_w[1]) * 0.5];
            let mid = cam.world_to_screen(mid_w);
            let est_half_w = (lbl.chars().count() as f32 * 5.7 + 10.0) * 0.5;
            cards_layer = cards_layer.child(
                el().key(format!("canvas-edge-lbl-{i}"))
                    .absolute(mid[0] - est_half_w, mid[1] - 10.0)
                    .px(5.0)
                    .py(1.5)
                    .radius(3.0)
                    .fill(t.topbar_bg.alpha(0.94))
                    .border(1.0, t.border)
                    .child(text(lbl.clone()).font(t.mono(9.5, 500.0)).color(t.text_muted)),
            );
        }
    }

    // Floating toolbar (Add card, zoom, recenter, counts)
    let toolbar = row()
        .key("canvas-toolbar")
        .absolute(12.0, 12.0)
        .gap(6.0)
        .center_y()
        .padding(5.0)
        .radius(5.0)
        .fill(t.topbar_bg.alpha(0.92))
        .border(1.0, t.border)
        .child(
            text(format!(
                "{} · {} {} · {} {}",
                tr.canvas_preview_title,
                canvas_doc.nodes.len(),
                tr.canvas_nodes,
                canvas_doc.edges.len(),
                tr.canvas_edges
            ))
            .font(t.mono(10.0, 600.0))
            .color(t.accent),
        )
        .child(
            el().key("canvas-add-node")
                .role("button")
                .label(tr.canvas_add_node)
                .px(7.0)
                .py(3.0)
                .radius(3.0)
                .cursor(Cursor::Pointer)
                .fill(t.accent_soft)
                .border(1.0, t.accent)
                .child(
                    row()
                        .gap(4.0)
                        .center_y()
                        .child(icon(&ICON_PLUS, 11.0).color(t.accent))
                        .child(text(tr.canvas_add_node).font(t.mono(10.0, 600.0)).color(t.accent)),
                )
                .on_press_tx(|s: &mut AppState, tx| s.add_canvas_text_node(tx)),
        )
        .child(
            el().key("canvas-zoom-out")
                .role("button")
                .label("Zoom out")
                .size(24.0, 24.0)
                .center()
                .radius(3.0)
                .cursor(Cursor::Pointer)
                .fill(t.surface)
                .border(1.0, t.border)
                .child(text("-").font(t.mono(11.0, 600.0)).color(t.text))
                .on_press(|s: &mut AppState| s.canvas_view.camera.zoom_center(1.0 / 1.2)),
        )
        .child(
            el().key("canvas-zoom-in")
                .role("button")
                .label("Zoom in")
                .size(24.0, 24.0)
                .center()
                .radius(3.0)
                .cursor(Cursor::Pointer)
                .fill(t.surface)
                .border(1.0, t.border)
                .child(text("+").font(t.mono(11.0, 600.0)).color(t.text))
                .on_press(|s: &mut AppState| s.canvas_view.camera.zoom_center(1.2)),
        )
        .child(
            el().key("canvas-recenter")
                .role("button")
                .label(tr.graph_recenter)
                .size(24.0, 24.0)
                .center()
                .radius(3.0)
                .cursor(Cursor::Pointer)
                .fill(t.surface)
                .border(1.0, t.border)
                .child(icon(&ICON_RECENTER, 12.0).color(t.text))
                .on_press(|s: &mut AppState| s.recenter_active_canvas()),
        );

    el().key("canvas-preview-pane")
        .grow(grow_weight)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .child(gpu_canvas)
        .child(cards_layer)
        .child(toolbar)
}

fn side_anchor(rect: [f32; 4], side: Option<&str>, other: [f32; 4]) -> [f32; 2] {
    let [x, y, w, h] = rect;
    match side {
        Some("top") => [x + w * 0.5, y],
        Some("bottom") => [x + w * 0.5, y + h],
        Some("left") => [x, y + h * 0.5],
        Some("right") => [x + w, y + h * 0.5],
        _ => {
            let cx = x + w * 0.5;
            let cy = y + h * 0.5;
            let ocx = other[0] + other[2] * 0.5;
            let ocy = other[1] + other[3] * 0.5;
            if (ocx - cx).abs() > (ocy - cy).abs() {
                if ocx >= cx {
                    [x + w, cy]
                } else {
                    [x, cy]
                }
            } else if ocy >= cy {
                [cx, y + h]
            } else {
                [cx, y]
            }
        }
    }
}

fn canvas_color(code: Option<&str>, t: &ForgeTheme) -> Color {
    match code {
        Some("1") => hex("#F87171").unwrap_or(t.warn),
        Some("2") => hex("#FB923C").unwrap_or(t.warn),
        Some("3") => hex("#FACC15").unwrap_or(t.warn),
        Some("4") => t.accent,
        Some("5") => hex("#38BDF8").unwrap_or(t.tag_text),
        Some("6") => hex("#A78BFA").unwrap_or(t.tag_text),
        Some(raw) if raw.starts_with('#') => hex(raw).unwrap_or(t.accent),
        _ => t.border,
    }
}

fn dot_path(center: [f32; 2], radius: f32) -> Path {
    let mut p = Path::new();
    for i in 0..6 {
        let a = (i as f32 / 6.0) * TAU;
        let pt = [center[0] + a.cos() * radius, center[1] + a.sin() * radius];
        if i == 0 {
            p = p.move_to(pt);
        } else {
            p = p.line_to(pt);
        }
    }
    p.close()
}

fn rect_path(tl: [f32; 2], br: [f32; 2]) -> Path {
    Path::new()
        .move_to(tl)
        .line_to([br[0], tl[1]])
        .line_to(br)
        .line_to([tl[0], br[1]])
        .close()
}
