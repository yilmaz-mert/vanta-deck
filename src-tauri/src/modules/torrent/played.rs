//! Whether the library plays a game out of a download's own folder: the
//! downloaded files are that game then, and deleting them is the library's
//! business (it asks its own questions), never a download's.
//!
//! # Interface
//! - [`LibraryGames::of`]: where the library's games really are. Blocking.
//! - [`LibraryGames::live_in`]: whether one of them lives in a download.
//! - [`LibraryGames::installed_in`]: whether one of them is in an install's folder.
//! - [`LibraryGames::ensure_none_in`]: the same question before a deletion.
//! - [`ensure_unshared`]: whether another download of the list has its files
//!   in the same place: they are not this one's to delete either.
//! - [`ensure_unused`]: whether another module uses one of its files right now
//!   (`core::held_folders`); [`other_user`]: which uses those are;
//!   [`ensure_not_watched`]: only whether a film is open from it.
//!
//! Every deletion of downloaded files passes here. Paths are compared as the
//! folders they really are (links, short names, case).

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use super::model::{CompletedFile, PayloadKind};
use super::repo::LibraryGame;
use super::{installer, payload};
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::folder_move::{drive_is_there, resolved_or_gone};
use crate::core::held_folders::{Held, Hold, Holder};

/// The parts of the place `path` really is, comparable.
pub fn parts(path: &Path) -> Vec<String> {
    let path = resolved_or_gone(path);
    path.components().filter(|c| !matches!(c, Component::CurDir)).map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect()
}

/// The parts of a listed file's path in its download, comparable.
fn listed_parts(file: &CompletedFile) -> Vec<String> {
    file.path.split('/').map(str::to_lowercase).collect()
}

/// Whether the files a download brought into `home` (parts below its folder)
/// are what the game there is played from. A game put right where its setup
/// files or archives lie shares the folder with them: then only a game's
/// program among the files tells.
fn is_brought(home: &[String], files: &[Vec<String>]) -> bool {
    let inside = files.iter().filter(|file| file.len() > home.len() && file.starts_with(home));
    // Each with its folders below `home`; what is in a runtime's folder says nothing.
    let names = inside.clone().filter_map(|file| file[home.len()..].split_last()).filter(|(_, dirs)| !dirs.iter().any(|dir| installer::is_support_folder(dir)));
    if names.clone().any(|(name, _)| installer::is_installer_name(name) || payload::is_archive(name)) {
        return names.into_iter().any(|(name, _)| installer::is_game_program(name));
    }
    inside.count() > 0
}

/// Whether deleting `files` of the download in `root` touches `place`: it is
/// the download's folder, or one of the files is it or lies in it.
fn touches(root: &[String], files: &[CompletedFile], place: &[String]) -> bool {
    place.strip_prefix(root).is_some_and(|below| below.is_empty() || files.iter().any(|file| listed_parts(file).starts_with(below)))
}

/// Refuses when one of `others` (the folders of the other downloads) is where
/// `files` of the download in `folder` lie: deleting them would take the
/// other's. Blocking.
pub fn ensure_unshared(folder: &Path, files: &[CompletedFile], others: &[PathBuf]) -> AppResult<()> {
    let root = parts(folder);
    if !others.iter().any(|other| touches(&root, files, &parts(other))) {
        return Ok(());
    }
    Err(AppError::InvalidCoded {
        message: "Listedeki başka bir indirme de bu klasörü kullanıyor; hiçbir şey silinmedi".into(),
        code: ErrorCode::new("torrent.sharedFolder"),
    })
}

const WATCHING: &str = "torrent.inUseWatching";

/// The code of the refusal when a folder is used this way by another module.
/// `None`: this module's own uses, which it tells apart itself
/// ([`ensure_unshared`], `Torrents::ensure_idle`); asked here, a download would
/// stand in its own way. No `_` on purpose: a new kind of use has to be decided.
pub fn other_user(hold: Hold) -> Option<&'static str> {
    match hold {
        Hold::Shared | Hold::Own | Hold::InUse(Holder::Download | Holder::Sharing | Holder::Install) => None,
        Hold::InUse(Holder::Saves) => Some("torrent.inUseSaves"),
        Hold::InUse(Holder::Watching) => Some(WATCHING),
    }
}

