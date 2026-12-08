//! Custom lightweight force-directed physics and camera state for Constelação Forge.

use std::collections::{HashMap, HashSet};

use rune::TextEdit;
use vault_core::NoteId;
use vault_index::{FilteredGraphView, GraphFilter, GraphSnapshot};

const GOLDEN_ANGLE: f32 = 2.3999632;
const INITIAL_SPACING: f32 = 54.0;
const SOFTENING: f32 = 160.0;
const K_REPULSION: f32 = 34_000.0;
const K_SPRING: f32 = 3.2;
const REST_LEN_BASE: f32 = 104.0;
const K_GRAVITY: f32 = 0.45;
const DAMPING: f32 = 0.84;
const MAX_SPEED: f32 = 480.0;
const SLEEP_SPEED_THRESHOLD: f32 = 2.0;
const SLEEP_DISP_THRESHOLD: f32 = 0.12;
const SETTLE_FRAMES: u32 = 12;

pub const ZOOM_MIN: f32 = 0.20;
pub const ZOOM_MAX: f32 = 4.00;

#[derive(Debug, Clone)]
pub struct SimNode {
    pub pos: [f32; 2],
    pub vel: [f32; 2],
    pub pinned: bool,
    pub radius: f32,
    pub degree: usize,
    pub is_ghost: bool,
    pub key: String,
    pub label: String,
    pub create_target: String,
    pub note_id: Option<NoteId>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct SimEdge {
    pub a: usize,
    pub b: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct GraphCamera {
    pub pan: [f32; 2],
    pub zoom: f32,
    pub viewport: [f32; 2],
}

impl Default for GraphCamera {
    fn default() -> Self {
        Self {
            pan: [0.0, 0.0],
            zoom: 1.0,
            // Matches center workspace dimensions at default 1320x820 before Frame-0 on_layout.
            viewport: [807.0, 754.0],
        }
    }
}

impl GraphCamera {
    pub fn world_to_screen_in(&self, p: [f32; 2], size: [f32; 2]) -> [f32; 2] {
        [
            size[0] * 0.5 + (p[0] + self.pan[0]) * self.zoom,
            size[1] * 0.5 + (p[1] + self.pan[1]) * self.zoom,
        ]
    }

    pub fn world_to_screen(&self, p: [f32; 2]) -> [f32; 2] {
        self.world_to_screen_in(p, self.viewport)
    }

    pub fn screen_to_world_in(&self, s: [f32; 2], size: [f32; 2]) -> [f32; 2] {
        [
            (s[0] - size[0] * 0.5) / self.zoom - self.pan[0],
            (s[1] - size[1] * 0.5) / self.zoom - self.pan[1],
        ]
    }

    pub fn screen_to_world(&self, s: [f32; 2]) -> [f32; 2] {
        self.screen_to_world_in(s, self.viewport)
    }

    /// Adjusts zoom by `factor` while keeping the world point under `screen_pt` stationary.
    pub fn zoom_at(&mut self, factor: f32, screen_pt: [f32; 2]) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let world_before = self.screen_to_world(screen_pt);
        let new_zoom = (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        self.zoom = new_zoom;
        self.pan = [
            (screen_pt[0] - self.viewport[0] * 0.5) / new_zoom - world_before[0],
            (screen_pt[1] - self.viewport[1] * 0.5) / new_zoom - world_before[1],
        ];
    }

    pub fn zoom_center(&mut self, factor: f32) {
        let center = [self.viewport[0] * 0.5, self.viewport[1] * 0.5];
        self.zoom_at(factor, center);
    }

    pub fn reset(&mut self) {
        self.pan = [0.0, 0.0];
        self.zoom = 1.0;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphDragMode {
    #[default]
    None,
    DragNode(usize),
    PanCamera,
}

#[derive(Debug, Clone)]
pub struct GraphSimulation {
    pub nodes: Vec<SimNode>,
    pub edges: Vec<SimEdge>,
    pub neighbors: Vec<Vec<usize>>,
    pub sleeping: bool,
    pub settled_frames: u32,
    pub revision: u64,
}

impl Default for GraphSimulation {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            edges: Vec::new(),
            neighbors: Vec::new(),
            sleeping: true,
            settled_frames: SETTLE_FRAMES,
            revision: 0,
        }
    }
}

impl GraphSimulation {
    pub fn is_sleeping(&self) -> bool {
        self.sleeping
    }

    pub fn wake(&mut self) {
        self.sleeping = false;
        self.settled_frames = 0;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn is_neighbor(&self, a: usize, b: usize) -> bool {
        self.neighbors.get(a).is_some_and(|list| list.contains(&b))
    }

    pub fn pin_node(&mut self, idx: usize, pinned: bool) {
        if let Some(node) = self.nodes.get_mut(idx) {
            node.pinned = pinned;
            if pinned {
                node.vel = [0.0, 0.0];
            }
            self.wake();
        }
    }

    pub fn set_node_pos_and_wake(&mut self, idx: usize, pos: [f32; 2]) {
        if let Some(node) = self.nodes.get_mut(idx) {
            node.pos = pos;
            node.vel = [0.0, 0.0];
            self.wake();
        }
    }

    /// Rebuilds simulation nodes & adjacency from `snapshot`, preserving `(pos, vel)` by `key`.
    pub fn sync_snapshot(&mut self, snapshot: &GraphSnapshot) {
        let mut prev_by_key: HashMap<String, ([f32; 2], [f32; 2])> =
            HashMap::with_capacity(self.nodes.len());
        for n in &self.nodes {
            prev_by_key.insert(n.key.clone(), (n.pos, n.vel));
        }

        let count = snapshot.nodes.len();
        let mut nodes = Vec::with_capacity(count);
        let mut is_new = vec![false; count];

        for (i, gn) in snapshot.nodes.iter().enumerate() {
            let radius = node_base_radius(gn.degree);
            let (pos, vel) = if let Some(&(p, v)) = prev_by_key.get(&gn.key) {
                (p, v)
            } else {
                is_new[i] = true;
                (spiral_pos(i), [0.0, 0.0])
            };
            nodes.push(SimNode {
                pos,
                vel,
                pinned: false,
                radius,
                degree: gn.degree,
                is_ghost: gn.is_ghost,
                key: gn.key.clone(),
                label: gn.label.clone(),
                create_target: gn.create_target.clone(),
                note_id: gn.note_id.clone(),
                tags: gn.tags.clone(),
            });
        }

        let mut edges = Vec::with_capacity(snapshot.edges.len());
        let mut neighbors = vec![Vec::new(); count];
        for ge in &snapshot.edges {
            if ge.source < count && ge.target < count && ge.source != ge.target {
                edges.push(SimEdge {
                    a: ge.source,
                    b: ge.target,
                });
                if !neighbors[ge.source].contains(&ge.target) {
                    neighbors[ge.source].push(ge.target);
                }
                if !neighbors[ge.target].contains(&ge.source) {
                    neighbors[ge.target].push(ge.source);
                }
            }
        }

        // Spawn newly added nodes near their existing neighbors' centroid for smooth incremental growth.
        if !prev_by_key.is_empty() {
            for i in 0..count {
                if !is_new[i] {
                    continue;
                }
                let mut sum = [0.0_f32; 2];
                let mut n_count = 0usize;
                for &nbr in &neighbors[i] {
                    if !is_new[nbr] {
                        sum[0] += nodes[nbr].pos[0];
                        sum[1] += nodes[nbr].pos[1];
                        n_count += 1;
                    }
                }
                if n_count > 0 {
                    let angle = (i as f32) * GOLDEN_ANGLE;
                    nodes[i].pos = [
                        sum[0] / n_count as f32 + angle.cos() * 28.0,
                        sum[1] / n_count as f32 + angle.sin() * 28.0,
                    ];
                }
            }
        }

        self.nodes = nodes;
        self.edges = edges;
        self.neighbors = neighbors;

        if self.nodes.is_empty() {
            self.sleeping = true;
            self.settled_frames = SETTLE_FRAMES;
            self.revision = self.revision.wrapping_add(1);
        } else {
            self.wake();
        }
    }

    pub fn reset_layout(&mut self) {
        for (i, n) in self.nodes.iter_mut().enumerate() {
            n.pos = spiral_pos(i);
            n.vel = [0.0, 0.0];
            n.pinned = false;
        }
        if !self.nodes.is_empty() {
            self.wake();
        }
    }

    /// Advances physics by `dt` seconds. Returns `true` if any node moved or is active.
    pub fn step(&mut self, dt: f32, filter: &GraphFilter) -> bool {
        if self.sleeping || self.nodes.is_empty() {
            return false;
        }

        let dt = dt.clamp(1.0 / 120.0, 1.0 / 24.0);
        let n = self.nodes.len();
        let active: Vec<bool> = self
            .nodes
            .iter()
            .map(|node| {
                if node.is_ghost {
                    filter.show_ghosts
                } else {
                    filter.show_orphans || node.degree > 0
                }
            })
            .collect();

        let mut forces = vec![[0.0_f32; 2]; n];

        // 1. Coulomb-like node repulsion between active nodes
        for i in 0..n {
            if !active[i] {
                continue;
            }
            for j in (i + 1)..n {
                if !active[j] {
                    continue;
                }
                let mut dx = self.nodes[j].pos[0] - self.nodes[i].pos[0];
                let mut dy = self.nodes[j].pos[1] - self.nodes[i].pos[1];
                let mut dist_sq = dx * dx + dy * dy;
                if dist_sq < 1e-4 {
                    let angle = ((i + j) as f32) * GOLDEN_ANGLE;
                    dx = angle.cos() * 0.5;
                    dy = angle.sin() * 0.5;
                    dist_sq = 0.25;
                }
                let dist = dist_sq.sqrt();
                let mag = K_REPULSION / (dist_sq + SOFTENING);
                let fx = mag * (dx / dist);
                let fy = mag * (dy / dist);
                forces[i][0] -= fx;
                forces[i][1] -= fy;
                forces[j][0] += fx;
                forces[j][1] += fy;
            }
        }

        // 2. Hooke's law edge springs
        for edge in &self.edges {
            let a = edge.a;
            let b = edge.b;
            if !active[a] || !active[b] {
                continue;
            }
            let dx = self.nodes[b].pos[0] - self.nodes[a].pos[0];
            let dy = self.nodes[b].pos[1] - self.nodes[a].pos[1];
            let dist = (dx * dx + dy * dy).sqrt().max(0.01);
            let hub_bonus =
                ((self.nodes[a].degree + self.nodes[b].degree) as f32).sqrt() * 8.0;
            let rest_len = REST_LEN_BASE + hub_bonus;
            let mag = K_SPRING * (dist - rest_len);
            let fx = mag * (dx / dist);
            let fy = mag * (dy / dist);
            forces[a][0] += fx;
            forces[a][1] += fy;
            forces[b][0] -= fx;
            forces[b][1] -= fy;
        }

        // 3. Gentle center gravity + integration
        let mut max_speed = 0.0_f32;
        let mut max_disp = 0.0_f32;
        let mut any_active = false;

        for (i, node) in self.nodes.iter_mut().enumerate() {
            if !active[i] {
                node.vel = [0.0, 0.0];
                continue;
            }
            any_active = true;
            if node.pinned {
                node.vel = [0.0, 0.0];
                continue;
            }

            let grav_x = -K_GRAVITY * node.pos[0];
            let grav_y = -K_GRAVITY * node.pos[1];
            let vx = (node.vel[0] + (forces[i][0] + grav_x) * dt) * DAMPING;
            let vy = (node.vel[1] + (forces[i][1] + grav_y) * dt) * DAMPING;
            let speed = (vx * vx + vy * vy).sqrt();
            let (vx, vy) = if speed > MAX_SPEED {
                let s = MAX_SPEED / speed;
                (vx * s, vy * s)
            } else {
                (vx, vy)
            };

            let dx = vx * dt;
            let dy = vy * dt;
            node.vel = [vx, vy];
            node.pos[0] += dx;
            node.pos[1] += dy;

            max_speed = max_speed.max(speed.min(MAX_SPEED));
            max_disp = max_disp.max((dx * dx + dy * dy).sqrt());
        }

        if !any_active {
            self.sleeping = true;
            self.settled_frames = SETTLE_FRAMES;
            return false;
        }

        if max_speed < SLEEP_SPEED_THRESHOLD && max_disp < SLEEP_DISP_THRESHOLD {
            self.settled_frames += 1;
            if self.settled_frames >= SETTLE_FRAMES {
                for node in &mut self.nodes {
                    node.vel = [0.0, 0.0];
                }
                self.sleeping = true;
            }
        } else {
            self.settled_frames = 0;
        }

        self.revision = self.revision.wrapping_add(1);
        true
    }
}

pub struct GraphViewState {
    pub sim: GraphSimulation,
    pub camera: GraphCamera,
    pub filter_query: TextEdit,
    pub show_orphans: bool,
    pub show_ghosts: bool,
    pub focus_mode: bool,
    pub hovered_node: Option<usize>,
    pub selected_node: Option<usize>,
    pub drag_mode: GraphDragMode,
    pub last_pointer_local: [f32; 2],
    pub cached_filtered: FilteredGraphView,
    pub matched_nodes: HashSet<usize>,
}

impl Default for GraphViewState {
    fn default() -> Self {
        Self {
            sim: GraphSimulation::default(),
            camera: GraphCamera::default(),
            filter_query: TextEdit::new(""),
            show_orphans: true,
            show_ghosts: true,
            focus_mode: false,
            hovered_node: None,
            selected_node: None,
            drag_mode: GraphDragMode::None,
            last_pointer_local: [0.0, 0.0],
            cached_filtered: FilteredGraphView {
                visible_nodes: Vec::new(),
                visible_edges: Vec::new(),
                matched_nodes: HashSet::new(),
            },
            matched_nodes: HashSet::new(),
        }
    }
}

impl GraphViewState {
    pub fn filter(&self) -> GraphFilter {
        GraphFilter {
            query: self.filter_query.text.clone(),
            show_orphans: self.show_orphans,
            show_ghosts: self.show_ghosts,
        }
    }

    pub fn sync_snapshot(&mut self, snapshot: &GraphSnapshot) {
        self.sim.sync_snapshot(snapshot);
        self.recompute_filtered(snapshot);
        self.hovered_node = self
            .hovered_node
            .filter(|idx| self.cached_filtered.is_node_visible(*idx));
        self.selected_node = self
            .selected_node
            .filter(|idx| self.cached_filtered.is_node_visible(*idx));
    }

    pub fn recompute_filtered(&mut self, snapshot: &GraphSnapshot) {
        let filter = self.filter();
        self.cached_filtered = snapshot.filtered(&filter);
        self.matched_nodes = self.cached_filtered.matched_nodes.clone();
    }

    pub fn toggle_orphans(&mut self, snapshot: &GraphSnapshot) {
        self.show_orphans = !self.show_orphans;
        self.recompute_filtered(snapshot);
        self.hovered_node = self
            .hovered_node
            .filter(|idx| self.cached_filtered.is_node_visible(*idx));
        self.selected_node = self
            .selected_node
            .filter(|idx| self.cached_filtered.is_node_visible(*idx));
        self.sim.wake();
    }

    pub fn toggle_ghosts(&mut self, snapshot: &GraphSnapshot) {
        self.show_ghosts = !self.show_ghosts;
        self.recompute_filtered(snapshot);
        self.hovered_node = self
            .hovered_node
            .filter(|idx| self.cached_filtered.is_node_visible(*idx));
        self.selected_node = self
            .selected_node
            .filter(|idx| self.cached_filtered.is_node_visible(*idx));
        self.sim.wake();
    }

    pub fn recenter(&mut self) {
        self.camera.reset();
        self.sim.wake();
    }

    pub fn focus_node(&self) -> Option<usize> {
        self.hovered_node.or(self.selected_node)
    }

    pub fn node_screen_radius(&self, node: &SimNode) -> f32 {
        (node.radius * self.camera.zoom).clamp(3.5, 36.0)
    }

    /// Hit-tests visible nodes at local canvas coordinates `pt`, preferring focused/topmost nodes.
    pub fn hit_test_node(&self, pt: [f32; 2]) -> Option<usize> {
        let focus = self.focus_node();
        // Check focused node first (drawn topmost), then reverse visible draw order.
        if let Some(f) = focus {
            if self.cached_filtered.is_node_visible(f) {
                if let Some(node) = self.sim.nodes.get(f) {
                    if hit_circle(self.camera.world_to_screen(node.pos), self.node_screen_radius(node), pt) {
                        return Some(f);
                    }
                }
            }
        }
        for &idx in self.cached_filtered.visible_nodes.iter().rev() {
            if Some(idx) == focus {
                continue;
            }
            if let Some(node) = self.sim.nodes.get(idx) {
                if hit_circle(self.camera.world_to_screen(node.pos), self.node_screen_radius(node), pt) {
                    return Some(idx);
                }
            }
        }
        None
    }

    /// Counts visible real notes and visible edges for Concept C footer stats.
    pub fn visible_counts(&self) -> (usize, usize) {
        let real_nodes = self
            .cached_filtered
            .visible_nodes
            .iter()
            .filter(|&&idx| self.sim.nodes.get(idx).is_some_and(|n| !n.is_ghost))
            .count();
        (real_nodes, self.cached_filtered.visible_edges.len())
    }
}

pub fn node_base_radius(degree: usize) -> f32 {
    5.5 + 2.8 * (degree as f32).sqrt()
}

fn spiral_pos(i: usize) -> [f32; 2] {
    let theta = (i as f32) * GOLDEN_ANGLE;
    let r = INITIAL_SPACING * ((i + 1) as f32).sqrt();
    [theta.cos() * r, theta.sin() * r]
}

fn hit_circle(center: [f32; 2], radius: f32, pt: [f32; 2]) -> bool {
    let dx = pt[0] - center[0];
    let dy = pt[1] - center[1];
    let hit_r = radius + 4.0;
    dx * dx + dy * dy <= hit_r * hit_r
}

#[cfg(test)]
mod tests {
    use vault_index::{GraphEdge, GraphNode};

    use super::*;

    fn sample_snapshot() -> GraphSnapshot {
        GraphSnapshot {
            nodes: vec![
                GraphNode {
                    key: "a.md".into(),
                    note_id: Some(NoteId("a.md".into())),
                    label: "A".into(),
                    create_target: "a.md".into(),
                    is_ghost: false,
                    degree: 2,
                    tags: vec!["core".into()],
                },
                GraphNode {
                    key: "b.md".into(),
                    note_id: Some(NoteId("b.md".into())),
                    label: "B".into(),
                    create_target: "b.md".into(),
                    is_ghost: false,
                    degree: 1,
                    tags: vec![],
                },
                GraphNode {
                    key: "ghost:roadmap".into(),
                    note_id: None,
                    label: "Roadmap".into(),
                    create_target: "Roadmap".into(),
                    is_ghost: true,
                    degree: 1,
                    tags: vec![],
                },
                GraphNode {
                    key: "orphan.md".into(),
                    note_id: Some(NoteId("orphan.md".into())),
                    label: "Orphan".into(),
                    create_target: "orphan.md".into(),
                    is_ghost: false,
                    degree: 0,
                    tags: vec![],
                },
            ],
            edges: vec![
                GraphEdge { source: 0, target: 1 },
                GraphEdge { source: 0, target: 2 },
            ],
        }
    }

    #[test]
    fn golden_angle_layout_places_nodes_distinctly_and_preserves_positions() {
        let mut sim = GraphSimulation::default();
        let snap = sample_snapshot();
        sim.sync_snapshot(&snap);
        assert_eq!(sim.nodes.len(), 4);
        assert!(!sim.is_sleeping());

        for i in 0..sim.nodes.len() {
            for j in (i + 1)..sim.nodes.len() {
                let dx = sim.nodes[i].pos[0] - sim.nodes[j].pos[0];
                let dy = sim.nodes[i].pos[1] - sim.nodes[j].pos[1];
                assert!(dx * dx + dy * dy > 100.0, "nodes {i} and {j} overlapped");
            }
        }

        // Preserve positions across incremental snapshot sync
        sim.nodes[0].pos = [123.0, -45.0];
        let mut snap2 = snap;
        snap2.nodes.push(GraphNode {
            key: "c.md".into(),
            note_id: Some(NoteId("c.md".into())),
            label: "C".into(),
            create_target: "c.md".into(),
            is_ghost: false,
            degree: 1,
            tags: vec![],
        });
        snap2.edges.push(GraphEdge { source: 0, target: 4 });
        sim.sync_snapshot(&snap2);
        assert_eq!(sim.nodes[0].pos, [123.0, -45.0]);
        assert_eq!(sim.nodes.len(), 5);
    }

    #[test]
    fn forces_damp_into_sleep_and_wake_on_drag_and_filter_toggle() {
        let snap = sample_snapshot();
        let mut g = GraphViewState::default();
        g.sync_snapshot(&snap);
        let filter = g.filter();

        let p0_before = g.sim.nodes[0].pos;
        assert!(g.sim.step(1.0 / 60.0, &filter));
        assert_ne!(g.sim.nodes[0].pos, p0_before, "forces should move nodes");

        // Step until stabilized and auto-sleeping
        for _ in 0..1200 {
            if g.sim.is_sleeping() {
                break;
            }
            g.sim.step(1.0 / 60.0, &filter);
        }
        assert!(g.sim.is_sleeping(), "simulation must enter sleep state");
        assert!(
            g.sim.nodes.iter().all(|n| n.vel == [0.0, 0.0]),
            "sleeping simulation must zero velocities"
        );
        assert!(
            !g.sim.step(1.0 / 60.0, &filter),
            "sleeping step must be a no-op"
        );

        // Dragging a node wakes simulation immediately
        g.sim.pin_node(0, true);
        g.sim.set_node_pos_and_wake(0, [220.0, 40.0]);
        assert!(!g.sim.is_sleeping());
        g.sim.pin_node(0, false);

        // Settle again then verify filter toggle wakes simulation
        for _ in 0..1200 {
            if g.sim.is_sleeping() {
                break;
            }
            g.sim.step(1.0 / 60.0, &filter);
        }
        assert!(g.sim.is_sleeping());

        g.toggle_orphans(&snap);
        assert!(!g.sim.is_sleeping());
        assert_eq!(g.cached_filtered.visible_nodes.len(), 3);

        g.toggle_ghosts(&snap);
        assert!(!g.sim.is_sleeping());
        assert_eq!(g.cached_filtered.visible_nodes.len(), 2);
    }

    #[test]
    fn camera_zoom_at_keeps_world_point_under_cursor() {
        let mut cam = GraphCamera::default();
        let cursor = [520.0, 290.0];
        let world_before = cam.screen_to_world(cursor);
        cam.zoom_at(1.5, cursor);
        let world_after = cam.screen_to_world(cursor);
        assert!((world_before[0] - world_after[0]).abs() < 1e-3);
        assert!((world_before[1] - world_after[1]).abs() < 1e-3);
    }
}
