use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use vault_core::NoteId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphNode {
    pub key: String,
    pub note_id: Option<NoteId>,
    pub label: String,
    pub create_target: String,
    pub is_ghost: bool,
    pub degree: usize,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GraphEdge {
    pub source: usize,
    pub target: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphSnapshot {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphFilter {
    pub query: String,
    pub show_orphans: bool,
    pub show_ghosts: bool,
}

impl Default for GraphFilter {
    fn default() -> Self {
        Self {
            query: String::new(),
            show_orphans: true,
            show_ghosts: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilteredGraphView {
    pub visible_nodes: Vec<usize>,
    pub visible_edges: Vec<usize>,
    pub matched_nodes: HashSet<usize>,
}

impl FilteredGraphView {
    pub fn is_node_visible(&self, idx: usize) -> bool {
        self.visible_nodes.binary_search(&idx).is_ok()
    }
}

impl GraphSnapshot {
    /// Applies orphan, ghost, and search-highlight filters without altering snapshot indices.
    pub fn filtered(&self, filter: &GraphFilter) -> FilteredGraphView {
        let mut is_visible = vec![false; self.nodes.len()];
        let mut visible_nodes = Vec::with_capacity(self.nodes.len());

        for (idx, node) in self.nodes.iter().enumerate() {
            let keep = if node.is_ghost {
                filter.show_ghosts
            } else {
                filter.show_orphans || node.degree > 0
            };
            if keep {
                is_visible[idx] = true;
                visible_nodes.push(idx);
            }
        }

        let mut visible_edges = Vec::with_capacity(self.edges.len());
        for (e_idx, edge) in self.edges.iter().enumerate() {
            if is_visible.get(edge.source).copied().unwrap_or(false)
                && is_visible.get(edge.target).copied().unwrap_or(false)
            {
                visible_edges.push(e_idx);
            }
        }

        let query = filter.query.trim().to_lowercase();
        let mut matched_nodes = HashSet::new();
        if !query.is_empty() {
            for &idx in &visible_nodes {
                let node = &self.nodes[idx];
                if node.label.to_lowercase().contains(&query)
                    || node.key.to_lowercase().contains(&query)
                    || node.tags.iter().any(|t| t.to_lowercase().contains(&query))
                {
                    matched_nodes.insert(idx);
                }
            }
        }

        FilteredGraphView {
            visible_nodes,
            visible_edges,
            matched_nodes,
        }
    }
}
