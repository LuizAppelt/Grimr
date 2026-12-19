#![forbid(unsafe_code)]

//! Sandboxed plugin runtime isolation, permissions, hot-reload, and execution telemetry.

pub mod runtime;
pub mod telemetry;
mod worker;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use plugin_api::{
    CURRENT_API_VERSION, ManifestError, PluginEvent, PluginManifest, PluginPermission,
    PluginResponse,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use worker::{PluginWorker, WorkerError};

pub use runtime::{
    NativePlugin, PluginRuntime, PluginRuntimeError, RuntimeFactory, ScriptHookFile,
    ScriptHookRuntime,
};
pub use telemetry::PluginTelemetry;

/// Default per-call timeout enforced on every plugin worker invocation.
pub const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_millis(50);

/// Errors returned by [`PluginHost`] operations.
#[derive(Debug, Error)]
pub enum HostError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("manifest error at {path}: {source}")]
    Manifest {
        path: PathBuf,
        #[source]
        source: ManifestError,
    },
    #[error("plugin `{plugin_id}` targets api_version {found}, but host supports {supported}")]
    IncompatibleApiVersion {
        plugin_id: String,
        found: u32,
        supported: u32,
    },
    #[error("plugin `{0}` is already registered")]
    DuplicatePluginId(String),
    #[error("plugin `{0}` not found")]
    PluginNotFound(String),
    #[error("plugin `{0}` is disabled")]
    PluginDisabled(String),
    #[error("plugin `{plugin_id}` lacks required permission `{permission}` for {action}")]
    PermissionDenied {
        plugin_id: String,
        permission: PluginPermission,
        action: String,
    },
    #[error("plugin `{plugin_id}` timed out after {timeout_ms}ms")]
    Timeout { plugin_id: String, timeout_ms: u64 },
    #[error("plugin `{plugin_id}` runtime error: {message}")]
    Runtime { plugin_id: String, message: String },
}

/// Lifecycle state of a registered plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PluginState {
    Enabled,
    Disabled,
    Failed(String),
}

/// Read-only snapshot of a plugin's metadata, state, and telemetry for UI display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginInfo {
    pub manifest: PluginManifest,
    pub plugin_dir: Option<PathBuf>,
    pub enabled: bool,
    pub state: PluginState,
    pub telemetry: PluginTelemetry,
}

/// Summary returned by [`PluginHost::discover_in_vault`].
#[derive(Debug, Default)]
pub struct DiscoveryReport {
    pub loaded: Vec<String>,
    pub errors: Vec<(PathBuf, HostError)>,
}

enum PluginSource {
    Disk {
        plugin_dir: PathBuf,
    },
    Native {
        factory: Arc<dyn Fn() -> Box<dyn PluginRuntime> + Send + Sync>,
    },
}

struct LoadedPlugin {
    manifest: PluginManifest,
    source: PluginSource,
    enabled: bool,
    state: PluginState,
    worker: Option<PluginWorker>,
    telemetry: PluginTelemetry,
}

/// Manages plugin discovery, permission enforcement, isolated worker threads, hot-reload, and telemetry.
pub struct PluginHost {
    plugins: HashMap<String, LoadedPlugin>,
    factories: HashMap<String, RuntimeFactory>,
    default_factory: RuntimeFactory,
    call_timeout: Duration,
}

impl Default for PluginHost {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginHost {
    /// Creates a host with the default 50ms per-call timeout.
    pub fn new() -> Self {
        Self::with_timeout(DEFAULT_CALL_TIMEOUT)
    }

    /// Creates a host with a custom per-call timeout.
    pub fn with_timeout(call_timeout: Duration) -> Self {
        Self {
            plugins: HashMap::new(),
            factories: HashMap::new(),
            default_factory: runtime::default_script_factory(),
            call_timeout,
        }
    }

    pub fn call_timeout(&self) -> Duration {
        self.call_timeout
    }

    pub fn set_call_timeout(&mut self, timeout: Duration) {
        self.call_timeout = timeout;
    }

