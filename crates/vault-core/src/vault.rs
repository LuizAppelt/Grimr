use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use tempfile::Builder;
use thiserror::Error;

use crate::document::{NoteId, ParsedNote, VaultTreeNode};
use crate::parser::{parse_note, rewrite_wikilinks_on_rename};

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("vault root does not exist or is not a directory: {0}")]
    InvalidRoot(PathBuf),
    #[error("path escapes vault root: {0}")]
    PathTraversal(String),
    #[error("note already exists: {0}")]
    AlreadyExists(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct Vault {
    root: PathBuf,
}

impl Vault {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, VaultError> {
        let path = root.as_ref();
        if !path.is_dir() {
            return Err(VaultError::InvalidRoot(path.to_path_buf()));
        }
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        Ok(Self { root: canonical })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn scan_tree(&self) -> Result<Vec<VaultTreeNode>, VaultError> {
        self.scan_dir(&self.root, Path::new(""))
    }

    fn scan_dir(&self, abs_dir: &Path, rel_dir: &Path) -> Result<Vec<VaultTreeNode>, VaultError> {
        let mut folders = Vec::new();
        let mut files = Vec::new();

        for entry in fs::read_dir(abs_dir)? {
            let entry = entry?;
            let name_os = entry.file_name();
            let name = name_os.to_string_lossy().into_owned();
            if should_ignore_name(&name) {
                continue;
            }
            let file_type = entry.file_type()?;
            let child_rel = rel_dir.join(&name);

            if file_type.is_dir() {
                let children = self.scan_dir(&entry.path(), &child_rel)?;
                let rel_path = NoteId::from_rel_path(&child_rel).0;
                folders.push(VaultTreeNode::Folder {
                    name,
                    rel_path,
                    children,
                });
            } else if file_type.is_file() {
                let lower = name.to_ascii_lowercase();
                let is_markdown = lower.ends_with(".md");
                let is_canvas = lower.ends_with(".canvas");
                if is_markdown || is_canvas {
                    files.push(VaultTreeNode::File {
                        id: NoteId::from_rel_path(&child_rel),
                        name,
                        is_markdown,
                        is_canvas,
                    });
                }
            }
        }

        folders.sort_by(|a, b| match (a, b) {
            (VaultTreeNode::Folder { name: na, .. }, VaultTreeNode::Folder { name: nb, .. }) => {
                na.to_ascii_lowercase().cmp(&nb.to_ascii_lowercase())
            }
            _ => std::cmp::Ordering::Equal,
        });
        files.sort_by(|a, b| match (a, b) {
            (VaultTreeNode::File { name: na, .. }, VaultTreeNode::File { name: nb, .. }) => {
                na.to_ascii_lowercase().cmp(&nb.to_ascii_lowercase())
            }
            _ => std::cmp::Ordering::Equal,
        });

        folders.extend(files);
        Ok(folders)
    }

    pub fn list_markdown_notes(&self) -> Result<Vec<NoteId>, VaultError> {
        let tree = self.scan_tree()?;
        let mut out = Vec::new();
        collect_md(&tree, &mut out);
        Ok(out)
    }

    pub fn resolve_path(&self, id: &NoteId) -> Result<PathBuf, VaultError> {
        let rel = Path::new(id.as_str());
        if rel.is_absolute() {
            return Err(VaultError::PathTraversal(id.0.clone()));
        }
        let mut normalized = PathBuf::new();
        for comp in rel.components() {
            match comp {
                Component::Normal(part) => normalized.push(part),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(VaultError::PathTraversal(id.0.clone()));
                }
            }
        }
        if normalized.as_os_str().is_empty() {
            return Err(VaultError::PathTraversal(id.0.clone()));
        }
        Ok(self.root.join(normalized))
    }

    pub fn read_note_raw(&self, id: &NoteId) -> Result<String, VaultError> {
        let abs = self.resolve_path(id)?;
        Ok(fs::read_to_string(abs)?)
    }

    pub fn read_and_parse_note(&self, id: &NoteId) -> Result<ParsedNote, VaultError> {
        let abs = self.resolve_path(id)?;
        let raw = fs::read_to_string(&abs)?;
        let modified_ms = fs::metadata(&abs)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        Ok(parse_note(id.clone(), abs, modified_ms, &raw))
    }

    /// Writes a note atomically via a temporary file in the target directory + `sync_all` + rename,
    /// ensuring a crash or power loss never leaves a truncated or corrupted `.md` file.
    pub fn write_note_atomic(&self, id: &NoteId, content: &str) -> Result<(), VaultError> {
        let abs = self.resolve_path(id)?;
        let parent = abs
            .parent()
            .ok_or_else(|| VaultError::PathTraversal(id.0.clone()))?;
        fs::create_dir_all(parent)?;

        let mut tmp = Builder::new()
            .prefix(".grimr-tmp-")
            .tempfile_in(parent)?;
        tmp.write_all(content.as_bytes())?;
        tmp.as_file().sync_all()?;
        tmp.persist(&abs).map_err(|e| e.error)?;
        Ok(())
    }

    pub fn create_note(&self, rel_path: &str, initial_content: &str) -> Result<NoteId, VaultError> {
        let cleaned = rel_path.trim().replace('\\', "/");
        let id = NoteId(cleaned);
        let abs = self.resolve_path(&id)?;
        if abs.exists() {
            return Err(VaultError::AlreadyExists(id.0));
        }
        self.write_note_atomic(&id, initial_content)?;
        Ok(id)
    }

    pub fn create_folder(&self, rel_path: &str) -> Result<String, VaultError> {
        let cleaned = rel_path.trim().replace('\\', "/");
        let id = NoteId(cleaned);
        let abs = self.resolve_path(&id)?;
        fs::create_dir_all(&abs)?;
        Ok(id.0)
    }

    // shortcut: removes file directly via fs::remove_file instead of OS Recycle Bin; upgrade to `trash` crate if soft-delete is required.
    pub fn delete_note(&self, id: &NoteId) -> Result<(), VaultError> {
        let abs = self.resolve_path(id)?;
        if abs.exists() {
            fs::remove_file(abs)?;
        }
        Ok(())
    }

    /// Renames a note and atomically rewrites every affected `[[wikilink]]`/`![[embed]]` in the vault.
    pub fn rename_note_and_update_links(
        &self,
        old_id: &NoteId,
        new_rel_path: &str,
    ) -> Result<(NoteId, usize), VaultError> {
        let mut cleaned = new_rel_path.trim().replace('\\', "/");
        if !cleaned.to_ascii_lowercase().ends_with(".md")
            && !cleaned.to_ascii_lowercase().ends_with(".canvas")
        {
            cleaned.push_str(".md");
        }
        let new_id = NoteId(cleaned);
        let old_abs = self.resolve_path(old_id)?;
        let new_abs = self.resolve_path(&new_id)?;
        if old_id == &new_id {
            return Ok((new_id, 0));
        }
        if new_abs.exists() {
            return Err(VaultError::AlreadyExists(new_id.0));
        }
        if let Some(parent) = new_abs.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&old_abs, &new_abs)?;

        let mut updated_files = 0usize;
        for note_id in self.list_markdown_notes()? {
            let Ok(raw) = self.read_note_raw(&note_id) else {
                continue;
            };
            if let Some(updated) = rewrite_wikilinks_on_rename(&raw, old_id, &new_id) {
                self.write_note_atomic(&note_id, &updated)?;
                updated_files += 1;
            }
        }
        Ok((new_id, updated_files))
    }
}

pub(crate) fn should_ignore_name(name: &str) -> bool {
    name.starts_with('.') || name == "node_modules" || name == "target"
}

fn collect_md(nodes: &[VaultTreeNode], out: &mut Vec<NoteId>) {
    for node in nodes {
        match node {
            VaultTreeNode::Folder { children, .. } => collect_md(children, out),
            VaultTreeNode::File {
                id,
                is_markdown: true,
                ..
            } => out.push(id.clone()),
            _ => {}
        }
    }
}
