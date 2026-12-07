use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Normalized vault-relative note identifier using forward slashes (e.g. `"projects/Grimr Architecture.md"`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NoteId(pub String);

impl NoteId {
    pub fn from_rel_path(rel: &Path) -> Self {
        let s = rel
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/");
        Self(s)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    pub fn title_from_filename(&self) -> String {
        let fname = self.file_name();
        fname.strip_suffix(".md").unwrap_or(fname).to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedNote {
    pub id: NoteId,
    pub abs_path: PathBuf,
    pub title: String,
    pub content_hash: u64,
    pub modified_unix_ms: i64,
    pub frontmatter: serde_json::Value,
    pub tags: Vec<String>,
    pub wikilinks: Vec<WikiLink>,
    pub headings: Vec<Heading>,
    pub tasks: Vec<TaskItem>,
    pub code_blocks: Vec<CodeBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiLink {
    pub target: String,
    pub subpath: Option<String>,
    pub alias: Option<String>,
    pub is_embed: bool,
    pub byte_range: (usize, usize),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub byte_offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskItem {
    pub line: usize,
    pub checked: bool,
    pub text: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeBlock {
    pub language: String,
    pub content: String,
    pub byte_range: (usize, usize),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VaultTreeNode {
    Folder {
        name: String,
        rel_path: String,
        children: Vec<VaultTreeNode>,
    },
    File {
        id: NoteId,
        name: String,
        is_markdown: bool,
        is_canvas: bool,
    },
}
