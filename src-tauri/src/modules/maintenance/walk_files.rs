//! A depth-first walk of one folder for the cleaner: every file and every
//! sub-folder, never entering or reporting links, junctions or other reparse
//! points (so it cannot leave the folder it started in).

use std::path::Path;
use std::time::SystemTime;

use crate::core::links::is_link;

pub enum Visit<'a> {
    File { path: &'a Path, modified: Option<SystemTime>, len: u64 },
    /// A sub-folder (never the root), reported before its contents.
    Folder { path: &'a Path },
    /// A folder or entry that could not be read.
    Unreadable,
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
                on(Visit::Folder { path: &path });
                stack.push(path);
            } else {
                on(Visit::File { path: &path, modified: meta.modified().ok(), len: meta.len() });
            }
        }
    }
}
