use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use plugin_api::{PluginEvent, PluginManifest, PluginResponse};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors raised while initializing or executing a [`PluginRuntime`].
#[derive(Debug, Error)]
pub enum PluginRuntimeError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid plugin entry: {0}")]
    InvalidEntry(String),
    #[error("plugin execution error: {0}")]
    Execution(String),
}

/// Execution backend for a single sandboxed plugin instance.
pub trait PluginRuntime: Send + 'static {
    fn on_load(&mut self, _manifest: &PluginManifest) -> Result<PluginResponse, PluginRuntimeError> {
        Ok(PluginResponse::default())
    }

    fn handle_event(&mut self, event: PluginEvent) -> Result<PluginResponse, PluginRuntimeError>;

    fn on_unload(&mut self) {}
}

type LoadHandler = Box<dyn FnMut(&PluginManifest) -> Result<PluginResponse, PluginRuntimeError> + Send>;
type EventHandler = Box<dyn FnMut(PluginEvent) -> Result<PluginResponse, PluginRuntimeError> + Send>;

/// In-process Rust plugin runtime for built-in plugins and tests.
pub struct NativePlugin {
    on_load: Option<LoadHandler>,
    on_event: EventHandler,
}

impl NativePlugin {
    pub fn new<F>(on_event: F) -> Self
    where
        F: FnMut(PluginEvent) -> Result<PluginResponse, PluginRuntimeError> + Send + 'static,
    {
        Self {
            on_load: None,
            on_event: Box::new(on_event),
        }
    }

    pub fn with_on_load<F>(mut self, on_load: F) -> Self
    where
        F: FnMut(&PluginManifest) -> Result<PluginResponse, PluginRuntimeError> + Send + 'static,
    {
        self.on_load = Some(Box::new(on_load));
        self
    }
}

impl PluginRuntime for NativePlugin {
    fn on_load(&mut self, manifest: &PluginManifest) -> Result<PluginResponse, PluginRuntimeError> {
        match &mut self.on_load {
            Some(f) => f(manifest),
            None => Ok(PluginResponse::default()),
        }
    }

    fn handle_event(&mut self, event: PluginEvent) -> Result<PluginResponse, PluginRuntimeError> {
        (self.on_event)(event)
    }
}

/// Declarative JSON hook file loaded by [`ScriptHookRuntime`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScriptHookFile {
    #[serde(default)]
    pub on_load: PluginResponse,
    #[serde(default)]
    pub events: HashMap<String, PluginResponse>,
}

/// Zero-dependency sandboxed declarative hook runtime for disk-discovered plugins.
// shortcut: executes declarative JSON hook entries instead of JS via rune-psychoscript (which pulls oxc_*, psychoscript git, and rune/wgpu/winit into plugin-host); wire PsychoscriptRuntime behind an optional feature when JS plugins are added.
pub struct ScriptHookRuntime {
    hooks: ScriptHookFile,
}

impl ScriptHookRuntime {
    /// Loads the plugin's entry file from `plugin_dir`, enforcing directory confinement.
    pub fn from_plugin_dir(
        manifest: &PluginManifest,
        plugin_dir: &Path,
    ) -> Result<Self, PluginRuntimeError> {
        manifest
            .validate()
            .map_err(|e| PluginRuntimeError::InvalidEntry(e.to_string()))?;

        let canonical_dir = fs::canonicalize(plugin_dir)?;
        let entry_path = canonical_dir.join(&manifest.entry);
        let canonical_entry = fs::canonicalize(&entry_path)?;
        if !canonical_entry.starts_with(&canonical_dir) {
            return Err(PluginRuntimeError::InvalidEntry(format!(
                "entry `{}` escapes plugin directory",
                manifest.entry
            )));
        }

        let raw = fs::read_to_string(&canonical_entry)?;
        let hooks: ScriptHookFile = serde_json::from_str(&raw)?;
        Ok(Self { hooks })
    }
}

impl PluginRuntime for ScriptHookRuntime {
    fn on_load(&mut self, _manifest: &PluginManifest) -> Result<PluginResponse, PluginRuntimeError> {
        Ok(self.hooks.on_load.clone())
    }

    fn handle_event(&mut self, event: PluginEvent) -> Result<PluginResponse, PluginRuntimeError> {
        let key = event_lookup_key(&event);
        if let Some(resp) = self.hooks.events.get(&key) {
            return Ok(resp.clone());
        }
        let fallback = event_kind_key(&event);
        Ok(self.hooks.events.get(fallback).cloned().unwrap_or_default())
    }
}

fn event_lookup_key(event: &PluginEvent) -> String {
    match event {
        PluginEvent::VaultLoaded { .. } => "vault_loaded".into(),
        PluginEvent::NoteOpened { .. } => "note_opened".into(),
        PluginEvent::NoteSaved { .. } => "note_saved".into(),
        PluginEvent::CommandInvoked { command_id } => format!("command:{command_id}"),
        PluginEvent::UiActionTriggered { action_id, .. } => format!("action:{action_id}"),
        PluginEvent::RenderCodeBlock { language, .. } => format!("code_block:{language}"),
    }
}

fn event_kind_key(event: &PluginEvent) -> &'static str {
    match event {
        PluginEvent::VaultLoaded { .. } => "vault_loaded",
        PluginEvent::NoteOpened { .. } => "note_opened",
        PluginEvent::NoteSaved { .. } => "note_saved",
        PluginEvent::CommandInvoked { .. } => "command_invoked",
        PluginEvent::UiActionTriggered { .. } => "ui_action_triggered",
        PluginEvent::RenderCodeBlock { .. } => "render_code_block",
    }
}

/// Factory used by `PluginHost` to instantiate a runtime on load and hot-reload.
pub type RuntimeFactory =
    Arc<dyn Fn(&PluginManifest, &Path) -> Result<Box<dyn PluginRuntime>, PluginRuntimeError> + Send + Sync>;

pub(crate) fn default_script_factory() -> RuntimeFactory {
    Arc::new(|manifest, dir| {
        let rt = ScriptHookRuntime::from_plugin_dir(manifest, dir)?;
        Ok(Box::new(rt))
    })
}
