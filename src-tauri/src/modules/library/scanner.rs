//! Finds games under a folder and guesses which `.exe` starts each one.
//!
//! # Interface
//! - [`scan`] walks a root and returns a [`ScanReport`]: one [`ScanCandidate`]
//!   per *candidate folder* (exe options best-first) plus counters that explain
//!   an empty result. Nothing is written anywhere: the caller shows the preview
//!   and imports what the user confirms.
//! - Every folder with a playable exe is a candidate, programs too. Each carries
//!   a [`Verdict`] (`scan_evidence`): the engine, store and data files beside
//!   the exe make it `Sure`, signs of a program `No`, and everything between is
//!   `Unsure`. Nothing found is dropped: a `No` is still in the report, so the
//!   preview can count it and show it. The scanned folder itself is never `No`.
//! - **Discovery** is top-down and breadth-first, so a spent folder budget costs
//!   the deepest folders, not the last names. A folder is a *game folder* when it holds a
//!   playable exe directly, or inside an engine sub-folder (`bin`, `x64`,
//!   `Binaries`, `Game`, `<Name>_Data`…; an `Engine` folder makes every child
//!   count). Otherwise it is a *container* and its sub-folders are examined,
//!   up to [`MAX_GAME_DEPTH`] levels below the root. A folder that holds two
//!   or more self-named games (`Hades/Hades.exe`, `Celeste/Celeste.exe`) is a
//!   container even if a stray exe sits in it, unless its own exe is named
//!   after it. The same goes for a stray exe that nothing calls a game while
//!   sure ones lie further down (`Stuff/rufus.exe`, `Stuff/games/Hades/Hades.exe`);
//!   the marks of such a game never count for the exe above it. Drive roots, Steam libraries (`…/steamapps/common`) and the
//!   folders the caller names (the user's own: Downloads, Desktop…) are always
//!   containers, and so is what lies beside `steamapps`. An exe directly in a
//!   container belongs to no folder of its own: it is no candidate, but counted
//!   ([`ScanReport::loose_exes`]). Folders with no playable exe never become candidates, nor does
//!   the Steam client's, unless a game lies in it.
//! - Libraries of programming tools, Store apps and Windows' caches are not
//!   entered while looking for games ([`is_not_entered`]). Only there: what
//!   decides about a folder to be moved or deleted still sees them.
//! - [`holds_several_games`] and [`may_hold_others`] ask the same of a folder that
//!   is about to be deleted or moved: the evidence, and the mere doubt.
//! - [`game_root`] goes the other way, from an exe the user picked up to its game.
//! - Symlinks and junctions are never followed (no cycles); installer,
//!   runtime, anti-cheat, updater, mod manager, soundtrack, mod and system
//!   folders are skipped ([`is_skipped_dir`]), and so are the folders the user
//!   called "not a game" ([`path_key`]); the walk is bounded by a folder
//!   budget and per-game entry budget.
//! - A folder whose only exes are helper tools (`patcher.exe`, `Trainer.exe`)
//!   is no game ([`is_helper_tool`]), unless the exe carries the folder's name:
//!   a small game may be called "Tiny Trainer". A wrong guess that hides a game
//!   is worse than one that shows a tool: the user can hide a tool with one
//!   click, but never learns about a hidden game.
//! - Ranking ([`rank_exes`]) is pure: noise (installers, redistributables,
//!   crash handlers, anti-cheat, updaters, servers…) is dropped; the rest is
//!   scored by name similarity to the folder, engine hints (Unreal
//!   `*-Win64-Shipping`, Unity `<Name>_Data`), closeness to the folder root
//!   and size. [`clean_title`] turns release-style folder names into titles.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use super::scan_evidence::{Entry, Evidence, Place, Verdict, is_console_exe, is_not_entered, is_source_mark, place_of, weigh};

/// How many folders below the scan root a game folder may sit
/// (`D:\` → `SteamLibrary\steamapps\common\Hades` = 4).
const MAX_GAME_DEPTH: usize = 5;
/// How deep inside one game folder an exe may sit (`Game/Proj/Binaries/Win64/x.exe` = 3).
const MAX_EXE_DEPTH: usize = 4;
/// How deep inside an engine sub-folder a probe looks for an exe.
const PROBE_DEPTH: usize = 3;
/// Directory entries visited per game folder before giving up on it.
const MAX_ENTRIES_PER_GAME: usize = 4_000;
/// Directory entries a single probe may visit.
const MAX_ENTRIES_PER_PROBE: usize = 1_500;
/// Folders listed during discovery before the scan stops early.
const MAX_FOLDERS: usize = 20_000;
/// Exe options offered per game in the preview dropdown.
const MAX_OPTIONS: usize = 8;
/// A name score at or above this means "this exe is named after the folder".
const SELF_NAMED: i32 = 35;

/// Folder names never descended into: installers, runtimes, anti-cheat,
/// updaters, mod managers, extras, user data and Windows system folders.
/// Compared as a whole by letters and digits only ([`folder_key`]), so
/// `_CommonRedist`, `Mod Manager` and `mod-manager` need one entry each, while
/// `Support Squad` or `Patch Quest` stay games.
const SKIPPED_DIRS: &[&str] = &[
    // Runtimes and installers
    "commonredist",
    "redist",
    "redists",
    "redistributable",
    "redistributables",
    "directx",
    "dotnet",
    "dotnetcore",
    "dotnetfx",
    "vcredist",
    "physx",
    "openal",
    "prereq",
    "prereqs",
    "prerequisites",
    "ueprereqsetup",
    "installer",
    "installers",
    "setup",
    "setups",
    "uninstall",
    "uninstaller",
    "patch",
    "patches",
    "updater",
    "autoupdater",
    "steamworksshared",
    "steamworkscommonredistributables",
    "steamworkssdkredist",
    // Helpers shipped with games
    "support",
    "tools",
    "sdk",
    "crashpad",
    "crashhandler",
    "crashreporter",
    "easyanticheat",
    "easyanticheateos",
    "eaanticheat",
    "battleye",
    // Mod managers and trainers
    "modmanager",
    "modmanagers",
    "modorganizer",
    "modorganizer2",
    "nexusmodmanager",
    "vortex",
    "vortexmods",
    "wemod",
    // Extras and user data
    "bonus",
    "extras",
    "soundtrack",
    "ost",
    "artbook",
    "wallpapers",
    "saves",
    "mods",
    // Windows
    "recyclebin",
    "systemvolumeinformation",
];

/// Folder names never taken for a game themselves. Unlike [`SKIPPED_DIRS`]
/// their exes still count as a choice of the game around them.
const NOT_A_GAME_DIRS: &[&str] = &["launcher", "gamelauncher"];

/// Store clients and launchers: never games themselves. Some of them keep the
/// games they install in a `games` sub-folder, which is still searched.
const LAUNCHER_DIRS: &[&str] = &[
    "riot client",
    "epic games launcher",
    "ea desktop",
    "ea app",
    "origin",
    "ubisoft connect",
    "ubisoft game launcher",
    "battle.net",
    "gog galaxy",
    "rockstar games launcher",
    "bethesda.net launcher",
    "paradox launcher",
    "wargaming.net game center",
    "redlauncher",
    "epic online services",
];

/// Launchers whose folder name only means something under its publisher.
const NESTED_LAUNCHER_DIRS: &[(&str, &str)] = &[
    ("epic games", "launcher"),
    ("rockstar games", "launcher"),
    ("paradox interactive", "launcher"),
    ("paradox interactive", "launcher-v2"),
    ("wargaming.net", "gamecenter"),
    ("electronic arts", "ea desktop"),
];

/// Executables of launchers, wherever they sit. Exact file stems, lower-case.
const LAUNCHER_EXES: &[&str] = &[
    "riot client",
    "riotclientservices",
    "riotclientux",
    "epicgameslauncher",
    "eadesktop",
    "ealauncher",
    "origin",
    "upc",
    "ubisoftconnect",
    "ubisoftgamelauncher",
    "uplay",
    "battle.net",
    "battle.net launcher",
    "galaxyclient",
    "rockstarservice",
    "bethesdanetlauncher",
    "bethesda.net launcher",
    "paradox launcher",
    // What Paradox games leave behind when they are removed.
    "dowser",
    "dowser.real",
    "wgc",
    "redlauncher",
];

/// Windows system folders, skipped only directly under a drive root (a game
/// may ship its build in `MyGame\Windows\`).
const SYSTEM_DIRS: &[&str] =
    &["windows", "windowsapps", "wpsystem", "programdata", "perflogs", "recovery", "$windows.~bt", "$windows.~ws", "msocache", "config.msi"];

/// Folder-name prefixes never descended into ([`folder_key`] form):
/// `vcredist_x64`, `UnityCrashHandler64`, `DirectX 9.0c Redist`.
const SKIPPED_DIR_PREFIXES: &[&str] = &["crashreport", "unitycrashhandler", "vcredist", "directxredist", "directxjun", "ueprereq", "dotnetfx"];

/// Engine/binary sub-folders: an exe inside one makes the *parent* the game folder.
const ENGINE_DIRS: &[&str] = &[
    "binaries", "engine", "bin", "bin32", "bin64", "x64", "x86", "win32", "win64", "game", "data", "live", "retail",
    "release",
];

/// The [`ENGINE_DIRS`] only programs have. The others are words any folder may
/// be called ([`game_root`]).
const PROGRAM_DIRS: &[&str] = &["binaries", "bin", "bin32", "bin64", "x64", "x86", "win32", "win64"];

/// Files that make the folder they lie in one where a program is written.
pub(super) const PROJECT_FILES: &[&str] = &["sln", "slnx", "vcxproj", "csproj", "uproject"];

/// File-stem prefixes of executables that are never the game.
const NOISE_PREFIXES: &[&str] = &[
    "unins",
    "setup",
    "install",
    "vcredist",
    "vc_redist",
    "dxsetup",
    "dxwebsetup",
    "dotnet",
    "ndp",
    // Not plain "crash": Crash Bandicoot and Crash Drive are games.
    "crashdump",
    "crashmon",
    "crashserver",
    "crashservice",
    "crashupload",
    "crash_",
    "crash-",
    "createdump",
    "unitycrashhandler",
    "ueprereq",
    "unrealcefsubprocess",
    "cef",
    "launcher_update",
    "updater",
    "report",
    "config",
    "benchmark",
    "server",
    "dedicated",
    "helper",
    "7z",
    "rar",
    "quicksfv",
    "verify",
    "easyanticheat",
    "battleye",
    "beservice",
    "oalinst",
    "physx",
    "touchup",
    "cleanup",
];

/// Mod managers and trainers: whole file stems, letters and digits only.
const MOD_TOOL_EXES: &[&str] = &["vortex", "wemod", "modmanager", "modorganizer", "nexusmodmanager", "nxmhandler"];

/// The last word of exes that help a game but are not one. Only used when a
/// folder holds nothing else ([`is_helper_tool`]).
const HELPER_TOOL_WORDS: &[&str] =
    &["tool", "tools", "patch", "patcher", "trainer", "settings", "configurator", "diagnostics", "modmanager", "keygen", "register", "registration"];

/// Substrings of file stems that mark tooling rather than the game.
const NOISE_PARTS: &[&str] = &[
    "anticheat",
    "uninst",
    "crashhandler",
    "crashreport",
    "crashpad",
    "crash_report",
    "crashsender",
    "unrar",
    "winrar",
    "redist",
    "helper",
    "updater",
    "uninstall",
    "installer",
    "errorreporter",
    "bugreport",
    "webhelper",
    "cefprocess",
    "subprocess",
    "handler",
    "runtime",
    "quicksfv",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExeOption {
    pub path: String,
    /// Path relative to the game folder, for display (`bin\x64\Game.exe`).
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
    /// One of the exe options is already in the library.
    pub already_added: bool,
    /// Whether it is a game at all.
    pub verdict: Verdict,
    /// Not sure, and its name may still tell (`name_check`).
    #[serde(skip)]
    pub ask_name: bool,
}

/// What one scan found, and enough counters to explain an empty result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    /// Sorted by title.
    pub candidates: Vec<ScanCandidate>,
    /// Folders examined while looking for games.
    pub folders_checked: usize,
    /// Executables dropped as installers, crash handlers, runtimes…
    pub exes_ignored: usize,
    /// Paths of the playable executables that lie among other things, not in a
    /// folder of their own, and are not in the library: only the user can say
    /// whether one is a game. Sorted.
    pub loose_exes: Vec<String>,
    /// Folders left out because the user said they are not games.
    pub folders_hidden: usize,
    /// The folder budget ran out before the whole tree was seen.
    pub limit_reached: bool,
}

/// Engine evidence attached to an exe; worth extra score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EngineHint {
    #[default]
    None,
    /// Unity player: `<Name>.exe` next to a `<Name>_Data` folder.
    UnityPlayer,
    /// Unreal packaged game: `<Project>-Win64-Shipping.exe` (or `-WinGDK-`).
    UnrealShipping,
}

/// One executable found inside a game folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExeFile {
    pub path: PathBuf,
    /// Folders between the game folder and the exe (0 = directly inside).
    pub depth: usize,
    pub size: u64,
    pub engine: EngineHint,
}

// ── Pure helpers ─────────────────────────────────────────────────────────

/// `true` when the exe is an installer, runtime, crash handler, anti-cheat,
/// updater or server — never offered as the game.
pub fn is_noise(file_stem: &str) -> bool {
    let stem = file_stem.to_lowercase();
    stem == "crash"
        || LAUNCHER_EXES.contains(&stem.as_str())
        || MOD_TOOL_EXES.contains(&compact(&stem).as_str())
        || NOISE_PREFIXES.iter().any(|p| stem.starts_with(p))
        || NOISE_PARTS.iter().any(|p| stem.contains(p))
}

