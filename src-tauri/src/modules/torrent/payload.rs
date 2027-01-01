//! What a finished download is: a repack, an installer, a game ready to play,
//! archives only, a film or series, or nothing we know. Decided from the files
//! alone, never from the download's name or source, and nothing is ever run.
//!
//! # Interface
//! - [`content_of_files`]: whether a list of files is a film or series, or a copy
//!   of a film disc (`core::film_files`).
//! - [`detect`]: the kind and, for the two installer kinds, every installer to
//!   choose from (the biggest first). Blocking.
//! - [`came_packed`]: whether a download brought an installer or archives, by
//!   the files it lists, whatever its folder looks like now.
//! - [`Payload::setup`]: the installer the user picked, only if it is one of
//!   those found.
//!
//! A repack is a `setup.exe`; GOG's files are named after the game
//! (`setup_hades_1.38.exe`), one for the game and one for each extra. A
//! `setup.exe` next to the game itself that is no Inno Setup installer is the
//! game's settings tool. The walk is bounded ([`MAX_DEPTH`], [`MAX_ENTRIES`]),
//! breadth first; links are never followed.
//!
//! A film is told first and by what the torrent listed, not by what lies in
//! the folder now: a program beside it is never offered as an installer or a
//! game, also not once the episodes were deleted and only the program is left.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use super::installer::{self, SetupLocation};
use super::model::{CompletedFile, Content, PayloadKind};
use crate::core::error::{AppError, AppResult};
use crate::core::film_files::content_of;

/// `…\Game\Engine\Binaries\Win64\Game-Win64-Shipping.exe` is still seen.
const MAX_DEPTH: usize = 5;
const MAX_ENTRIES: usize = 5_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    pub kind: PayloadKind,
    /// Empty unless the kind is an installer.
    pub setups: Vec<SetupLocation>,
}

impl Payload {
    /// The installer `relative` (to `root`) names, or the first one.
    pub fn setup(self, root: &Path, relative: Option<&str>) -> AppResult<SetupLocation> {
        let wanted = |s: &SetupLocation| relative.is_none_or(|r| s.relative_to(root).eq_ignore_ascii_case(r));
        self.setups.into_iter().find(wanted).ok_or_else(|| AppError::NotFound("Kurulum dosyası".into()))
    }
}

/// `game.rar`, `game.7z`, `game.iso`, and the parts of one (`.r07`, `.z01`, `.003`).
pub fn is_archive(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    let ext = ext.to_ascii_lowercase();
    let numbered = |rest: &str, digits: usize| rest.len() == digits && rest.bytes().all(|b| b.is_ascii_digit());
    matches!(ext.as_str(), "rar" | "7z" | "zip" | "iso")
        || numbered(&ext, 3)
        || ext.strip_prefix(['r', 'z']).is_some_and(|rest| numbered(rest, 2))
}

/// [`content_of`] of what a torrent listed.
pub fn content_of_files(files: &[CompletedFile]) -> Option<Content> {
    content_of(files.iter().map(|file| (file.path.as_str(), file.bytes)))
}

/// What the walk saw.
#[derive(Default)]
struct Survey {
    /// Every file, with its path below the root as a torrent lists it.
    files: Vec<CompletedFile>,
    bytes: u64,
    /// Archives in the folder or one below: a game's own data can be `.zip` too.
    archive_bytes: u64,
    archive_dirs: HashSet<PathBuf>,
    /// Folders holding a game's program.
    game_dirs: HashSet<PathBuf>,
}

impl Survey {
    fn of(root: &Path) -> Self {
        let mut seen = Self::default();
        let mut left = MAX_ENTRIES;
        let mut open = VecDeque::from([(root.to_path_buf(), 0_usize)]);
        while let Some((dir, depth)) = open.pop_front() {
            for (path, name, meta) in installer::entries(&dir) {
                if left == 0 {
                    return seen;
                }
                left -= 1;
                if meta.is_dir() {
                    if depth < MAX_DEPTH && !installer::is_support_folder(&name) {
                        open.push_back((path, depth + 1));
                    }
                    continue;
                }
                seen.bytes = seen.bytes.saturating_add(meta.len());
                if let Ok(below) = path.strip_prefix(root) {
                    seen.files.push(CompletedFile { path: below.to_string_lossy().replace('\\', "/"), bytes: meta.len() });
                }
                if depth <= 1 && is_archive(&name) {
                    seen.archive_bytes = seen.archive_bytes.saturating_add(meta.len());
                    seen.archive_dirs.insert(dir.clone());
                } else if installer::is_game_program(&name) {
                    seen.game_dirs.insert(dir.clone());
                }
            }
        }
        seen
    }