/// Refuses while another module (`held`) uses one of `files` of the download
/// in `folder`, the folder itself or one around it. Asked file by file: a game
/// installed below its own setup files is not touched when those go. Blocking.
pub fn ensure_unused(folder: &Path, files: &[CompletedFile], held: &[Held]) -> AppResult<()> {
    let root = parts(folder);
    let used = held.iter().filter_map(|held| Some((other_user(held.hold)?, parts(&held.folder)))).find(|(_, place)| root.starts_with(place) || touches(&root, files, place));
    let Some((code, _)) = used else { return Ok(()) };
    let message = if code == WATCHING {
        "Bu indirmedeki bir video şu an oynatıcıda açık; hiçbir şey silinmedi. Oynatıcıyı kapatıp yeniden dene"
    } else {
        "Bu klasördeki oyunun kayıtları şu an yedekleniyor ya da geri yükleniyor; hiçbir şey silinmedi. Birazdan yeniden dene"
    };
    Err(AppError::InvalidCoded { message: message.into(), code: ErrorCode::new(code) })
}

/// The same for a film alone: taken out of the list, a download that runs
/// never brings the rest of one that is watched. Blocking.
pub fn ensure_not_watched(folder: &Path, files: &[CompletedFile], held: &[Held]) -> AppResult<()> {
    let watched: Vec<Held> = held.iter().filter(|held| held.hold == Hold::InUse(Holder::Watching)).cloned().collect();
    ensure_unused(folder, files, &watched)
}

pub struct LibraryGames {
    /// Folders and programs.
    places: HashSet<Vec<String>>,
    /// The folders, and the ones the programs lie in.
    homes: HashSet<Vec<String>>,
    /// The programs' file names: only a downloaded file of that name is worth resolving.
    program_names: HashSet<String>,
}

impl LibraryGames {
    /// A game set aside counts only while its program is there: the library
    /// takes it back then. Without it there is no game to protect, and no
    /// page of it to send the user to.
    pub fn of(games: &[LibraryGame]) -> Self {
        let (mut places, mut homes, mut program_names) = (HashSet::new(), HashSet::new(), HashSet::new());
        for game in games {
            let path = Path::new(&game.program);
            // A drive that cannot answer is no proof that it is gone.
            if game.aside && matches!(path.try_exists(), Ok(false)) && drive_is_there(path) {
                continue;
            }
            let (program, folder) = (parts(path), parts(Path::new(&game.folder)));
            program_names.extend(program.last().cloned());
            homes.extend(program.split_last().map(|(_, home)| home.to_vec()).into_iter().chain([folder.clone()]));
            places.extend([program, folder]);
        }
        Self { places, homes, program_names }
    }

    /// Whether a game's program is one of the download's own `files` in
    /// `folder`, or those files are what is in its folder (it may start with a
    /// program of the user's: a mod loader), or — with neither an installer
    /// nor archives in it or among its files — a game lies anywhere in the
    /// folder. A game installed or unpacked among its own setup files is not in
    /// the way: only the listed files go, and none of them is the game's. The
    /// folder alone does not tell those apart: with the game in it, it looks
    /// like a ready one.
    pub fn live_in(&self, folder: &Path, files: &[CompletedFile], kind: PayloadKind) -> bool {
        let is_the_game = match kind {
            // A film too: a game that lies in its folder was not put there by it.
            PayloadKind::Ready | PayloadKind::Unknown | PayloadKind::Video | PayloadKind::Disc => !payload::came_packed(files),
            PayloadKind::Repack | PayloadKind::Installer | PayloadKind::Archive => false,
        };
        let root = parts(folder);
        let name_of = |file: &CompletedFile| file.path.rsplit('/').next().unwrap_or_default().to_lowercase();
        (is_the_game && self.places.iter().any(|place| place.starts_with(&root)))
            || files.iter().any(|file| self.program_names.contains(&name_of(file)) && self.places.contains(&parts(&folder.join(&file.path))))
            || {
                let mut below = self.homes.iter().filter_map(|home| home.strip_prefix(root.as_slice())).peekable();
                let files: Vec<Vec<String>> = if below.peek().is_some() { files.iter().map(listed_parts).collect() } else { Vec::new() };
                below.any(|home| is_brought(home, &files))
            }
    }

    /// Whether a library game is installed in `folder`: right there, or with
    /// `below` anywhere under it.
    pub fn installed_in(&self, folder: &Path, below: bool) -> bool {
        let root = parts(folder);
        self.places.iter().any(|place| *place == root || (below && place.starts_with(&root)))
    }

