//! Finds out at the next start that a restore was cut off: the power failed
//! or the process was killed while its files changed places, and the saves
//! may be a mix of old and new ones. Knows nothing about saves; blocking.
//!
//! # Interface
//! - [`Mark::leave`] writes a small note right before the first file changes
//!   (one per game, on the disk when it returns). Dropping the mark removes
//!   it: only a process that died in between leaves one behind.
//! - [`left_behind`] reads the notes an earlier run left; [`left_at`]: when
//!   that restore ran.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::core::error::{AppError, AppResult};

/// The restore a note is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutOff {
    pub game_id: String,
    pub title: String,
    /// Where the files it was about to overwrite were saved first.
    pub safety: Option<PathBuf>,
    /// The id the backup carries, when it is not this game's own (an unmatched one).
    pub from: Option<String>,
}

#[derive(Debug)]
pub struct Mark(PathBuf);

impl Mark {
    pub fn leave(file: &Path, restore: &CutOff) -> AppResult<Self> {
        let json = serde_json::to_vec(restore).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut out = File::create(file)?;
        // From here on it goes again, however this ends.
        let mark = Self(file.to_path_buf());
        out.write_all(&json)?;
        out.sync_all()?;
        Ok(mark)
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_file(&self.0) {
            tracing::warn!(error = %err, "could not remove the note of a finished restore");
        }
    }
}

/// The notes in `folder`, each with its file. One that does not read was cut
/// off itself, before any save changed: it goes.
pub fn left_behind(folder: &Path) -> AppResult<Vec<(PathBuf, CutOff)>> {
    if !folder.exists() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let file = entry?.path();
        match serde_json::from_slice(&fs::read(&file)?) {
            Ok(restore) => found.push((file, restore)),
            Err(_) => fs::remove_file(&file)?,
        }
    }
    Ok(found)
}

/// Unix seconds at which the note was written.
pub fn left_at(note: &Path) -> AppResult<i64> {
    let since = fs::metadata(note)?.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
    Ok(i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::scratch;

    #[test]
    fn only_a_restore_that_never_ended_is_found_at_the_next_start() -> AppResult<()> {
        let base = scratch("cut-off")?;
        let folder = base.join("marks");
        assert_eq!(left_behind(&folder)?, [], "no restore ever ran");
        let restore = CutOff { game_id: "g".into(), title: "Hades".into(), safety: Some(base.join("1.tar.zst")), from: Some("old".into()) };
        let file = folder.join("Hades [g].json");
        drop(Mark::leave(&file, &restore)?);
        assert_eq!(left_behind(&folder)?, [], "it ended");

        // A killed process drops nothing.
        std::mem::forget(Mark::leave(&file, &restore)?);
        fs::write(folder.join("torn.json"), r#"{"gameId":"#)?;
        assert_eq!(left_behind(&folder)?, [(file.clone(), restore)]);
        assert!(left_at(&file)? > 0);
        assert!(!folder.join("torn.json").exists());
        Ok(fs::remove_dir_all(base)?)
    }
}