    /// An installer that belongs to a game which is already there: below the
    /// game's program, or beside it and not made with Inno Setup.
    fn is_side_tool(&self, setup: &SetupLocation) -> bool {
        let Some(dir) = setup.setup.parent() else { return false };
        self.game_dirs.iter().any(|game| dir.starts_with(game) && (dir != game || !setup.inno))
    }

    /// Mostly archives, and no game beside them (a `Crack` folder is no game).
    fn is_packed(&self) -> bool {
        self.archive_bytes > self.bytes / 2 && self.game_dirs.is_disjoint(&self.archive_dirs)
    }
}

/// `files`: what the torrent listed; without a list the disk alone tells.
pub fn detect(root: &Path, files: &[CompletedFile]) -> Payload {
    let seen = Survey::of(root);
    let content = content_of_files(if files.is_empty() { &seen.files } else { files });
    if let Some(content) = content {
        return Payload { kind: content.into(), setups: Vec::new() };
    }
    let setups: Vec<SetupLocation> = installer::find_setups(root).into_iter().filter(|s| !seen.is_side_tool(s)).collect();
    let kind = match setups.first() {
        Some(first) if first.is_repack() => PayloadKind::Repack,
        Some(_) => PayloadKind::Installer,
        None if seen.is_packed() => PayloadKind::Archive,
        None if !seen.game_dirs.is_empty() => PayloadKind::Ready,
        None => PayloadKind::Unknown,
    };
    Payload { kind, setups }
}