    pub fn ensure_none_in(&self, folder: &Path, files: &[CompletedFile], kind: PayloadKind) -> AppResult<()> {
        if !self.live_in(folder, files, kind) {
            return Ok(());
        }
        Err(AppError::InvalidCoded {
            message: "Kütüphanedeki bir oyun bu indirmenin klasöründen çalışıyor; hiçbir şey silinmedi. Oyun kütüphanedeki sayfasından silinir".into(),
            code: ErrorCode::new("torrent.holdsGame"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::{junction, scratch};

    fn game(folder: &str, program: &str) -> LibraryGame {
        LibraryGame { id: "h".into(), title: "Hades".into(), folder: folder.into(), program: program.into(), aside: false }
    }

    fn files(paths: &[&str]) -> Vec<CompletedFile> {
        paths.iter().map(|path| CompletedFile { path: (*path).into(), bytes: 1 }).collect()
    }

    #[test]
    fn a_download_the_library_plays_from_is_told_from_setup_files() {
        use PayloadKind::{Archive, Installer, Ready, Repack, Unknown};
        let folder = Path::new(r"Q:\Downloads\Hades");
        let lives = |of: LibraryGame, own: &[&str], kind: PayloadKind| LibraryGames::of(&[of]).live_in(folder, &files(own), kind);
        let ready = || game(r"Q:\Downloads\Hades", r"q:\downloads\HADES\x64\Hades.exe");

        assert!(lives(ready(), &["x64/hades.exe", "a.pak"], Ready), "scanned where it was downloaded");
        assert!(lives(ready(), &["x64/hades.exe", "setup.exe"], Repack), "its program was downloaded, whatever else is there");
        assert!(lives(game(r"Q:\Downloads", r"Q:\Downloads\Hades\x64\Hades.exe"), &["x64/Hades.exe"], Archive), "the folder around it was scanned");
        assert!(lives(game(r"Q:\Downloads\Hades", r"Q:\Downloads\Hades\start.exe"), &["x64/hades.exe"], Ready), "started with a program of the user's");
        assert!(lives(ready(), &["a.pak"], Unknown), "its program is not among the files any more");

        for kind in [Repack, Installer, Archive] {
            let below = game(r"Q:\Downloads\Hades\Game", r"Q:\Downloads\Hades\Game\Hades.exe");
            assert!(!lives(below, &["setup.exe", "fg-01.bin"], kind), "installed below its own setup files: {kind:?}");

            let loader = |folder: &str| game(folder, r"Q:\Downloads\Hades\Game\skse64_loader.exe");
            let brought = ["setup.exe", "Game/SkyrimSE.exe", "Game/Data/a.bsa"];
            for folder in [r"Q:\Downloads\Hades\Game", r"Q:\Downloads\Hades", r"Q:\Downloads"] {
                assert!(lives(loader(folder), &brought, kind), "started with a mod loader below an installer: {kind:?}, {folder}");
            }
            assert!(lives(loader(r"Q:\Downloads\Hades\Game"), &["setup.exe", "Game/Data/a.bsa"], kind), "its data alone: {kind:?}");
            let beside = || game(r"Q:\Downloads\Hades", r"Q:\Downloads\Hades\loader.exe");
            assert!(lives(beside(), &["setup.exe", "Hades.exe", "a.pak"], kind), "beside the installer: {kind:?}");
            assert!(!lives(beside(), &["setup.exe", "fg-01.bin", "MD5/QuickSFV.exe", "_Redist/tool.exe"], kind), "installed right among its own setup files: {kind:?}");
            assert!(!lives(beside(), &["hades.rar", "hades.r00", "read.nfo"], kind), "unpacked beside its own archives: {kind:?}");
            let nested = game(r"Q:\Downloads\Hades\Hades [DODI]\Game", r"Q:\Downloads\Hades\Hades [DODI]\Game\bin\Hades.exe");
            assert!(!lives(nested, &["Hades [DODI]/Setup.exe", "Hades [DODI]/data1.doi"], kind), "the setup files lie deeper themselves: {kind:?}");
        }
        assert!(!lives(game(r"Q:\Downloads\Hades II", r"Q:\Downloads\Hades II\Hades.exe"), &["Hades.exe"], Ready), "a neighbour");
        assert!(!lives(game(r"Q:\Downloads", r"Q:\Downloads\tool.exe"), &["Hades.exe"], Ready), "the game lies around it, not in it");
        assert!(!lives(game("", ""), &["Hades.exe"], Ready));
        assert!(!LibraryGames::of(&[]).live_in(folder, &files(&["Hades.exe"]), Ready));
    }

    #[test]
    fn a_folder_two_downloads_use_belongs_to_neither() {
        let own = files(&["setup.exe", "Game/a.pak"]);
        let shared = |other: &str| {
            let refused = ensure_unshared(Path::new(r"Q:\Downloads\Hades"), &own, &[r"Q:\Downloads\Celeste".into(), other.into()]);
            refused.err().and_then(|err| err.code()).map(|code| code.code)
        };
        assert_eq!(shared(r"q:\downloads\HADES\").as_deref(), Some("torrent.sharedFolder"));
        assert_eq!(shared(r"Q:\Downloads\Hades\game").as_deref(), Some("torrent.sharedFolder"), "a part of it, with files of this one");
        assert_eq!(shared(r"Q:\Downloads\Hades\Other"), None, "none of the files is in it");
        assert_eq!(shared(r"Q:\Downloads\Hades (2)"), None);
        assert_eq!(shared(r"Q:\Downloads"), None, "the folder around it");
    }

    #[test]
    fn a_file_another_module_uses_keeps_its_download() {
        let own = files(&["S01/E01.mkv", "S01/E02.mkv"]);
        let refused = |place: &str, hold: Hold| {
            let held = [Held { folder: r"Q:\Elsewhere".into(), hold }, Held { folder: place.into(), hold }];
            ensure_unused(Path::new(r"Q:\Downloads\Show"), &own, &held).err().and_then(|err| err.code()).map(|code| code.code)
        };
        let saves = Hold::InUse(Holder::Saves);
        for place in [r"q:\downloads\SHOW\s01\e01.mkv", r"Q:\Downloads\Show\S01", r"Q:\Downloads\Show", r"Q:\Downloads"] {
            assert_eq!(refused(place, saves).as_deref(), Some("torrent.inUseSaves"), "{place}");
        }
        for place in [r"Q:\Downloads\Show\Game", r"Q:\Downloads\Show\S01\E01.tr.srt", r"Q:\Downloads\Show 2"] {
            assert_eq!(refused(place, saves), None, "{place}: none of its files");
        }
        let watching = Hold::InUse(Holder::Watching);
        assert_eq!(refused(r"Q:\Downloads\Show\S01\E02.mkv", watching).as_deref(), Some("torrent.inUseWatching"));
        let only_watched = |hold| ensure_not_watched(Path::new(r"Q:\Downloads\Show"), &own, &[Held { folder: r"Q:\Downloads\Show\S01\E02.mkv".into(), hold }]).is_err();
        assert!(only_watched(watching) && !only_watched(Hold::InUse(Holder::Saves)), "nothing is deleted there");
        assert_eq!(refused(r"Q:\Downloads\Show 2\S01\E02.mkv", watching), None, "the same episode of another download");
        for hold in [Hold::Shared, Hold::Own, Hold::InUse(Holder::Download), Hold::InUse(Holder::Sharing), Hold::InUse(Holder::Install)] {
            assert_eq!(refused(r"Q:\Downloads\Show", hold), None, "{hold:?}: its own");
        }
    }

    #[test]
    fn a_game_in_a_films_folder_is_protected() {
        let below = [game(r"Q:\Downloads\Show\Hades", r"Q:\Downloads\Show\Hades\Hades.exe")];
        for kind in [PayloadKind::Video, PayloadKind::Disc] {
            assert!(LibraryGames::of(&below).live_in(Path::new(r"Q:\Downloads\Show"), &files(&["E01.mkv", "E02.mkv", "setup.exe"]), kind), "{kind:?}");
        }
    }

    #[test]
    fn a_game_is_found_through_a_link_and_one_set_aside_only_with_its_program() -> AppResult<()> {
        let base = scratch("played")?;
        let (real, link) = (base.join("real"), base.join("link"));
        std::fs::create_dir_all(real.join("Hades"))?;
        std::fs::write(real.join("Hades").join("hades.exe"), b"x")?;
        junction(&link, &real)?;
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let through = link.join("Hades");
        let known = |aside: bool| [LibraryGame { id: "h".into(), title: "Hades".into(), folder: text(&through), program: text(&through.join("hades.exe")), aside }];
        let own = files(&["hades.exe"]);
        let lives = |aside: bool, kind: PayloadKind| LibraryGames::of(&known(aside)).live_in(&real.join("Hades"), &own, kind);

        assert!(lives(false, PayloadKind::Ready) && lives(false, PayloadKind::Repack));
        assert!(lives(true, PayloadKind::Ready), "set aside, but its program is there: it comes back");
        std::fs::remove_file(real.join("Hades").join("hades.exe"))?;
        assert!(!lives(true, PayloadKind::Unknown), "set aside and gone");
        assert!(lives(false, PayloadKind::Unknown), "still in the library");

        std::fs::remove_dir(&link)?;
        std::fs::remove_dir_all(&base)?;
        Ok(())
    }
}
