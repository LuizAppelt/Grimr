use serde::{Deserialize, Serialize};

use crate::manifest::PluginPermission;
use crate::ui_schema::{PluginUiNode, SlotRender};

/// Command exposed by a plugin in the Command Palette.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginCommand {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub default_shortcut: Option<String>,
}

/// Lifecycle, editor, and UI events dispatched from the host to plugins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum PluginEvent {
    VaultLoaded {
        vault_name: String,
        note_count: usize,
    },
    NoteOpened {
        note_id: String,
    },
    NoteSaved {
        note_id: String,
    },
    CommandInvoked {
        command_id: String,
    },
    UiActionTriggered {
        action_id: String,
        #[serde(default)]
        payload: serde_json::Value,
    },
    RenderCodeBlock {
        language: String,
        source: String,
        note_id: String,
    },
}

/// Privileged or UI action requested by a plugin from the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum HostRequest {
    ReadNote {
        note_id: String,
    },
    WriteNote {
        note_id: String,
        content: String,
    },
    CreateNote {
        note_id: String,
        content: String,
    },
    QueryIndex {
        query: String,
        #[serde(default)]
        limit: Option<usize>,
    },
    OpenNote {
        note_id: String,
    },
    ShowNotice {
        message: String,
        #[serde(default)]
        tone: Option<String>,
    },
}

impl HostRequest {
    /// Permission required to execute this request, or `None` for safe UI navigation/notices.
    pub const fn required_permission(&self) -> Option<PluginPermission> {
        match self {
            Self::ReadNote { .. } => Some(PluginPermission::ReadVault),
            Self::WriteNote { .. } | Self::CreateNote { .. } => Some(PluginPermission::WriteVault),
            Self::QueryIndex { .. } => Some(PluginPermission::QueryIndex),
            Self::OpenNote { .. } | Self::ShowNotice { .. } => None,
        }
    }

    pub const fn kind_name(&self) -> &'static str {
        match self {
            Self::ReadNote { .. } => "read_note",
            Self::WriteNote { .. } => "write_note",
            Self::CreateNote { .. } => "create_note",
            Self::QueryIndex { .. } => "query_index",
            Self::OpenNote { .. } => "open_note",
            Self::ShowNotice { .. } => "show_notice",
        }
    }
}

/// Output returned by a plugin in response to `on_load` or a [`PluginEvent`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginResponse {
    #[serde(default)]
    pub commands: Vec<PluginCommand>,
    #[serde(default)]
    pub requests: Vec<HostRequest>,
    #[serde(default)]
    pub ui_updates: Vec<SlotRender>,
    #[serde(default)]
    pub code_block_ui: Option<PluginUiNode>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_requests_and_response_roundtrip_json() {
        let ev = PluginEvent::RenderCodeBlock {
            language: "query".into(),
            source: "tag:#rust".into(),
            note_id: "index.md".into(),
        };
        let ev_json = serde_json::to_string(&ev).expect("serialize event");
        assert_eq!(serde_json::from_str::<PluginEvent>(&ev_json).unwrap(), ev);

        let resp = PluginResponse {
            commands: vec![PluginCommand {
                id: "daily.open".into(),
                title: "Open Today's Note".into(),
                default_shortcut: Some("Ctrl+Alt+D".into()),
            }],
            requests: vec![
                HostRequest::ReadNote {
                    note_id: "index.md".into(),
                },
                HostRequest::ShowNotice {
                    message: "Loaded".into(),
                    tone: Some("info".into()),
                },
            ],
            ui_updates: vec![],
            code_block_ui: Some(PluginUiNode::Badge { text: "ok".into() }),
        };
        let resp_json = serde_json::to_string(&resp).expect("serialize response");
        assert_eq!(
            serde_json::from_str::<PluginResponse>(&resp_json).unwrap(),
            resp
        );
        assert_eq!(
            resp.requests[0].required_permission(),
            Some(PluginPermission::ReadVault)
        );
        assert_eq!(resp.requests[1].required_permission(), None);
    }
}