/// `true` for an exe that only helps a game (`patcher`, `GameSettings`):
/// its last word says so. Not noise: next to a real game it stays a choice.
fn is_helper_tool(file_stem: &str) -> bool {
    words(file_stem).last().is_some_and(|last| HELPER_TOOL_WORDS.contains(&last.as_str()))
}

/// A folder name by its letters and digits: `_CommonRedist` → `commonredist`.
pub(super) fn folder_key(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Installers, runtimes, helpers, extras and hidden (`.name`) folders.
fn is_skipped_dir(name: &str) -> bool {
    let key = folder_key(name);
    name.starts_with('.') || SKIPPED_DIRS.contains(&key.as_str()) || SKIPPED_DIR_PREFIXES.iter().any(|p| key.starts_with(p))
}

/// The form in which folder paths are compared: lower-case, backslashes, no
/// trailing separator.
pub fn path_key(path: &str) -> String {
    path.trim().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

fn is_launcher_dir(dir: &Path) -> bool {
    let name = name_of(dir).to_lowercase();
    let parent = dir.parent().map(|p| name_of(p).to_lowercase()).unwrap_or_default();
    LAUNCHER_DIRS.contains(&name.as_str()) || NESTED_LAUNCHER_DIRS.iter().any(|(p, n)| *p == parent && *n == name)
}

/// The one folder of a launcher ([`is_launcher_dir`]) that is entered.
fn is_launcher_games_dir(dir: &Path) -> bool {
    name_of(dir).eq_ignore_ascii_case("games")
}

pub(super) fn is_engine_dir(name: &str) -> bool {
    let name = name.to_lowercase();
    ENGINE_DIRS.contains(&name.as_str()) || (name.len() > "_data".len() && name.ends_with("_data"))
}

fn is_unreal_shipping(stem: &str) -> bool {
    let stem = stem.to_lowercase();
    stem.ends_with("-win64-shipping") || stem.ends_with("-wingdk-shipping")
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
    let lower = exe_stem.to_lowercase();
    let exe_stem = ["-win64-shipping", "-wingdk-shipping"]
        .iter()
        .find(|suffix| lower.ends_with(*suffix))
        .map_or(exe_stem, |suffix| &exe_stem[..exe_stem.len() - suffix.len()]);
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

/// 0 or 20: engine layouts identify the real game binary.
fn engine_score(engine: EngineHint) -> i32 {
    match engine {
        EngineHint::None => 0,
        EngineHint::UnityPlayer | EngineHint::UnrealShipping => 20,
    }
}

/// Drops noise and orders the rest best-first. Ties keep the shallower,
/// then the larger exe, then path order — deterministic.
pub fn rank_exes(files: Vec<ExeFile>, folder_name: &str) -> Vec<(ExeFile, i32)> {
    let files: Vec<ExeFile> = files.into_iter().filter(|f| !is_noise(&stem_of(&f.path))).collect();
    let largest = files.iter().map(|f| f.size).max().unwrap_or(0);
    let mut ranked: Vec<(ExeFile, i32)> = files
        .into_iter()
        .map(|f| {
            let score = name_score(&stem_of(&f.path), folder_name)
                + depth_score(f.depth)
                + size_score(f.size, largest)
                + engine_score(f.engine);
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

pub(super) fn name_of(path: &Path) -> String {
    path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Display title from a folder name: separators become spaces. Used for
/// exe stems, where no release tags are expected.
pub fn title_from_folder(name: &str) -> String {
    let spaced: String = name.chars().map(|c| if c == '_' || c == '.' { ' ' } else { c }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Bracketed groups: `[v1.2]`, `(2024)`, `{GOG}`.
static BRACKETS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\([^)]*\)|\{[^}]*\}").ok());
/// Version, build and release tags outside brackets.
static RELEASE_TAGS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(?:",
        r"v\d+(?:[._]\d+)*[a-z]?",                // v1.0.4, v2_1
        r"|\d+(?:\.\d+){1,3}",                    // 1.0.4 (a lone number like 2077 stays)
        r"|build[\s._-]*\d+",                     // Build 12345
        r"|gog|portable|win64|win32|x64|x86|repack|steamrip|multi\d*|drm[\s._-]?free",
        r")\b",
    ))
    .ok()
});

/// Title from a release-style folder name: bracketed groups and version /
/// build / store / platform tags go; dots and underscores become spaces
/// (dots only when the name has no spaces, so `Mr. Prepper` keeps its dot);
/// a spaceless CamelCase name is split when every word has ≥ 3 letters
/// (`OxygenNotIncluded` → `Oxygen Not Included`, `AoE2DE` stays).
pub fn clean_title(name: &str) -> String {
    let mut text = name.replace('_', " ");
    if let Some(re) = BRACKETS.as_ref() {
        text = re.replace_all(&text, " ").into_owned();
    }
    if let Some(re) = RELEASE_TAGS.as_ref() {
        text = re.replace_all(&text, " ").into_owned();
    }
    let has_space = name.trim().contains(' ');
    let text: String = text.chars().map(|c| if c == '_' || (c == '.' && !has_space) { ' ' } else { c }).collect();
    let words: Vec<&str> = text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, '-' | '–' | ':' | '+')))
        .filter(|w| !w.is_empty())
        .collect();
    let mut title = words.join(" ");
    if !title.contains(' ') {
        title = split_camel(&title);
    }
    if title.is_empty() { title_from_folder(name) } else { title }
}

fn split_camel(word: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut prev_lower = false;
    for c in word.chars() {
        if c.is_uppercase() && prev_lower {
            parts.push(String::new());
        }
        if parts.is_empty() {
            parts.push(String::new());
        }
        if let Some(last) = parts.last_mut() {
            last.push(c);
        }
        prev_lower = c.is_lowercase();
    }
    let all_words = parts.len() >= 2 && parts.iter().all(|p| p.chars().count() >= 3 && p.chars().all(char::is_alphabetic));
    if all_words { parts.join(" ") } else { word.to_owned() }
}

fn is_exe(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

// ── File-system walk ─────────────────────────────────────────────────────

/// One folder's direct contents. Symlinks/junctions are dropped
/// (`DirEntry::file_type` does not follow links), skipped folders too.
struct Listing {
    exes: Vec<(PathBuf, u64)>,
    dirs: Vec<PathBuf>,
}

fn list(dir: &Path) -> Option<Listing> {
    let entries = fs::read_dir(dir).ok()?;
    let mut listing = Listing { exes: Vec::new(), dirs: Vec::new() };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else { continue };
        let path = entry.path();
        if file_type.is_dir() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let system = is_drive_root(dir) && SYSTEM_DIRS.contains(&name.to_lowercase().as_str());
            if !system && !is_skipped_dir(&name) {
                listing.dirs.push(path);
            }
        } else if file_type.is_file() && is_exe(&path) {
            listing.exes.push((path, entry.metadata().map(|m| m.len()).unwrap_or(0)));
        }
    }
    listing.dirs.sort();
    listing.exes.sort();
    Some(listing)
}

/// A drive root (`D:\`) or anything without a final name.
fn is_drive_root(dir: &Path) -> bool {
    dir.parent().is_none() || dir.file_name().is_none()
}

fn is_steamapps(dir: &Path) -> bool {
    name_of(dir).eq_ignore_ascii_case("steamapps")
}

/// The `steamapps/common` folder when `dir` is a Steam library root, its
/// `steamapps` folder, or `common` itself.
fn steam_common(dir: &Path) -> Option<PathBuf> {
    if name_of(dir).eq_ignore_ascii_case("common") && dir.parent().is_some_and(is_steamapps) {
        return Some(dir.to_path_buf());
    }
    let common = if is_steamapps(dir) { dir.join("common") } else { dir.join("steamapps").join("common") };
    let real_dir = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink());
    (real_dir(&common) && common.parent().is_some_and(real_dir)).then_some(common)
}

/// Whether the Steam client's files lie in `dir`. `D:\Steam` with games in it is
/// an ordinary folder, and so is a game that came with a client of its own.
fn is_steam_client(dir: &Path, listing: &Listing) -> bool {
    listing.exes.iter().any(|(exe, _)| name_of(exe).eq_ignore_ascii_case("steam.exe")) && dir.join("steamclient.dll").is_file()
}

/// Folders of the Steam client with exes, or with many folders and never a game.
const STEAM_OWN_DIRS: &[&str] = &["appcache", "bin", "config", "logs", "steamui", "userdata"];

fn is_steam_own_dir(dir: &Path) -> bool {
    STEAM_OWN_DIRS.contains(&name_of(dir).to_lowercase().as_str())
}

static NO_PATHS: LazyLock<HashSet<String>> = LazyLock::new(HashSet::new);

struct Walk<'a> {
    known: &'a HashSet<String>,
    /// Folders the user called "not a game" ([`path_key`] form).
    hidden: &'a HashSet<String>,
    /// Folders that are never a game themselves ([`path_key`] form).
    containers: &'a HashSet<String>,
    hidden_met: HashSet<PathBuf>,
    /// Folders discovery may list ([`MAX_FOLDERS`]).
    budget: usize,
    folders: usize,
    noise: HashSet<PathBuf>,
    /// The exes among them that the library starts a game with.
    known_noise: Vec<PathBuf>,
    /// See [`ScanReport::loose_exes`].
    loose: Vec<String>,
    limit_reached: bool,
    found: Vec<ScanCandidate>,
}

impl<'a> Walk<'a> {
    fn new(known: &'a HashSet<String>, hidden: &'a HashSet<String>, containers: &'a HashSet<String>) -> Self {
        Self {
            known,
            hidden,
            containers,
            hidden_met: HashSet::new(),
            budget: MAX_FOLDERS,
            folders: 0,
            noise: HashSet::new(),
            known_noise: Vec::new(),
            loose: Vec::new(),
            limit_reached: false,
            found: Vec::new(),
        }
    }

