use std::f32::consts::TAU;

use rune::{
    Color, Cursor, Drag, DragOutcome, El, LineCap, Path, PointerEvent, Shape, WheelEvent,
    canvas_with, el, icon, row, text,
};
use rune_kit::TextInput;

use crate::graph::GraphDragMode;
use crate::i18n::strings;
use crate::state::AppState;
use crate::theme::{ForgeTheme, ICON_EXIT_FOCUS, ICON_FOCUS, ICON_RECENTER};

#[derive(Clone)]
struct RenderNode {
    pos: [f32; 2],
    radius: f32,
    label: String,
    is_ghost: bool,
    degree: usize,
    highlighted: bool,
    dimmed: bool,
    show_label: bool,
}

#[derive(Clone)]
struct RenderEdge {
    a: [f32; 2],
    b: [f32; 2],
    highlighted: bool,
    dimmed: bool,
}

pub fn graph_workspace(s: &AppState, t: &ForgeTheme) -> El {
    let tr = strings(s.locale);
    let g = &s.graph;
    let cam = g.camera;
    let filter = g.filter();
    let active_focus = g.focus_node();
    let query = g.filter_query.text.trim().to_ascii_lowercase();

    let (visible_nodes_count, visible_edges_count) = g.visible_counts();

    let mut visible_indices = Vec::with_capacity(g.sim.nodes.len());
    let mut index_to_vis = vec![None; g.sim.nodes.len()];
    for (idx, node) in g.sim.nodes.iter().enumerate() {
        let show = if node.is_ghost {
            filter.show_ghosts
        } else {
            filter.show_orphans || node.degree > 0
        };
        if show {
            index_to_vis[idx] = Some(visible_indices.len());
            visible_indices.push(idx);
        }
    }

    let mut render_nodes = Vec::with_capacity(visible_indices.len());
    for &idx in &visible_indices {
        let node = &g.sim.nodes[idx];
        let is_focus = active_focus == Some(idx);
        let is_neighbor = active_focus.is_some_and(|f| g.sim.is_neighbor(f, idx));
        let matches_query = !query.is_empty()
            && if let Some(tag_q) = query.strip_prefix('#') {
                !tag_q.is_empty()
                    && node
                        .tags
                        .iter()
                        .any(|tg| tg.to_ascii_lowercase().contains(tag_q))
            } else if let Some(path_q) = query.strip_prefix("path:") {
                let pq = path_q.trim();
                !pq.is_empty()
                    && node
                        .note_id
                        .as_ref()
                        .is_some_and(|id| id.as_str().to_ascii_lowercase().contains(pq))
            } else {
                node.label.to_ascii_lowercase().contains(&query)
                    || node
                        .note_id
                        .as_ref()
                        .is_some_and(|id| id.as_str().to_ascii_lowercase().contains(&query))
                    || node
                        .tags
                        .iter()
                        .any(|tg| tg.to_ascii_lowercase().contains(&query))
            };
        let highlighted = is_focus || is_neighbor || matches_query;
        let has_highlight_context = active_focus.is_some() || !query.is_empty();
        let dimmed = has_highlight_context && !highlighted;
        let show_label = is_focus || is_neighbor || matches_query || cam.zoom >= 1.35;

        render_nodes.push(RenderNode {
            pos: node.pos,
            radius: g.node_screen_radius(node),
            label: node.label.clone(),
            is_ghost: node.is_ghost,
            degree: node.degree,
            highlighted,
            dimmed,
            show_label,
        });
    }

    let mut render_edges = Vec::with_capacity(g.sim.edges.len());
    for edge in &g.sim.edges {
        if let (Some(va), Some(vb)) = (index_to_vis[edge.a], index_to_vis[edge.b]) {
            let na = &render_nodes[va];
            let nb = &render_nodes[vb];
            let highlighted = active_focus
                .is_some_and(|f| f == edge.a || f == edge.b);
            let has_highlight_context = active_focus.is_some() || !query.is_empty();
            let dimmed = has_highlight_context && !highlighted;
            render_edges.push(RenderEdge {
                a: na.pos,
                b: nb.pos,
                highlighted,
                dimmed,
            });
        }
    }

    let bg_color = t.editor_bg;
    let dot_color = t.border.alpha(0.75);
    let edge_color = t.text_faint.alpha(0.35);
    let edge_dim = t.text_faint.alpha(0.12);
    let accent = t.accent;
    let node_fill = t.text_muted;
    let node_hub = t.text;
    let ghost_stroke = t.text_faint;

    let nodes_for_draw = render_nodes.clone();
    let edges_for_draw = render_edges.clone();

    let canvas = canvas_with(move |size, _scale| {
        let mut shape = Shape::new();
        let center = [size[0] * 0.5, size[1] * 0.5];

        // 1. Dotted background grid
        let spacing: f32 = (28.0 * cam.zoom).clamp(16.0, 56.0);
        let ox = ((cam.pan[0] + center[0]) % spacing + spacing) % spacing;
        let oy = ((cam.pan[1] + center[1]) % spacing + spacing) % spacing;
        let mut y = oy;
        while y < size[1] {
            let mut x = ox;
            while x < size[0] {
                shape = shape.fill_path(&circle_path([x, y], 1.0, 6), dot_color);
                x += spacing;
            }
            y += spacing;
        }

        // 2. Edges
        for e in &edges_for_draw {
            let pa = cam.world_to_screen_in(e.a, size);
            let pb = cam.world_to_screen_in(e.b, size);
            let (w, col) = if e.highlighted {
                (1.6, accent.alpha(0.78))
            } else if e.dimmed {
                (0.9, edge_dim)
            } else {
                (1.1, edge_color)
            };
            shape = shape.line(pa, pb, w, LineCap::Round, col);
        }

        // 3. Nodes (real scaled by degree + hollow/dashed ghost circles + emerald halo)
        for n in &nodes_for_draw {
            let p = cam.world_to_screen_in(n.pos, size);
            let r = n.radius;
            let alpha_mul = if n.dimmed { 0.22 } else { 1.0 };

            if n.highlighted {
                shape = shape.fill_path(&circle_path(p, r + 6.5, 20), accent.alpha(0.18));
            } else if !n.is_ghost && n.degree >= 3 && !n.dimmed {
                shape = shape.fill_path(&circle_path(p, r + 4.0, 18), accent.alpha(0.08));
            }

            if n.is_ghost {
                let col = if n.highlighted {
                    accent.alpha(0.95)
                } else {
                    ghost_stroke.alpha(0.75 * alpha_mul)
                };
                shape = draw_dashed_circle(shape, p, r, 10, 1.3, col);
            } else {
                let col = if n.highlighted {
                    accent
                } else if n.degree >= 3 {
                    node_hub.alpha(alpha_mul)
                } else {
                    node_fill.alpha(alpha_mul)
                };
                shape = shape.fill_path(&circle_path(p, r, 18), col);
            }
        }

        shape
    })
    .key("graph-canvas")
    .w_full()
    .h_full()
    .fill(bg_color)
        .on_layout(|s: &mut AppState, rect| {
            s.graph.camera.viewport = [rect[2], rect[3]];
        })
        .on_press(|s: &mut AppState| {
            let local = s.graph.last_pointer_local;
            s.graph.selected_node = s.graph.hit_test_node(local);
        })
        .on_drag(|s: &mut AppState, drag: &mut Drag, _tx| {
            if matches!(s.graph.drag_mode, GraphDragMode::None) {
                let start = [drag.start_x, drag.start_y];
                s.graph.last_pointer_local = start;
                if let Some(idx) = s.graph.hit_test_node(start) {
                    s.graph.selected_node = Some(idx);
                    s.graph.drag_mode = GraphDragMode::DragNode(idx);
                    s.graph.sim.pin_node(idx, true);
                    s.graph.sim.wake();
                } else {
                    s.graph.drag_mode = GraphDragMode::PanCamera;
                }
            }
            let cur = [drag.x, drag.y];
            let step = [
                cur[0] - s.graph.last_pointer_local[0],
                cur[1] - s.graph.last_pointer_local[1],
            ];
            s.graph.last_pointer_local = cur;
            match s.graph.drag_mode {
                GraphDragMode::DragNode(idx) => {
                    let world = s.graph.camera.screen_to_world(cur);
                    s.graph.sim.set_node_pos_and_wake(idx, world);
                }
                GraphDragMode::PanCamera => {
                    let z = s.graph.camera.zoom.max(0.01);
                    s.graph.camera.pan[0] += step[0] / z;
                    s.graph.camera.pan[1] += step[1] / z;
                }
                GraphDragMode::None => {}
            }
        })
    .on_drag_end(|s: &mut AppState, _outcome: DragOutcome, _tx| {
        if let GraphDragMode::DragNode(idx) = s.graph.drag_mode {
            s.graph.sim.pin_node(idx, false);
        }
        s.graph.drag_mode = GraphDragMode::None;
    })
    .on_pointer_move_local(|s: &mut AppState, ev: PointerEvent, _tx| {
        let local = [ev.x, ev.y];
        s.graph.last_pointer_local = local;
        if matches!(s.graph.drag_mode, GraphDragMode::None) {
            s.graph.hovered_node = s.graph.hit_test_node(local);
        }
    })
    .on_double_press(|s: &mut AppState| {
        if let Some(idx) = s.graph.selected_node.or(s.graph.hovered_node) {
            s.open_graph_node(idx);
        }
    })
    .on_wheel(|s: &mut AppState, ev: WheelEvent, _tx| {
        let factor = if ev.dy > 0.0 { 1.12 } else { 1.0 / 1.12 };
        s.graph.camera.zoom_at(factor, [ev.x, ev.y]);
        true
    });

    // Label overlay layer (only hovered, neighbors, matched search, or high zoom)
    let mut labels_layer = el()
        .key("graph-labels-layer")
        .w_full()
        .h_full()
        .absolute(0.0, 0.0);
    for (i, n) in render_nodes.iter().enumerate() {
        if !n.show_label {
            continue;
        }
        let p = cam.world_to_screen(n.pos);
        labels_layer = labels_layer.child(
            el().key(format!("g-lbl-{i}"))
                .absolute(p[0] + n.radius + 5.0, p[1] - 7.0)
                .px(5.0)
                .py(1.5)
                .radius(3.0)
                .fill(t.topbar_bg.alpha(0.88))
                .border(1.0, if n.highlighted { t.accent } else { t.border })
                .child(
                    text(n.label.clone())
                        .font(t.mono(10.5, if n.highlighted { 600.0 } else { 400.0 }))
                        .color(if n.highlighted { t.accent } else { t.text }),
                ),
        );
    }

    // Floating controls (top-left search + filters, top-right recenter/zoom/focus)
    let toggle_pill = |key: &'static str,
                       label: &'static str,
                       active: bool,
                       on_press: fn(&mut AppState)| {
        el().key(key)
            .role("button")
            .label(label)
            .px(8.0)
            .py(4.0)
            .radius(3.0)
            .cursor(Cursor::Pointer)
            .fill(if active { t.accent_soft } else { t.surface })
            .border(1.0, if active { t.accent } else { t.border })
            .child(
                text(label)
                    .font(t.mono(10.5, if active { 600.0 } else { 400.0 }))
                    .color(if active { t.accent } else { t.text_muted }),
            )
            .on_press(on_press)
    };

    let top_left = row()
        .key("graph-controls-left")
        .absolute(14.0, 14.0)
        .gap(6.0)
        .center_y()
        .padding(6.0)
        .radius(5.0)
        .fill(t.topbar_bg.alpha(0.92))
        .border(1.0, t.border)
        .child(
            el().w(165.0).child(
                TextInput::new(&s.graph.filter_query)
                    .placeholder(tr.graph_filter_placeholder)
                    .label(tr.graph_filter_placeholder)
                    .width(None)
                    .on_edit(|s: &mut AppState| &mut s.graph.filter_query)
                    .on_change(|s: &mut AppState, _| {
                        let snap = s.graph_snapshot.clone();
                        s.graph.recompute_filtered(&snap);
                    })
                    .build(&t.kit)
                    .key("graph-filter-input"),
            ),
        )
        .child(toggle_pill(
            "graph-toggle-orphans",
            tr.graph_orphans,
            s.graph.show_orphans,
            |s| {
                let snap = s.graph_snapshot.clone();
                s.graph.toggle_orphans(&snap);
            },
        ))
        .child(toggle_pill(
            "graph-toggle-ghosts",
            tr.graph_ghosts,
            s.graph.show_ghosts,
            |s| {
                let snap = s.graph_snapshot.clone();
                s.graph.toggle_ghosts(&snap);
            },
        ))
        .child(
            text(format!(
                "{} {} · {} {}",
                visible_nodes_count, tr.notes_count, visible_edges_count, tr.graph_links
            ))
            .font(t.mono(10.0, 500.0))
            .color(t.text_faint),
        );

    let icon_btn = |key: &'static str,
                    label: &'static str,
                    ic: &'static rune::Icon,
                    on_press: fn(&mut AppState)| {
        el().key(key)
            .role("button")
            .label(label)
            .size(26.0, 26.0)
            .center()
            .radius(3.0)
            .cursor(Cursor::Pointer)
            .fill(t.surface)
            .hover_fill(t.surface_hover)
            .border(1.0, t.border)
            .child(icon(ic, 13.0).color(t.text))
            .on_press(on_press)
    };

    let top_right = row()
        .key("graph-controls-right")
        .absolute(14.0, 14.0) // overridden cleanly via pin_right below
        .pin(None, Some(14.0), Some(14.0), None)
        .gap(5.0)
        .center_y()
        .padding(5.0)
        .radius(5.0)
        .fill(t.topbar_bg.alpha(0.92))
        .border(1.0, t.border)
        .child(
            el().key("graph-zoom-out")
                .role("button")
                .label("Zoom out")
                .size(26.0, 26.0)
                .center()
                .radius(3.0)
                .cursor(Cursor::Pointer)
                .fill(t.surface)
                .border(1.0, t.border)
                .child(text("-").font(t.mono(12.0, 600.0)).color(t.text))
                .on_press(|s: &mut AppState| s.graph.camera.zoom_center(1.0 / 1.2)),
        )
        .child(
            el().key("graph-zoom-in")
                .role("button")
                .label("Zoom in")
                .size(26.0, 26.0)
                .center()
                .radius(3.0)
                .cursor(Cursor::Pointer)
                .fill(t.surface)
                .border(1.0, t.border)
                .child(text("+").font(t.mono(12.0, 600.0)).color(t.text))
                .on_press(|s: &mut AppState| s.graph.camera.zoom_center(1.2)),
        )
        .child(icon_btn(
            "graph-recenter",
            tr.graph_recenter,
            &ICON_RECENTER,
            |s| s.graph.recenter(),
        ))
        .child(icon_btn(
            "graph-focus-toggle",
            if s.graph.focus_mode {
                tr.graph_exit_focus
            } else {
                tr.graph_focus_mode
            },
            if s.graph.focus_mode {
                &ICON_EXIT_FOCUS
            } else {
                &ICON_FOCUS
            },
            |s| s.toggle_graph_focus(),
        ));

    let mut root = el()
        .key("graph-workspace")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .child(canvas)
        .child(labels_layer);

    if s.graph.focus_mode {
        root = root
            .child(
                el().key("graph-focus-exit")
                    .pin(None, Some(14.0), Some(14.0), None)
                    .child(icon_btn(
                        "graph-focus-toggle",
                        tr.graph_exit_focus,
                        &ICON_EXIT_FOCUS,
                        |s| s.toggle_graph_focus(),
                    )),
            )
            .child(
                el().key("graph-focus-stats")
                    .pin(None, None, Some(16.0), Some(14.0))
                    .child(
                        text(format!(
                            "{} {} · {} {}",
                            visible_nodes_count, tr.notes_count, visible_edges_count, tr.graph_links
                        ))
                        .font(t.mono(10.5, 500.0))
                        .color(t.text_faint),
                    ),
            );
    } else {
        root = root.child(top_left).child(top_right);
    }

    root
}

fn circle_path(center: [f32; 2], radius: f32, segments: usize) -> Path {
    let mut p = Path::new();
    for i in 0..segments {
        let a = (i as f32 / segments as f32) * TAU;
        let pt = [center[0] + a.cos() * radius, center[1] + a.sin() * radius];
        if i == 0 {
            p = p.move_to(pt);
        } else {
            p = p.line_to(pt);
        }
    }
    p.close()
}

fn draw_dashed_circle(
    mut shape: Shape,
    center: [f32; 2],
    radius: f32,
    dashes: usize,
    width: f32,
    color: Color,
) -> Shape {
    let step = TAU / dashes as f32;
    for i in 0..dashes {
        let a0 = i as f32 * step;
        let a1 = a0 + step * 0.55;
        let p0 = [center[0] + a0.cos() * radius, center[1] + a0.sin() * radius];
        let p1 = [center[0] + a1.cos() * radius, center[1] + a1.sin() * radius];
        shape = shape.line(p0, p1, width, LineCap::Round, color);
    }
    shape
}
