//! Folders that must not be deleted along with something else, read from the
//! modules that use them (Step 15.9).
//!
//! # Interface
//! - [`HeldFolders::watch`]: a module's `init` hands in a function that lists
//!   the folders it uses now. Nothing is copied here, so nothing can go stale.
//! - [`HeldFolders::current`] (blocking: a source may read the database).
//! - [`Held::blocks`]: whether one of them stands in the way of deleting a
//!   folder. The torrent module deletes file by file and asks its own question
//!   (`torrent::played::ensure_unused`): there only [`Hold::InUse`] by another
//!   module counts, so a use it has to respect is reported as one.
//! - [`Holder`]: what uses the folder now, so that a refusal can say it.
//!
//! Like `core::busy`, this only knows the kinds of use, never the modules: the
//! library asks before it deletes a game's folder without knowing that it is
//! the torrent module that answers. A source that cannot tell answers with an
//! error, and nothing is deleted then. `HeldFolders` is a cheap `Clone` handle.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use super::error::AppResult;
use super::folder_move::resolved_or_gone;

/// What reads or writes the files of a [`Hold::InUse`] folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    /// A download in the list that is not finished: running, paused, stopped
    /// or waiting to be loaded.
    Download,
    /// A finished download that is still shared.
    Sharing,
    /// An install, or a finished download being checked or put in its place.
    Install,
    /// Saves being backed up or restored, or waiting for it.
    Saves,
    /// A film or an episode that is open in the player: that very file.
    Watching,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// Other things live here too: neither it nor a folder around it may go.
    Shared,
    /// Belongs to something of its own (a finished download). It may be the
    /// folder that is deleted, but never a part of it.
    Own,
    /// Files in it are being read or written right now: nothing around it and
    /// nothing inside it may go.
    InUse(Holder),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// May be a single file: an episode that is being played.
    pub folder: PathBuf,
    pub hold: Hold,
}

/// Lower-case parts of a path, links and short names on the way resolved.
fn parts(path: &Path) -> Vec<String> {
    resolved_or_gone(path).components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect()
}

impl Held {
    /// Whether deleting `folder` would take (or break) what is held here.
    pub fn blocks(&self, folder: &Path) -> bool {
        let (held, folder) = (parts(&self.folder), parts(folder));
        let inside = held.starts_with(&folder);
        match self.hold {
            Hold::Shared => inside,
            Hold::Own => inside && held.len() > folder.len(),
            Hold::InUse(_) => inside || folder.starts_with(&held),
        }
    }
}

type Source = Arc<dyn Fn() -> AppResult<Vec<Held>> + Send + Sync>;

#[derive(Clone, Default)]
pub struct HeldFolders {
    sources: Arc<RwLock<Vec<Source>>>,
}

impl HeldFolders {
    pub fn watch(&self, source: impl Fn() -> AppResult<Vec<Held>> + Send + Sync + 'static) {
        self.sources.write().unwrap_or_else(PoisonError::into_inner).push(Arc::new(source));
    }

    pub fn current(&self) -> AppResult<Vec<Held>> {
        // Called without the lock: a source may take its module's own locks.
        let sources = self.sources.read().unwrap_or_else(PoisonError::into_inner).clone();
        let mut all = Vec::new();
        for source in sources {
            all.extend(source()?);
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::AppError;

    fn held(folder: &str, hold: Hold) -> Held {
        Held { folder: PathBuf::from(folder), hold }
    }

    #[test]
    fn what_stands_in_the_way_depends_on_the_kind() {
        let game = Path::new(r"Q:\Games\Hades");
        assert!(held(r"q:\games\hades", Hold::Shared).blocks(game) && held(r"Q:\Games\Hades\Downloads", Hold::Shared).blocks(game));
        assert!(!held(r"Q:\Games", Hold::Shared).blocks(game), "the game lies in it, not around it");
        assert!(!held(r"Q:\Games\Hades II", Hold::Shared).blocks(game), "a neighbour");

        assert!(!held(r"Q:\Games\Hades", Hold::Own).blocks(game), "a ready game: the download is the game");
        assert!(!held(r"Q:\Games", Hold::Own).blocks(game));
        assert!(held(r"Q:\Games\Hades\repack", Hold::Own).blocks(game));

        for around in [r"Q:\Games", r"Q:\Games\Hades", r"Q:\Games\Hades\x64"] {
            for holder in [Holder::Download, Holder::Sharing, Holder::Install, Holder::Saves, Holder::Watching] {
                assert!(held(around, Hold::InUse(holder)).blocks(game), "{around}");
            }
        }
        assert!(!held(r"Q:\Games\Hades II", Hold::InUse(Holder::Download)).blocks(game));
    }

    /// A library entry whose program is gone, in a folder reached through a link.
    #[test]
    fn a_place_that_is_gone_is_still_found_inside_its_folder() -> AppResult<()> {
        let base = crate::core::test_support::scratch("held-gone")?;
        let (real, link) = (base.join("real"), base.join("link"));
        std::fs::create_dir_all(real.join("Hades"))?;
        crate::core::test_support::junction(&link, &real)?;
        let gone = |below: &str| Held { folder: link.join(below), hold: Hold::Shared };
        for game in [link.join("Hades"), real.join("Hades")] {
            assert!(gone(r"Hades\mods\tool.exe").blocks(&game));
            assert!(!gone(r"Hades II\hades.exe").blocks(&game));
        }
        std::fs::remove_dir(&link)?;
        std::fs::remove_dir_all(&base)?;
        Ok(())
    }

    #[test]
    fn every_module_is_asked_and_one_that_cannot_tell_stops_it() -> AppResult<()> {
        let holders = HeldFolders::default();
        assert!(holders.current()?.is_empty());
        holders.watch(|| Ok(vec![held(r"Q:\A", Hold::Own)]));
        holders.clone().watch(|| Ok(vec![held(r"Q:\B", Hold::InUse(Holder::Saves))]));
        assert_eq!(holders.current()?.len(), 2);
        holders.watch(|| Err(AppError::NotFound("x".into())));
        assert!(holders.current().is_err());
        Ok(())
    }
}