    /// For a question about one folder: nothing known, nothing hidden.
    fn plain() -> Walk<'static> {
        Walk::new(&NO_PATHS, &NO_PATHS, &NO_PATHS)
    }

    fn is_hidden(&mut self, dir: &Path) -> bool {
        let hidden = !self.hidden.is_empty() && self.hidden.contains(&path_key(&dir.to_string_lossy()));
        if hidden {
            self.hidden_met.insert(dir.to_path_buf());
        }
        hidden
    }

    /// [`list`] without the folders the user hid.
    fn list(&mut self, dir: &Path) -> Option<Listing> {
        let mut listing = list(dir)?;
        listing.dirs.retain(|d| !self.is_hidden(d));
        Some(listing)
    }

    fn note_noise(&mut self, path: &Path) -> bool {
        let noise = is_noise(&stem_of(path));
        if noise && self.noise.insert(path.to_path_buf()) && self.known.contains(&path.to_string_lossy().to_lowercase()) {
            self.known_noise.push(path.to_path_buf());
        }
        noise
    }

    /// Counts the exes directly in `dir`, a folder that is no game itself. Not
    /// where programs live, nor helper tools (`Downloads\patcher.exe`), and a
    /// set-up is one wherever its name says so (`SignalSetup.exe`).
    fn note_loose(&mut self, dir: &Path, listing: &Listing) {
        if place_of(dir) != Place::Elsewhere {
            return;
        }
        for (path, _) in &listing.exes {
            let (stem, shown) = (stem_of(path), path.to_string_lossy());
            if self.note_noise(path) || is_helper_tool(&stem) || self.known.contains(&shown.to_lowercase()) {
                continue;
            }
            if stem.to_lowercase().contains("setup") {
                self.noise.insert(path.clone());
            } else {
                self.loose.push(shown.into_owned());
            }
        }
    }

    /// Breadth-first exe search under `dir`, within `max_depth` and
    /// `budget` entries. `stop_at_first` returns after one playable exe.
    fn exes_under(&mut self, dir: &Path, max_depth: usize, budget: usize, stop_at_first: bool) -> Vec<ExeFile> {
        let mut found = Vec::new();
        let mut queue = VecDeque::from([(dir.to_path_buf(), 0usize)]);
        let mut visited = 0usize;
        while let Some((current, depth)) = queue.pop_front() {
            let Some(listing) = self.list(&current) else { continue };
            visited += listing.exes.len() + listing.dirs.len();
            for (path, size) in listing.exes {
                if self.note_noise(&path) {
                    continue;
                }
                let stem = stem_of(&path);
                let engine = if is_unreal_shipping(&stem) {
                    EngineHint::UnrealShipping
                } else if current.join(format!("{stem}_Data")).is_dir() {
                    EngineHint::UnityPlayer
                } else {
                    EngineHint::None
                };
                found.push(ExeFile { path, depth, size, engine });
                if stop_at_first {
                    return found;
                }
            }
            if visited > budget {
                break;
            }
            if depth < max_depth {
                queue.extend(listing.dirs.into_iter().map(|d| (d, depth + 1)));
            }
        }
        found
    }

    /// Exes that make `dir` a game folder: direct ones, or ones inside its
    /// engine sub-folders (every sub-folder, when an `Engine` folder exists).
    fn has_game_exe(&mut self, listing: &Listing) -> bool {
        let mut direct = false;
        for (path, _) in &listing.exes {
            direct |= !self.note_noise(path);
        }
        if direct {
            return true;
        }
        let unreal = listing.dirs.iter().any(|d| name_of(d).eq_ignore_ascii_case("engine"));
        listing
            .dirs
            .iter()
            .filter(|d| unreal || is_engine_dir(&name_of(d)))
            .any(|d| !self.exes_under(d, PROBE_DEPTH, MAX_ENTRIES_PER_PROBE, true).is_empty())
    }

    /// `true` when `dir` is a game folder whose own exe is named after it —
    /// strong evidence of an independent game (`Hades/Hades.exe`).
    fn is_self_named_game(&mut self, dir: &Path) -> bool {
        let Some(listing) = self.list(dir) else { return false };
        if !self.has_game_exe(&listing) {
            return false;
        }
        let folder = name_of(dir);
        self.exes_under(dir, 2, MAX_ENTRIES_PER_PROBE, false)
            .iter()
            .any(|f| name_score(&stem_of(&f.path), &folder) >= SELF_NAMED)
    }

    /// `true` when `child` looks like a game of its own, not like a part of the
    /// one around it.
    fn is_game_beside(&mut self, child: &Path) -> bool {
        let name = name_of(child);
        if is_engine_dir(&name) || NOT_A_GAME_DIRS.contains(&folder_key(&name).as_str()) {
            return false;
        }
        self.list(child).is_some_and(|listing| self.has_game_exe(&listing))
    }

    /// Whether [`Self::discover`] may find a game in the folder of a launcher
    /// that lies `depth` below the root: it goes on to the folders in `games`,
    /// and to a Steam library. What is in those is not asked here.
    fn may_lead_to_a_game(&mut self, launcher: &Path, depth: usize) -> bool {
        if steam_common(launcher).is_some() {
            return true;
        }
        let games = self.list(launcher).and_then(|l| l.dirs.into_iter().find(|d| is_launcher_games_dir(d)));
        depth + 2 <= MAX_GAME_DEPTH && games.and_then(|dir| self.list(&dir)).is_some_and(|listing| !listing.dirs.is_empty())
    }

    /// Whether [`Self::discover`] gets to `dir`, or to a game in it, from `top`,
    /// a folder `depth` below the root.
    fn is_reached(&mut self, top: &Path, dir: &Path, depth: usize) -> bool {
        let depth = depth + folders_between(top, dir).len();
        if depth > MAX_GAME_DEPTH || dir.ancestors().take_while(|at| *at != top).any(is_not_entered) {
            return false;
        }
        let mut below = dir;
        for above in dir.ancestors().skip(1).take_while(|at| *at != top) {
            if is_launcher_dir(above) && !is_launcher_games_dir(below) && !is_steamapps(below) {
                return false;
            }
            below = above;
        }
        !is_launcher_dir(dir) || self.may_lead_to_a_game(dir, depth)
    }

    /// A folder that looks like a game but really holds games: two or more
    /// game-like sub-folders, or — when only a stray direct exe made it look
    /// like a game — one self-named game below it. Never when its own exe is
    /// named after it or it is an Unreal root (`Engine` sub-folder). `scanned_at`:
    /// how deep `dir` lies in a scan that would enter it for them: a launcher's
    /// folder is no reason to then, when the scan goes no further in it.
    fn holds_several_games(&mut self, dir: &Path, listing: &Listing, scanned_at: Option<usize>) -> bool {
        let folder = name_of(dir);
        if listing.exes.iter().any(|(p, _)| !is_noise(&stem_of(p)) && name_score(&stem_of(p), &folder) >= SELF_NAMED) {
            return false;
        }
        if listing.dirs.iter().any(|d| name_of(d).eq_ignore_ascii_case("engine")) {
            return false;
        }
        let stray = listing.exes.iter().any(|(p, _)| !is_noise(&stem_of(p))) && !listing.dirs.iter().any(|d| is_engine_dir(&name_of(d)));
        let (mut games, mut reached, mut self_named) = (0, 0, 0);
        for child in &listing.dirs {
            if !self.is_game_beside(child) {
                continue;
            }
            games += 1;
            if scanned_at.is_none_or(|depth| !is_launcher_dir(child) || self.may_lead_to_a_game(child, depth + 1)) {
                reached += 1;
                self_named += usize::from(self.is_self_named_game(child));
            }
            if (games >= 2 && reached >= 1) || (stray && self_named >= 1) {
                return true;
            }
        }
        false
    }

    /// Looks for games in `root` and below, the shallowest folders first.
    fn discover(&mut self, root: &Path) {
        let mut queue = VecDeque::from([(root.to_path_buf(), 0usize, false)]);
        while let Some((dir, depth, container)) = queue.pop_front() {
            if self.folders >= self.budget {
                self.limit_reached = true;
                return;
            }
            self.folders += 1;
            if self.is_hidden(&dir) || (depth > 0 && NOT_A_GAME_DIRS.contains(&folder_key(&name_of(&dir)).as_str())) {
                continue;
            }
            let mut container = container || is_drive_root(&dir) || self.containers.contains(&path_key(&dir.to_string_lossy()));
            let mut beside_steamapps = false;
            if let Some(common) = steam_common(&dir) {
                container = true;
                if common != dir {
                    let hops = common.components().count().saturating_sub(dir.components().count());
                    queue.push_back((common, depth + hops, true));
                    if is_steamapps(&dir) {
                        continue;
                    }
                    // `D:\Games` may be a Steam library and hold other games too.
                    beside_steamapps = true;
                }
            }
            let Some(mut listing) = self.list(&dir) else { continue };
            listing.dirs.retain(|d| !(is_not_entered(d) || beside_steamapps && is_steamapps(d)));
            if is_launcher_dir(&dir) {
                let games = listing.dirs.into_iter().filter(|d| is_launcher_games_dir(d));
                queue.extend(games.map(|d| (d, depth + 1, true)));
                continue;
            }
            let mut steam_client = container && is_steam_client(&dir, &listing);
            if !container && self.has_game_exe(&listing) && !self.holds_several_games(&dir, &listing, Some(depth)) {
                match self.look_at(&dir, root, &listing, depth) {
                    Look::Game(candidate) => {
                        self.found.push(candidate);
                        continue;
                    }
                    Look::Nothing => continue,
                    Look::Several => {}
                    Look::SteamClient => steam_client = true,
                }
            }
            if steam_client {
                // No game itself, nor is its own `bin`; one may lie beside them.
                listing.dirs.retain(|d| !is_steam_own_dir(d));
            } else {
                self.note_loose(&dir, &listing);
            }
            if depth < MAX_GAME_DEPTH {
                queue.extend(listing.dirs.into_iter().map(|d| (d, depth + 1, false)));
            }
        }
    }

    /// The marks in `game_dir`, as deep as its exes are looked for and within
    /// the same budget, counted in folders. Stops at an engine's: that decides.
    /// A folder of `games` keeps its marks to itself: another game's engine says
    /// nothing about the exe beside it. `loose`: see [`Walk::look_at`].
    fn evidence_in(&mut self, game_dir: &Path, games: Vec<PathBuf>, loose: bool) -> Parts {
        let mut parts = Parts { own: Evidence::default(), games: games.into_iter().map(|dir| (dir, Evidence::default())).collect() };
        let mut queue = VecDeque::from([Stop { dir: game_dir.to_path_buf(), depth: 0, game: None, far: false }]);
        let mut visited = 0usize;
        while !parts.own.has_engine() && visited <= MAX_ENTRIES_PER_GAME {
            let Some(at) = queue.pop_front() else { break };
            let Ok(listed) = fs::read_dir(&at.dir) else { continue };
            let (mut entries, mut dirs) = (Vec::new(), Vec::new());
            for entry in listed.flatten() {
                // Links are neither: not followed, no mark.
                let Ok(kind) = entry.file_type() else { continue };
                if !kind.is_dir() && !kind.is_file() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if kind.is_dir() && !is_skipped_dir(&name) {
                    dirs.push(entry.path());
                }
                let size = if kind.is_file() { entry.metadata().map(|m| m.len()).unwrap_or(0) } else { 0 };
                entries.push(Entry { name: name.to_lowercase(), is_dir: kind.is_dir(), size });
            }
            match at.game.and_then(|i| parts.games.get_mut(i)) {
                Some((dir, evidence)) => evidence.note_folder(&entries, folders_between(dir, &at.dir).len()),
                None if at.far => {}
                None => parts.own.note_folder(&entries, at.depth),
            }
            dirs.retain(|d| !self.is_hidden(d));
            visited += dirs.len();
            if at.depth < MAX_EXE_DEPTH {
                dirs.sort();
                for dir in dirs {
                    let game = at.game.or_else(|| parts.games.iter().position(|(game, _)| *game == dir));
                    let far = at.far || (loose && at.depth == 1 && !is_engine_dir(&name_of(&at.dir)));
                    // Too far to speak for the loose exe: only another game may lie there.
                    if game.is_some() || !far || parts.games.iter().any(|(game, _)| game.starts_with(&dir)) {
                        queue.push_back(Stop { dir, depth: at.depth + 1, game, far });
                    }
                }
            }
        }
        parts
    }

    /// Whether `dir` (found by scanning `root`), whose best exe is `best`, is a
    /// game by `evidence`.
    fn verdict_on(evidence: &Evidence, dir: &Path, root: &Path, best: &Path) -> Verdict {
        Self::weigh_on(evidence, dir, root, best).0
    }

    /// [`Self::verdict_on`], and whether the folder's name may still tell.
    fn weigh_on(evidence: &Evidence, dir: &Path, root: &Path, best: &Path) -> (Verdict, bool) {
        let source_above = || dir.ancestors().skip(1).take_while(|above| *above != root && above.starts_with(root)).any(is_written_in);
        weigh(evidence, dir, &stem_of(best), source_above, || is_console_exe(best) == Some(true))
    }

    /// Whether the games in `game_dir` are what the user is after, and not the
    /// exe `own` that made it look like one: nothing makes that a sure game, and
    /// below it lie two sure ones, or one that carries its folder's name. A
    /// known program (`own` is `No`) gives way to any game of that kind.
    fn gives_way(parts: &Parts, own: Verdict, game_dir: &Path, root: &Path, exes: &[(ExeFile, i32)]) -> bool {
        if own == Verdict::Sure {
            return false;
        }
        let gives_way_to_any = own == Verdict::No && place_of(game_dir) == Place::Elsewhere;
        let mut sure = 0;
        for (dir, evidence) in &parts.games {
            let name = name_of(dir);
            let files: Vec<ExeFile> = exes.iter().filter(|(f, _)| f.path.starts_with(dir)).map(|(f, _)| f.clone()).collect();
            let ranked = rank_exes(files, &name);
            let Some((best, _)) = ranked.first() else { continue };
            let is_sure = Self::verdict_on(evidence, dir, root, &best.path) == Verdict::Sure;
            sure += usize::from(is_sure);
            let self_named = ranked.iter().any(|(f, _)| name_score(&stem_of(&f.path), &name) >= SELF_NAMED);
            if sure >= 2 || (self_named && (is_sure || gives_way_to_any)) {
                return true;
            }
        }
        false
    }

    /// What `game_dir`, a folder with a playable exe `depth` levels below
    /// `root`, turns out to be. An exe is *loose* when it lies directly in a
    /// folder that is not named after it: `Downloads2\rufus.exe`. The folder may
    /// hold anything then, so only what lies beside the exe, one folder down or
    /// in an engine folder speaks for it.
    fn look_at(&mut self, game_dir: &Path, root: &Path, listing: &Listing, depth: usize) -> Look {
        let mut folder_name = name_of(game_dir);
        // `XboxGames\Forza Horizon 5\Content`: the game's name is one up.
        if folder_name.eq_ignore_ascii_case("content")
            && game_dir.join("MicrosoftGame.config").is_file()
            && let Some(above) = game_dir.parent().map(name_of).filter(|name| !name.is_empty())
        {
            folder_name = above;
        }
        let exes = self.exes_under(game_dir, MAX_EXE_DEPTH, MAX_ENTRIES_PER_GAME, false);
        let ranked = rank_exes(exes, &folder_name);
        let is_named = |exe: &ExeFile| name_score(&stem_of(&exe.path), &folder_name) >= SELF_NAMED;
        // Nothing but helpers, none named after the folder: no game lives here.
        let Some((best, _)) = ranked.iter().find(|(f, _)| !is_helper_tool(&stem_of(&f.path)) || is_named(f)).and(ranked.first()) else {
            return Look::Nothing;
        };

        let unreal = listing.dirs.iter().any(|d| name_of(d).eq_ignore_ascii_case("engine"));
        let games = if unreal { Vec::new() } else { games_below(game_dir, &ranked) };
        let own: Vec<&ExeFile> = ranked.iter().map(|(f, _)| f).filter(|f| !games.iter().any(|g| f.path.starts_with(g))).collect();
        let named = own.iter().any(|f| is_named(f));
        let loose = !unreal && !named && own.iter().any(|f| f.depth == 0);
        let mut parts = self.evidence_in(game_dir, games, loose);
        for (exe, _) in &ranked {
            let stem = stem_of(&exe.path);
            let game = parts.games.iter_mut().find(|(dir, _)| exe.path.starts_with(dir));
            // An editor anywhere in it keeps the whole folder unticked.
            parts.own.note_exe(&stem, if game.is_some() { EngineHint::None } else { exe.engine });
            if let Some((_, evidence)) = game {
                evidence.note_exe(&stem, exe.engine);
            }
        }

        if is_steam_client(game_dir, listing) && (stem_of(&best.path).eq_ignore_ascii_case("steam") || !parts.own.has_engine()) {
            return Look::SteamClient;
        }
        let (own_verdict, own_ask) = own.first().map_or((Verdict::Unsure, false), |exe| Self::weigh_on(&parts.own, game_dir, root, &exe.path));
        let (mut verdict, mut ask_name) = (own_verdict, own_ask);
        if let Some((_, game)) = parts.games.iter().find(|(dir, _)| best.path.starts_with(dir)) {
            // The folder is started by an exe further down: its marks count.
            let mut whole = parts.own.clone();
            whole.absorb(game);
            (verdict, ask_name) = Self::weigh_on(&whole, game_dir, root, &best.path);
        }
        // What discovery would not reach again is no reason to enter.
        parts.games.retain(|(dir, _)| self.is_reached(game_dir, dir, depth));
        if !named && Self::gives_way(&parts, own_verdict, game_dir, root, &ranked) {
            return Look::Several;
        }

        let known = |path: &Path| self.known.contains(&path.to_string_lossy().to_lowercase());
        let already_added = ranked.iter().any(|(f, _)| known(&f.path)) || self.known_noise.iter().any(|exe| exe.starts_with(game_dir));
        // A trainer in a folder named after the game it is for.
        let helper = is_helper_tool(&stem_of(&best.path));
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
        Look::Game(ScanCandidate {
            title: clean_title(&folder_name),
            install_dir: game_dir.to_string_lossy().into_owned(),
            exe_options,
            already_added,
            // The user pointed at this very folder.
            verdict: if verdict == Verdict::No && game_dir == root { Verdict::Unsure } else { verdict },
            ask_name: ask_name && !already_added && !helper,
        })
    }
}

