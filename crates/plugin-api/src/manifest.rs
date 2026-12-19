use std::fmt;
use std::fs;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Current plugin API contract version supported by Grimr.
pub const CURRENT_API_VERSION: u32 = 1;

/// Capabilities a plugin must explicitly declare in its manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PluginPermission {
    #[serde(rename = "vault:read", alias = "read_vault", alias = "ReadVault")]
    ReadVault,
    #[serde(rename = "vault:write", alias = "write_vault", alias = "WriteVault")]
    WriteVault,
    #[serde(rename = "index:query", alias = "query_index", alias = "QueryIndex")]
    QueryIndex,
    #[serde(rename = "ui:sidebar", alias = "ui_sidebar", alias = "UiSidebar")]
    UiSidebar,
    #[serde(rename = "ui:status_bar", alias = "ui_status_bar", alias = "UiStatusBar")]
    UiStatusBar,
    #[serde(rename = "ui:modal", alias = "ui_modal", alias = "UiModal")]
    UiModal,
    #[serde(rename = "ui:code_block", alias = "code_block", alias = "CodeBlock")]
    CodeBlock,
}

impl PluginPermission {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadVault => "vault:read",
            Self::WriteVault => "vault:write",
            Self::QueryIndex => "index:query",
            Self::UiSidebar => "ui:sidebar",
            Self::UiStatusBar => "ui:status_bar",
            Self::UiModal => "ui:modal",
            Self::CodeBlock => "ui:code_block",
        }
    }
}

impl fmt::Display for PluginPermission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Errors returned when loading, parsing, or validating a plugin manifest.
#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("io error reading manifest: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid JSON manifest: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid TOML manifest at line {line}: {message}")]
    TomlParse { line: usize, message: String },
    #[error("invalid manifest field `{field}`: {reason}")]
    InvalidField { field: &'static str, reason: String },
}

/// Metadata and permission contract loaded from `.grimr/plugins/<id>/plugin.toml` (or `.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api_version: u32,
    pub entry: String,
    #[serde(default)]
    pub permissions: Vec<PluginPermission>,
    #[serde(default)]
    pub runtime: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

impl PluginManifest {
    /// Parses and validates a manifest from TOML text.
    pub fn from_toml_str(input: &str) -> Result<Self, ManifestError> {
        let value = parse_flat_toml(input)?;
        let manifest: Self = serde_json::from_value(value)?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Parses and validates a manifest from JSON text.
    pub fn from_json_str(input: &str) -> Result<Self, ManifestError> {
        let manifest: Self = serde_json::from_str(input)?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Loads, parses, and validates a manifest file (`.toml` or `.json`).
    pub fn from_path(path: &Path) -> Result<Self, ManifestError> {
        let raw = fs::read_to_string(path)?;
        match path.extension().and_then(|e| e.to_str()) {
            Some(ext) if ext.eq_ignore_ascii_case("json") => Self::from_json_str(&raw),
            _ => Self::from_toml_str(&raw),
        }
    }

    /// Validates trust-boundary invariants on manifest fields.
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.id.is_empty()
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(ManifestError::InvalidField {
                field: "id",
                reason: "must be non-empty ASCII alphanumeric, '-', or '_'".into(),
            });
        }
        if self.name.trim().is_empty() {
            return Err(ManifestError::InvalidField {
                field: "name",
                reason: "must not be empty".into(),
            });
        }
        if self.version.trim().is_empty() {
            return Err(ManifestError::InvalidField {
                field: "version",
                reason: "must not be empty".into(),
            });
        }
        if self.api_version == 0 {
            return Err(ManifestError::InvalidField {
                field: "api_version",
                reason: "must be >= 1".into(),
            });
        }
        if self.entry.trim().is_empty() {
            return Err(ManifestError::InvalidField {
                field: "entry",
                reason: "must not be empty".into(),
            });
        }
        let entry_path = Path::new(&self.entry);
        if entry_path.is_absolute()
            || entry_path.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(ManifestError::InvalidField {
                field: "entry",
                reason: "must be a relative path inside the plugin directory".into(),
            });
        }
        Ok(())
    }

    pub fn has_permission(&self, permission: PluginPermission) -> bool {
        self.permissions.contains(&permission)
    }
}