    /// Registers a named runtime backend (matched against `manifest.runtime`).
    pub fn register_runtime_factory(
        &mut self,
        runtime_name: impl Into<String>,
        factory: RuntimeFactory,
    ) {
        self.factories.insert(runtime_name.into(), factory);
    }

    /// Registers and starts an in-process Rust plugin backed by a factory (supporting disable/enable/reload).
    pub fn register_native_plugin<F>(
        &mut self,
        manifest: PluginManifest,
        factory: F,
    ) -> Result<PluginResponse, HostError>
    where
        F: Fn() -> Box<dyn PluginRuntime> + Send + Sync + 'static,
    {
        validate_manifest_for_host(&manifest, Path::new("<native>"))?;
        let id = manifest.id.clone();
        if self.plugins.contains_key(&id) {
            return Err(HostError::DuplicatePluginId(id));
        }

        self.plugins.insert(
            id.clone(),
            LoadedPlugin {
                manifest,
                source: PluginSource::Native {
                    factory: Arc::new(factory),
                },
                enabled: false,
                state: PluginState::Disabled,
                worker: None,
                telemetry: PluginTelemetry::default(),
            },
        );

        self.enable(&id)
    }

    /// Discovers and loads plugins under `<vault_root>/.grimr/plugins/*/plugin.{toml,json}`.
    pub fn discover_in_vault(&mut self, vault_root: &Path) -> DiscoveryReport {
        let mut report = DiscoveryReport::default();
        let plugins_root = vault_root.join(".grimr").join("plugins");
        let entries = match fs::read_dir(&plugins_root) {
            Ok(rd) => rd,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return report,
            Err(err) => {
                report.errors.push((plugins_root, HostError::Io(err)));
                return report;
            }
        };

        let mut dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();

        for dir in dirs {
            if resolve_manifest_path(&dir).is_none() {
                continue;
            }
            match self.load_plugin_dir(&dir) {
                Ok((id, _)) => report.loaded.push(id),
                Err(err) => {
                    tracing::warn!(dir = %dir.display(), error = %err, "failed to load plugin");
                    report.errors.push((dir, err));
                }
            }
        }

        report
    }

    /// Loads and enables a single plugin from a directory containing `plugin.toml` or `plugin.json`.
    pub fn load_plugin_dir(
        &mut self,
        plugin_dir: &Path,
    ) -> Result<(String, PluginResponse), HostError> {
        let manifest_path = resolve_manifest_path(plugin_dir).ok_or_else(|| {
            HostError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("no plugin.toml or plugin.json in {}", plugin_dir.display()),
            ))
        })?;

        let manifest = PluginManifest::from_path(&manifest_path).map_err(|source| {
            HostError::Manifest {
                path: manifest_path.clone(),
                source,
            }
        })?;
        validate_manifest_for_host(&manifest, &manifest_path)?;

        let id = manifest.id.clone();
        if self.plugins.contains_key(&id) {
            return Err(HostError::DuplicatePluginId(id));
        }

        self.plugins.insert(
            id.clone(),
            LoadedPlugin {
                manifest,
                source: PluginSource::Disk {
                    plugin_dir: plugin_dir.to_path_buf(),
                },
                enabled: false,
                state: PluginState::Disabled,
                worker: None,
                telemetry: PluginTelemetry::default(),
            },
        );