/// What a folder with a playable exe turns out to be ([`Walk::look_at`]).
enum Look {
    Game(ScanCandidate),
    /// Helper tools only.
    Nothing,
    /// A loose exe above other games: they are looked for instead.
    Several,
    SteamClient,
}

/// The marks of a candidate's own files, and of every other game below it.
struct Parts {
    own: Evidence,
    games: Vec<(PathBuf, Evidence)>,
}

/// One folder of [`Walk::evidence_in`]'s walk.
struct Stop {
    dir: PathBuf,
    depth: usize,
    /// The index of the game it belongs to; `None`: the candidate's own.
    game: Option<usize>,
    /// Too far from the loose exe to speak for it.
    far: bool,
}

/// The folders between `top` and `dir`, `dir` included.
fn folders_between(top: &Path, dir: &Path) -> Vec<String> {
    dir.strip_prefix(top).map(|rel| rel.iter().map(|name| name.to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

/// The folders below `game_dir` that look like games of their own: they hold an
/// exe, directly or in an engine folder. Not the engine and launcher folders of
/// `game_dir` itself, nor what lies in them. The topmost only.
fn games_below(game_dir: &Path, exes: &[(ExeFile, i32)]) -> Vec<PathBuf> {
    let homes: HashSet<PathBuf> = exes
        .iter()
        .filter_map(|(exe, _)| exe.path.parent())
        .map(|dir| {
            let names = folders_between(game_dir, dir);
            let own = names.iter().take_while(|n| !is_engine_dir(n) && !NOT_A_GAME_DIRS.contains(&folder_key(n).as_str()));
            own.fold(game_dir.to_path_buf(), |home, name| home.join(name))
        })
        .filter(|home| home != game_dir)
        .collect();
    let mut games: Vec<PathBuf> = homes.iter().filter(|home| !home.ancestors().skip(1).any(|above| homes.contains(above))).cloned().collect();
    games.sort();
    games
}

/// Whether a program is written in `dir`, by its version control or project
/// files. For the verdict only: [`game_root`] asks [`holds_source_code`].
fn is_written_in(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| entries.flatten().any(|e| is_source_mark(&e.file_name().to_string_lossy().to_lowercase())))
}

/// The best `.exe` in one game's folder, ranked like a scan's first option
/// (the same depth and entry budgets). `None`: no playable one. Blocking.
pub fn best_exe(game_dir: &Path) -> Option<PathBuf> {
    let exes = Walk::plain().exes_under(game_dir, MAX_EXE_DEPTH, MAX_ENTRIES_PER_GAME, false);
    rank_exes(exes, &name_of(game_dir)).into_iter().next().map(|(file, _)| file.path)
}

/// Whether `dir` holds other games besides the one `exe` starts, by the rule
/// that makes a scan enter a folder instead of calling it a game. `exe`: the
/// game's own when known; it may be gone already. Blocking.
pub fn holds_several_games(dir: &Path, exe: Option<&Path>) -> bool {
    if exe.is_some_and(|exe| name_score(&stem_of(exe), &name_of(dir)) >= SELF_NAMED) {
        return false;
    }
    let mut walk = Walk::plain();
    list(dir).is_some_and(|listing| walk.holds_several_games(dir, &listing, None))
}

/// Whether a game lies in `dir`, a folder above the `bin` or `x64` of another
/// one: one is enough, and no name speaks against it. Never in an Unreal root.
/// Blocking.
pub fn holds_game_beside(dir: &Path) -> bool {
    let mut walk = Walk::plain();
    list(dir).is_some_and(|listing| {
        !listing.dirs.iter().any(|d| name_of(d).eq_ignore_ascii_case("engine")) && listing.dirs.iter().any(|d| walk.is_game_beside(d))
    })
}

/// Whether a program is written in `dir`: its project file or `.git` is there.
fn holds_source_code(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else { return false };
    entries.flatten().any(|e| {
        let path = e.path();
        name_of(&path).eq_ignore_ascii_case(".git")
            || path.extension().is_some_and(|ext| PROJECT_FILES.iter().any(|known| ext.eq_ignore_ascii_case(known)))
    })
}

/// The folder of the game an `.exe` picked by hand belongs to: above the
/// engine folders the exe lies in, and above an Unreal project whose neighbour
/// is `Engine`. Out of [`PROGRAM_DIRS`] always; out of a folder with an
/// ordinary name (`Game`, `Data`) only into one named like the exe; out of
/// `Release`, where compilers put what they build, never, nor into a folder of
/// source code. As high as `is_own` allows (a folder above may not be this
/// game's), at least the exe's own folder. Blocking.
pub fn game_root(exe: &Path, is_own: &dyn Fn(&Path) -> bool) -> PathBuf {
    let own = exe.parent().unwrap_or(exe);
    let stem = stem_of(exe);
    // An exe called `game` is named like any folder of games.
    let named = |dir: &Path| !is_engine_dir(&stem) && name_score(&stem, &name_of(dir)) >= SELF_NAMED;
    let mut climbed = Vec::new();
    let (mut dir, mut in_binaries, mut needs_name) = (own, false, false);
    while let Some(above) = dir.parent() {
        let name = name_of(dir);
        let unreal = in_binaries && above.join("Engine").is_dir();
        if !unreal && (!is_engine_dir(&name) || name.eq_ignore_ascii_case("release")) {
            break;
        }
        needs_name |= !unreal && !PROGRAM_DIRS.contains(&name.to_lowercase().as_str());
        climbed.push((above, needs_name));
        in_binaries = name.eq_ignore_ascii_case("binaries");
        dir = above;
    }
    let fits = |(dir, needs_name): &(&Path, bool)| (!needs_name || named(dir)) && !holds_source_code(dir) && is_own(dir);
    climbed.into_iter().rev().find(fits).map_or(own, |(dir, _)| dir).to_path_buf()
}

/// Whether other things than the game may lie in `dir`, though no second game
/// was found: `exe` is not named after it, and folders no game engine makes
/// are in it, or files lie beside the folder `exe` is in, or `exe` is (or was)
/// directly in it and the user scans `dir` for games (`scanned`). A game with
/// an odd exe name looks the same. Blocking.
pub fn may_hold_others(dir: &Path, exe: &Path, scanned: bool) -> bool {
    let same = |a: &Path, b: &Path| path_key(&a.to_string_lossy()) == path_key(&b.to_string_lossy());
    if name_score(&stem_of(exe), &name_of(dir)) >= SELF_NAMED {
        return false;
    }
    let direct = exe.parent().is_some_and(|parent| same(parent, dir));
    let Ok(entries) = fs::read_dir(dir) else { return false };
    let (mut dirs, mut files) = (Vec::new(), false);
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            dirs.push(entry.file_name().to_string_lossy().into_owned());
        } else {
            files = true;
        }
    }
    let loose = if direct { scanned } else { files };
    !dirs.iter().any(|d| d.eq_ignore_ascii_case("engine")) && (loose || dirs.iter().any(|d| !is_engine_dir(d)))
}

/// How far the best `.exe` must lead the next for [`clear_game`].
const CLEAR_LEAD: i32 = 15;

/// The game a scan of one installed game's folder found beyond doubt: the only
/// candidate, whatever its verdict, or the only `Sure` one when all the others
/// are `No` (one that is `Unsure` may be the game). None of its exes is in the
/// library, and its best exe is its only one or leads its next rival
/// ([`clear_exe`]) by [`CLEAR_LEAD`] points. `None`: the user picks.
pub fn clear_game(report: &ScanReport) -> Option<(&ScanCandidate, &ExeOption)> {
    let game = match report.candidates.as_slice() {
        [only] => only,
        several => {
            let mut possible = several.iter().filter(|c| c.verdict != Verdict::No);
            possible.next().filter(|c| c.verdict == Verdict::Sure && possible.next().is_none())?
        }
    };
    if game.already_added {
        return None;
    }
    clear_exe(&game.exe_options).map(|exe| (game, exe))
}

/// Ends of the names a game's builds for other graphics have.
const GRAPHICS_BUILDS: [&str; 3] = ["_dx11", "_dx12", "_vulkan"];

/// The exe that starts the game, of `options` (best first), when nothing else
/// comes close to the best. Not a rival: the same file name further down in
/// the best one's folder; the same game's builds for other graphics
/// (`game_dx11` beside `game`), of which the plain one is taken.
fn clear_exe(options: &[ExeOption]) -> Option<&ExeOption> {
    let place = |exe: &ExeOption| {
        let path = exe.path.to_lowercase();
        let (dir, name) = path.rsplit_once('\\').unwrap_or(("", &path));
        (format!("{dir}\\"), name.trim_end_matches(".exe").to_owned())
    };
    let build_of = |exe: &ExeOption, plain: &ExeOption| {
        let ((dir, name), (plain_dir, plain_name)) = (place(exe), place(plain));
        dir == plain_dir && GRAPHICS_BUILDS.iter().any(|end| name.strip_suffix(end) == Some(plain_name.as_str()))
    };
    let first = options.first()?;
    let best = options.iter().find(|plain| build_of(first, plain)).unwrap_or(first);
    let copy_below = |exe: &ExeOption| {
        let ((dir, name), (best_dir, best_name)) = (place(exe), place(best));
        name == best_name && dir != best_dir && dir.starts_with(&best_dir)
    };
    let rival = options.iter().find(|exe| exe.path != best.path && !build_of(exe, best) && !copy_below(exe));
    rival.is_none_or(|rival| first.score - rival.score >= CLEAR_LEAD).then_some(best)
}

