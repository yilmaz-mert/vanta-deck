//! What a finished download is: a repack, an installer, a game ready to play,
//! archives only, or nothing we know. Decided from the files alone, never from
//! the download's name or source, and nothing is ever run.
//!
//! # Interface
//! - [`detect`]: the kind and, for the two installer kinds, every installer to
//!   choose from (the biggest first). Blocking.
//! - [`Payload::setup`]: the installer the user picked, only if it is one of
//!   those found.
//!
//! A repack is a `setup.exe`; GOG's files are named after the game
//! (`setup_hades_1.38.exe`), one for the game and one for each extra. A
//! `setup.exe` next to the game itself that is no Inno Setup installer is the
//! game's settings tool. The walk is bounded ([`MAX_DEPTH`], [`MAX_ENTRIES`]),
//! breadth first; links are never followed.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use super::installer::{self, SetupLocation};
use super::model::PayloadKind;
use crate::core::error::{AppError, AppResult};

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
fn is_archive(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    let ext = ext.to_ascii_lowercase();
    let numbered = |rest: &str, digits: usize| rest.len() == digits && rest.bytes().all(|b| b.is_ascii_digit());
    matches!(ext.as_str(), "rar" | "7z" | "zip" | "iso")
        || numbered(&ext, 3)
        || ext.strip_prefix(['r', 'z']).is_some_and(|rest| numbered(rest, 2))
}

/// What the walk saw.
#[derive(Default)]
struct Survey {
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

pub fn detect(root: &Path) -> Payload {
    let seen = Survey::of(root);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::scratch;

    const INNO: &str = "MZ <assemblyIdentity name=\"JR.Inno.Setup\">";

    #[test]
    fn downloads_are_told_apart_by_their_files() -> AppResult<()> {
        use PayloadKind::{Archive, Installer, Ready, Repack, Unknown};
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
            ("video", &[("film.mkv", big)], Unknown, None),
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
            let found = detect(&root);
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
