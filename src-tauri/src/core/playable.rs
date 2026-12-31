//! The films a download holds, asked by the player from the module that
//! downloads (Stage 2 of films and series).
//!
//! # Interface
//! - [`PlayableFiles::answer_with`]: the torrent module's `init` hands in a
//!   function that looks a download up. Nothing is copied here.
//! - [`PlayableFiles::of`] (blocking): the videos and subtitles of one
//!   download and which of them are whole, wherever the download is now.
//! - [`DownloadRef`]: how the page names it. Only the hash stays the same when
//!   a download finishes: its number in the engine is given to another one.
//!
//! Not an event: every event is written to the log, and the paths and names of
//! somebody's films do not belong there. So [`Playable`] has no `Debug` and no
//! `Serialize` either; the page gets names from the player, never a path.

use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use serde::Deserialize;

use super::error::{AppError, AppResult};

/// Mirrored by `DownloadRef` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum DownloadRef {
    /// In the engine: running, paused or shared.
    Engine(usize),
    /// Finished, out of the engine.
    Finished(i64),
    /// Its info hash: in the engine, or finished.
    Hash(String),
}

#[derive(Clone)]
pub struct Playable {
    pub info_hash: String,
    pub name: String,
    /// What the user chose to download and can be played or read beside it, as
    /// the torrent lists it.
    pub files: Vec<PlayFile>,
}

#[derive(Clone)]
pub struct PlayFile {
    /// `S01/E02.mkv`: its name in the download, also after a restart or a move.
    pub listed: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub role: PlayRole,
    pub state: PlayFileState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayRole {
    Video,
    Subtitle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayFileState {
    /// Whole, checked and there.
    Ready,
    Arriving,
    /// Nobody can tell now: the download is being checked or has failed.
    Checking,
    /// It was whole, and is not there any more.
    Missing,
}

type Source = Arc<dyn Fn(&DownloadRef) -> AppResult<Playable> + Send + Sync>;

#[derive(Clone, Default)]
pub struct PlayableFiles {
    source: Arc<RwLock<Option<Source>>>,
}

impl PlayableFiles {
    pub fn answer_with(&self, source: impl Fn(&DownloadRef) -> AppResult<Playable> + Send + Sync + 'static) {
        *self.source.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(source));
    }

    pub fn of(&self, download: &DownloadRef) -> AppResult<Playable> {
        // Called without the lock: the source takes its module's own locks.
        let source = self.source.read().unwrap_or_else(PoisonError::into_inner).clone();
        source.ok_or_else(|| AppError::NotFound("İndirme".into()))?(download)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_is_named_the_way_the_page_does() -> Result<(), serde_json::Error> {
        let read = |json: &str| serde_json::from_str::<DownloadRef>(json);
        assert_eq!(read(r#"{"kind":"engine","id":3}"#)?, DownloadRef::Engine(3));
        assert_eq!(read(r#"{"kind":"finished","id":7}"#)?, DownloadRef::Finished(7));
        assert_eq!(read(r#"{"kind":"hash","id":"ab"}"#)?, DownloadRef::Hash("ab".into()));
        assert!(read(r#"{"kind":"path","id":"C:\\x"}"#).is_err());
        Ok(())
    }

    #[test]
    fn without_the_module_that_knows_there_is_nothing_to_play() -> AppResult<()> {
        let files = PlayableFiles::default();
        assert!(matches!(files.of(&DownloadRef::Finished(1)), Err(AppError::NotFound(_))));
        files.clone().answer_with(|_| Ok(Playable { info_hash: "ab".into(), name: "x".into(), files: Vec::new() }));
        assert_eq!(files.of(&DownloadRef::Finished(1))?.info_hash, "ab");
        Ok(())
    }
}