        let resp = self.enable(&id)?;
        Ok((id, resp))
    }

    /// Starts (or restarts) a plugin's isolated worker and runs `on_load`.
    pub fn enable(&mut self, plugin_id: &str) -> Result<PluginResponse, HostError> {
        let timeout = self.call_timeout;
        let (manifest, runtime_res) = {
            let entry = self
                .plugins
                .get(plugin_id)
                .ok_or_else(|| HostError::PluginNotFound(plugin_id.to_string()))?;
            let runtime = self.build_runtime(&entry.manifest, &entry.source);
            (entry.manifest.clone(), runtime)
        };

        let start = Instant::now();
        let runtime = match runtime_res {
            Ok(rt) => rt,
            Err(err) => {
                let msg = err.to_string();
                if let Some(entry) = self.plugins.get_mut(plugin_id) {
                    entry.enabled = false;
                    entry.worker = None;
                    entry.state = PluginState::Failed(msg.clone());
                    entry.telemetry.record_error(msg.clone());
                }
                return Err(HostError::Runtime {
                    plugin_id: plugin_id.to_string(),
                    message: msg,
                });
            }
        };

        let worker = PluginWorker::spawn(plugin_id, runtime)?;
        let load_res = worker.load(manifest.clone(), timeout);
        let elapsed = start.elapsed();

        let entry = self
            .plugins
            .get_mut(plugin_id)
            .ok_or_else(|| HostError::PluginNotFound(plugin_id.to_string()))?;
        entry.telemetry.record_startup(elapsed);

        match load_res {
            Ok(response) => {
                if let Err(perm_err) = validate_response_permissions(&manifest, &response) {
                    let msg = perm_err.to_string();
                    entry.enabled = false;
                    entry.worker = None;
                    entry.state = PluginState::Failed(msg.clone());
                    entry.telemetry.record_error(msg);
                    return Err(perm_err);
                }
                entry.worker = Some(worker);
                entry.enabled = true;
                entry.state = PluginState::Enabled;
                Ok(response)
            }
            Err(WorkerError::Timeout) => {
                let err = HostError::Timeout {
                    plugin_id: plugin_id.to_string(),
                    timeout_ms: timeout.as_millis() as u64,
                };
                entry.enabled = false;
                entry.worker = None;
                entry.state = PluginState::Failed(err.to_string());
                entry.telemetry.record_timeout(err.to_string());
                Err(err)
            }
            Err(WorkerError::Runtime(message)) => {
                entry.enabled = false;
                entry.worker = None;
                entry.state = PluginState::Failed(message.clone());
                entry.telemetry.record_error(message.clone());
                Err(HostError::Runtime {
                    plugin_id: plugin_id.to_string(),
                    message,
                })
            }
            Err(WorkerError::Disconnected) => {
                let message = "plugin worker exited during on_load".to_string();
                entry.enabled = false;
                entry.worker = None;
                entry.state = PluginState::Failed(message.clone());
                entry.telemetry.record_error(message.clone());
                Err(HostError::Runtime {
                    plugin_id: plugin_id.to_string(),
                    message,
                })
            }
        }
    }

    /// Disables a plugin without restarting the app, tearing down its worker thread.
    pub fn disable(&mut self, plugin_id: &str) -> Result<(), HostError> {
        let entry = self
            .plugins
            .get_mut(plugin_id)
            .ok_or_else(|| HostError::PluginNotFound(plugin_id.to_string()))?;
        entry.worker = None;
        entry.enabled = false;
        entry.state = PluginState::Disabled;
        Ok(())
    }

    /// Hot-reloads a plugin without restarting the app.
    /// For disk-backed plugins, re-reads and re-validates `plugin.toml`/`plugin.json` and the entry file.
    pub fn reload(&mut self, plugin_id: &str) -> Result<PluginResponse, HostError> {
        let disk_dir = {
            let entry = self
                .plugins
                .get(plugin_id)
                .ok_or_else(|| HostError::PluginNotFound(plugin_id.to_string()))?;
            match &entry.source {
                PluginSource::Disk { plugin_dir } => Some(plugin_dir.clone()),
                PluginSource::Native { .. } => None,
            }
        };

        if let Some(dir) = disk_dir {
            let manifest_path = resolve_manifest_path(&dir).ok_or_else(|| {
                HostError::Io(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("no plugin.toml or plugin.json in {}", dir.display()),
                ))
            })?;
            let new_manifest = PluginManifest::from_path(&manifest_path).map_err(|source| {
                HostError::Manifest {
                    path: manifest_path.clone(),
                    source,
                }
            })?;
            validate_manifest_for_host(&new_manifest, &manifest_path)?;
            if new_manifest.id != plugin_id {
                return Err(HostError::Manifest {
                    path: manifest_path,
                    source: ManifestError::InvalidField {
                        field: "id",
                        reason: format!(
                            "cannot change plugin id on reload (expected `{plugin_id}`, found `{}`)",
                            new_manifest.id
                        ),
                    },
                });
            }
            if let Some(entry) = self.plugins.get_mut(plugin_id) {
                entry.manifest = new_manifest;
            }
        }

        self.disable(plugin_id)?;
        self.enable(plugin_id)
    }

    /// Checks whether a registered plugin has declared `permission`.
    pub fn check_permission(
        &self,
        plugin_id: &str,
        permission: PluginPermission,
    ) -> Result<(), HostError> {
        let entry = self
            .plugins
            .get(plugin_id)
            .ok_or_else(|| HostError::PluginNotFound(plugin_id.to_string()))?;
        if entry.manifest.has_permission(permission) {
            Ok(())
        } else {
            Err(HostError::PermissionDenied {
                plugin_id: plugin_id.to_string(),
                permission,
                action: format!("capability `{permission}`"),
            })
        }
    }

    /// Dispatches an event to a single enabled plugin on its isolated worker thread.
    pub fn dispatch(
        &mut self,
        plugin_id: &str,
        event: PluginEvent,
    ) -> Result<PluginResponse, HostError> {
        let timeout = self.call_timeout;
        let entry = self
            .plugins
            .get_mut(plugin_id)
            .ok_or_else(|| HostError::PluginNotFound(plugin_id.to_string()))?;

        if !entry.enabled {
            return Err(HostError::PluginDisabled(plugin_id.to_string()));
        }

        if matches!(event, PluginEvent::RenderCodeBlock { .. })
            && !entry.manifest.has_permission(PluginPermission::CodeBlock)
        {
            let err = HostError::PermissionDenied {
                plugin_id: plugin_id.to_string(),
                permission: PluginPermission::CodeBlock,
                action: "render_code_block".into(),
            };
            entry.telemetry.record_error(err.to_string());
            return Err(err);
        }

        let worker = entry
            .worker
            .as_ref()
            .ok_or_else(|| HostError::PluginDisabled(plugin_id.to_string()))?;

        let start = Instant::now();
        let res = worker.dispatch(event, timeout);
        let elapsed = start.elapsed();

        match res {
            Ok(response) => {
                if let Err(perm_err) = validate_response_permissions(&entry.manifest, &response) {
                    entry.telemetry.record_error(perm_err.to_string());
                    return Err(perm_err);
                }
                entry.telemetry.record_call(elapsed);
                Ok(response)
            }
            Err(WorkerError::Timeout) => {
                let err = HostError::Timeout {
                    plugin_id: plugin_id.to_string(),
                    timeout_ms: timeout.as_millis() as u64,
                };
                entry.telemetry.record_timeout(err.to_string());
                Err(err)
            }
            Err(WorkerError::Runtime(message)) => {
                entry.telemetry.record_error(message.clone());
                Err(HostError::Runtime {
                    plugin_id: plugin_id.to_string(),
                    message,
                })
            }
            Err(WorkerError::Disconnected) => {
                let message = "plugin worker disconnected".to_string();
                entry.enabled = false;
                entry.worker = None;
                entry.state = PluginState::Failed(message.clone());
                entry.telemetry.record_error(message.clone());
                Err(HostError::Runtime {
                    plugin_id: plugin_id.to_string(),
                    message,
                })
            }
        }
    }

    /// Broadcasts an event to all enabled plugins in deterministic ID order.
    /// For `RenderCodeBlock`, plugins without `CodeBlock` permission are skipped.
    pub fn broadcast(&mut self, event: &PluginEvent) -> Vec<(String, Result<PluginResponse, HostError>)> {
        let is_code_block = matches!(event, PluginEvent::RenderCodeBlock { .. });
        let mut ids: Vec<String> = self
            .plugins
            .iter()
            .filter(|(_, p)| {
                p.enabled && (!is_code_block || p.manifest.has_permission(PluginPermission::CodeBlock))
            })
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort();

        ids.into_iter()
            .map(|id| {
                let res = self.dispatch(&id, event.clone());
                (id, res)
            })
            .collect()
    }

    pub fn telemetry(&self, plugin_id: &str) -> Option<&PluginTelemetry> {
        self.plugins.get(plugin_id).map(|p| &p.telemetry)
    }

    pub fn plugin_info(&self, plugin_id: &str) -> Option<PluginInfo> {
        self.plugins.get(plugin_id).map(|p| PluginInfo {
            manifest: p.manifest.clone(),
            plugin_dir: match &p.source {
                PluginSource::Disk { plugin_dir } => Some(plugin_dir.clone()),
                PluginSource::Native { .. } => None,
            },
            enabled: p.enabled,
            state: p.state.clone(),
            telemetry: p.telemetry.clone(),
        })
    }

    pub fn list_plugins(&self) -> Vec<PluginInfo> {
        let mut ids: Vec<&String> = self.plugins.keys().collect();
        ids.sort();
        ids.into_iter()
            .filter_map(|id| self.plugin_info(id))
            .collect()
    }

    fn build_runtime(
        &self,
        manifest: &PluginManifest,
        source: &PluginSource,
    ) -> Result<Box<dyn PluginRuntime>, PluginRuntimeError> {
        match source {
            PluginSource::Native { factory } => Ok(factory()),
            PluginSource::Disk { plugin_dir } => {
                if let Some(rt_name) = manifest.runtime.as_deref()
                    && let Some(factory) = self.factories.get(rt_name)
                {
                    return factory(manifest, plugin_dir);
                }
                (self.default_factory)(manifest, plugin_dir)
            }
        }
    }
}

