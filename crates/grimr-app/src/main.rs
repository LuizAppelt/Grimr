#![forbid(unsafe_code)]

mod graph;
mod i18n;
mod live_preview;
mod session;
mod state;
mod theme;
mod views;

use rune::{AppSpec, Key, KeyEvent, Tx, Waker};

use crate::i18n::Locale;
use crate::state::{ActiveOverlay, AppState, EditorMode, RightPanelTab};

fn setup(s: &mut AppState, waker: Waker) {
    s.install_waker(waker);
}

fn poll(s: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    s.poll(clock, tx)
}

fn on_key(s: &mut AppState, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if ev.is_command('o') {
        s.open_quick_switcher();
        return true;
    }
    if ev.is_command('p') {
        s.open_command_palette();
        return true;
    }
    if ev.is_command('f') && ev.mods.shift {
        s.open_global_search();
        return true;
    }
    if ev.is_command('g') {
        s.toggle_graph_view();
        return true;
    }
    if matches!(ev.key, rune::Key::Function(2)) && !s.tabs.is_empty() {
        s.open_rename_note();
        return true;
    }
    if ev.key == Key::Escape && s.graph_view_open && s.overlay == ActiveOverlay::None {
        if s.graph.focus_mode {
            s.toggle_graph_focus();
        } else {
            s.exit_graph_view();
        }
        return true;
    }
    if ev.is_command('s') {
        s.save_active_now();
        return true;
    }
    if ev.is_command('b') {
        s.left_sidebar_open = !s.left_sidebar_open;
        return true;
    }
    if ev.is_command('n') {
        s.create_new_note();
        return true;
    }
    if ev.is_command('w') && !s.tabs.is_empty() {
        let idx = s.active_tab;
        s.close_tab(idx);
        return true;
    }
    if ev.is_command('1') {
        s.editor_mode = EditorMode::Source;
        return true;
    }
    if ev.is_command('2') {
        s.editor_mode = EditorMode::Split;
        return true;
    }
    if ev.is_command('3') {
        s.editor_mode = EditorMode::Reading;
        return true;
    }
    if ev.is_command('4') {
        s.editor_mode = EditorMode::LivePreview;
        return true;
    }
    if ev.is_command('t') && ev.mods.shift {
        s.dark = !s.dark;
        return true;
    }
    false
}

fn scene_light(s: &mut AppState) {
    s.dark = false;
    s.right_panel = RightPanelTab::Links;
}

fn scene_pt(s: &mut AppState) {
    s.locale = Locale::PtBr;
    s.right_panel = RightPanelTab::Properties;
}

fn scene_reading(s: &mut AppState) {
    s.editor_mode = EditorMode::Reading;
    s.right_panel = RightPanelTab::Outline;
}

fn scene_source(s: &mut AppState) {
    s.editor_mode = EditorMode::Source;
    s.right_panel = RightPanelTab::Links;
}

fn main() {
    rune::run(AppSpec::<AppState> {
        min_size: Some((760.0, 480.0)),
        scenes: &[
            ("light", scene_light),
            ("pt", scene_pt),
            ("reading", scene_reading),
            ("source", scene_source),
            ("live", |s| {
                s.editor_mode = EditorMode::LivePreview;
                if let Some(tab) = s.tabs.get_mut(s.active_tab) {
                    let pos = tab.editor.text.find("Grimr separates").unwrap_or(0);
                    tab.editor.set_caret(pos);
                }
            }),
            ("canvas", |s| {
                s.open_note(&vault_core::NoteId("boards/roadmap.canvas".into()));
                s.editor_mode = EditorMode::Reading;
            }),
            ("graph", |s| s.prepare_graph_scene(false, true)),
            ("graph-light", |s| s.prepare_graph_scene(false, false)),
            ("graph-focus", |s| s.prepare_graph_scene(true, true)),
        ],
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new(
            "Grimr — Forge Mono",
            (1320.0, 820.0),
            AppState::init_from_args,
            views::shell::view,
        )
    });
}

