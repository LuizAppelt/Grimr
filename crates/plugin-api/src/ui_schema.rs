use serde::{Deserialize, Serialize};

use crate::manifest::PluginPermission;

/// Declarative UI tree emitted by plugins and translated into native Rune elements by `grimr-app`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PluginUiNode {
    Column {
        #[serde(default)]
        gap: f32,
        #[serde(default)]
        children: Vec<PluginUiNode>,
    },
    Row {
        #[serde(default)]
        gap: f32,
        #[serde(default)]
        children: Vec<PluginUiNode>,
    },
    Text {
        value: String,
        #[serde(default)]
        tone: Option<String>,
    },
    Button {
        label: String,
        action_id: String,
        #[serde(default)]
        payload: serde_json::Value,
    },
    Checkbox {
        label: String,
        checked: bool,
        action_id: String,
        #[serde(default)]
        payload: serde_json::Value,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    NoteLink {
        note_id: String,
        label: String,
    },
    Badge {
        text: String,
    },
}

/// Named UI surface where a plugin can mount a declarative [`PluginUiNode`] tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "slot", rename_all = "snake_case")]
pub enum UiSlot {
    LeftSidebar {
        panel_id: String,
        title: String,
        icon: String,
    },
    RightSidebar {
        panel_id: String,
        title: String,
        icon: String,
    },
    StatusBar {
        item_id: String,
        priority: i32,
    },
    CodeBlock {
        language: String,
    },
    Modal {
        modal_id: String,
        title: String,
    },
}

impl UiSlot {
    /// Permission required for a plugin to render into this UI slot.
    pub const fn required_permission(&self) -> PluginPermission {
        match self {
            Self::LeftSidebar { .. } | Self::RightSidebar { .. } => PluginPermission::UiSidebar,
            Self::StatusBar { .. } => PluginPermission::UiStatusBar,
            Self::CodeBlock { .. } => PluginPermission::CodeBlock,
            Self::Modal { .. } => PluginPermission::UiModal,
        }
    }
}

/// Pair of target UI slot and declarative UI tree returned by a plugin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotRender {
    pub slot: UiSlot,
    pub root: PluginUiNode,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_node_and_slot_roundtrip_json() {
        let render = SlotRender {
            slot: UiSlot::RightSidebar {
                panel_id: "tasks".into(),
                title: "Tasks".into(),
                icon: "check".into(),
            },
            root: PluginUiNode::Column {
                gap: 8.0,
                children: vec![
                    PluginUiNode::Row {
                        gap: 4.0,
                        children: vec![
                            PluginUiNode::Text {
                                value: "Open tasks".into(),
                                tone: Some("muted".into()),
                            },
                            PluginUiNode::Badge { text: "2".into() },
                        ],
                    },
                    PluginUiNode::Checkbox {
                        label: "Ship Phase 4".into(),
                        checked: false,
                        action_id: "toggle_task".into(),
                        payload: serde_json::json!({ "line": 12 }),
                    },
                    PluginUiNode::Button {
                        label: "Refresh".into(),
                        action_id: "refresh".into(),
                        payload: serde_json::Value::Null,
                    },
                    PluginUiNode::NoteLink {
                        note_id: "projects/roadmap.md".into(),
                        label: "Roadmap".into(),
                    },
                    PluginUiNode::Table {
                        headers: vec!["Note".into(), "Status".into()],
                        rows: vec![vec!["roadmap.md".into(), "active".into()]],
                    },
                ],
            },
        };

        let json = serde_json::to_string(&render).expect("serialize");
        let parsed: SlotRender = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, render);
        assert_eq!(
            parsed.slot.required_permission(),
            PluginPermission::UiSidebar
        );
    }
}
