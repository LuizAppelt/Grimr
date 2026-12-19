//! Session persistence: per-vault `<vault>/.grimr/state.json` and global last-vault config.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const DEFAULT_LEFT_WIDTH: f32 = 232.0;
pub const DEFAULT_RIGHT_WIDTH: f32 = 240.0;
pub const DEFAULT_SPLIT_RATIO: f32 = 0.50;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    pub last_vault: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VaultSession {
    pub open_tabs: Vec<String>,
    pub active_tab: usize,
    pub editor_mode: String,
    pub dark: bool,
    pub locale: String,
    pub left_sidebar_open: bool,
    pub right_sidebar_open: bool,
    pub left_sidebar_width: f32,
    pub right_sidebar_width: f32,
    pub split_ratio: f32,
    pub collapsed_folders: Vec<String>,
}

impl Default for VaultSession {
    fn default() -> Self {
        Self {
            open_tabs: Vec::new(),
            active_tab: 0,
            editor_mode: "split".into(),
            dark: true,
            locale: "en".into(),
            left_sidebar_open: true,
            right_sidebar_open: true,
            left_sidebar_width: DEFAULT_LEFT_WIDTH,
            right_sidebar_width: DEFAULT_RIGHT_WIDTH,
            split_ratio: DEFAULT_SPLIT_RATIO,
            collapsed_folders: Vec::new(),
        }
    }
}

impl VaultSession {
    pub fn clamped(mut self) -> Self {
        self.left_sidebar_width = self.left_sidebar_width.clamp(160.0, 440.0);
        self.right_sidebar_width = self.right_sidebar_width.clamp(180.0, 440.0);
        self.split_ratio = self.split_ratio.clamp(0.20, 0.80);
        self
    }
}

pub fn app_config_path() -> Option<PathBuf> {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(appdata).join("grimr").join("config.json"));
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(xdg).join("grimr").join("config.json"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config").join("grimr").join("config.json"))
}

pub fn vault_session_path(vault_root: &Path) -> PathBuf {
    vault_root.join(".grimr").join("state.json")
}

pub fn load_app_config() -> AppConfig {
    let Some(path) = app_config_path() else {
        return AppConfig::default();
    };
    load_json_or_default(&path)
}

pub fn save_app_config(cfg: &AppConfig) {
    if let Some(path) = app_config_path() {
        let _ = write_json_atomic(&path, cfg);
    }
}

pub fn load_vault_session(vault_root: &Path) -> Option<VaultSession> {
    let path = vault_session_path(vault_root);
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str::<VaultSession>(&raw)
        .ok()
        .map(VaultSession::clamped)
}

pub fn save_vault_session(vault_root: &Path, session: &VaultSession) -> std::io::Result<()> {
    let path = vault_session_path(vault_root);
    write_json_atomic(&path, session)
}

fn load_json_or_default<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> T {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Writes JSON atomically via sibling temp file + rename so crashes never corrupt state.
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_session_roundtrip_clamps_bounds_and_recovers_from_corrupt_json() {
        let dir = std::env::temp_dir().join(format!(
            "grimr-session-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();

        let original = VaultSession {
            open_tabs: vec!["Welcome.md".into(), "projects/Grimr Architecture.md".into()],
            active_tab: 1,
            editor_mode: "reading".into(),
            dark: false,
            locale: "pt-br".into(),
            left_sidebar_open: false,
            right_sidebar_open: true,
            left_sidebar_width: 999.0, // out of range -> must clamp to 440.0
            right_sidebar_width: 50.0, // out of range -> must clamp to 180.0
            split_ratio: 0.01,         // out of range -> must clamp to 0.20
            collapsed_folders: vec!["specs".into()],
        };
        save_vault_session(&dir, &original).unwrap();
        let loaded = load_vault_session(&dir).expect("session must load");
        assert_eq!(loaded.open_tabs, original.open_tabs);
        assert_eq!(loaded.active_tab, 1);
        assert_eq!(loaded.editor_mode, "reading");
        assert!(!loaded.dark);
        assert_eq!(loaded.locale, "pt-br");
        assert_eq!(loaded.left_sidebar_width, 440.0);
        assert_eq!(loaded.right_sidebar_width, 180.0);
        assert_eq!(loaded.split_ratio, 0.20);

        // Corrupt file degrades gracefully to None without panicking
        fs::write(vault_session_path(&dir), "{ not valid json").unwrap();
        assert!(load_vault_session(&dir).is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
