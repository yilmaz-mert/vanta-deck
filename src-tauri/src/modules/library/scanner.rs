//! Finds games under a folder and guesses which `.exe` starts each one.
//!
//! # Interface
//! - [`scan`] walks a root (depth- and entry-limited, symlinks/junctions
//!   skipped) and returns one [`ScanCandidate`] per game folder, with its exe
//!   options best-first. Nothing is written anywhere: the caller shows the
//!   preview and imports what the user confirms.
//! - Layout rules: if the root itself holds a plausible game exe, the root is
//!   one game; otherwise every immediate sub-folder is one game. A Steam
//!   library root (`…/steamapps/common`) is entered automatically.
//! - Ranking ([`rank_exes`]) is pure: noise (installers, redistributables,
//!   crash handlers, anti-cheat, updaters…) is dropped; the rest is scored by
//!   name similarity to the folder, closeness to the folder root and size.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// How deep inside one game folder an exe may sit (`Game/Binaries/Win64/x.exe` = 3).
const MAX_EXE_DEPTH: usize = 4;
/// Directory entries visited per game folder before giving up on it.
const MAX_ENTRIES_PER_GAME: usize = 4_000;
/// Exe options offered per game in the preview dropdown.
const MAX_OPTIONS: usize = 8;

/// Folder names never descended into: they only hold installers and runtimes.
const SKIPPED_DIRS: &[&str] = &[
    "_commonredist",
    "commonredist",
    "redist",
    "redistributable",
    "redistributables",
    "_redist",
    "directx",
    "vcredist",
    "dotnet",
    "prereq",
    "prerequisites",
    "__installer",
    "installer",
    "installers",
    "support",
    "easyanticheat",
    "battleye",
    "crashpad",
    "crashreportclient",
    "$recycle.bin",
    "system volume information",
];

/// File-stem prefixes of executables that are never the game.
const NOISE_PREFIXES: &[&str] = &[
    "unins",
    "setup",
    "vcredist",
    "vc_redist",
    "dxsetup",
    "dxwebsetup",
    "ueprereq",
    "easyanticheat",
    "battleye",
    "beservice",
    "dotnet",
    "ndp",
    "oalinst",
    "physx",
    "install",
    "touchup",
    "cleanup",
];

