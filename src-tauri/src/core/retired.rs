//! Data folders of features that no longer exist, removed from `$APPDATA`.
//!
//! # Interface
//! - [`spawn_cleanup`] — call once at start-up. Runs off the main thread;
//!   once the folders are gone it does nothing. A failure is only logged (the
//!   next start tries again).
//!
//! Only the fixed names in [`FOLDERS`], directly under the data dir, are ever
//! touched, and only when they are real folders: a link or junction in their
//! place is left alone, and links inside are removed, not followed
//! (`std::fs::remove_dir_all`).

use std::io::ErrorKind;
use std::path::Path;

use super::links::is_link;

/// The RSS feed module's picture copies and its search cache (removed in Step 5.3).
const FOLDERS: [&str; 2] = ["feed-images", "feed-search-cache"];

pub fn spawn_cleanup(data_dir: &Path) {
    let data_dir = data_dir.to_owned();
    tauri::async_runtime::spawn_blocking(move || remove_folders(&data_dir));
}

fn remove_folders(data_dir: &Path) {
    for name in FOLDERS {
        match remove_real_folder(&data_dir.join(name)) {
            Ok(true) => tracing::info!(folder = name, "removed a retired data folder"),
            Ok(false) => {}
            Err(err) => tracing::warn!(folder = name, error = %err, "could not remove a retired data folder"),
        }
    }
}

/// `true` when there was a real folder at `path` and it is gone now.
fn remove_real_folder(path: &Path) -> std::io::Result<bool> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    if !meta.is_dir() || is_link(&meta) {
        return Ok(false);
    }
    std::fs::remove_dir_all(path)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::{junction, scratch};

    #[test]
    fn only_the_retired_folders_go_and_a_second_run_is_a_no_op() -> AppResult<()> {
        let data = scratch("retired")?;
        std::fs::create_dir_all(data.join("feed-images").join("1"))?;
        std::fs::write(data.join("feed-images").join("1").join("a.jpg"), b"x")?;
        std::fs::create_dir_all(data.join("feed-search-cache"))?;
        std::fs::create_dir_all(data.join("catalog-images"))?;
        std::fs::write(data.join("catalog-images").join("c.jpg"), b"x")?;
        remove_folders(&data);
        assert!(!data.join("feed-images").exists() && !data.join("feed-search-cache").exists());
        assert!(data.join("catalog-images").join("c.jpg").is_file(), "other data stays");
        assert!(!remove_real_folder(&data.join("feed-images"))?, "nothing left to do");
        std::fs::remove_dir_all(&data)?;
        Ok(())
    }

    #[test]
    fn links_are_never_followed() -> AppResult<()> {
        let data = scratch("retired-links")?;
        let outside = scratch("retired-outside")?;
        std::fs::write(outside.join("keep.txt"), b"x")?;
        // A junction inside the folder, and one in place of a folder.
        std::fs::create_dir_all(data.join("feed-images"))?;
        junction(&data.join("feed-images").join("in"), &outside)?;
        junction(&data.join("feed-search-cache"), &outside)?;
        remove_folders(&data);
        assert!(!data.join("feed-images").exists());
        assert!(outside.join("keep.txt").is_file(), "what links point to is untouched");
        std::fs::remove_dir(data.join("feed-search-cache"))?;
        std::fs::remove_dir_all(&data)?;
        std::fs::remove_dir_all(&outside)?;
        Ok(())
    }
}