fn resolve_manifest_path(plugin_dir: &Path) -> Option<PathBuf> {
    let toml_path = plugin_dir.join("plugin.toml");
    if toml_path.is_file() {
        return Some(toml_path);
    }
    let json_path = plugin_dir.join("plugin.json");
    if json_path.is_file() {
        return Some(json_path);
    }
    None
}

fn validate_manifest_for_host(manifest: &PluginManifest, path: &Path) -> Result<(), HostError> {
    manifest.validate().map_err(|source| HostError::Manifest {
        path: path.to_path_buf(),
        source,
    })?;
    if manifest.api_version != CURRENT_API_VERSION {
        return Err(HostError::IncompatibleApiVersion {
            plugin_id: manifest.id.clone(),
            found: manifest.api_version,
            supported: CURRENT_API_VERSION,
        });
    }
    Ok(())
}

fn validate_response_permissions(
    manifest: &PluginManifest,
    response: &PluginResponse,
) -> Result<(), HostError> {
    for req in &response.requests {
        if let Some(perm) = req.required_permission()
            && !manifest.has_permission(perm)
        {
            return Err(HostError::PermissionDenied {
                plugin_id: manifest.id.clone(),
                permission: perm,
                action: format!("host request `{}`", req.kind_name()),
            });
        }
    }

    for update in &response.ui_updates {
        let perm = update.slot.required_permission();
        if !manifest.has_permission(perm) {
            return Err(HostError::PermissionDenied {
                plugin_id: manifest.id.clone(),
                permission: perm,
                action: "ui slot render".into(),
            });
        }
    }

    if response.code_block_ui.is_some() && !manifest.has_permission(PluginPermission::CodeBlock) {
        return Err(HostError::PermissionDenied {
            plugin_id: manifest.id.clone(),
            permission: PluginPermission::CodeBlock,
            action: "code_block_ui".into(),
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use plugin_api::{HostRequest, PluginCommand, PluginUiNode, SlotRender, UiSlot};

    use super::*;

    fn test_manifest(id: &str, permissions: Vec<PluginPermission>) -> PluginManifest {
        PluginManifest {
            id: id.into(),
            name: format!("Plugin {id}"),
            version: "0.1.0".into(),
            api_version: CURRENT_API_VERSION,
            entry: "native".into(),
            permissions,
            runtime: Some("native".into()),
            description: None,
        }
    }

    #[test]
    fn discovers_plugins_in_vault_and_rejects_bad_api_version() {
        let vault = tempfile::tempdir().expect("tempdir");
        let plugins_dir = vault.path().join(".grimr").join("plugins");

        // Valid plugin
        let good_dir = plugins_dir.join("hello");
        fs::create_dir_all(&good_dir).unwrap();
        fs::write(
            good_dir.join("plugin.toml"),
            r#"
id = "hello"
name = "Hello Plugin"
version = "0.1.0"
api_version = 1
entry = "hooks.json"
permissions = ["ui:status_bar"]
"#,
        )
        .unwrap();
        let hooks = ScriptHookFile {
            on_load: PluginResponse {
                commands: vec![PluginCommand {
                    id: "hello.ping".into(),
                    title: "Ping".into(),
                    default_shortcut: None,
                }],
                ..Default::default()
            },
            events: HashMap::from([(
                "command:hello.ping".into(),
                PluginResponse {
                    ui_updates: vec![SlotRender {
                        slot: UiSlot::StatusBar {
                            item_id: "hello".into(),
                            priority: 10,
                        },
                        root: PluginUiNode::Badge {
                            text: "pong".into(),
                        },
                    }],
                    ..Default::default()
                },
            )]),
        };
        fs::write(
            good_dir.join("hooks.json"),
            serde_json::to_string_pretty(&hooks).unwrap(),
        )
        .unwrap();

        // Incompatible api_version plugin
        let future_dir = plugins_dir.join("future");
        fs::create_dir_all(&future_dir).unwrap();
        fs::write(
            future_dir.join("plugin.toml"),
            r#"
id = "future"
name = "Future Plugin"
version = "2.0.0"
api_version = 99
entry = "hooks.json"
"#,
        )
        .unwrap();

        let mut host = PluginHost::new();
        let report = host.discover_in_vault(vault.path());
        assert_eq!(report.loaded, vec!["hello".to_string()]);
        assert_eq!(report.errors.len(), 1);
        assert!(matches!(
            report.errors[0].1,
            HostError::IncompatibleApiVersion {
                found: 99,
                supported: CURRENT_API_VERSION,
                ..
            }
        ));

        let resp = host
            .dispatch(
                "hello",
                PluginEvent::CommandInvoked {
                    command_id: "hello.ping".into(),
                },
            )
            .expect("dispatch ok");
        assert_eq!(resp.ui_updates.len(), 1);
    }

    #[test]
    fn enforces_permissions_on_requests_slots_and_code_blocks() {
        let mut host = PluginHost::new();

        // Plugin with NO permissions tries to write a note
        host.register_native_plugin(test_manifest("no-perms", vec![]), || {
            Box::new(NativePlugin::new(|event| match event {
                PluginEvent::NoteSaved { note_id } => Ok(PluginResponse {
                    requests: vec![HostRequest::WriteNote {
                        note_id,
                        content: "hacked".into(),
                    }],
                    ..Default::default()
                }),
                PluginEvent::NoteOpened { .. } => Ok(PluginResponse {
                    ui_updates: vec![SlotRender {
                        slot: UiSlot::LeftSidebar {
                            panel_id: "p".into(),
                            title: "P".into(),
                            icon: "i".into(),
                        },
                        root: PluginUiNode::Text {
                            value: "hi".into(),
                            tone: None,
                        },
                    }],
                    ..Default::default()
                }),
                _ => Ok(PluginResponse::default()),
            }))
        })
        .expect("register");

        // WriteNote denied
        let err = host
            .dispatch(
                "no-perms",
                PluginEvent::NoteSaved {
                    note_id: "a.md".into(),
                },
            )
            .unwrap_err();
        assert!(matches!(
            err,
            HostError::PermissionDenied {
                permission: PluginPermission::WriteVault,
                ..
            }
        ));

        // UiSidebar denied
        let err = host
            .dispatch(
                "no-perms",
                PluginEvent::NoteOpened {
                    note_id: "a.md".into(),
                },
            )
            .unwrap_err();
        assert!(matches!(
            err,
            HostError::PermissionDenied {
                permission: PluginPermission::UiSidebar,
                ..
            }
        ));

        // RenderCodeBlock denied up front
        let err = host
            .dispatch(
                "no-perms",
                PluginEvent::RenderCodeBlock {
                    language: "query".into(),
                    source: "all".into(),
                    note_id: "a.md".into(),
                },
            )
            .unwrap_err();
        assert!(matches!(
            err,
            HostError::PermissionDenied {
                permission: PluginPermission::CodeBlock,
                ..
            }
        ));

        // Direct check_permission
        assert!(host
            .check_permission("no-perms", PluginPermission::ReadVault)
            .is_err());
        assert!(host.telemetry("no-perms").unwrap().last_error.is_some());
    }

    #[test]
    fn isolates_slow_plugin_with_50ms_timeout_without_blocking_other_plugins() {
        let mut host = PluginHost::new();
        assert_eq!(host.call_timeout(), Duration::from_millis(50));

        host.register_native_plugin(test_manifest("slow", vec![]), || {
            Box::new(NativePlugin::new(|_| {
                thread::sleep(Duration::from_millis(250));
                Ok(PluginResponse::default())
            }))
        })
        .expect("register slow");

        host.register_native_plugin(test_manifest("fast", vec![]), || {
            Box::new(NativePlugin::new(|_| {
                Ok(PluginResponse {
                    requests: vec![HostRequest::ShowNotice {
                        message: "fast ok".into(),
                        tone: None,
                    }],
                    ..Default::default()
                })
            }))
        })
        .expect("register fast");

        let start = Instant::now();
        let err = host
            .dispatch(
                "slow",
                PluginEvent::NoteOpened {
                    note_id: "x.md".into(),
                },
            )
            .unwrap_err();
        let elapsed = start.elapsed();

        assert!(matches!(
            err,
            HostError::Timeout {
                timeout_ms: 50,
                ..
            }
        ));
        assert!(
            elapsed < Duration::from_millis(180),
            "timeout took too long: {elapsed:?}"
        );

        // Healthy plugin must still respond immediately while `slow` is still sleeping
        let fast_start = Instant::now();
        let resp = host
            .dispatch(
                "fast",
                PluginEvent::NoteOpened {
                    note_id: "x.md".into(),
                },
            )
            .expect("fast plugin unaffected");
        assert!(fast_start.elapsed() < Duration::from_millis(40));
        assert_eq!(resp.requests.len(), 1);

        let slow_tel = host.telemetry("slow").unwrap();
        assert_eq!(slow_tel.timeouts, 1);
        assert!(slow_tel.last_error.as_deref().unwrap().contains("timed out"));

        let fast_tel = host.telemetry("fast").unwrap();
        assert_eq!(fast_tel.calls, 1);
        assert_eq!(fast_tel.timeouts, 0);
        assert!(fast_tel.avg_call_ms >= 0.0);
    }

    #[test]
    fn supports_disable_enable_and_hot_reload_from_disk() {
        let vault = tempfile::tempdir().expect("tempdir");
        let plugin_dir = vault.path().join(".grimr").join("plugins").join("counter");
        fs::create_dir_all(&plugin_dir).unwrap();

        fs::write(
            plugin_dir.join("plugin.toml"),
            r#"
id = "counter"
name = "Counter"
version = "0.1.0"
api_version = 1
entry = "hooks.json"
permissions = ["ui:status_bar"]
"#,
        )
        .unwrap();

        let v1_hooks = ScriptHookFile {
            on_load: PluginResponse::default(),
            events: HashMap::from([(
                "vault_loaded".into(),
                PluginResponse {
                    ui_updates: vec![SlotRender {
                        slot: UiSlot::StatusBar {
                            item_id: "ver".into(),
                            priority: 1,
                        },
                        root: PluginUiNode::Badge { text: "v1".into() },
                    }],
                    ..Default::default()
                },
            )]),
        };
        fs::write(
            plugin_dir.join("hooks.json"),
            serde_json::to_string(&v1_hooks).unwrap(),
        )
        .unwrap();

        let mut host = PluginHost::new();
        let report = host.discover_in_vault(vault.path());
        assert_eq!(report.loaded, vec!["counter".to_string()]);

        let ev = PluginEvent::VaultLoaded {
            vault_name: "demo".into(),
            note_count: 5,
        };
        let r1 = host.dispatch("counter", ev.clone()).unwrap();
        assert_eq!(
            r1.ui_updates[0].root,
            PluginUiNode::Badge { text: "v1".into() }
        );

        // Disable blocks dispatch
        host.disable("counter").unwrap();
        assert!(!host.plugin_info("counter").unwrap().enabled);
        assert!(matches!(
            host.dispatch("counter", ev.clone()),
            Err(HostError::PluginDisabled(_))
        ));

        // Update plugin.toml & hooks.json on disk, then hot-reload without restarting host
        fs::write(
            plugin_dir.join("plugin.toml"),
            r#"
id = "counter"
name = "Counter"
version = "0.2.0"
api_version = 1
entry = "hooks.json"
permissions = ["ui:status_bar"]
"#,
        )
        .unwrap();
        let v2_hooks = ScriptHookFile {
            on_load: PluginResponse::default(),
            events: HashMap::from([(
                "vault_loaded".into(),
                PluginResponse {
                    ui_updates: vec![SlotRender {
                        slot: UiSlot::StatusBar {
                            item_id: "ver".into(),
                            priority: 1,
                        },
                        root: PluginUiNode::Badge { text: "v2".into() },
                    }],
                    ..Default::default()
                },
            )]),
        };
        fs::write(
            plugin_dir.join("hooks.json"),
            serde_json::to_string(&v2_hooks).unwrap(),
        )
        .unwrap();

        host.reload("counter").unwrap();
        let info = host.plugin_info("counter").unwrap();
        assert!(info.enabled);
        assert_eq!(info.manifest.version, "0.2.0");

        let r2 = host.dispatch("counter", ev).unwrap();
        assert_eq!(
            r2.ui_updates[0].root,
            PluginUiNode::Badge { text: "v2".into() }
        );
    }

    #[test]
    fn records_telemetry_and_catches_panics() {
        let mut host = PluginHost::new();
        let loads = Arc::new(AtomicUsize::new(0));
        let loads_ref = Arc::clone(&loads);

        host.register_native_plugin(test_manifest("metrics", vec![]), move || {
            let loads_inner = Arc::clone(&loads_ref);
            Box::new(
                NativePlugin::new(|event| match event {
                    PluginEvent::CommandInvoked { command_id } if command_id == "boom" => {
                        panic!("simulated plugin crash");
                    }
                    _ => Ok(PluginResponse::default()),
                })
                .with_on_load(move |_| {
                    loads_inner.fetch_add(1, Ordering::SeqCst);
                    Ok(PluginResponse::default())
                }),
            )
        })
        .expect("register");

        assert_eq!(loads.load(Ordering::SeqCst), 1);

        for _ in 0..3 {
            host.dispatch(
                "metrics",
                PluginEvent::NoteOpened {
                    note_id: "n.md".into(),
                },
            )
            .expect("ok");
        }

        let tel = host.telemetry("metrics").unwrap();
        assert_eq!(tel.calls, 3);
        assert_eq!(tel.timeouts, 0);
        assert!(tel.startup_ms >= 0.0);
        assert!(tel.avg_call_ms >= 0.0);
        assert!(tel.last_error.is_none());

        // Panic is caught and reported as HostError::Runtime
        let err = host
            .dispatch(
                "metrics",
                PluginEvent::CommandInvoked {
                    command_id: "boom".into(),
                },
            )
            .unwrap_err();
        assert!(matches!(err, HostError::Runtime { .. }));
        assert!(host
            .telemetry("metrics")
            .unwrap()
            .last_error
            .as_deref()
            .unwrap()
            .contains("simulated plugin crash"));

        // Reload recreates runtime cleanly
        host.reload("metrics").expect("reload");
        assert_eq!(loads.load(Ordering::SeqCst), 2);
    }
}