/// Substrings of file stems that mark tooling rather than the game.
const NOISE_PARTS: &[&str] = &[
    "crash",
    "redist",
    "helper",
    "updater",
    "uninstall",
    "unitycrashhandler",
    "cefprocess",
    "webhelper",
    "errorreporter",
    "bugreport",
    "quicksfv",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExeOption {
    pub path: String,
    /// Path relative to the game folder, for display.
    pub relative: String,
    pub size_bytes: u64,
    pub score: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanCandidate {
    pub title: String,
    pub install_dir: String,
    /// Best first; never empty.
    pub exe_options: Vec<ExeOption>,
    /// The best exe is already in the library.
    pub already_added: bool,
}

/// One executable found inside a game folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExeFile {
    pub path: PathBuf,
    /// Folders between the game folder and the exe (0 = directly inside).
    pub depth: usize,
    pub size: u64,
}

/// `true` when the exe is an installer, runtime, crash handler, anti-cheat
/// or updater — never offered as the game.
pub fn is_noise(file_stem: &str) -> bool {
    let stem = file_stem.to_lowercase();
    NOISE_PREFIXES.iter().any(|p| stem.starts_with(p)) || NOISE_PARTS.iter().any(|p| stem.contains(p))
}

/// Lower-case alphanumerics only: `"Hollow_Knight-v1.5"` → `"hollowknightv15"`.
fn compact(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// Words of length ≥ 2, lower-cased; splits on non-alphanumerics and camelCase.
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut prev_lower = false;
    for c in s.chars() {
        if !c.is_alphanumeric() {
            prev_lower = false;
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            continue;
        }
        if c.is_uppercase() && prev_lower && !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        current.extend(c.to_lowercase());
    }
    if !current.is_empty() {
        out.push(current);
    }
    out.retain(|w| w.chars().count() >= 2);
    out
}

/// 0–60: how strongly the exe name points at the game folder's name.
fn name_score(exe_stem: &str, folder: &str) -> i32 {
    let (exe, dir) = (compact(exe_stem), compact(folder));
    if exe.is_empty() || dir.is_empty() {
        return 0;
    }
    if exe == dir {
        return 60;
    }
    if exe.len() >= 3 && dir.len() >= 3 && (dir.contains(&exe) || exe.contains(&dir)) {
        return 45;
    }
    let dir_words = words(folder);
    if dir_words.len() >= 2 {
        let initials: String = dir_words.iter().filter_map(|w| w.chars().next()).collect();
        if exe.starts_with(&initials) {
            return 35;
        }
    }
    let exe_words: HashSet<String> = words(exe_stem).into_iter().collect();
    if dir_words.is_empty() || exe_words.is_empty() {
        return 0;
    }
    let shared = dir_words.iter().filter(|w| exe_words.contains(*w)).count();
    let ratio = shared as f32 / dir_words.len().max(exe_words.len()) as f32;
    (ratio * 30.0).round() as i32
}

/// 0–20: shallow exes are usually the real entry point.
fn depth_score(depth: usize) -> i32 {
    match depth {
        0 => 20,
        1 => 12,
        2 => 6,
        _ => 2,
    }
}

/// 0–20: the game binary is usually the biggest exe in the folder.
fn size_score(size: u64, largest: u64) -> i32 {
    if largest == 0 {
        return 0;
    }
    ((size as f64 / largest as f64) * 20.0).round() as i32
}

/// Drops noise and orders the rest best-first. Ties keep the shallower,
/// then the larger exe, then path order — deterministic.
pub fn rank_exes(files: Vec<ExeFile>, folder_name: &str) -> Vec<(ExeFile, i32)> {
    let files: Vec<ExeFile> = files.into_iter().filter(|f| !is_noise(&stem_of(&f.path))).collect();
    let largest = files.iter().map(|f| f.size).max().unwrap_or(0);
    let mut ranked: Vec<(ExeFile, i32)> = files
        .into_iter()
        .map(|f| {
            let score = name_score(&stem_of(&f.path), folder_name) + depth_score(f.depth) + size_score(f.size, largest);
            (f, score)
        })
        .collect();
    ranked.sort_by(|(a, sa), (b, sb)| {
        sb.cmp(sa).then(a.depth.cmp(&b.depth)).then(b.size.cmp(&a.size)).then(a.path.cmp(&b.path))
    });
    ranked
}

fn stem_of(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Display title from a folder name: separators become spaces.
pub fn title_from_folder(name: &str) -> String {
    let spaced: String = name.chars().map(|c| if c == '_' || c == '.' { ' ' } else { c }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_exe(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

fn is_skipped_dir(name: &str) -> bool {
    let name = name.to_lowercase();
    SKIPPED_DIRS.contains(&name.as_str())
}

/// Breadth-first exe search under one game folder, within the depth and
/// entry budgets. Unreadable folders are skipped, not fatal.
fn collect_exes(game_dir: &Path) -> Vec<ExeFile> {
    let mut found = Vec::new();
    let mut queue = VecDeque::from([(game_dir.to_path_buf(), 0usize)]);
    let mut visited = 0usize;
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_ENTRIES_PER_GAME {
                return found;
            }
            // `file_type` does not follow links: symlinks and junctions are skipped.
            let Ok(file_type) = entry.file_type() else { continue };
            let path = entry.path();
            if file_type.is_dir() {
                if depth < MAX_EXE_DEPTH && !is_skipped_dir(&entry.file_name().to_string_lossy()) {
                    queue.push_back((path, depth + 1));
                }
            } else if file_type.is_file() && is_exe(&path) {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                found.push(ExeFile { path, depth, size });
            }
        }
    }
    found
}

/// Root-level exes only (no descent): used to decide whether the root is itself one game.
fn root_has_game_exe(root: &Path) -> bool {
    let Ok(entries) = fs::read_dir(root) else { return false };
    entries.flatten().any(|e| {
        let path = e.path();
        e.file_type().is_ok_and(|t| t.is_file()) && is_exe(&path) && !is_noise(&stem_of(&path))
    })
}

fn candidate_for(game_dir: &Path, known: &HashSet<String>) -> Option<ScanCandidate> {
    let folder_name = game_dir.file_name()?.to_string_lossy().into_owned();
    let ranked = rank_exes(collect_exes(game_dir), &folder_name);
    if ranked.is_empty() {
        return None;
    }
    let exe_options: Vec<ExeOption> = ranked
        .into_iter()
        .take(MAX_OPTIONS)
        .map(|(file, score)| ExeOption {
            relative: file.path.strip_prefix(game_dir).unwrap_or(&file.path).to_string_lossy().into_owned(),
            path: file.path.to_string_lossy().into_owned(),
            size_bytes: file.size,
            score,
        })
        .collect();
    let already_added = exe_options.first().is_some_and(|o| known.contains(&o.path.to_lowercase()));
    Some(ScanCandidate {
        title: title_from_folder(&folder_name),
        install_dir: game_dir.to_string_lossy().into_owned(),
        exe_options,
        already_added,
    })
}

/// Scans `root` for games. `known_exes` are lower-cased exe paths already in
/// the library; matching candidates are flagged, not hidden. Blocking.
pub fn scan(root: &Path, known_exes: &HashSet<String>) -> Vec<ScanCandidate> {
    let steam_common = root.join("steamapps").join("common");
    let root = if steam_common.is_dir() { steam_common.as_path() } else { root };

    if root_has_game_exe(root) {
        return candidate_for(root, known_exes).into_iter().collect();
    }
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !is_skipped_dir(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect();
    dirs.sort();
    let mut candidates: Vec<ScanCandidate> = dirs.iter().filter_map(|d| candidate_for(d, known_exes)).collect();
    candidates.sort_by_key(|c| c.title.to_lowercase());
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe(path: &str, depth: usize, size: u64) -> ExeFile {
        ExeFile { path: PathBuf::from(path), depth, size }
    }

    fn best(files: Vec<ExeFile>, folder: &str) -> Option<String> {
        rank_exes(files, folder).into_iter().next().map(|(f, _)| stem_of(&f.path))
    }

    #[test]
    fn noise_executables_are_recognised() {
        for stem in [
            "unins000",
            "Setup",
            "vcredist_x64",
            "VC_redist.x64",
            "DXSETUP",
            "UnityCrashHandler64",
            "CrashReportClient",
            "UEPrereqSetup_x64",
            "EasyAntiCheat_EOS_Setup",
            "BattlEye_Launcher_Helper",
            "dotnetfx35",
            "notification_helper",
            "GameUpdater",
            "steamwebhelper",
        ] {
            assert!(is_noise(stem), "{stem} should be noise");
        }
        for stem in ["Hades", "eldenring", "Cyberpunk2077", "HollowKnight", "Launcher", "BattleBrothers"] {
            assert!(!is_noise(stem), "{stem} should not be noise");
        }
    }

    #[test]
    fn noise_is_never_ranked_even_when_largest() {
        let ranked = rank_exes(
            vec![exe("G\\UnityCrashHandler64.exe", 0, 9_000_000), exe("G\\unins000.exe", 0, 8_000_000)],
            "G",
        );
        assert!(ranked.is_empty());
    }

    #[test]
    fn exe_named_like_the_folder_wins_over_a_bigger_one() {
        let files = vec![exe("Hades\\x64\\Hades.exe", 1, 10_000_000), exe("Hades\\x64\\EngineWin64s.exe", 1, 40_000_000)];
        assert_eq!(best(files, "Hades").as_deref(), Some("Hades"));
    }

    #[test]
    fn folder_name_with_separators_and_case_still_matches() {
        let files = vec![exe("Hollow Knight\\hollow_knight.exe", 0, 600_000), exe("Hollow Knight\\tool.exe", 0, 900_000)];
        assert_eq!(best(files, "Hollow Knight").as_deref(), Some("hollow_knight"));
    }

    #[test]
    fn initials_match_abbreviated_exe_names() {
        let files = vec![exe("Grand Theft Auto V\\GTA5.exe", 0, 60_000_000), exe("Grand Theft Auto V\\PlayGTAV.exe", 0, 70_000_000)];
        assert_eq!(best(files, "Grand Theft Auto V").as_deref(), Some("GTA5"));
    }

    #[test]
    fn shallow_exe_beats_deep_one_when_names_tell_nothing() {
        let files = vec![exe("X\\start.exe", 0, 1_000_000), exe("X\\bin\\win64\\other.exe", 2, 1_000_000)];
        assert_eq!(best(files, "Some Game").as_deref(), Some("start"));
    }

    #[test]
    fn largest_exe_wins_when_name_and_depth_tie() {
        let files = vec![exe("X\\a.exe", 0, 1_000), exe("X\\b.exe", 0, 50_000_000)];
        assert_eq!(best(files, "Unrelated").as_deref(), Some("b"));
    }

    #[test]
    fn unreal_shipping_binary_is_preferred_over_unrelated_tools() {
        let files = vec![
            exe("Stray\\Stray.exe", 0, 300_000),
            exe("Stray\\Hk_project\\Binaries\\Win64\\Stray-Win64-Shipping.exe", 3, 90_000_000),
            exe("Stray\\Engine\\Binaries\\Win64\\CrashReportClient.exe", 3, 20_000_000),
        ];
        let ranked = rank_exes(files, "Stray");
        let stems: Vec<String> = ranked.iter().map(|(f, _)| stem_of(&f.path)).collect();
        assert_eq!(stems, ["Stray", "Stray-Win64-Shipping"]);
    }

    #[test]
    fn ranking_is_deterministic_on_full_ties() {
        let files = vec![exe("X\\b.exe", 0, 10), exe("X\\a.exe", 0, 10)];
        assert_eq!(best(files, "Zzz").as_deref(), Some("a"));
    }

    #[test]
    fn titles_come_from_folder_names() {
        assert_eq!(title_from_folder("Hollow_Knight"), "Hollow Knight");
        assert_eq!(title_from_folder("  Disco.Elysium "), "Disco Elysium");
        assert_eq!(title_from_folder("ELDEN RING"), "ELDEN RING");
    }

    #[test]
    fn words_split_camel_case_and_separators() {
        assert_eq!(words("HollowKnight_v1.5"), ["hollow", "knight", "v1"]);
        assert_eq!(words("Cyberpunk2077"), ["cyberpunk2077"]);
    }

    /// Builds a throwaway folder tree; removed on drop.
    struct TempTree(PathBuf);

    impl TempTree {
        fn new(files: &[(&str, usize)]) -> std::io::Result<Self> {
            let root = std::env::temp_dir().join(format!("vanta-scan-{}", uuid::Uuid::new_v4()));
            for (rel, size) in files {
                let path = root.join(rel);
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&path, vec![0u8; *size])?;
            }
            fs::create_dir_all(&root)?;
            Ok(Self(root))
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn scan_treats_each_subfolder_as_a_game() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Hades/Hades.exe", 64),
            ("Hades/_CommonRedist/vcredist.exe", 128),
            ("Celeste/Celeste.exe", 32),
            ("Celeste/unins000.exe", 512),
            ("Empty/readme.txt", 4),
            ("Deep/a/b/c/d/e/too_deep.exe", 8),
        ])?;
        let known: HashSet<String> =
            [tree.0.join("Celeste").join("Celeste.exe").to_string_lossy().to_lowercase()].into_iter().collect();
        let found = scan(&tree.0, &known);
        let summary: Vec<(&str, usize, bool)> =
            found.iter().map(|c| (c.title.as_str(), c.exe_options.len(), c.already_added)).collect();
        assert_eq!(summary, [("Celeste", 1, true), ("Hades", 1, false)]);
        Ok(())
    }

    #[test]
    fn scan_of_a_single_game_folder_returns_that_game() -> std::io::Result<()> {
        // The temp folder's random name matches neither exe, so depth decides.
        let tree = TempTree::new(&[("Game.exe", 48), ("Binaries/Win64/Game-Win64-Shipping.exe", 64)])?;
        let found = scan(&tree.0, &HashSet::new());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].exe_options.len(), 2);
        assert_eq!(found[0].exe_options[0].relative, "Game.exe");
        Ok(())
    }

    #[test]
    fn scan_enters_a_steam_library_automatically() -> std::io::Result<()> {
        let tree = TempTree::new(&[("steamapps/common/Hades/Hades.exe", 16)])?;
        let found = scan(&tree.0, &HashSet::new());
        assert_eq!(found.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Hades"]);
        Ok(())
    }
}