#[cfg(test)]
mod ui_tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use vault_core::NoteId;

    use super::*;
    use crate::state::ActiveOverlay;

    fn sample_vault_state() -> AppState {
        let mut s = AppState::init_from_args();
        let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/sample-vault");
        s.open_vault(&sample);
        s
    }

    fn cmd_mods(shift: bool) -> Mods {
        Mods {
            cmd: true,
            shift,
            ..Mods::default()
        }
    }

    fn wait_until(rt: &mut Runtime<AppState>, mut pred: impl FnMut(&AppState) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            rt.frame(1.0 / 60.0);
            if pred(&rt.state) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for async worker condition");
    }

    fn type_chars(rt: &mut Runtime<AppState>, text: &str) {
        for ch in text.chars() {
            rt.key(KeyEvent::from(Key::Text(ch.to_string())));
        }
        rt.frame(1.0 / 60.0);
    }

    fn click_key(rt: &mut Runtime<AppState>, key: &str) {
        let (x, y) = rt
            .find(key)
            .unwrap_or_else(|| panic!("expected element key `{key}` in view"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn headless_ui_switches_tabs_modes_theme_and_locale() {
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(
            sample_vault_state(),
            views::shell::view,
            (1320.0, 820.0),
            env,
        );
        rt.frame(0.0);

        // Initial vault note opened in Split mode, Dark theme, EN locale
        assert_eq!(rt.state.tabs.len(), 1);
        assert_eq!(rt.state.editor_mode, EditorMode::Split);
        assert!(rt.state.dark);
        assert_eq!(rt.state.locale, Locale::En);

        // Click Welcome.md in the file tree -> opens a second tab
        click_key(&mut rt, "file:Welcome.md");
        assert_eq!(rt.state.tabs.len(), 2);
        assert_eq!(rt.state.active_tab().unwrap().id.as_str(), "Welcome.md");

        // Switch editor mode to Reading -> Split -> Source
        click_key(&mut rt, "mode-reading");
        assert_eq!(rt.state.editor_mode, EditorMode::Reading);
        click_key(&mut rt, "mode-source");
        assert_eq!(rt.state.editor_mode, EditorMode::Source);

        // Toggle locale EN -> PT-BR
        click_key(&mut rt, "btn-locale");
        assert_eq!(rt.state.locale, Locale::PtBr);

        // Toggle theme Dark -> Light
        click_key(&mut rt, "rail-theme");
        assert!(!rt.state.dark);

        // Switch right inspector to Links tab
        click_key(&mut rt, "rtab-links");
        assert_eq!(rt.state.right_panel, RightPanelTab::Links);
    }

    #[test]
    fn headless_overlays_and_off_thread_index() {
        let mut rt = Runtime::new(
            sample_vault_state(),
            views::shell::view,
            (1320.0, 820.0),
            Env::new(true, 1.0),
        );
        rt.poll = Some(poll);
        rt.on_key = Some(on_key);
        rt.frame(0.0);

        // Wait for off-thread vault-index worker to populate graph_snapshot & indexed_note_ids
        wait_until(&mut rt, |s| !s.graph_snapshot.nodes.is_empty());
        assert!(rt.state.indexed_note_ids.contains(&NoteId("Welcome.md".into())));

        // 1. Quick Switcher via Ctrl+O
        rt.key(KeyEvent {
            key: Key::Command('o'),
            mods: cmd_mods(false),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.overlay, ActiveOverlay::QuickSwitcher);
        assert!(rt.find("overlay-quick-switcher").is_some());
        assert!(rt.find("qs-input").is_some());

        type_chars(&mut rt, "Welcome");
        wait_until(&mut rt, |s| {
            s.qs_results
                .first()
                .is_some_and(|it| it.id.as_str() == "Welcome.md")
        });
        assert!(rt.find("qs-item-0").is_some());

        rt.key(KeyEvent::from(Key::Enter));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.overlay, ActiveOverlay::None);
        assert_eq!(rt.state.active_tab().unwrap().id.as_str(), "Welcome.md");

        // 2. Command Palette via Ctrl+P -> toggle theme via keyboard
        rt.key(KeyEvent {
            key: Key::Command('p'),
            mods: cmd_mods(false),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.overlay, ActiveOverlay::CommandPalette);
        assert!(rt.find("overlay-command-palette").is_some());

        type_chars(&mut rt, "Toggle Theme");
        assert!(rt.find("cp-item-0").is_some());
        assert!(rt.state.dark);
        rt.key(KeyEvent::from(Key::Enter));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.overlay, ActiveOverlay::None);
        assert!(!rt.state.dark);

        // 3. Global Search via Ctrl+Shift+F -> FTS5 snippet match + Escape dismiss
        rt.key(KeyEvent {
            key: Key::Command('f'),
            mods: cmd_mods(true),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.overlay, ActiveOverlay::GlobalSearch);
        assert!(rt.find("overlay-global-search").is_some());

        type_chars(&mut rt, "Mermaid");
        wait_until(&mut rt, |s| !s.gs_results.is_empty());
        assert!(rt.find("gs-item-0").is_some());
        assert!(rt.state.gs_results.iter().any(|h| h.snippet.contains('«')));

        rt.key(KeyEvent::from(Key::Escape));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.overlay, ActiveOverlay::None);

        // 4. Activity rail search button opens Global Search & Up/Down navigates results
        click_key(&mut rt, "rail-search");
        assert_eq!(rt.state.overlay, ActiveOverlay::GlobalSearch);
        type_chars(&mut rt, "Grimr");
        wait_until(&mut rt, |s| s.gs_results.len() >= 2);
        rt.key(KeyEvent::from(Key::Down));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.overlay_selected, 1);
        rt.key(KeyEvent::from(Key::Up));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.overlay_selected, 0);
        rt.key(KeyEvent::from(Key::Escape));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.overlay, ActiveOverlay::None);
    }

    #[test]
    fn headless_wikilink_resolves_and_creates_missing_note() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("grimr-m3-wikilink-{uniq}"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("Alpha.md"),
            "---\ntitle: Alpha\n---\n\nLink to [[Beta]] and [[sub/Missing Ghost|Ghost]].\n",
        )
        .unwrap();
        std::fs::write(root.join("Beta.md"), "# Beta\n\nTarget note.\n").unwrap();

        let mut state = AppState::init_from_args();
        state.open_vault(&root);

        let mut rt = Runtime::new(state, views::shell::view, (1320.0, 820.0), Env::new(true, 1.0));
        rt.poll = Some(poll);
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        wait_until(&mut rt, |s| !s.graph_snapshot.nodes.is_empty());

        // Existing wikilink opens Beta.md
        assert!(rt.state.open_wikilink("Beta#Section|Alias"));
        assert_eq!(rt.state.active_tab().unwrap().id.as_str(), "Beta.md");

        // Unresolved wikilink creates sub/Missing Ghost.md with frontmatter and opens it
        assert!(rt.state.open_wikilink("sub/Missing Ghost|Ghost"));
        assert_eq!(
            rt.state.active_tab().unwrap().id.as_str(),
            "sub/Missing Ghost.md"
        );
        let created = std::fs::read_to_string(root.join("sub/Missing Ghost.md")).unwrap();
        assert!(created.contains("title: Missing Ghost"));
        assert!(rt
            .state
            .indexed_note_ids
            .contains(&NoteId("sub/Missing Ghost.md".into())));

        // Quick Switcher "Create note" row creates BrandNew.md when query has no exact match
        rt.key(KeyEvent {
            key: Key::Command('o'),
            mods: cmd_mods(false),
        });
        rt.frame(1.0 / 60.0);
        type_chars(&mut rt, "BrandNew");
        wait_until(&mut rt, |s| s.qs_results.is_empty());
        assert_eq!(
            rt.state.quick_switcher_create_target().as_deref(),
            Some("BrandNew")
        );
        rt.key(KeyEvent::from(Key::Enter));
        rt.frame(1.0 / 60.0);
        assert!(root.join("BrandNew.md").is_file());
        assert_eq!(rt.state.active_tab().unwrap().id.as_str(), "BrandNew.md");

        drop(rt);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn headless_graph_view_opens_filters_zooms_focuses_and_navigates() {
        let mut rt = Runtime::new(
            sample_vault_state(),
            views::shell::view,
            (1320.0, 820.0),
            Env::new(true, 1.0),
        );
        rt.poll = Some(poll);
        rt.on_key = Some(on_key);
        rt.frame(0.0);

        wait_until(&mut rt, |s| !s.graph_snapshot.nodes.is_empty());

        // Open Graph View via Ctrl+G
        rt.key(KeyEvent {
            key: Key::Command('g'),
            mods: cmd_mods(false),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.graph_view_open);
        assert!(rt.find("graph-workspace").is_some());
        assert!(rt.find("graph-canvas").is_some());
        assert!(rt.find("graph-controls-left").is_some());
        assert!(rt.find("graph-controls-right").is_some());

        // Toggle Orphans & Ghosts via floating HUD buttons
        let initial_visible = rt.state.graph.cached_filtered.visible_nodes.len();
        click_key(&mut rt, "graph-toggle-orphans");
        assert!(!rt.state.graph.show_orphans);
        assert!(rt.state.graph.cached_filtered.visible_nodes.len() <= initial_visible);
        click_key(&mut rt, "graph-toggle-orphans");
        assert!(rt.state.graph.show_orphans);

        click_key(&mut rt, "graph-toggle-ghosts");
        assert!(!rt.state.graph.show_ghosts);
        click_key(&mut rt, "graph-toggle-ghosts");
        assert!(rt.state.graph.show_ghosts);

        // Zoom in & recenter
        click_key(&mut rt, "graph-zoom-in");
        assert!(rt.state.graph.camera.zoom > 1.0);
        click_key(&mut rt, "graph-recenter");
        assert!((rt.state.graph.camera.zoom - 1.0).abs() < 1e-4);

        // Toggle Focus Mode (Concept C): collapses sidebars & hides top-left controls
        click_key(&mut rt, "graph-focus-toggle");
        assert!(rt.state.graph.focus_mode);
        assert!(!rt.state.left_sidebar_open);
        assert!(!rt.state.right_sidebar_open);
        assert!(rt.find("graph-controls-left").is_none());
        assert!(rt.find("graph-focus-stats").is_some());

        // Escape exits Focus Mode first, restoring sidebars
        rt.key(KeyEvent::from(Key::Escape));
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.graph.focus_mode);
        assert!(rt.state.graph_view_open);
        assert!(rt.state.left_sidebar_open);
        assert!(rt.state.right_sidebar_open);

        // Clicking a node opens it and returns to editor
        let idx = rt
            .state
            .graph
            .sim
            .nodes
            .iter()
            .position(|n| n.note_id.as_ref().is_some_and(|id| id.as_str() == "Welcome.md"))
            .expect("Welcome.md should be in graph simulation");
        assert!(rt.state.open_graph_node(idx));
        assert!(!rt.state.graph_view_open);
        assert_eq!(rt.state.active_tab().unwrap().id.as_str(), "Welcome.md");
    }

    #[test]
    fn headless_phase3a_outline_jump_autocomplete_and_smart_rename() {
        let dir = std::env::temp_dir().join(format!(
            "grimr-phase3a-ui-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Alpha.md"),
            "---\ntitle: Alpha\ntags: [rust]\n---\n\n# Intro\nHello\n\n## Details\nSee [[Beta]]\n",
        )
        .unwrap();
        std::fs::write(dir.join("Beta.md"), "# Beta\nContent\n").unwrap();

        let mut s = AppState::init_from_args();
        s.open_vault(&dir);
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(s, views::shell::view, (1320.0, 820.0), env);
        rt.frame(0.0);

        // 1. Click second heading in Outline -> jumps caret directly to `## Details`
        let target_offset = rt.state.active_tab().unwrap().parsed.headings[1].byte_offset;
        click_key(&mut rt, "heading-1");
        assert_eq!(rt.state.active_tab().unwrap().editor.focus, target_offset);

        // 2. Inline `[[` autocomplete detects match and inserts `[[Beta]]` on click
        {
            let tab = &mut rt.state.tabs[rt.state.active_tab];
            tab.editor.text.push_str("\nRef [[B");
            let end = tab.editor.text.len();
            tab.editor.set_caret(end);
        }
        // Send real 'e' keystroke to focused editor so Rune commits the updated view
        rt.key(KeyEvent::from(Key::Text("e".into())));
        rt.frame(1.0 / 60.0);
        click_key(&mut rt, "ac-item-0");
        assert!(rt.state.active_tab().unwrap().editor.text.contains("Ref [[Beta]]"));

        // 3. Smart rename Beta.md -> Gamma.md updates Alpha.md wikilinks atomically
        rt.state.open_note(&vault_core::NoteId("Beta.md".into()));
        rt.state.open_rename_note();
        rt.state.overlay_query = rune::TextEdit::new("Gamma.md");
        rt.state.submit_rename_note();
        assert!(dir.join("Gamma.md").is_file());
        assert!(!dir.join("Beta.md").is_file());
        let alpha_disk = std::fs::read_to_string(dir.join("Alpha.md")).unwrap();
        assert!(alpha_disk.contains("[[Gamma]]"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn headless_phase3b_live_preview_and_2d_canvas_editor() {
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(
            sample_vault_state(),
            views::shell::view,
            (1320.0, 820.0),
            env,
        );
        rt.frame(0.0);

        // 1. Switch to Live Preview mode via topbar button
        click_key(&mut rt, "mode-live");
        assert_eq!(rt.state.editor_mode, EditorMode::LivePreview);

        // 2. Open roadmap.canvas -> 2D GPU canvas renders nodes & toolbar
        click_key(&mut rt, "file:boards/roadmap.canvas");
        assert!(rt.find("json-canvas-gpu").is_some());
        assert!(rt.find("canvas-node:n-ui").is_some());
        let initial_nodes = rt
            .state
            .active_tab()
            .unwrap()
            .canvas
            .as_ref()
            .unwrap()
            .nodes
            .len();

        // 3. Click "+ Card" -> adds a new JSON Canvas text node & serializes valid JSON
        click_key(&mut rt, "canvas-add-node");
        let tab = rt.state.active_tab().unwrap();
        let new_nodes = tab.canvas.as_ref().unwrap().nodes.len();
        assert_eq!(new_nodes, initial_nodes + 1);
        assert!(vault_core::CanvasDocument::from_json_str(&tab.editor.text).is_ok());

        // 4. Zoom & recenter on 2D canvas
        click_key(&mut rt, "canvas-zoom-in");
        assert!(rt.state.canvas_view.camera.zoom > 1.0);
        click_key(&mut rt, "canvas-recenter");
        assert!((rt.state.canvas_view.camera.zoom - 1.0).abs() < 1e-4);
    }

    #[test]
    fn headless_plugin_renderer_and_live_toggle() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use plugin_api::{
            CURRENT_API_VERSION, PluginCommand, PluginEvent, PluginManifest, PluginPermission,
            PluginResponse, PluginUiNode, SlotRender, UiSlot,
        };
        use plugin_host::NativePlugin;

        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut state = sample_vault_state();
        let clicks = Arc::new(AtomicUsize::new(0));
        let clicks_for_plugin = Arc::clone(&clicks);

        let build_response = |count: usize| PluginResponse {
            commands: vec![PluginCommand {
                id: "demo.ping".into(),
                title: "Demo Plugin: Ping".into(),
                default_shortcut: None,
            }],
            ui_updates: vec![
                SlotRender {
                    slot: UiSlot::RightSidebar {
                        panel_id: "summary".into(),
                        title: "Demo Summary".into(),
                        icon: "spark".into(),
                    },
                    root: PluginUiNode::Column {
                        gap: 6.0,
                        children: vec![
                            PluginUiNode::Badge {
                                text: format!("clicks:{count}"),
                            },
                            PluginUiNode::Table {
                                headers: vec!["Key".into(), "Val".into()],
                                rows: vec![vec!["Clicks".into(), count.to_string()]],
                            },
                            PluginUiNode::Button {
                                label: "Increment".into(),
                                action_id: "inc".into(),
                                payload: serde_json::json!({ "delta": 1 }),
                            },
                            PluginUiNode::NoteLink {
                                note_id: "Welcome.md".into(),
                                label: "Open Welcome".into(),
                            },
                        ],
                    },
                },
                SlotRender {
                    slot: UiSlot::StatusBar {
                        item_id: "counter".into(),
                        priority: 1,
                    },
                    root: PluginUiNode::Badge {
                        text: format!("P:{count}"),
                    },
                },
            ],
            ..Default::default()
        };

        let manifest = PluginManifest {
            id: "demo-ui".into(),
            name: "Demo UI".into(),
            version: "0.1.0".into(),
            api_version: CURRENT_API_VERSION,
            entry: "native".into(),
            permissions: vec![PluginPermission::UiSidebar, PluginPermission::UiStatusBar],
            runtime: Some("native".into()),
            description: None,
        };

        state
            .register_native_plugin(manifest, move || {
                let c_load = Arc::clone(&clicks_for_plugin);
                let c_ev = Arc::clone(&clicks_for_plugin);
                Box::new(
                    NativePlugin::new(move |ev| match ev {
                        PluginEvent::UiActionTriggered { action_id, .. } if action_id == "inc" => {
                            let next = c_ev.fetch_add(1, Ordering::SeqCst) + 1;
                            Ok(build_response(next))
                        }
                        _ => Ok(PluginResponse::default()),
                    })
                    .with_on_load(move |_| Ok(build_response(c_load.load(Ordering::SeqCst)))),
                )
            })
            .expect("register demo plugin");

        let mut rt = Runtime::new(state, views::shell::view, (1320.0, 820.0), env);
        rt.frame(0.0);

        // StatusBar slot is mounted immediately and Command Palette exposes plugin command
        assert!(rt.find("pstatus-demo-ui-counter").is_some());
        assert!(rt
            .state
            .filtered_commands()
            .iter()
            .any(|c| c.label == "Demo Plugin: Ping"));

        // Switch right inspector to Plugins tab -> card + declarative UI nodes render
        click_key(&mut rt, "rtab-plugins");
        assert_eq!(rt.state.right_panel, RightPanelTab::Plugins);
        assert!(rt.find("plugin-card-demo-ui").is_some());
        assert!(rt.find("pslot-demo-ui-summary-c1-table").is_some());
        assert!(rt.find("pslot-demo-ui-summary-c0-badge").is_some());

        // Click rendered PluginUiNode::Button -> dispatches UiActionTriggered and updates state
        click_key(&mut rt, "pslot-demo-ui-summary-c2-btn-inc");
        assert_eq!(clicks.load(Ordering::SeqCst), 1);
        assert_eq!(rt.state.plugin_host.telemetry("demo-ui").unwrap().calls, 1);

        // Click rendered PluginUiNode::NoteLink -> opens Welcome.md
        click_key(&mut rt, "pslot-demo-ui-summary-c3-link-Welcome.md");
        assert_eq!(rt.state.active_tab().unwrap().id.as_str(), "Welcome.md");

        // Disable plugin live without restart -> slots & commands unmount
        click_key(&mut rt, "plugin-toggle-demo-ui");
        assert!(!rt.state.plugin_host.plugin_info("demo-ui").unwrap().enabled);
        assert!(rt.state.plugin_slots.is_empty());
        assert!(rt.state.plugin_commands.is_empty());
        assert!(rt.find("pstatus-demo-ui-counter").is_none());

        // Re-enable plugin live without restart -> slots & commands remount
        click_key(&mut rt, "plugin-toggle-demo-ui");
        assert!(rt.state.plugin_host.plugin_info("demo-ui").unwrap().enabled);
        assert_eq!(rt.state.plugin_slots.len(), 2);
        assert!(rt.find("pstatus-demo-ui-counter").is_some());
        assert!(rt.find("pslot-demo-ui-summary-c1-table").is_some());
    }
}
