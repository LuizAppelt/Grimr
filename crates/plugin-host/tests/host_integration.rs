use std::collections::HashMap;
use std::fs;

use plugin_api::{
    CURRENT_API_VERSION, HostRequest, PluginEvent, PluginManifest, PluginPermission,
    PluginResponse, PluginUiNode, SlotRender, UiSlot,
};
use plugin_host::{HostError, NativePlugin, PluginHost, PluginState, ScriptHookFile};

fn make_manifest(id: &str, permissions: Vec<PluginPermission>) -> PluginManifest {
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
fn broadcast_filters_disabled_and_code_block_permissions() {
    let mut host = PluginHost::new();

    host.register_native_plugin(
        make_manifest("alpha", vec![PluginPermission::CodeBlock]),
        || {
            Box::new(NativePlugin::new(|event| match event {
                PluginEvent::RenderCodeBlock { language, .. } => Ok(PluginResponse {
                    code_block_ui: Some(PluginUiNode::Badge { text: language }),
                    ..Default::default()
                }),
                _ => Ok(PluginResponse::default()),
            }))
        },
    )
    .unwrap();

    host.register_native_plugin(
        make_manifest("beta", vec![PluginPermission::ReadVault]),
        || Box::new(NativePlugin::new(|_| Ok(PluginResponse::default()))),
    )
    .unwrap();

    // RenderCodeBlock broadcast only reaches `alpha` (which has CodeBlock permission)
    let cb_results = host.broadcast(&PluginEvent::RenderCodeBlock {
        language: "query".into(),
        source: "tag:#work".into(),
        note_id: "index.md".into(),
    });
    assert_eq!(cb_results.len(), 1);
    assert_eq!(cb_results[0].0, "alpha");
    assert_eq!(
        cb_results[0].1.as_ref().unwrap().code_block_ui,
        Some(PluginUiNode::Badge {
            text: "query".into()
        })
    );

    // Disabling `alpha` excludes it from broadcasts
    host.disable("alpha").unwrap();
    let note_results = host.broadcast(&PluginEvent::NoteOpened {
        note_id: "index.md".into(),
    });
    assert_eq!(note_results.len(), 1);
    assert_eq!(note_results[0].0, "beta");

    let listed = host.list_plugins();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].manifest.id, "alpha");
    assert_eq!(listed[0].state, PluginState::Disabled);
    assert_eq!(listed[1].manifest.id, "beta");
    assert_eq!(listed[1].state, PluginState::Enabled);
}

#[test]
fn denies_unauthorized_on_load_ui_and_query_requests() {
    let mut host = PluginHost::new();

    // Plugin without UiModal tries to render a modal during on_load
    let err = host
        .register_native_plugin(make_manifest("bad-load", vec![]), || {
            Box::new(
                NativePlugin::new(|_| Ok(PluginResponse::default())).with_on_load(|_| {
                    Ok(PluginResponse {
                        ui_updates: vec![SlotRender {
                            slot: UiSlot::Modal {
                                modal_id: "m1".into(),
                                title: "Surprise".into(),
                            },
                            root: PluginUiNode::Text {
                                value: "blocked".into(),
                                tone: None,
                            },
                        }],
                        ..Default::default()
                    })
                }),
            )
        })
        .unwrap_err();
    assert!(matches!(
        err,
        HostError::PermissionDenied {
            permission: PluginPermission::UiModal,
            ..
        }
    ));
    assert!(matches!(
        host.plugin_info("bad-load").unwrap().state,
        PluginState::Failed(_)
    ));

    // Plugin with ReadVault but without QueryIndex is denied QueryIndex
    host.register_native_plugin(
        make_manifest("reader", vec![PluginPermission::ReadVault]),
        || {
            Box::new(NativePlugin::new(|event| match event {
                PluginEvent::CommandInvoked { command_id } if command_id == "read" => {
                    Ok(PluginResponse {
                        requests: vec![HostRequest::ReadNote {
                            note_id: "a.md".into(),
                        }],
                        ..Default::default()
                    })
                }
                _ => Ok(PluginResponse {
                    requests: vec![HostRequest::QueryIndex {
                        query: "rust".into(),
                        limit: Some(10),
                    }],
                    ..Default::default()
                }),
            }))
        },
    )
    .unwrap();

    assert!(host
        .dispatch(
            "reader",
            PluginEvent::CommandInvoked {
                command_id: "read".into(),
            },
        )
        .is_ok());

    let query_err = host
        .dispatch(
            "reader",
            PluginEvent::CommandInvoked {
                command_id: "query".into(),
            },
        )
        .unwrap_err();
    assert!(matches!(
        query_err,
        HostError::PermissionDenied {
            permission: PluginPermission::QueryIndex,
            ..
        }
    ));
}

#[test]
fn discovers_json_manifest_and_handles_missing_plugins_folder() {
    let vault = tempfile::tempdir().unwrap();
    let mut host = PluginHost::new();

    // Missing .grimr/plugins is not an error
    let empty = host.discover_in_vault(vault.path());
    assert!(empty.loaded.is_empty());
    assert!(empty.errors.is_empty());

    // Add a plugin.json plugin
    let dir = vault.path().join(".grimr").join("plugins").join("json-demo");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("plugin.json"),
        r#"{
            "id": "json-demo",
            "name": "JSON Demo",
            "version": "1.0.0",
            "api_version": 1,
            "entry": "hooks.json",
            "permissions": ["ui:status_bar"]
        }"#,
    )
    .unwrap();
    let hooks = ScriptHookFile {
        on_load: PluginResponse::default(),
        events: HashMap::new(),
    };
    fs::write(dir.join("hooks.json"), serde_json::to_string(&hooks).unwrap()).unwrap();

    let report = host.discover_in_vault(vault.path());
    assert_eq!(report.loaded, vec!["json-demo".to_string()]);
    assert!(report.errors.is_empty());
}
