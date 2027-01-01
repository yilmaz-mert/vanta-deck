//! The films a download holds, asked by the player from the module that
//! downloads (Stages 2 and 3 of films and series).
//!
//! # Interface
//! - [`PlayableFiles::answer_with`]: the torrent module's `init` hands in what
//!   looks a download up ([`Supply`]). Nothing is copied here.
//! - [`PlayableFiles::of`] (blocking): the videos and subtitles of one
//!   download and which of them are whole, wherever the download is now.
//! - [`PlayableFiles::arrival`] (blocking, quick): which parts of one file are
//!   there and checked, how fast the rest comes and why it does not.
//! - [`PlayableFiles::want`]: the one place that is fetched before all others.
//! - [`DownloadRef`]: how the page names it. Only the hash stays the same when
//!   a download finishes: its number in the engine is given to another one.
//!
//! Not an event: every event is written to the log, and the paths and names of
//! somebody's films do not belong there. So [`Playable`] has no `Debug` and no
//! `Serialize` either; the page gets names from the player, never a path.

use std::ops::Range;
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

/// One file of a download, for as long as either exists.
#[derive(Clone, PartialEq, Eq)]
pub struct FileRef {
    pub info_hash: String,
    pub listed: String,
}

/// How much of a file is there.
#[derive(Clone)]
pub struct Arrival {
    pub path: PathBuf,
    pub bytes: u64,
    /// Bytes that are on the disk and were checked: in order, none empty, none touching the next.
    pub whole: Vec<Range<u64>>,
    /// Bytes a second of the whole download, evened out.
    pub speed: u64,
    /// The speed limit that is on.
    pub limit: Option<u64>,
    pub fetch: Fetch,
}

/// What the download is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fetch {
    /// From so many.
    Arriving { peers: u32 },
    Nobody,
    Offline,
    Paused,
    /// Automation paused it for a game.
    GameMode,
    /// It was paused for another film that is watched.
    MakesWay,
    Checking,
    Failed,
    /// Nothing more will come, and nothing is missing.
    Done,
}

impl Arrival {
    pub fn is_whole(&self) -> bool {
        self.whole_to(0) >= self.bytes
    }

    /// Where the part that holds `at` ends; `at` itself if that is missing.
    pub fn whole_to(&self, at: u64) -> u64 {
        self.whole.iter().find(|part| part.contains(&at)).map_or(at, |part| part.end)
    }

    /// What is missing in `within`, in order.
    pub fn holes(&self, within: Range<u64>) -> Vec<Range<u64>> {
        let mut holes = Vec::new();
        let mut at = within.start;
        for part in self.whole.iter().filter(|part| part.end > within.start && part.start < within.end) {
            if part.start > at {
                holes.push(at..part.start);
            }
            at = at.max(part.end);
        }
        if at < within.end {
            holes.push(at..within.end);
        }
        holes
    }

    pub fn missing(&self, within: Range<u64>) -> u64 {
        self.holes(within).iter().map(|hole| hole.end - hole.start).sum()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Wish {
    pub file: FileRef,
    /// The first byte that is missing.
    pub at: u64,
    /// The other downloads make way.
    pub alone: bool,
}

/// The module that downloads.
pub trait Supply: Send + Sync + 'static {
    /// Blocking.
    fn of(&self, download: &DownloadRef) -> AppResult<Playable>;
    /// Blocking, but quick: it is asked several times a second.
    fn arrival(&self, file: &FileRef) -> AppResult<Arrival>;
    /// `None`: whatever comes next, as if nobody watched. Never blocks.
    fn want(&self, wish: Option<Wish>);
}

#[derive(Clone, Default)]
pub struct PlayableFiles {
    supply: Arc<RwLock<Option<Arc<dyn Supply>>>>,
}

impl PlayableFiles {
    pub fn answer_with(&self, supply: impl Supply) {
        *self.supply.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(supply));
    }

    fn supply(&self) -> AppResult<Arc<dyn Supply>> {
        // Called without the lock: the module takes its own locks.
        let supply = self.supply.read().unwrap_or_else(PoisonError::into_inner).clone();
        supply.ok_or_else(|| AppError::NotFound("İndirme".into()))
    }

    pub fn of(&self, download: &DownloadRef) -> AppResult<Playable> {
        self.supply()?.of(download)
    }

    pub fn arrival(&self, file: &FileRef) -> AppResult<Arrival> {
        self.supply()?.arrival(file)
    }

    pub fn want(&self, wish: Option<Wish>) {
        if let Ok(supply) = self.supply() {
            supply.want(wish);
        }
    }
}

#[cfg(test)]
#[expect(clippy::single_range_in_vec_init, reason = "the one part that is there")]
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
        files.want(None);
        Ok(())
    }

    #[test]
    fn a_file_with_holes_knows_what_is_missing() {
        let of = |whole: Vec<Range<u64>>| Arrival { path: PathBuf::new(), bytes: 100, whole, speed: 0, limit: None, fetch: Fetch::Nobody };
        let some = of(vec![0..10, 40..60, 90..100]);
        assert_eq!((some.whole_to(0), some.whole_to(9), some.whole_to(10), some.whole_to(45), some.whole_to(100)), (10, 10, 10, 60, 100));
        assert_eq!(some.holes(0..100), [10..40, 60..90]);
        assert_eq!(some.holes(50..70), std::slice::from_ref(&(60..70)));
        assert_eq!((some.missing(5..95), some.missing(41..59), some.missing(100..100)), (60, 0, 0));
        assert!(!some.is_whole() && of(vec![0..100]).is_whole());
        assert_eq!(of(Vec::new()).holes(0..100), std::slice::from_ref(&(0..100)));
    }
}
