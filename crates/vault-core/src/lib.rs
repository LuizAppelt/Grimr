#![forbid(unsafe_code)]

//! Core vault filesystem, atomic persistence, Markdown/YAML parsing, file watching, and JSON Canvas models.

pub mod canvas;
pub mod document;
pub mod parser;
pub mod vault;
pub mod watcher;

pub use canvas::{CanvasDocument, CanvasEdge, CanvasNode};
pub use document::{
    CodeBlock, Heading, NoteId, ParsedNote, TaskItem, VaultTreeNode, WikiLink,
};
pub use parser::{
    extract_heading_section, parse_note, rewrite_wikilinks_on_rename, split_frontmatter,
    toggle_task_at_line,
};
pub use vault::{Vault, VaultError};
pub use watcher::{VaultFsEvent, VaultWatcher};
