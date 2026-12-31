//! A film or series that is on the PC already goes into the film folder
//! ("Başka klasörden al"): which folder may be taken, and where it goes.
//!
//! # Interface
//! - [`route`]: checks the picked folder and gives both ends of the move, or
//!   refuses. Nothing is changed. Blocking. The move itself is
//!   `core::folder_move`, started by the service.
//!
//! The whole folder goes, with everything in it. So it must hold a film, be
//! nobody else's (a personal folder, a game, a part of a download) and not be
//! in use. A finished download in it goes along: its card follows.

use std::path::{Component, Path, PathBuf};

use super::model::PayloadKind;
use super::paths::{self, Forbidden};
use super::payload;
use super::played::{LibraryGames, parts};
use super::repo::LibraryGame;
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::fence::Fence;
use crate::core::folder_move::{MoveError, Route, io_failed, resolved, resolved_or_gone};
use crate::core::held_folders::{Held, Hold};
use crate::core::links::is_link;

/// What else is on this PC.
pub struct Around<'a> {
    pub fence: &'a Fence,
    pub forbidden: &'a Forbidden,
    pub games: &'a [LibraryGame],
    /// The folders of the downloads in the list.
    pub listed: &'a [PathBuf],
    pub held: &'a [Held],
}

fn refused(message: &str, code: &'static str) -> AppError {
    AppError::InvalidCoded { message: message.into(), code: ErrorCode::new(code) }
}

