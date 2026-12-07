#![forbid(unsafe_code)]

mod i18n;
mod state;
mod theme;
mod views;

use rune::{AppSpec, KeyEvent, Tx, Waker};

use crate::i18n::Locale;
use crate::state::{AppState, EditorMode, RightPanelTab};

fn setup(s: &mut AppState, waker: Waker) {
    s.install_waker(waker);
}

fn poll(s: &mut AppState, clock: f64, _tx: &mut Tx) -> bool {
    s.poll(clock)
}

fn on_key(s: &mut AppState, ev: &KeyEvent, _tx: &mut Tx) -> bool {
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

    use rune::{Env, Runtime};

    use super::*;

    fn sample_vault_state() -> AppState {
        let mut s = AppState::init_from_args();
        let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/sample-vault");
        s.open_vault(&sample);
        s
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
}