/// Whether the listed `files` are an installer or mostly archives: a game in
/// their folder was installed or unpacked there, it is not the download. The
/// rules of [`detect`], without the disk; where a game's program is beside
/// them, they may be that game's own, and the answer is no. So it is for what
/// an emulator plays as it is: a disc image, a `.zip` or `.7z` in one piece.
/// A film never came packed, whatever program lies beside it.
pub fn came_packed(files: &[CompletedFile]) -> bool {
    if content_of_files(files).is_some() {
        return false;
    }
    let (mut bytes, mut archive_bytes) = (0_u64, 0_u64);
    let (mut archive_dirs, mut game_dirs, mut setup_dirs) = (HashSet::new(), HashSet::new(), HashSet::new());
    for file in files {
        let path = file.path.to_lowercase();
        let mut dirs: Vec<String> = path.split('/').map(str::to_owned).collect();
        let Some(name) = dirs.pop() else { continue };
        if dirs.iter().any(|dir| installer::is_support_folder(dir)) {
            continue;
        }
        bytes = bytes.saturating_add(file.bytes);
        let playable = [".iso", ".zip", ".7z"].iter().any(|ext| name.ends_with(ext));
        if dirs.len() <= 1 && is_archive(&name) && !playable {
            archive_bytes = archive_bytes.saturating_add(file.bytes);
            archive_dirs.insert(dirs);
        } else if installer::is_installer_name(&name) {
            setup_dirs.insert(dirs);
        } else if installer::is_game_program(&name) {
            game_dirs.insert(dirs);
        }
    }
    let is_side_tool = |setup: &[String]| game_dirs.iter().any(|game| setup.starts_with(game));
    setup_dirs.iter().any(|setup| !is_side_tool(setup)) || (archive_bytes > bytes / 2 && game_dirs.is_disjoint(&archive_dirs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_download_brought_is_told_by_its_list() {
        let packed = |files: &[(&str, u64)]| came_packed(&files.iter().map(|(path, bytes)| CompletedFile { path: (*path).into(), bytes: *bytes }).collect::<Vec<_>>());
        for files in [
            &[("hades.rar", 50), ("hades.r00", 50), ("read.nfo", 1)][..],
            &[("Hades/hades.rar", 50), ("Crack/hades.exe", 1)],
            &[("hades.7z.001", 50), ("hades.7z.002", 50)],
            &[("setup.exe", 1), ("fg-01.bin", 90), ("MD5/QuickSFV.exe", 1)],
            &[("Hades [DODI]/Setup.exe", 1), ("Hades [DODI]/data1.doi", 90)],
            &[("setup_hades_1.38.exe", 90)],
        ] {
            assert!(packed(files), "{files:?}");
        }
        for files in [
            &[("Hades.exe", 1), ("data.zip", 90)][..],
            &[("x64/Hades.exe", 1), ("a.pak", 90)],
            &[("Hades.exe", 1), ("setup.exe", 1), ("a.pak", 90)],
            &[("a.pak", 90), ("_Redist/setup.exe", 1)],
            &[("Hades.exe", 1), ("a.pak", 90), ("extras/bonus.rar", 5)],
            &[("Shadow of the Colossus.iso", 90)],
            &[("Pokemon Emerald.zip", 90)],
            &[("Show S01E01.mkv", 90), ("setup.exe", 1)],
            &[],
        ] {
            assert!(!packed(files), "{files:?}");
        }
    }
    use crate::core::test_support::scratch;

    const INNO: &str = "MZ <assemblyIdentity name=\"JR.Inno.Setup\">";

    #[test]
    fn a_film_stays_one_when_its_episodes_are_gone() -> AppResult<()> {
        let root = scratch("payload-film")?;
        std::fs::write(root.join("setup.exe"), INNO)?;
        let listed = [("Show.S01E01.mkv", 900), ("setup.exe", 1)].map(|(path, bytes)| CompletedFile { path: path.into(), bytes });
        let found = detect(&root, &listed);
        assert_eq!((found.kind, found.setups.len()), (PayloadKind::Video, 0), "only the program is left: still nothing to install");
        assert_eq!(detect(&root, &[]).kind, PayloadKind::Repack, "without a list the folder alone tells");
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn downloads_are_told_apart_by_their_files() -> AppResult<()> {
        use PayloadKind::{Archive, Disc, Installer, Ready, Repack, Unknown, Video};
        // (case, files as (path, contents), kind, the installer proposed)
        type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], PayloadKind, Option<&'a str>);
        let big = "x".repeat(400);
        let big = big.as_str();
        let cases: &[Case<'_>] = &[
            ("fitgirl", &[("setup.exe", INNO), ("fg-01.bin", big), ("MD5/QuickSFV.exe", "")], Repack, Some("setup.exe")),
            ("dodi", &[("Game [DODI Repack]/Setup.exe", INNO), ("Game [DODI Repack]/data1.doi", big)], Repack, Some(r"Game [DODI Repack]\Setup.exe")),
            ("another maker's setup", &[("setup.exe", "MZ"), ("data.cab", big)], Repack, Some("setup.exe")),
            (
                "gog with an extra",
                &[("setup_hades_soundtrack_1.0.exe", INNO), ("setup_hades_1.38.exe", INNO), ("setup_hades_1.38-1.bin", big)],
                Installer,
                Some("setup_hades_1.38.exe"),
            ),
            ("ready", &[("Hades/Hades.exe", "MZ"), ("Hades/Content/a.pak", big), ("Hades/_CommonRedist/vc_redist.x64.exe", big)], Ready, None),
            ("unreal", &[("Game/Engine/Binaries/Win64/Game-Win64-Shipping.exe", "MZ"), ("Game/a.pak", big)], Ready, None),
            ("settings tool", &[("Game.exe", "MZ"), ("setup.exe", "MZ"), ("data.pak", big)], Ready, None),
            ("bundled installer", &[("Game.exe", "MZ"), ("Extras/setup.exe", INNO), ("unins000.exe", "MZ")], Ready, None),
            ("own zip data", &[("Game.exe", "MZ"), ("assets.zip", big)], Ready, None),
            ("rar parts", &[("g.rar", big), ("g.r00", big), ("g.nfo", "x")], Archive, None),
            ("disc image with a crack", &[("game.iso", big), ("Crack/game.exe", "MZ")], Archive, None),
            ("runtimes only", &[("_CommonRedist/setup.exe", INNO), ("dxsetup.exe", "MZ")], Unknown, None),
            ("video", &[("film.mkv", big)], Video, None),
            ("video with an installer", &[("film.mkv", big), ("setup.exe", INNO)], Video, None),
            ("video with a program", &[("film.mkv/film.mkv", big), ("player.exe", "MZ")], Video, None),
            ("disc copy", &[("Film/BDMV/STREAM/00001.m2ts", big), ("Film/BDMV/index.bdmv", "x")], Disc, None),
        ];
        for (case, files, kind, proposed) in cases {
            let root = scratch("payload")?;
            for (path, contents) in *files {
                let path = root.join(path.replace('/', "\\"));
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                std::fs::write(path, contents)?;
            }
            let found = detect(&root, &[]);
            assert_eq!(found.kind, *kind, "{case}");
            assert_eq!(found.setups.first().map(|s| s.relative_to(&root)).as_deref(), *proposed, "{case}");
            if *kind == Installer {
                assert_eq!(found.setups.len(), 2, "{case}");
                assert!(found.clone().setup(&root, Some("setup_hades_soundtrack_1.0.exe")).is_ok());
                assert!(found.setup(&root, Some(r"..\evil.exe")).is_err(), "only what was found");
            }
            std::fs::remove_dir_all(root)?;
        }
        Ok(())
    }
}