/// Scans `root` for games. `known_exes` are lower-cased exe paths already in
/// the library; matching candidates are flagged, not hidden. `hidden` are the
/// folders the user called "not a game" ([`path_key`] form): neither they nor
/// anything below them is offered. `containers` (the same form) are looked into
/// but never a game themselves: one loose exe in Downloads is not a game called
/// "Downloads". Blocking.
pub fn scan(root: &Path, known_exes: &HashSet<String>, hidden: &HashSet<String>, containers: &HashSet<String>) -> ScanReport {
    let mut walk = Walk::new(known_exes, hidden, containers);
    walk.discover(root);
    let (mut candidates, mut loose_exes) = (walk.found, walk.loose);
    loose_exes.sort();
    candidates.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(a.install_dir.cmp(&b.install_dir)));
    ScanReport {
        candidates,
        folders_checked: walk.folders,
        exes_ignored: walk.noise.len(),
        loose_exes,
        folders_hidden: walk.hidden_met.len(),
        limit_reached: walk.limit_reached,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report_with(candidates: Vec<ScanCandidate>) -> ScanReport {
        ScanReport { candidates, folders_checked: 1, exes_ignored: 0, loose_exes: Vec::new(), folders_hidden: 0, limit_reached: false }
    }

    #[test]
    fn only_one_plain_game_is_added_without_asking() {
        let option = |name: &str, score: i32| ExeOption { path: format!(r"D:\G\{name}.exe"), relative: format!("{name}.exe"), size_bytes: 1, score };
        let candidate = |options: Vec<ExeOption>, already_added: bool| ScanCandidate {
            title: "G".into(),
            install_dir: r"D:\G".into(),
            exe_options: options,
            already_added,
            verdict: Verdict::Sure,
            ask_name: false,
        };
        let picked = |r: &ScanReport| clear_game(r).map(|(_, exe)| exe.relative.clone());
        assert_eq!(picked(&report_with(vec![candidate(vec![option("Game", 50)], false)])), Some("Game.exe".into()));
        assert_eq!(picked(&report_with(vec![candidate(vec![option("Game", 90), option("Tool", 60)], false)])), Some("Game.exe".into()), "far ahead");
        assert_eq!(picked(&report_with(vec![candidate(vec![option("Game", 70), option("Launcher", 60)], false)])), None, "close: the user picks");
        assert_eq!(picked(&report_with(vec![candidate(vec![option("Game", 50)], true)])), None, "in the library already");
        let two = vec![candidate(vec![option("A", 50)], false), candidate(vec![option("B", 50)], false)];
        assert_eq!(picked(&report_with(two)), None, "two games");
        assert_eq!(picked(&report_with(Vec::new())), None, "none");
    }

    #[test]
    fn a_games_own_other_builds_are_no_rivals() {
        let picked = |options: &[(&str, i32)]| {
            let options: Vec<ExeOption> = options
                .iter()
                .map(|(relative, score)| ExeOption { path: format!(r"D:\G\{relative}"), relative: (*relative).into(), size_bytes: 1, score: *score })
                .collect();
            clear_exe(&options).map(|exe| exe.relative.clone())
        };
        let some = |name: &str| Some(name.to_owned());
        assert_eq!(picked(&[(r"bin\bg3.exe", 70), (r"bin\bg3_dx11.exe", 68)]), some(r"bin\bg3.exe"));
        assert_eq!(picked(&[(r"bin\bg3_dx11.exe", 70), (r"bin\bg3.exe", 68)]), some(r"bin\bg3.exe"), "whichever ranks first");
        assert_eq!(picked(&[("Game.exe", 70), ("Game_DX12.exe", 69), ("Game_vulkan.exe", 69)]), some("Game.exe"));
        assert_eq!(picked(&[("Game_dx11.exe", 70), ("Game_dx12.exe", 70)]), None, "no plain one to take");
        assert_eq!(picked(&[("Game.exe", 70), (r"bin\Game_dx11.exe", 69)]), None, "in another folder");
        assert_eq!(picked(&[("Game.exe", 70), (r"bin\x64\game.exe", 69)]), some("Game.exe"), "it starts the one below");
        assert_eq!(picked(&[(r"bin\x64\Game.exe", 70), (r"bin\x86\Game.exe", 69)]), None, "side by side: the user picks");
        assert_eq!(picked(&[("bg3.exe", 70), ("bg3_dx11.exe", 69), ("Launcher.exe", 60)]), None, "a real rival is still close");
        assert_eq!(picked(&[("bg3.exe", 80), ("bg3_dx11.exe", 79), ("Launcher.exe", 60)]), some("bg3.exe"));
        assert_eq!(picked(&[]), None);
    }

    fn exe(path: &str, depth: usize, size: u64) -> ExeFile {
        ExeFile { path: PathBuf::from(path), depth, size, engine: EngineHint::None }
    }

    fn best(files: Vec<ExeFile>, folder: &str) -> Option<String> {
        rank_exes(files, folder).into_iter().next().map(|(f, _)| stem_of(&f.path))
    }

    #[test]
    fn noise_executables_are_recognised() {
        for stem in [
            "unins000",
            "Setup",
            "install_game",
            "vcredist_x64",
            "VC_redist.x64",
            "DXSETUP",
            "dotNetFx40_Full",
            "UnityCrashHandler64",
            "CrashReportClient",
            "crs-handler",
            "createdump",
            "UEPrereqSetup_x64",
            "UnrealCEFSubProcess",
            "CefSharp.BrowserSubprocess",
            "launcher_update",
            "Updater",
            "ReportTool",
            "ConfigTool",
            "Benchmark",
            "ServerLauncher",
            "DedicatedServer",
            "7zFM",
            "UnRAR",
            "rar",
            "QuickSFV",
            "verify_integrity",
            "EasyAntiCheat_EOS_Setup",
            "BattlEye_Launcher_Helper",
            "RainbowSixHelper",
            "launcher-installer-windows_2024.14",
            "windowsdesktop-runtime-6.0.11-win-x64",
            "steamwebhelper",
            "EAAntiCheat.GameServiceLauncher",
            "uninst",
            "CrashDumpTool",
            "crash_uploader",
            "Vortex",
            "WeMod",
            "Mod Manager",
            "ModOrganizer",
        ] {
            assert!(is_noise(stem), "{stem} should be noise");
        }
        for stem in ["Hades", "eldenring", "Cyberpunk2077", "HollowKnight", "Launcher", "BattleBrothers", "PalServer", "CrashBandicootNSaneTrilogy", "CrashDrive3", "VortexAttack", "ModTool"] {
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
    fn unreal_shipping_binary_beats_the_bootstrap_and_drops_tools() {
        let mut shipping = exe("Stray\\Hk_project\\Binaries\\Win64\\Stray-Win64-Shipping.exe", 3, 90_000_000);
        shipping.engine = EngineHint::UnrealShipping;
        let files = vec![
            exe("Stray\\Stray.exe", 0, 300_000),
            shipping,
            exe("Stray\\Engine\\Binaries\\Win64\\CrashReportClient.exe", 3, 20_000_000),
        ];
        let stems: Vec<String> = rank_exes(files, "Stray").iter().map(|(f, _)| stem_of(&f.path)).collect();
        assert_eq!(stems, ["Stray-Win64-Shipping", "Stray"]);
    }

    #[test]
    fn unity_player_beats_a_bigger_unrelated_exe() {
        // Without the hint the bigger launcher would win on size.
        let mut player = exe("PEAK\\PEAK.exe", 0, 60_000_000);
        player.engine = EngineHint::UnityPlayer;
        let files = vec![exe("X\\Launcher.exe", 0, 80_000_000), player];
        assert_eq!(best(files, "Unrelated").as_deref(), Some("PEAK"));
    }

    #[test]
    fn ranking_is_deterministic_on_full_ties() {
        let files = vec![exe("X\\b.exe", 0, 10), exe("X\\a.exe", 0, 10)];
        assert_eq!(best(files, "Zzz").as_deref(), Some("a"));
    }

    #[test]
    fn titles_lose_release_tags_and_separators() {
        for (folder, title) in [
            ("Hollow_Knight", "Hollow Knight"),
            ("  Disco.Elysium ", "Disco Elysium"),
            ("ELDEN RING", "ELDEN RING"),
            ("Cyberpunk 2077 [v2.1] (2020)", "Cyberpunk 2077"),
            ("Hades v1.38290 GOG", "Hades"),
            ("Disco.Elysium.v1.2-GOG", "Disco Elysium"),
            ("Stardew Valley Build 12345 Portable x64", "Stardew Valley"),
            ("Celeste 1.4.0.0 Win64", "Celeste"),
            ("OxygenNotIncluded", "Oxygen Not Included"),
            ("AoE2DE", "AoE2DE"),
            ("Half-Life 2", "Half-Life 2"),
            ("Mr. Prepper", "Mr. Prepper"),
            ("Cities_Skylines", "Cities Skylines"),
            ("Tom Clancy's Rainbow Six Siege", "Tom Clancy's Rainbow Six Siege"),
            ("Hollow_Knight_v1.5", "Hollow Knight"),
            ("Stardew_Valley_GOG", "Stardew Valley"),
        ] {
            assert_eq!(clean_title(folder), title, "{folder}");
        }
    }

    #[test]
    fn words_split_camel_case_and_separators() {
        assert_eq!(words("HollowKnight_v1.5"), ["hollow", "knight", "v1"]);
        assert_eq!(words("Cyberpunk2077"), ["cyberpunk2077"]);
    }

    /// Builds a throwaway folder tree; removed on drop.
    struct TempTree(PathBuf);

    impl TempTree {
        /// Paths ending in `/` are created as empty folders.
        fn new(entries: &[(&str, usize)]) -> std::io::Result<Self> {
            let root = std::env::temp_dir().join(format!("vanta-scan-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&root)?;
            for (rel, size) in entries {
                let path = root.join(rel);
                if rel.ends_with('/') {
                    fs::create_dir_all(&path)?;
                    continue;
                }
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&path, vec![0u8; *size])?;
            }
            Ok(Self(root))
        }

        fn scan(&self, known: &HashSet<String>) -> ScanReport {
            scan(&self.0, known, &NO_PATHS, &NO_PATHS)
        }

        fn scan_hiding(&self, rels: &[&str]) -> ScanReport {
            let hidden = rels.iter().map(|r| path_key(&self.0.join(r).to_string_lossy())).collect();
            scan(&self.0, &NO_PATHS, &hidden, &NO_PATHS)
        }

        fn scan_sub(&self, rel: &str) -> ScanReport {
            scan(&self.0.join(rel), &NO_PATHS, &NO_PATHS, &NO_PATHS)
        }

        fn known(&self, rels: &[&str]) -> HashSet<String> {
            rels.iter().map(|r| self.0.join(r.replace('/', "\\")).to_string_lossy().to_lowercase()).collect()
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// `(title, install dir relative to the tree, best exe relative to the game)`.
    fn summary(tree: &TempTree, report: &ScanReport) -> Vec<(String, String, String)> {
        report
            .candidates
            .iter()
            .map(|c| {
                let dir = Path::new(&c.install_dir).strip_prefix(&tree.0).map(|p| p.to_string_lossy().replace('\\', "/"));
                let exe = c.exe_options.first().map(|o| o.relative.replace('\\', "/")).unwrap_or_default();
                (c.title.clone(), dir.unwrap_or_default(), exe)
            })
            .collect()
    }

    fn row(title: &str, dir: &str, exe: &str) -> (String, String, String) {
        (title.to_owned(), dir.to_owned(), exe.to_owned())
    }

    #[test]
    fn an_empty_folder_yields_nothing_and_says_how_much_it_looked_at() -> std::io::Result<()> {
        let tree = TempTree::new(&[("Docs/readme.txt", 4), ("Empty/", 0)])?;
        let report = tree.scan(&HashSet::new());
        assert!(report.candidates.is_empty());
        assert_eq!(report.folders_checked, 3);
        assert!(!report.limit_reached);
        Ok(())
    }

    #[test]
    fn a_library_root_lists_each_game_not_itself() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Hades/Hades.exe", 64),
            ("Hades/_CommonRedist/vcredist.exe", 128),
            ("Celeste/Celeste.exe", 32),
            ("Celeste/unins000.exe", 512),
            ("Stub Without Exe/appmanifest.txt", 4),
        ])?;
        let report = tree.scan(&HashSet::new());
        assert_eq!(
            summary(&tree, &report),
            [row("Celeste", "Celeste", "Celeste.exe"), row("Hades", "Hades", "Hades.exe")]
        );
        assert_eq!(report.exes_ignored, 1, "unins000 counted; _CommonRedist never entered");
        Ok(())
    }

    #[test]
    fn a_stray_tool_in_the_library_root_does_not_turn_it_into_one_game() -> std::io::Result<()> {
        let tree = TempTree::new(&[("tool.exe", 900), ("Hades/Hades.exe", 64), ("Celeste/Celeste.exe", 32)])?;
        let titles: Vec<String> = tree.scan(&HashSet::new()).candidates.into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Celeste", "Hades"]);
        Ok(())
    }

    #[test]
    fn a_single_game_folder_is_one_game_even_with_exes_only_in_engine_folders() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Cyberpunk 2077/bin/x64/Cyberpunk2077.exe", 900),
            ("Cyberpunk 2077/bin/x64/REDprelauncher.exe", 100),
            ("Cyberpunk 2077/archive/pc/content/basegame.archive", 10),
            ("Cyberpunk 2077/tools/redmod/bin/redMod.exe", 300),
        ])?;
        let report = tree.scan_sub("Cyberpunk 2077");
        assert_eq!(summary(&tree, &report), [row("Cyberpunk 2077", "Cyberpunk 2077", "bin/x64/Cyberpunk2077.exe")]);
        assert_eq!(report.candidates[0].exe_options.len(), 2, "tools/ is never offered");
        Ok(())
    }

    #[test]
    fn category_folders_are_entered_to_find_the_real_games() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("RPG/The Witcher 3/bin/x64/witcher3.exe", 900),
            ("RPG/Baldurs Gate 3/bin/bg3.exe", 800),
            ("RPG/Baldurs Gate 3/Launcher/LariLauncher.exe", 100),
            ("RPG/Baldurs Gate 3/DotNetCore/windowsdesktop-runtime-6.0.11-win-x64.exe", 500),
            ("Indie/Hades/x64/Hades.exe", 64),
            ("Indie/Pixel/Games/Celeste/Celeste.exe", 32),
        ])?;
        assert_eq!(
            summary(&tree, &tree.scan(&HashSet::new())),
            [
                row("Baldurs Gate 3", "RPG/Baldurs Gate 3", "bin/bg3.exe"),
                row("Celeste", "Indie/Pixel/Games/Celeste", "Celeste.exe"),
                row("Hades", "Indie/Hades", "x64/Hades.exe"),
                row("The Witcher 3", "RPG/The Witcher 3", "bin/x64/witcher3.exe"),
            ]
        );
        Ok(())
    }

    #[test]
    fn publisher_folders_are_containers_and_wrapper_folders_belong_to_their_game() -> std::io::Result<()> {
        // Mirrors a real `Riot Games` install.
        let tree = TempTree::new(&[
            ("Riot Games/League of Legends/LeagueClient.exe", 400),
            ("Riot Games/League of Legends/LeagueCrashHandler64.exe", 100),
            ("Riot Games/League of Legends/Game/League of Legends.exe", 900),
            ("Riot Games/Riot Client/RiotClientServices.exe", 300),
            ("Riot Games/Teamfight Tactics/Live/TFTClient.exe", 500),
        ])?;
        assert_eq!(
            summary(&tree, &tree.scan(&HashSet::new())),
            [
                row("League of Legends", "Riot Games/League of Legends", "Game/League of Legends.exe"),
                row("Teamfight Tactics", "Riot Games/Teamfight Tactics", "Live/TFTClient.exe"),
            ]
        );
        Ok(())
    }

    #[test]
    fn unreal_layout_is_one_game_rooted_above_binaries() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Games/Stray/Engine/Binaries/Win64/CrashReportClient.exe", 500),
            ("Games/Stray/Hk_project/Binaries/Win64/Hk_project-Win64-Shipping.exe", 900),
            ("Games/Satisfactory/Engine/Binaries/ThirdParty/x.dll", 1),
            ("Games/Satisfactory/FactoryGame/Binaries/Win64/FactoryGame-Win64-Shipping.exe", 900),
            ("Games/Satisfactory/FactoryGame.exe", 50),
        ])?;
        assert_eq!(
            summary(&tree, &tree.scan(&HashSet::new())),
            [
                row("Satisfactory", "Games/Satisfactory", "FactoryGame/Binaries/Win64/FactoryGame-Win64-Shipping.exe"),
                row("Stray", "Games/Stray", "Hk_project/Binaries/Win64/Hk_project-Win64-Shipping.exe"),
            ]
        );
        Ok(())
    }

    #[test]
    fn unity_player_is_found_next_to_its_data_folder() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("PEAK/PEAK.exe", 60),
            ("PEAK/PEAK_Data/level0", 1),
            ("PEAK/UnityCrashHandler64.exe", 160),
            ("PEAK/ModTool.exe", 900),
        ])?;
        let report = tree.scan(&HashSet::new());
        assert_eq!(summary(&tree, &report), [row("PEAK", "PEAK", "PEAK.exe")]);
        assert_eq!(report.exes_ignored, 1);
        Ok(())
    }

    #[test]
    fn noise_folders_and_noise_only_folders_never_become_games() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("_CommonRedist/DirectX/DXSETUP.exe", 10),
            ("Soundtrack/player.exe", 10),
            ("Installers/setup_game.exe", 10),
            ("Only Noise/unins000.exe", 10),
            ("Only Noise/UnityCrashHandler64.exe", 10),
            ("CrashReports/CrashReportClient.exe", 10),
            ("Hades/Hades.exe", 64),
        ])?;
        let titles: Vec<String> = tree.scan(&HashSet::new()).candidates.into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Hades"]);
        Ok(())
    }

    /// Every folder of the noise report, each holding an exe whose own name
    /// would pass as a game.
    #[test]
    fn tool_and_redistributable_folders_never_become_games() -> std::io::Result<()> {
        let folders = [
            "_CommonRedist",
            "Redist",
            "DirectX",
            "VCRedist",
            "vcredist_x64",
            "DotNet",
            "Support",
            "Tools",
            "SDK",
            "Launcher",
            "Updater",
            "CrashHandler",
            "UnityCrashHandler",
            "UnityCrashHandler64",
            "UEPrereqSetup",
            "EasyAntiCheat",
            "EasyAntiCheat_EOS",
            "BattlEye",
            "Uninstall",
            "Setup",
            "Patch",
            "ModManager",
            "Mod Manager",
            "Vortex",
            "WeMod",
            "Steamworks Shared",
            "Steamworks Common Redistributables",
        ];
        let files: Vec<String> = folders.iter().map(|f| format!("{f}/app.exe")).collect();
        let mut entries: Vec<(&str, usize)> = files.iter().map(|f| (f.as_str(), 10)).collect();
        entries.push(("Hades/Hades.exe", 64));
        let tree = TempTree::new(&entries)?;
        let titles: Vec<String> = tree.scan(&HashSet::new()).candidates.into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Hades"]);
        Ok(())
    }

    #[test]
    fn a_folder_with_only_helper_tools_is_not_a_game() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Elden Fixes/patcher.exe", 10),
            ("Elden Fixes/GraphicsSettings.exe", 10),
            ("FLiNG/trainer.exe", 10),
            ("Hades/Hades.exe", 64),
            ("Hades/HadesPatcher.exe", 64),
        ])?;
        let report = tree.scan(&HashSet::new());
        assert_eq!(summary(&tree, &report), [row("Hades", "Hades", "Hades.exe")]);
        assert_eq!(report.candidates[0].exe_options.len(), 2, "next to a game a helper stays a choice");
        Ok(())
    }

    #[test]
    fn a_trainer_in_a_folder_named_after_its_game_is_not_asked_by_name() -> std::io::Result<()> {
        let tree = TempTree::new(&[("Elden Ring/Elden Ring Trainer.exe", 10), ("Moonlit Farm/Moonlit Farm.exe", 10)])?;
        let report = tree.scan(&HashSet::new());
        let asked: Vec<(&str, bool)> = report.candidates.iter().map(|c| (c.title.as_str(), c.ask_name)).collect();
        assert!(!asked.contains(&("Elden Ring", true)), "{asked:?}");
        assert!(asked.contains(&("Moonlit Farm", true)), "{asked:?}");
        Ok(())
    }

    #[test]
    fn small_games_whose_names_sound_like_tools_are_kept() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Tiny Trainer/TinyTrainer.exe", 4),
            ("Patch Quest/PatchQuest.exe", 4),
            ("Support Squad/game.exe", 4),
            ("Tools Up!/ToolsUp.exe", 4),
            ("Crash Drive 3/CrashDrive3.exe", 4),
            ("Setup Wars/wars.exe", 4),
            ("a/a.exe", 1),
            ("Minecraft Launcher/MinecraftLauncher.exe", 4),
        ])?;
        let titles: Vec<String> = tree.scan(&HashSet::new()).candidates.into_iter().map(|c| c.title).collect();
        assert_eq!(
            titles,
            ["a", "Crash Drive 3", "Minecraft Launcher", "Patch Quest", "Setup Wars", "Support Squad", "Tiny Trainer", "Tools Up!"]
        );
        Ok(())
    }

    #[test]
    fn folders_the_user_hid_stay_hidden_with_everything_below_them() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Hades/Hades.exe", 64),
            ("OBS Studio/bin/64bit/obs64.exe", 64),
            ("OBS Studio/bin/obs.exe", 64),
            ("Emulators/Dolphin/Dolphin.exe", 64),
            ("Emulators/Games/Celeste/Celeste.exe", 64),
        ])?;
        assert_eq!(tree.scan(&HashSet::new()).candidates.len(), 4);
        let report = tree.scan_hiding(&["obs studio/", "Emulators"]);
        assert_eq!(summary(&tree, &report), [row("Hades", "Hades", "Hades.exe")]);
        assert_eq!(report.folders_hidden, 2);
        // Scanning the hidden folder itself changes nothing: only the user's undo does.
        let hidden = HashSet::from([path_key(&tree.0.join("Emulators").to_string_lossy())]);
        let direct = scan(&tree.0.join("Emulators"), &NO_PATHS, &hidden, &NO_PATHS);
        assert!(direct.candidates.is_empty());
        assert_eq!(direct.folders_hidden, 1);
        Ok(())
    }

    #[test]
    fn path_keys_ignore_case_separators_and_the_trailing_slash() {
        assert_eq!(path_key(" D:/Games/Foo\\ "), "d:\\games\\foo");
        assert_eq!(path_key("D:\\GAMES\\FOO"), path_key("d:\\games\\foo\\"));
        assert_ne!(path_key("D:\\Games\\Foo 2"), path_key("D:\\Games\\Foo"));
    }

    #[test]
    fn launchers_are_not_games() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Riot Games/Riot Client/RiotClientElectron/Riot Client.exe", 500),
            ("Riot Games/Riot Client/RiotClientServices.exe", 500),
            ("Riot Games/League of Legends/Game/League of Legends.exe", 64),
            ("Epic Games/Launcher/Portal/Binaries/Win64/EpicGamesLauncher.exe", 500),
            ("Epic Games/Hades/Hades.exe", 64),
            ("Battle.net/Battle.net Launcher.exe", 500),
            ("EA Desktop/EA Desktop/EADesktop.exe", 500),
            ("Rockstar Games/Launcher/Launcher.exe", 500),
            ("Wargaming.net/GameCenter/wgc.exe", 500),
            ("Stray/upc.exe", 500),
        ])?;
        let titles: Vec<String> = tree.scan(&HashSet::new()).candidates.into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Hades", "League of Legends"]);
        Ok(())
    }

    #[test]
    fn games_installed_inside_a_launcher_folder_are_still_found() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Ubisoft Game Launcher/upc.exe", 500),
            ("Ubisoft Game Launcher/cache/tool.exe", 5),
            ("Ubisoft Game Launcher/games/Anno 1800/Bin/Win64/Anno1800.exe", 64),
        ])?;
        let titles: Vec<String> = tree.scan(&HashSet::new()).candidates.into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Anno 1800"]);
        Ok(())
    }

    /// What a launcher's folder holds outside `games` is never found: no folder
    /// may give way to it.
    #[test]
    fn a_folder_does_not_give_way_to_what_is_never_entered() -> std::io::Result<()> {
        let titles = |files: &[(&str, usize)]| -> std::io::Result<Vec<String>> {
            Ok(TempTree::new(files)?.scan(&NO_PATHS).candidates.into_iter().map(|c| c.title).collect())
        };
        // Its own exe is loose; the sure game lies in a launcher's folder.
        assert_eq!(titles(&[("Karma/play.exe", 9), ("Karma/x/Origin/Hades/Hades.exe", 9), ("Karma/x/Origin/Hades/steam_api64.dll", 1)])?, ["Karma"]);
        assert_eq!(titles(&[("Karma/play.exe", 9), ("Karma/x/Origin/games/Hades/Hades.exe", 9), ("Karma/x/Origin/games/Hades/steam_api64.dll", 1)])?, ["Hades"]);
        // The launcher itself lies beside the exe.
        assert_eq!(titles(&[("Karma/play.exe", 9), ("Karma/Origin/Origin Client.exe", 9)])?, ["Karma"]);
        // With a game in the folder of it that is entered, whatever else the launcher holds.
        for at in ["Karma/Ubisoft Game Launcher", "Karma/x/Ubisoft Game Launcher"] {
            let (launcher, game, mark) = (format!("{at}/UbisoftGameLauncher64.exe"), format!("{at}/games/Hades/Hades.exe"), format!("{at}/games/Hades/steam_api64.dll"));
            assert_eq!(titles(&[("Karma/rufus.exe", 9), (&launcher, 9), (&game, 9), (&mark, 1)])?, ["Hades"], "{at}");
        }
        // Also one that is not called like its folder, or whose exe lies in a folder of its own.
        let launcher = ("Karma/x/Ubisoft Game Launcher/UbisoftGameLauncher64.exe", 9);
        let forge = "Karma/x/Ubisoft Game Launcher/games/Assassin's Creed IV";
        assert_eq!(titles(&[("Karma/play.exe", 9), launcher, (&format!("{forge}/AC4BFSP.exe"), 9), (&format!("{forge}/uplay_r1_loader64.dll"), 1), (&format!("{forge}/steam_api64.dll"), 1)])?, ["Assassin's Creed IV"]);
        let deeper = [("Karma/play.exe", 9), ("Karma/GOG Galaxy/GOG Galaxy Renderer.exe", 9), ("Karma/GOG Galaxy/Games/Deus Ex/System/DeusEx.exe", 9)];
        assert!(!titles(&deeper)?.contains(&"Karma".to_owned()));
        let steam = [("Karma/play.exe", 9), ("Karma/Origin/Origin Client.exe", 9), ("Karma/Origin/steamapps/common/Hades/Hades.exe", 9)];
        assert_eq!(titles(&steam)?, ["Hades"]);
        // Too deep to be found there: the folder itself stays in the list.
        let far = [("a/b/Karma/play.exe", 9), ("a/b/Karma/Origin/Origin Client.exe", 9), ("a/b/Karma/Origin/games/Hades/Hades.exe", 9)];
        assert_eq!(titles(&far)?, ["Karma"]);
        // Beside a game it still says that the folder is a collection.
        assert_eq!(titles(&[("Karma/play.exe", 9), ("Karma/Origin/Origin Client.exe", 9), ("Karma/Moon/orbit.exe", 9)])?, ["Moon"]);
        Ok(())
    }

    #[test]
    fn steam_libraries_are_entered_and_uninstalled_stubs_skipped() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("SteamLibrary/steamapps/common/Slay the Spire 2/SlayTheSpire2.exe", 64),
            ("SteamLibrary/steamapps/common/Palworld/appmanifest.txt", 1),
            ("SteamLibrary/steamapps/common/Crimson Desert/bin64/CrimsonDesert.exe", 900),
            ("SteamLibrary/steamapps/common/Crimson Desert/bin64/crashpad_handler.exe", 90),
            ("SteamLibrary/steamapps/shadercache/123/fozpipelinesv6/x.foz", 1),
            ("SteamLibrary/steamapps/workshop/content/1/mod.exe", 1),
            ("SteamLibrary/steam.dll", 1),
        ])?;
        assert_eq!(
            summary(&tree, &tree.scan(&HashSet::new())),
            [
                row("Crimson Desert", "SteamLibrary/steamapps/common/Crimson Desert", "bin64/CrimsonDesert.exe"),
                row("Slay the Spire 2", "SteamLibrary/steamapps/common/Slay the Spire 2", "SlayTheSpire2.exe"),
            ]
        );
        // Picking `steamapps` or `common` directly works the same way.
        assert_eq!(tree.scan_sub("SteamLibrary/steamapps").candidates.len(), 2);
        assert_eq!(tree.scan_sub("SteamLibrary/steamapps/common").candidates.len(), 2);
        Ok(())
    }

    #[test]
    fn games_beside_a_steam_library_are_listed_too() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Games/steamapps/common/Portal 2/portal2.exe", 64),
            ("Games/steamapps/downloading/620/half.exe", 64),
            ("Games/Hades/Hades.exe", 64),
            ("Games/Old/Celeste/Celeste.exe", 32),
            // The client's own folder, with a game somebody put into it.
            ("Steam/steam.exe", 9),
            ("Steam/steamclient.dll", 1),
            ("Steam/GameOverlayUI.exe", 9),
            ("Steam/bin/cef/x.exe", 9),
            ("Steam/userdata/1/2/remote/save.exe", 9),
            ("Steam/steamapps/common/Moon/Moon.exe", 9),
            ("Steam/Tunic/Tunic.exe", 9),
            ("Steam/Game/Inside/Inside.exe", 9),
        ])?;
        let report = tree.scan(&HashSet::new());
        let titles = |report: &ScanReport| report.candidates.iter().map(|c| c.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&report), ["Celeste", "Hades", "Inside", "Moon", "Portal 2", "Tunic"]);
        assert!(report.loose_exes.is_empty(), "the client's: {:?}", report.loose_exes);
        // The tree, Games, common, Hades, Old, Portal 2, Celeste; Steam, common, Tunic, Moon, Game, Inside.
        assert_eq!(report.folders_checked, 13);
        assert_eq!(titles(&tree.scan_sub("Games")), ["Celeste", "Hades", "Portal 2"], "the scanned folder itself");
        assert_eq!(titles(&tree.scan_sub("Games/steamapps")), ["Portal 2"]);
        Ok(())
    }

    #[test]
    fn an_exe_that_has_no_folder_of_its_own_is_counted() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Downloads/tiny game.exe", 9),
            ("Downloads/mine.exe", 9),
            ("Downloads/patcher.exe", 9),
            ("Downloads/unins000.exe", 9),
            ("Downloads/SignalSetup.exe", 9),
            ("Mix/rufus.exe", 9),
            ("Mix/Hades/Hades.exe", 64),
            ("Mix/Celeste/Celeste.exe", 32),
            ("Lib/steamapps/common/Moon/Moon.exe", 9),
            ("Lib/portable.exe", 9),
            ("Stray/Stray.exe", 9),
        ])?;
        let at = |rel: &str| tree.0.join(rel.replace('/', "\\")).to_string_lossy().into_owned();
        let personal = HashSet::from([path_key(&at("Downloads"))]);
        let report = scan(&tree.0, &tree.known(&["Downloads/mine.exe"]), &NO_PATHS, &personal);
        assert_eq!(report.loose_exes, [at("Downloads/tiny game.exe"), at("Lib/portable.exe"), at("Mix/rufus.exe")]);
        assert_eq!(report.exes_ignored, 2, "set-ups in Downloads are among those left out");
        let titles: Vec<&str> = report.candidates.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Celeste", "Hades", "Moon", "Stray"]);
        Ok(())
    }

    #[test]
    fn games_deeper_than_the_depth_limit_are_not_reached() -> std::io::Result<()> {
        let tree = TempTree::new(&[("a/b/c/d/Five/Five.exe", 8), ("a/b/c/d/e/Six/Six.exe", 8)])?;
        let titles: Vec<String> = tree.scan(&HashSet::new()).candidates.into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Five"]);
        Ok(())
    }

    #[test]
    fn games_already_in_the_library_are_flagged_by_any_of_their_exes() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Hades/Hades.exe", 64),
            ("Hades/Launcher.exe", 8),
            ("Celeste/Celeste.exe", 32),
        ])?;
        // The library launches Hades through its launcher: still the same game.
        let report = tree.scan(&tree.known(&["Hades/Launcher.exe"]));
        let flags: Vec<(String, bool)> = report.candidates.into_iter().map(|c| (c.title, c.already_added)).collect();
        assert_eq!(flags, [("Celeste".to_owned(), false), ("Hades".to_owned(), true)]);
        Ok(())
    }

    #[test]
    fn a_self_named_exe_keeps_a_game_whole_despite_sub_games() -> std::io::Result<()> {
        // Bonus content shipped as separate self-named folders inside the game.
        let tree = TempTree::new(&[
            ("Celeste/Celeste.exe", 64),
            ("Celeste/Farewell/Farewell.exe", 8),
            ("Celeste/Prologue/Prologue.exe", 8),
        ])?;
        assert_eq!(summary(&tree, &tree.scan_sub("Celeste")), [row("Celeste", "Celeste", "Celeste.exe")]);
        Ok(())
    }

    #[test]
    fn a_stray_exe_with_unrelated_game_names_still_means_a_container() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("tools.exe", 900),
            ("Satisfactory/FactoryGame.exe", 64),
            ("Cyberpunk 2077/bin/x64/Cyberpunk2077.exe", 900),
            ("RPG/tool.exe", 10),
            ("RPG/The Witcher 3/bin/x64/witcher3.exe", 900),
        ])?;
        let titles: Vec<String> = tree.scan(&HashSet::new()).candidates.into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Cyberpunk 2077", "Satisfactory", "The Witcher 3"]);
        Ok(())
    }

    #[test]
    fn a_launcher_folder_beside_a_game_is_not_a_second_game() -> std::io::Result<()> {
        let tree = TempTree::new(&[("Disco Elysium/start.exe", 64), ("Disco Elysium/Launcher/Launcher.exe", 8)])?;
        assert_eq!(summary(&tree, &tree.scan(&HashSet::new())), [row("Disco Elysium", "Disco Elysium", "start.exe")]);
        Ok(())
    }

    #[test]
    fn a_folder_of_several_games_is_told_from_one_game_s_own() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Mixed/a.exe", 1),
            ("Mixed/Other/Other.exe", 1),
            ("Mixed/Third/Third.exe", 1),
            ("One Beside/a.exe", 1),
            ("One Beside/Other/Other.exe", 1),
            ("Hades/Hades.exe", 1),
            ("Hades/Editor/Editor.exe", 1),
            ("Hades/Viewer/Viewer.exe", 1),
            ("Disco Elysium/start.exe", 1),
            ("Disco Elysium/Launcher/Launcher.exe", 1),
            ("Stray/Engine/Binaries/x.dll", 1),
            ("Stray/Hk_project/Binaries/Win64/Hk_project-Win64-Shipping.exe", 1),
            ("Stray/Extra/Extra.exe", 1),
            ("Leftover/ModTool/ModTool.exe", 1),
            ("Notes Beside/a.exe", 1),
            ("Notes Beside/Notes/x.txt", 1),
        ])?;
        let several = |dir: &str, exe: &str| holds_several_games(&tree.0.join(dir), Some(&tree.0.join(dir).join(exe)));
        assert!(several("Mixed", "a.exe"));
        assert!(several("Mixed", "gone.exe"), "also when the game's own exe is gone");
        assert!(several("One Beside", "a.exe"));
        assert!(!several("Hades", "Hades.exe"), "its own exe carries the folder's name");
        assert!(!several("Mixed", "bin\\Mixed.exe"), "and so does one that is gone, or deeper");
        assert!(!several("Disco Elysium", "start.exe"), "a launcher is no second game");
        assert!(!several("Stray", "Stray.exe"), "an Unreal root");
        assert!(!several("Leftover", "start.exe"), "what an uninstaller left of one game");
        assert!(!several("Notes Beside", "a.exe") && !several("Missing", "a.exe"));
        Ok(())
    }

    #[test]
    fn a_loose_exe_beside_other_folders_leaves_a_doubt() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Mixed/a.exe", 1),
            ("Mixed/Notes/x.txt", 1),
            ("Hades/h.exe", 1),
            ("Hades/data/level0", 1),
            ("Celeste/Celeste.exe", 1),
            ("Celeste/Content/x", 1),
            ("Satisfactory/FactoryGame.exe", 1),
            ("Satisfactory/Engine/x.dll", 1),
            ("Satisfactory/FactoryGame/x.pak", 1),
            ("Witcher/bin/x64/w3.exe", 1),
            ("Witcher/content/x", 1),
            ("Tools Only/bin/x.exe", 1),
        ])?;
        let doubt = |dir: &str, exe: &str, scanned: bool| may_hold_others(&tree.0.join(dir), &tree.0.join(dir).join(exe), scanned);
        assert!(doubt("Mixed", "a.exe", false));
        assert!(doubt("Mixed", "gone.exe", false), "also when the exe is gone");
        assert!(!doubt("Hades", "h.exe", false), "only folders games have");
        assert!(doubt("Hades", "h.exe", true), "a scanned folder may be a collection");
        assert!(!doubt("Celeste", "Celeste.exe", true));
        assert!(!doubt("Satisfactory", "FactoryGame.exe", true), "an Unreal root is one game");
        assert!(!doubt("Witcher", "bin\\x64\\witcher.exe", true));
        assert!(doubt("Witcher", "bin\\x64\\w3.exe", false), "an odd name from below is no better");
        assert!(doubt("Hades", "data\\x.exe", false), "loose files beside the folder the game is in");
        assert!(!doubt("Tools Only", "bin\\x.exe", true), "nothing else is there");
        Ok(())
    }

    #[test]
    fn an_ordinary_folder_is_left_only_for_one_named_like_the_exe() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("ELDEN RING/Game/eldenring.exe", 1),
            ("Foo/data/bin/foo.exe", 1),
            ("Stuff/Game/foo.exe", 1),
            ("Stuff/photo.jpg", 1),
            ("Game Stuff/Game/game.exe", 1),
            ("Stuff/Live/bin/foo.exe", 1),
            ("Stray/Engine/x.dll", 1),
            ("Stray/Game/Binaries/Win64/Hk.exe", 1),
        ])?;
        let root = |exe: &str| {
            let dir = game_root(&tree.0.join(exe.replace('/', "\\")), &|dir| dir.starts_with(&tree.0) && dir != tree.0);
            dir.strip_prefix(&tree.0).map(|d| d.to_string_lossy().replace('\\', "/")).unwrap_or_default()
        };
        assert_eq!(root("ELDEN RING/Game/eldenring.exe"), "ELDEN RING");
        assert_eq!(root("Foo/data/bin/foo.exe"), "Foo");
        assert_eq!(root("Stuff/Game/foo.exe"), "Stuff/Game", "nothing ties the game to the folder above");
        assert_eq!(root("Game Stuff/Game/game.exe"), "Game Stuff/Game", "an exe called game names no game");
        assert_eq!(root("Stuff/Live/bin/foo.exe"), "Stuff/Live");
        assert_eq!(root("Stray/Game/Binaries/Win64/Hk.exe"), "Stray", "Engine beside it says enough");
        Ok(())
    }

    #[test]
    fn a_program_built_here_never_takes_its_source_code_along() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("MySolution/x64/Release/MySolution.exe", 1),
            ("MySolution/main.cpp", 1),
            ("Plain/Release/Plain.exe", 1),
            ("Solved/bin/x64/Solved.exe", 1),
            ("Solved/Solved.sln", 1),
            ("Cloned/bin/Cloned.exe", 1),
            ("Cloned/.git/HEAD", 1),
        ])?;
        let root = |exe: &str| {
            let dir = game_root(&tree.0.join(exe.replace('/', "\\")), &|dir| dir.starts_with(&tree.0) && dir != tree.0);
            dir.strip_prefix(&tree.0).map(|d| d.to_string_lossy().replace('\\', "/")).unwrap_or_default()
        };
        assert_eq!(root("MySolution/x64/Release/MySolution.exe"), "MySolution/x64/Release");
        assert_eq!(root("Plain/Release/Plain.exe"), "Plain/Release");
        assert_eq!(root("Solved/bin/x64/Solved.exe"), "Solved/bin");
        assert_eq!(root("Cloned/bin/Cloned.exe"), "Cloned/bin");
        Ok(())
    }

    #[test]
    fn a_game_picked_by_its_exe_gets_its_whole_folder() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Games/Cyberpunk 2077/bin/x64/Cyberpunk2077.exe", 1),
            ("Games/Stray/Engine/x.dll", 1),
            ("Games/Stray/Hk_project/Binaries/Win64/Hk.exe", 1),
            ("Games/Foo/Foo/Binaries/Win64/Foo-Win64-Shipping.exe", 1),
            ("Games/Hades/Hades.exe", 1),
            ("Mixed/game/foo.exe", 1),
        ])?;
        let root = |exe: &str, shared: &str| {
            let refused = tree.0.join(shared);
            let dir = game_root(&tree.0.join(exe.replace('/', "\\")), &|dir| dir.starts_with(&tree.0) && dir != tree.0 && dir != refused);
            dir.strip_prefix(&tree.0).map(|d| d.to_string_lossy().replace('\\', "/")).unwrap_or_default()
        };
        assert_eq!(root("Games/Cyberpunk 2077/bin/x64/Cyberpunk2077.exe", "Games"), "Games/Cyberpunk 2077");
        assert_eq!(root("Games/Stray/Hk_project/Binaries/Win64/Hk.exe", "Games"), "Games/Stray", "an Unreal root holds an Engine folder");
        assert_eq!(root("Games/Foo/Foo/Binaries/Win64/Foo-Win64-Shipping.exe", "Games"), "Games/Foo/Foo");
        assert_eq!(root("Games/Hades/Hades.exe", "Games"), "Games/Hades");
        assert_eq!(root("Mixed/game/foo.exe", "Mixed"), "Mixed/game", "the folder above is not this game's");
        assert_eq!(root("Games/Stray/Hk_project/Binaries/Win64/Hk.exe", "Games/Stray"), "Games/Stray/Hk_project", "as high as it may go");
        Ok(())
    }

    #[test]
    fn a_windows_build_folder_inside_a_game_is_not_skipped() -> std::io::Result<()> {
        let tree = TempTree::new(&[("MyGame/Windows/MyGame.exe", 64)])?;
        assert_eq!(tree.scan(&HashSet::new()).candidates.len(), 1);
        Ok(())
    }

    #[test]
    fn junction_loops_are_not_followed() -> std::io::Result<()> {
        let tree = TempTree::new(&[("Hades/Hades.exe", 64), ("Loop/readme.txt", 1)])?;
        let link = tree.0.join("Loop").join("back");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&tree.0)
            .output()?;
        if !made.status.success() {
            return Ok(()); // junctions unavailable here; nothing to test
        }
        let report = tree.scan(&HashSet::new());
        assert_eq!(report.candidates.len(), 1, "Hades found once, never through the junction");
        let _ = fs::remove_dir(&link);
        Ok(())
    }

    /// `(title, verdict)` of everything a plain scan of the tree finds.
    fn verdicts(tree: &TempTree) -> Vec<(String, Verdict)> {
        tree.scan(&NO_PATHS).candidates.into_iter().map(|c| (c.title, c.verdict)).collect()
    }

    fn on(title: &str, verdict: Verdict) -> (String, Verdict) {
        (title.to_owned(), verdict)
    }

    #[test]
    fn games_and_programs_are_told_apart_and_none_is_dropped() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Hades/Hades.exe", 64),
            ("Hades/x64/steam_api64.dll", 1),
            ("Moon/Moon.exe", 64),
            ("Moon/Moon_Data/level0", 1),
            ("Notes/Notes.exe", 64),
            ("OBS/obs64.exe", 64),
            ("Code/.git/HEAD", 1),
            ("Code/out/app/app.exe", 64),
        ])?;
        assert_eq!(
            verdicts(&tree),
            [on("app", Verdict::No), on("Hades", Verdict::Sure), on("Moon", Verdict::Sure), on("Notes", Verdict::Unsure), on("OBS", Verdict::No)]
        );
        Ok(())
    }

    #[test]
    fn node_modules_and_store_apps_are_not_entered() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("web/node_modules/esbuild/esbuild.exe", 1),
            ("py/Lib/site-packages/tool/tool.exe", 1),
            ("Program Files/WindowsApps/Notepad/Notepad.exe", 1),
            ("NVIDIA Corporation/Tool/Tool.exe", 1),
            ("Hades/Hades.exe", 1),
        ])?;
        let report = tree.scan(&NO_PATHS);
        let titles: Vec<&str> = report.candidates.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Hades", "Tool"], "a vendor's folder is entered");
        // The tree, web, py, Lib, Program Files, NVIDIA Corporation, Tool, Hades.
        assert_eq!(report.folders_checked, 8);
        assert_eq!(tree.scan_sub("web/node_modules").candidates.len(), 1, "unless the user picks one");
        Ok(())
    }

    #[test]
    fn the_budget_reaches_a_late_name_before_deep_folders() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("aaa/1/a/x.txt", 1),
            ("aaa/2/a/x.txt", 1),
            ("aaa/3/a/x.txt", 1),
            ("aaa/Deep/Deep.exe", 1),
            ("Zelda/Zelda.exe", 1),
        ])?;
        let mut walk = Walk::plain();
        walk.budget = 4;
        walk.discover(&tree.0);
        assert_eq!(walk.found.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Zelda"]);
        assert!(walk.limit_reached);
        assert_eq!(walk.folders, 4);
        Ok(())
    }

    #[test]
    fn the_scanned_folder_itself_is_never_no() -> std::io::Result<()> {
        let tree = TempTree::new(&[("OBS/obs64.exe", 64), ("Mine/Cargo.toml", 1), ("Mine/mine.exe", 1)])?;
        assert_eq!(verdicts(&tree), [on("Mine", Verdict::No), on("OBS", Verdict::No)]);
        for dir in ["OBS", "Mine"] {
            let found: Vec<Verdict> = tree.scan_sub(dir).candidates.into_iter().map(|c| c.verdict).collect();
            assert_eq!(found, [Verdict::Unsure], "{dir}");
        }
        Ok(())
    }

    #[test]
    fn a_loose_exe_in_a_personal_folder_does_not_swallow_it() -> std::io::Result<()> {
        let tree = TempTree::new(&[("Downloads/tool.exe", 9), ("Downloads/Pictures/x.jpg", 1), ("Downloads/stuff/Hades 2/start.exe", 1)])?;
        assert_eq!(summary(&tree, &tree.scan(&NO_PATHS)), [row("Downloads", "Downloads", "tool.exe")], "an ordinary folder is one candidate");
        let personal = HashSet::from([path_key(&tree.0.join("Downloads").to_string_lossy())]);
        for root in [tree.0.clone(), tree.0.join("Downloads")] {
            let report = scan(&root, &NO_PATHS, &NO_PATHS, &personal);
            assert_eq!(summary(&tree, &report), [row("Hades 2", "Downloads/stuff/Hades 2", "start.exe")]);
        }
        Ok(())
    }

    #[test]
    fn the_steam_client_is_no_game_but_games_in_a_folder_called_steam_are() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Client/Steam/steam.exe", 9),
            ("Client/Steam/steamclient.dll", 1),
            ("Client/Steam/bin/x64launcher.exe", 1),
            ("Client/Steam/mss32.dll", 1),
            ("Client/Steam/Disco/start.exe", 1),
            ("D/Steam/Hades/Hades.exe", 1),
            ("Library/Steam/steam.exe", 9),
            ("Library/Steam/steamclient.dll", 1),
            ("Library/Steam/steamapps/common/Celeste/Celeste.exe", 1),
        ])?;
        assert_eq!(
            summary(&tree, &tree.scan(&NO_PATHS)),
            [
                row("Celeste", "Library/Steam/steamapps/common/Celeste", "Celeste.exe"),
                row("Disco", "Client/Steam/Disco", "start.exe"),
                row("Hades", "D/Steam/Hades", "Hades.exe"),
            ]
        );
        Ok(())
    }

    /// The user's report: a loose program among folders of games.
    #[test]
    fn a_loose_program_neither_hides_the_games_below_it_nor_borrows_their_marks() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Indirilenler/rufus.exe", 900),
            ("Indirilenler/oyunlar/Moon/Moon.exe", 9),
            ("Indirilenler/oyunlar/Moon/UnityPlayer.dll", 1),
            ("Indirilenler/oyunlar/Hades/Hades.exe", 9),
            ("Indirilenler/oyunlar/Hades/steam_appid.txt", 1),
            ("Yedek/belge.exe", 900),
            ("Yedek/oyunlar/Celeste/Celeste.exe", 9),
            ("Yedek/oyunlar/Celeste/x64/steam_api64.dll", 1),
            ("Araclar/rufus.exe", 9),
            ("Araclar/oyunlar/Tiny/Tiny.exe", 9),
        ])?;
        let sure = |report: &ScanReport| report.candidates.iter().filter(|c| c.verdict == Verdict::Sure).map(|c| c.title.clone()).collect::<Vec<_>>();
        let report = tree.scan(&NO_PATHS);
        assert_eq!(
            summary(&tree, &report),
            [
                row("Celeste", "Yedek/oyunlar/Celeste", "Celeste.exe"),
                row("Hades", "Indirilenler/oyunlar/Hades", "Hades.exe"),
                row("Moon", "Indirilenler/oyunlar/Moon", "Moon.exe"),
                row("Tiny", "Araclar/oyunlar/Tiny", "Tiny.exe"),
            ]
        );
        assert_eq!(sure(&report), ["Celeste", "Hades", "Moon"]);
        assert_eq!(sure(&tree.scan_sub("Indirilenler")), ["Hades", "Moon"], "the folder the user picked, too");
        Ok(())
    }

    #[test]
    fn a_loose_exe_is_judged_by_what_lies_close_to_it() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Belgeler/HxD.exe", 9),
            ("Belgeler/video/tatil/intro.bik", 1),
            ("Eski/belge.exe", 9),
            ("Eski/oyunlar/Hades/x64/steam_api64.dll", 1),
            ("Half-Life/hl.exe", 9),
            ("Half-Life/valve/liblist.gam", 1),
            ("Kotor/swk.exe", 9),
            ("Kotor/data/movies/intro.bik", 1),
            ("Long/Long.exe", 9),
            ("Long/a/b/intro.bik", 1),
            ("Pack/start.exe", 900),
            ("Pack/client/play.exe", 1),
            ("Pack/client/UnityPlayer.dll", 1),
        ])?;
        assert_eq!(
            verdicts(&tree),
            [
                on("Belgeler", Verdict::Unsure),
                on("Eski", Verdict::Unsure),
                on("Half-Life", Verdict::Sure),
                on("Kotor", Verdict::Sure),
                on("Long", Verdict::Sure),
                on("Pack", Verdict::Unsure),
            ]
        );
        Ok(())
    }

    #[test]
    fn a_game_with_an_odd_exe_is_not_taken_for_a_collection() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            // Its editors carry no mark of a game.
            ("Old Strategy/play.exe", 9),
            ("Old Strategy/extra/editors/MapEd/MapEd.exe", 1),
            ("Old Strategy/extra/editors/UnitEd/UnitEd.exe", 1),
            // Its own marks say enough.
            ("Shooter/run.exe", 9),
            ("Shooter/UnityPlayer.dll", 1),
            ("Shooter/extra/Moon/Moon.exe", 1),
            ("Shooter/extra/Moon/steam_api.dll", 1),
            // Started by an exe one folder down.
            ("Wrapped/go.exe", 1),
            ("Wrapped/client/Wrapped.exe", 900),
            ("Wrapped/client/UnityPlayer.dll", 1),
        ])?;
        assert_eq!(verdicts(&tree), [on("Old Strategy", Verdict::Unsure), on("Shooter", Verdict::Sure), on("Wrapped", Verdict::Sure)]);
        Ok(())
    }

    #[test]
    fn games_too_deep_to_be_found_again_do_not_cost_the_candidate() -> std::io::Result<()> {
        let tree = TempTree::new(&[("a/b/c/d/rufus.exe", 9), ("a/b/c/d/x/Moon/Moon.exe", 1), ("a/b/c/d/x/Moon/UnityPlayer.dll", 1)])?;
        assert_eq!(verdicts(&tree), [on("d", Verdict::No)]);
        Ok(())
    }

    #[test]
    fn a_game_the_library_starts_through_a_launcher_is_already_added() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Hearts of Iron IV/hoi4.exe", 9),
            ("Hearts of Iron IV/dowser.exe", 9),
            ("Hearts of Iron IV/steam_api64.dll", 1),
            ("Hearts of Iron/hoi.exe", 9),
        ])?;
        let report = tree.scan(&tree.known(&["Hearts of Iron IV/dowser.exe"]));
        let flags: Vec<(&str, bool)> = report.candidates.iter().map(|c| (c.title.as_str(), c.already_added)).collect();
        assert_eq!(flags, [("Hearts of Iron", false), ("Hearts of Iron IV", true)]);
        assert_eq!(report.candidates[1].exe_options.len(), 1, "it is still no choice");
        Ok(())
    }

    #[test]
    fn a_game_that_came_with_steams_files_is_kept() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("CS Source/hl2.exe", 9),
            ("CS Source/steam.exe", 1),
            ("CS Source/steamclient.dll", 1),
            ("CS Source/cstrike/gameinfo.txt", 1),
            ("CS Source/bin/engine.dll", 1),
        ])?;
        assert_eq!(summary(&tree, &tree.scan(&NO_PATHS)), [row("CS Source", "CS Source", "hl2.exe")]);
        assert_eq!(verdicts(&tree), [on("CS Source", Verdict::Sure)]);
        Ok(())
    }

    #[test]
    fn a_dowser_leftover_is_no_game() -> std::io::Result<()> {
        let tree = TempTree::new(&[("Hearts of Iron IV/dowser.real.exe", 9), ("Hearts of Iron IV/dowser.exe", 9), ("Hearts of Iron IV/steam_api64.dll", 1)])?;
        assert!(tree.scan(&NO_PATHS).candidates.is_empty());
        assert!(!is_noise("dowsergame"), "whole names only");
        Ok(())
    }

    #[test]
    fn an_xbox_content_folder_takes_its_parents_name() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("XboxGames/Forza Horizon 5/Content/ForzaHorizon5.exe", 9),
            ("XboxGames/Forza Horizon 5/Content/MicrosoftGame.config", 1),
            ("Odd/Content/thing.exe", 9),
        ])?;
        let report = tree.scan(&NO_PATHS);
        assert_eq!(
            summary(&tree, &report),
            [row("Content", "Odd/Content", "thing.exe"), row("Forza Horizon 5", "XboxGames/Forza Horizon 5/Content", "ForzaHorizon5.exe")]
        );
        assert_eq!(report.candidates.iter().map(|c| c.verdict).collect::<Vec<_>>(), [Verdict::Unsure, Verdict::Sure]);
        Ok(())
    }

    /// A report of candidates called `A`, `B`…, one exe each.
    fn report_of(verdicts: &[Verdict]) -> ScanReport {
        let candidates = verdicts
            .iter()
            .zip('A'..)
            .map(|(&verdict, name)| ScanCandidate {
                title: name.to_string(),
                install_dir: format!(r"D:\G\{name}"),
                exe_options: vec![ExeOption { path: format!(r"D:\G\{name}\x.exe"), relative: "x.exe".into(), size_bytes: 1, score: 50 }],
                already_added: false,
                verdict,
                ask_name: false,
            })
            .collect();
        report_with(candidates)
    }

    fn cleared(verdicts: &[Verdict]) -> Option<String> {
        clear_game(&report_of(verdicts)).map(|(game, _)| game.title.clone())
    }

    #[test]
    fn clear_game_takes_an_unsure_only_candidate() {
        for verdict in [Verdict::Sure, Verdict::Unsure, Verdict::No] {
            assert_eq!(cleared(&[verdict]).as_deref(), Some("A"));
        }
    }

    #[test]
    fn clear_game_takes_the_sure_one_among_no() {
        assert_eq!(cleared(&[Verdict::No, Verdict::Sure, Verdict::No]).as_deref(), Some("B"));
        let mut added = report_of(&[Verdict::No, Verdict::Sure]);
        added.candidates[1].already_added = true;
        assert!(clear_game(&added).is_none(), "in the library already");
    }

    #[test]
    fn clear_game_asks_when_another_is_unsure() {
        assert_eq!(cleared(&[Verdict::Sure, Verdict::Unsure]), None);
        assert_eq!(cleared(&[Verdict::Sure, Verdict::Sure]), None);
        assert_eq!(cleared(&[Verdict::Unsure, Verdict::No]), None);
        assert_eq!(cleared(&[Verdict::No, Verdict::No]), None);
    }

    /// What the scan does not enter, or calls a program, still counts when a
    /// folder is about to be deleted or moved.
    #[test]
    fn delete_guards_see_what_they_saw_before() -> std::io::Result<()> {
        let tree = TempTree::new(&[
            ("Mixed/a.exe", 1),
            ("Mixed/node_modules/node_modules.exe", 1),
            ("Vendors/NVIDIA Corporation/x.exe", 1),
            ("Vendors/WindowsApps/y.exe", 1),
            ("Vendors/Steam/steam.exe", 1),
            ("Vendors/Steam/steamclient.dll", 1),
            ("Beside/site-packages/z.exe", 1),
            ("Beside/bin/game.exe", 1),
            ("Alone/bin/game.exe", 1),
        ])?;
        assert!(holds_several_games(&tree.0.join("Mixed"), Some(&tree.0.join("Mixed").join("a.exe"))));
        assert!(holds_several_games(&tree.0.join("Vendors"), None));
        assert!(holds_game_beside(&tree.0.join("Beside")));
        assert!(!holds_game_beside(&tree.0.join("Alone")));
        Ok(())
    }
}
