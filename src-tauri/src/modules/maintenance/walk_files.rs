//! A depth-first walk of one folder for the cleaner: every file and every
//! sub-folder, never entering or reporting links, junctions or other reparse
//! points (so it cannot leave the folder it started in).

use std::fs::Metadata;
use std::path::Path;
use std::time::SystemTime;

use crate::core::links::is_link;

pub enum Visit<'a> {
    File { path: &'a Path, since: Option<SystemTime>, len: u64 },
    /// A sub-folder (never the root), reported before its contents (so its
    /// `since` is from before anything in it is deleted).
    Folder { path: &'a Path, since: Option<SystemTime> },
    /// A folder or entry that could not be read.
    Unreadable,
}

/// Since when it has been here unchanged: the later of its creation and its
/// last change. An unpacked or copied file keeps the old date of its change,
/// only its creation is new. `None` when either cannot be read.
fn since(meta: &Metadata) -> Option<SystemTime> {
    Some(meta.created().ok()?.max(meta.modified().ok()?))
}

/// Visits everything under `root`; nothing when `root` is missing or a link.
pub fn visit(root: &Path, on: &mut dyn FnMut(Visit<'_>)) {
    match std::fs::symlink_metadata(root) {
        Ok(meta) if meta.is_dir() && !is_link(&meta) => {}
        _ => return,
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            on(Visit::Unreadable);
            continue;
        };
        for entry in entries {
            let Ok((path, meta)) = entry.and_then(|e| e.metadata().map(|m| (e.path(), m))) else {
                on(Visit::Unreadable);
                continue;
            };
            if is_link(&meta) {
                continue;
            }
            if meta.is_dir() {
                on(Visit::Folder { path: &path, since: since(&meta) });
                stack.push(path);
            } else {
                on(Visit::File { path: &path, since: since(&meta), len: meta.len() });
            }
        }
    }
}