// shortcut: parses flat key/value + array TOML subset (no nested [tables]); swap in the `toml` crate if manifests grow nested sections.
fn parse_flat_toml(input: &str) -> Result<serde_json::Value, ManifestError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut parser = TomlCursor::new(input);
    let mut map = serde_json::Map::new();

    loop {
        parser.skip_ws_and_comments();
        if parser.is_eof() {
            break;
        }
        let key_line = parser.line;
        let key = parser.parse_key()?;
        parser.skip_inline_ws();
        if !parser.consume_char('=') {
            return Err(parser.err_at(key_line, format!("expected '=' after key `{key}`")));
        }
        parser.skip_inline_ws();
        let val = parser.parse_value()?;
        parser.skip_inline_ws();
        parser.skip_comment();
        if !parser.is_eof() && !parser.consume_newline() {
            return Err(parser.err("expected end of line after value"));
        }
        if map.insert(key.clone(), val).is_some() {
            return Err(parser.err_at(key_line, format!("duplicate key `{key}`")));
        }
    }

    Ok(serde_json::Value::Object(map))
}

struct TomlCursor<'a> {
    src: &'a str,
    pos: usize,
    line: usize,
}

impl<'a> TomlCursor<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.src.len()
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
        }
        Some(ch)
    }

    fn consume_char(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.next_char();
            true
        } else {
            false
        }
    }

    fn consume_newline(&mut self) -> bool {
        if self.peek() == Some('\r') {
            self.next_char();
            self.consume_char('\n');
            true
        } else {
            self.consume_char('\n')
        }
    }

    fn skip_inline_ws(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.next_char();
        }
    }

    fn skip_comment(&mut self) {
        if self.peek() == Some('#') {
            while let Some(ch) = self.peek() {
                if ch == '\n' || ch == '\r' {
                    break;
                }
                self.next_char();
            }
        }
    }

    fn skip_ws_and_comments(&mut self) {
        loop {
            while matches!(self.peek(), Some(' ' | '\t' | '\n' | '\r')) {
                self.next_char();
            }
            if self.peek() == Some('#') {
                self.skip_comment();
            } else {
                break;
            }
        }
    }

    fn err(&self, message: impl Into<String>) -> ManifestError {
        self.err_at(self.line, message)
    }

    fn err_at(&self, line: usize, message: impl Into<String>) -> ManifestError {
        ManifestError::TomlParse {
            line,
            message: message.into(),
        }
    }

    fn parse_key(&mut self) -> Result<String, ManifestError> {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                self.next_char();
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(self.err("expected identifier key"));
        }
        Ok(self.src[start..self.pos].to_string())
    }

    fn parse_value(&mut self) -> Result<serde_json::Value, ManifestError> {
        match self.peek() {
            Some('"') => Ok(serde_json::Value::String(self.parse_basic_string()?)),
            Some('\'') => Ok(serde_json::Value::String(self.parse_literal_string()?)),
            Some('[') => self.parse_array(),
            Some(_) => self.parse_bare_scalar(),
            None => Err(self.err("unexpected end of file while parsing value")),
        }
    }

    fn parse_basic_string(&mut self) -> Result<String, ManifestError> {
        let start_line = self.line;
        self.next_char(); // opening '"'
        let mut out = String::new();
        while let Some(ch) = self.next_char() {
            match ch {
                '"' => return Ok(out),
                '\\' => match self.next_char() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        return Err(self.err(format!("unsupported escape `\\{other}`")));
                    }
                    None => return Err(self.err_at(start_line, "unterminated string escape")),
                },
                '\n' | '\r' => {
                    return Err(self.err_at(start_line, "unterminated basic string"));
                }
                other => out.push(other),
            }
        }
        Err(self.err_at(start_line, "unterminated basic string"))
    }

    fn parse_literal_string(&mut self) -> Result<String, ManifestError> {
        let start_line = self.line;
        self.next_char(); // opening '\''
        let mut out = String::new();
        while let Some(ch) = self.next_char() {
            match ch {
                '\'' => return Ok(out),
                '\n' | '\r' => return Err(self.err_at(start_line, "unterminated literal string")),
                other => out.push(other),
            }
        }
        Err(self.err_at(start_line, "unterminated literal string"))
    }

    fn parse_array(&mut self) -> Result<serde_json::Value, ManifestError> {
        let start_line = self.line;
        self.next_char(); // '['
        let mut items = Vec::new();
        loop {
            self.skip_ws_and_comments();
            if self.consume_char(']') {
                return Ok(serde_json::Value::Array(items));
            }
            if self.is_eof() {
                return Err(self.err_at(start_line, "unterminated array"));
            }
            items.push(self.parse_value()?);
            self.skip_ws_and_comments();
            if self.consume_char(',') {
                continue;
            }
            if self.consume_char(']') {
                return Ok(serde_json::Value::Array(items));
            }
            return Err(self.err("expected ',' or ']' in array"));
        }
    }

    fn parse_bare_scalar(&mut self) -> Result<serde_json::Value, ManifestError> {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if matches!(ch, ' ' | '\t' | '\n' | '\r' | '#' | ',' | ']') {
                break;
            }
            self.next_char();
        }
        let token = &self.src[start..self.pos];
        if token == "true" {
            Ok(serde_json::Value::Bool(true))
        } else if token == "false" {
            Ok(serde_json::Value::Bool(false))
        } else if let Ok(n) = token.replace('_', "").parse::<i64>() {
            Ok(serde_json::Value::Number(n.into()))
        } else {
            Err(self.err(format!("unexpected bare value `{token}`")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_TOML: &str = r#"
# Plugin manifest
id = "daily-notes"
name = "Daily Notes"
version = "0.1.0"
api_version = 1
entry = "main.json"
runtime = "script"
permissions = [
    "vault:read",
    "vault:write", # trailing comment
    "index:query",
    "ui:sidebar",
    "ui:status_bar",
    "ui:modal",
    "ui:code_block",
]
"#;

    #[test]
    fn parses_valid_toml_manifest() {
        let manifest = PluginManifest::from_toml_str(SAMPLE_TOML).expect("valid toml");
        assert_eq!(manifest.id, "daily-notes");
        assert_eq!(manifest.name, "Daily Notes");
        assert_eq!(manifest.version, "0.1.0");
        assert_eq!(manifest.api_version, CURRENT_API_VERSION);
        assert_eq!(manifest.entry, "main.json");
        assert_eq!(manifest.runtime.as_deref(), Some("script"));
        assert_eq!(manifest.permissions.len(), 7);
        assert!(manifest.has_permission(PluginPermission::ReadVault));
        assert!(manifest.has_permission(PluginPermission::CodeBlock));
    }

    #[test]
    fn parses_valid_json_manifest_and_aliases() {
        let json = r#"{
            "id": "tasks_pro",
            "name": "Tasks",
            "version": "1.2.0",
            "api_version": 1,
            "entry": "hooks/tasks.json",
            "permissions": ["read_vault", "CodeBlock", "ui:sidebar"]
        }"#;
        let manifest = PluginManifest::from_json_str(json).expect("valid json");
        assert_eq!(manifest.id, "tasks_pro");
        assert_eq!(
            manifest.permissions,
            vec![
                PluginPermission::ReadVault,
                PluginPermission::CodeBlock,
                PluginPermission::UiSidebar,
            ]
        );
    }

    #[test]
    fn rejects_path_traversal_in_entry_and_id() {
        let bad_entry = r#"
id = "evil"
name = "Evil"
version = "0.1.0"
api_version = 1
entry = "../secret.js"
"#;
        let err = PluginManifest::from_toml_str(bad_entry).unwrap_err();
        assert!(matches!(
            err,
            ManifestError::InvalidField { field: "entry", .. }
        ));

        let bad_id = r#"
id = "../evil"
name = "Evil"
version = "0.1.0"
api_version = 1
entry = "main.js"
"#;
        let err = PluginManifest::from_toml_str(bad_id).unwrap_err();
        assert!(matches!(
            err,
            ManifestError::InvalidField { field: "id", .. }
        ));
    }

    #[test]
    fn rejects_unknown_permission_and_malformed_toml() {
        let unknown_perm = r#"
id = "demo"
name = "Demo"
version = "0.1.0"
api_version = 1
entry = "main.js"
permissions = ["root:all"]
"#;
        assert!(PluginManifest::from_toml_str(unknown_perm).is_err());

        let bad_syntax = "id = \"unterminated\nname = \"x\"";
        assert!(matches!(
            PluginManifest::from_toml_str(bad_syntax),
            Err(ManifestError::TomlParse { line: 1, .. })
        ));
    }

    #[test]
    fn loads_manifest_from_path_by_extension() {
        let dir = tempfile::tempdir().expect("tempdir");
        let toml_path = dir.path().join("plugin.toml");
        fs::write(&toml_path, SAMPLE_TOML).expect("write toml");
        let from_toml = PluginManifest::from_path(&toml_path).expect("load toml");

        let json_path = dir.path().join("plugin.json");
        fs::write(&json_path, serde_json::to_string(&from_toml).unwrap()).expect("write json");
        let from_json = PluginManifest::from_path(&json_path).expect("load json");

        assert_eq!(from_toml, from_json);
    }
}
