use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crossbeam_channel::{Receiver, unbounded};
use notify::RecursiveMode;
use notify_debouncer_mini::new_debouncer;

use crate::vault::{VaultError, should_ignore_name};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultFsEvent {
    Changed(PathBuf),
}

pub struct VaultWatcher {
    _inner: notify_debouncer_mini::Debouncer<notify::RecommendedWatcher>,
    rx: Receiver<VaultFsEvent>,
}

impl VaultWatcher {
    pub fn start(root: &Path, debounce: Duration) -> Result<Self, VaultError> {
        let root_canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let (tx, rx) = unbounded();
        let root_for_cb = root_canonical.clone();

        let mut debouncer = new_debouncer(debounce, move |res: notify_debouncer_mini::DebounceEventResult| {
            match res {
                Ok(events) => {
                    for ev in events {
                        if !is_ignored_path(&root_for_cb, &ev.path) {
                            let _ = tx.send(VaultFsEvent::Changed(ev.path));
                        }
                    }
                }
                Err(err) => {
                    tracing::warn!(error = %err, "vault watcher error");
                }
            }
        })
        .map_err(|e| VaultError::Io(std::io::Error::other(e.to_string())))?;

        debouncer
            .watcher()
            .watch(&root_canonical, RecursiveMode::Recursive)
            .map_err(|e| VaultError::Io(std::io::Error::other(e.to_string())))?;

        Ok(Self {
            _inner: debouncer,
            rx,
        })
    }

    pub fn receiver(&self) -> &Receiver<VaultFsEvent> {
        &self.rx
    }
}

fn is_ignored_path(root: &Path, path: &Path) -> bool {
    let rel = path.strip_prefix(root).unwrap_or(path);
    for comp in rel.components() {
        if let Component::Normal(os) = comp {
            let s = os.to_string_lossy();
            if should_ignore_name(&s) {
                return true;
            }
        }
    }
    false
}
