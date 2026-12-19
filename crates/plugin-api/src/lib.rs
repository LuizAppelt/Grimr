#![forbid(unsafe_code)]

//! Stable extension contracts for Grimr plugins (manifests, events, declarative UI nodes).

pub mod events;
pub mod manifest;
pub mod ui_schema;

pub use events::{HostRequest, PluginCommand, PluginEvent, PluginResponse};
pub use manifest::{CURRENT_API_VERSION, ManifestError, PluginManifest, PluginPermission};
pub use ui_schema::{PluginUiNode, SlotRender, UiSlot};