/// From the folder the user picked to a new one of the same name in `films`.
pub fn route(picked: &str, films: &Path, around: &Around<'_>) -> AppResult<Route> {
    let picked = PathBuf::from(picked.trim());
    if !picked.is_absolute() || picked.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(MoveError::SourceMissing.into());
    }
    let meta = std::fs::symlink_metadata(&picked).map_err(|_| MoveError::SourceMissing)?;
    if is_link(&meta) {
        return Err(MoveError::SourceLink.into());
    }
    if !meta.is_dir() {
        return Err(MoveError::SourceMissing.into());
    }
    let source = resolved(&picked).map_err(|err| io_failed(&err))?;
    let (from, to) = (parts(&source), parts(films));
    if from.starts_with(&to) {
        return Err(MoveError::SameFolder.into());
    }
    let Some(name) = source.file_name().map(|name| name.to_string_lossy().into_owned()) else {
        return Err(MoveError::SourceShared.into());
    };
    if around.fence.guards(&source) || paths::is_forbidden(&source, around.forbidden, resolved_or_gone) {
        return Err(MoveError::SourceShared.into());
    }
    if to.starts_with(&from) {
        return Err(MoveError::Overlap.into());
    }
    if LibraryGames::of(around.games).installed_in(&source, true) {
        return Err(MoveError::SharedWithGame.into());
    }
    // A game started from the desktop does not make all of the desktop its own.
    let homes = around.games.iter().filter(|game| !game.aside).map(|game| Path::new(&game.folder));
    if homes.filter(|home| home.file_name().is_some() && from.starts_with(&parts(home))).any(|home| !around.fence.guards(home)) {
        return Err(MoveError::InsideOtherGame.into());
    }
    if around.listed.iter().map(|folder| parts(folder)).any(|folder| from.len() > folder.len() && from.starts_with(&folder)) {
        return Err(refused("Bu klasör İndirmeler'deki bir indirmenin parçası; o indirmenin klasörünü seç", "torrent.partOfDownload"));
    }
    let blocked = |place: &Path, hold: fn(Hold) -> bool| around.held.iter().any(|held| hold(held.hold) && held.blocks(place));
    if blocked(&source, |hold| hold == Hold::Shared) {
        return Err(MoveError::SourceShared.into());
    }
    if blocked(&source, |hold| matches!(hold, Hold::InUse(_))) {
        return Err(MoveError::InUse.into());
    }
    // Last: it reads the whole folder.
    if !matches!(payload::detect(&source, &[]).kind, PayloadKind::Video | PayloadKind::Disc) {
        return Err(refused("Bu klasörde film ya da dizi bulunamadı", "torrent.notFilm"));
    }
    let dest = paths::unique_folder(films, &name, around.listed)?;
    Ok(Route { source, dest })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::held_folders::Holder;
    use crate::core::test_support::{junction, scratch};

    /// `<base>\desk\Show.S01E02.mkv\…` beside a game, and an empty `<base>\films`.
    struct Bench {
        base: PathBuf,
        desk: PathBuf,
        show: PathBuf,
        films: PathBuf,
        fence: Fence,
        forbidden: Forbidden,
        games: Vec<LibraryGame>,
        listed: Vec<PathBuf>,
        held: Vec<Held>,
    }

    impl Bench {
        fn new(name: &str) -> AppResult<Self> {
            let base = resolved(&scratch(name)?)?;
            let (desk, films) = (base.join("desk"), base.join("films"));
            let show = desk.join("Show.S01E02.mkv");
            std::fs::create_dir_all(&show)?;
            std::fs::create_dir_all(&films)?;
            std::fs::write(show.join("Show.S01E02.mkv"), vec![7_u8; 4_000])?;
            std::fs::write(show.join("Show.S01E02.tr.srt"), b"1")?;
            let fence = Fence { personal: vec![desk.clone()], ..Fence::default() };
            Ok(Self { base, desk, show, films, fence, forbidden: Forbidden::default(), games: vec![], listed: vec![], held: vec![] })
        }

        fn route(&self, picked: &Path) -> AppResult<Route> {
            let around = Around { fence: &self.fence, forbidden: &self.forbidden, games: &self.games, listed: &self.listed, held: &self.held };
            route(&picked.to_string_lossy(), &self.films, &around)
        }

        fn refusal(&self, picked: &Path) -> String {
            match self.route(picked) {
                Err(AppError::InvalidCoded { code, .. }) => code.code,
                other => format!("{other:?}"),
            }
        }

        fn game(&mut self, folder: &Path) {
            let folder = folder.to_string_lossy().into_owned();
            self.games = vec![LibraryGame { id: "g".into(), title: "G".into(), program: format!(r"{folder}\g.exe"), folder, aside: false }];
        }
    }

    #[test]
    fn an_episode_on_the_desktop_goes_into_a_folder_of_its_own_name() -> AppResult<()> {
        let mut bench = Bench::new("film-take")?;
        let to = |name: &str| Route { source: bench.show.clone(), dest: bench.films.join(name) };
        assert_eq!(bench.route(&bench.show)?, to("Show.S01E02.mkv"));
        std::fs::create_dir(bench.films.join("Show.S01E02.mkv"))?;
        let numbered = to("Show.S01E02.mkv (2)");
        assert_eq!(bench.route(&bench.show)?, numbered, "nothing is written over");
        // A finished download there goes along, and so does a game's exe beside it.
        bench.listed = vec![bench.show.clone()];
        bench.held = vec![Held { folder: bench.show.clone(), hold: Hold::Own }];
        bench.game(&bench.desk.clone());
        assert_eq!(bench.route(&bench.show)?, numbered);
        std::fs::remove_dir_all(&bench.base)?;
        Ok(())
    }

    #[test]
    fn a_folder_that_is_not_a_films_own_is_refused() -> AppResult<()> {
        let mut bench = Bench::new("film-refuse")?;
        let (show, desk, films) = (bench.show.clone(), bench.desk.clone(), bench.films.clone());
        for missing in [desk.join("nope"), show.join("Show.S01E02.mkv"), PathBuf::from("Show"), show.join("..")] {
            assert_eq!(bench.refusal(&missing), "move.sourceMissing", "{}", missing.display());
        }
        let link = desk.join("link");
        junction(&link, &show)?;
        assert_eq!(bench.refusal(&link), "move.sourceLink");
        std::fs::remove_dir(&link)?;
        assert_eq!(bench.refusal(&desk), "move.sourceShared", "the desktop itself");
        assert_eq!(bench.refusal(&films), "move.sameFolder");
        std::fs::create_dir(films.join("Film"))?;
        assert_eq!(bench.refusal(&films.join("Film")), "move.sameFolder");
        bench.fence = Fence::default();
        assert_eq!(bench.refusal(&bench.base), "move.overlap");
        bench.forbidden = Forbidden { trees: vec![desk.clone()], exactly: vec![] };
        assert_eq!(bench.refusal(&show), "move.sourceShared", "a system folder");
        bench.forbidden = Forbidden::default();

        bench.listed = vec![desk.clone()];
        assert_eq!(bench.refusal(&show), "torrent.partOfDownload");
        bench.listed = vec![];
        bench.game(&show);
        assert_eq!(bench.refusal(&show), "move.sharedWithGame");
        bench.game(&desk);
        assert_eq!(bench.refusal(&show), "move.insideOtherGame", "a game's own videos");
        bench.games = vec![];
        for (hold, code) in [(Hold::Shared, "move.sourceShared"), (Hold::InUse(Holder::Sharing), "move.inUse")] {
            bench.held = vec![Held { folder: show.clone(), hold }];
            assert_eq!(bench.refusal(&show), code);
        }
        bench.held = vec![];
        std::fs::write(show.join("setup.exe"), vec![0_u8; 9_000])?;
        assert_eq!(bench.refusal(&show), "torrent.notFilm");
        std::fs::remove_dir_all(&bench.base)?;
        Ok(())
    }
}
