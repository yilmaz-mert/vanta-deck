//! Tells a game from a program by the files beside it.
//!
//! # Interface
//! - [`Evidence`] collects the marks of one candidate folder: the scanner walks
//!   it and hands every folder's entries to [`Evidence::note_folder`], and the
//!   exes it found to [`Evidence::note_exe`].
//! - [`weigh`] turns marks, place and best exe into a [`Verdict`], and says
//!   whether the folder's name may still decide. Pure: the two answers that
//!   need the disk are asked for only when they decide.
//! - A mark is **an engine's** (its libraries and data formats: decisive),
//!   **a release's** (store and crack leftovers), **a store API's** (programs
//!   ship those too: launchers, overlays) or a mere hint. Marks are files; only
//!   the names in [`GAME_DIRS`] and [`REDIST_DIRS`] count as folders.
//! - A folder may hold more than one game: the scanner keeps the marks of each
//!   apart, and [`Evidence::absorb`] puts together what belongs together.
//! - [`is_not_entered`] names the folders the scan does not look for games in.
//!   Vendor folders are not among them: they only weigh on the verdict, so
//!   whatever lies in one is still counted.
//! - The lists of names (programs, vendors) can only make a verdict lower, and
//!   never hide a candidate: [`Verdict::No`] is counted and can be opened.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path};
use std::sync::LazyLock;

use regex::RegexSet;
use serde::Serialize;

use super::scanner::{EngineHint, PROJECT_FILES, folder_key};

/// Whether a candidate is a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    /// Something only games have was found: offered ticked.
    Sure,
    /// Nothing speaks for or against it: counted, shown on request.
    Unsure,
    /// It looks like a program: counted, shown on request.
    No,
}

/// What a file (or one of the few folders) speaks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Mark {
    Engine,
    Release,
    Api,
    /// Electron and CEF: programs far more often than games.
    Browser,
    // Hints: one of them says little, two different ones are enough.
    Sound,
    Video,
    Gpu,
    Play,
    Archive,
    BigPak,
}

impl Mark {
    fn is_hint(self) -> bool {
        !matches!(self, Self::Engine | Self::Release | Self::Api | Self::Browser)
    }
}

/// File names, lower-case, matched as a whole.
const FILE_MARKS: &[(Mark, &str)] = &[
    (Mark::Engine, r"unityplayer\.dll|gameassembly\.dll|globalgamemanagers|data\.unity3d"),
    (Mark::Engine, r".*-win(64|32|gdk)-shipping\.exe|.*\.(ucas|utoc|upk)"),
    // GameMaker, RPG Maker, Ren'Py, LÖVE, FNA and MonoGame, Source and GoldSrc, Godot
    (Mark::Engine, r"data\.win|rgss[\w.]*\.dll|.*\.rgss(ad|2a|3a)|rpg_rt\.(exe|ldb|lmt)|rpg_core\.js|rmmz_core\.js|.*\.(rvdata2|rxdata)"),
    (Mark::Engine, r".*\.rpa|love\.dll|.*\.love|fna\.dll|monogame\.framework.*\.dll|.*\.xnb|gameinfo\.txt|liblist\.gam|libgodot.*\.dll"),
    (Mark::Engine, r"cry(system|game|engine.*)\.dll|granny2(_x64)?\.dll|.*\.wad\.client"),
    (Mark::Engine, r".*\.(vpk|pk2|pk3|pk4|bsp|bsa|ba2|esm|forge|rpf|ttarch2?|mpq|grf|drs|bk2|bik|smk|epk)"),
    (Mark::Release, r"steam_appid\.txt|steam_interfaces\.txt|installscript\.vdf|goggame-\d+\..*|microsoftgame\.config|\.build\.info"),
    // `codex.ini` is a crack's; `codex` alone is OpenAI's program, and any other
    // `.cdx` a FoxPro index or a ChemDraw drawing.
    (Mark::Release, r"(codex|rune|flt|ali213|tenoke|empress|skidrow|3dmgame|plaza|hoodlum|valve)\.(ini|cfg)|(steam_api|steamclient)(64)?\.cdx"),
    (Mark::Release, r"steam_emu\.ini|cream_api\.ini|onlinefix(64)?\.(dll|ini)|steamclient_loader.*"),
    (Mark::Api, r"steam_api(64)?\.dll|galaxy(peer)?(64)?\.dll|eossdk-win(32|64)-shipping\.dll"),
    (Mark::Api, r"uplay_r1(_loader)?(64)?\.dll|uplay_r2_loader(64)?\.dll|upc_r[12]_loader(64)?\.dll"),
    (Mark::Browser, r"app\.asar|chrome_100_percent\.pak|libcef\.dll|electron\.exe"),
    (Mark::Sound, r"fmod(ex|studio|l|64|ex64|studiol)?\.dll|.*\.(bank|bnk|fsb)|mss(32|64)\.dll|aksoundengine.*\.dll|x3daudio.*|bass\.dll"),
    (Mark::Video, r"binkw?2?w?(32|64)\.dll"),
    (Mark::Gpu, r"nvngx_dls.*\.dll|libxess\.dll|amd_fidelityfx.*\.dll|ffx_fsr.*\.dll|gfsdk_.*|physx\d?.*\.dll|d3dx9_\d+\.dll"),
    (Mark::Play, r"discord_game_sdk\.dll|playfab.*\.dll|ddraw\.dll|dgvoodoo.*|cnc-ddraw.*|dosbox.*"),
    (Mark::Archive, r".*\.(wad|arc|lod|mix|big|gob|grp|pck|wdf|hog)"),
];

static FILE_PATTERNS: LazyLock<Option<RegexSet>> =
    LazyLock::new(|| RegexSet::new(FILE_MARKS.iter().map(|(_, pattern)| format!("^(?:{pattern})$"))).ok());

/// Folders only an engine or a store makes (Ren'Py, Epic, Unreal).
const GAME_DIRS: &[&str] = &["renpy", ".egstore", "paks"];
/// Folders stores put runtimes for games in: a [`Mark::Play`] hint.
const REDIST_DIRS: &[&str] = &["_commonredist", "commonredist", "_redist"];

/// Epic's overlay is named like an Unreal game and lies beside launchers.
const UNREAL_LOOKALIKE: &str = "eosoverlayrenderer";

/// Textures, models and sounds in formats programs hardly use. Not `.map`,
/// `.lua`, `.sav` or `.res`: those are source maps, scripts and resources too.
const ASSET_EXTENSIONS: &[&str] = &["dds", "tga", "ogg", "wem", "mdl", "nif", "pcx", "xm", "s3m", "lvl"];
/// This many of them are a hint.
const MANY_ASSETS: usize = 30;
/// Browsers ship `.pak` files as well, but small ones.
const BIG_PAK_BYTES: u64 = 50_000_000;

/// Game editors: whatever else lies beside them, they are not a game.
const EDITORS: &[&str] = &["unrealeditor", "ue4editor", "unity"];

/// Well-known programs, whole file stems ([`folder_key`] form).
const PROGRAMS: &[&str] = &[
    "adb", "anydesk", "audacity", "autohotkey64", "autoruns", "bittorrent", "blender", "brave", "ccleaner", "chrome",
    "code", "cpuz", "cpuzx64", "crystaldiskinfo", "crystaldiskmark", "dbeaver", "devenv", "discord", "everything",
    "fancontrol", "ffmpeg", "filezilla", "firefox", "furmark", "gimp", "git", "gpuz", "handbrake", "heidisql", "hwinfo64",
    "hwmonitor", "krita", "mpchc64", "msedge", "msiafterburner", "notepad", "obs32", "obs64", "occt", "opera", "parsecd",
    "potplayermini64", "powertoys", "processhacker", "procexp", "procexp64", "putty", "qbittorrent", "razerappengine",
    "revouninpro", "rufus", "sharex", "slack", "spotify", "sqlservr", "sublimetext", "teams", "teamviewer", "telegram",
    "tiled", "treesizefree", "utorrent", "vivaldi", "vlc", "whatsapp", "winscp", "wiztree", "wiztree64", "zoom",
];

/// What players keep beside their games (emulators, launchers, tools): shown,
/// never ticked. Whole file stems ([`folder_key`] form).
const BESIDE_GAMES: &[&str] = &[
    "3dmark", "aseprite", "cemu", "citra", "citraqt", "desmume", "dolphin", "duckstationqtx64releaseltcg", "epsxe",
    "gogdl", "heroic", "itch", "losslessscaling", "mame", "mgba", "minecraftlauncher", "pcsx2", "pcsx2qt", "playnite",
    "playnitedesktopapp", "ppssppwindows", "ppssppwindows64", "project64", "retroarch", "rpcs3", "ryujinx", "snes9x",
    "snes9xx64", "soundpad", "suyu", "ue4editor", "unity", "unrealeditor", "vrmonitor", "wallpaper32", "wallpaper64",
    "xemu", "xenia", "xeniacanary", "yuzu",
];

/// Folders directly in Program Files or AppData whose makers write no games
/// ([`folder_key`] form). `Windows…` and `Microsoft…` count without a line here.
const VENDORS: &[&str] = &[
    "7zip", "adobe", "amd", "android", "applicationverifier", "asus", "autodesk", "autohotkey", "bravesoftware",
    "cloudflare", "commonfiles", "corsair", "cpuid", "dbeaver", "devexpress", "discord", "docker", "dotnet",
    "eclipseadoptium", "eclipsefoundation", "figma", "futuremark", "git", "githubcli", "githubdesktop", "google", "gpuz",
    "hyperv", "hyperx", "iis", "iisexpress", "intel", "internetexplorer", "java", "jetbrains", "lghub", "logioptionsplus",
    "logitech", "modifiablewindowsapps", "mongodb", "mozillafirefox", "msbuild", "msi", "msiafterburner", "mysql",
    "nodejs", "notion", "nvidia", "nvidiacorporation", "obsstudio", "parsec", "pawnio", "postgresql", "postman",
    "powershell", "powertoys", "proton", "python", "qbittorrent", "razer", "realtek", "referenceassemblies",
    "rivatunerstatisticsserver", "samsung", "slack", "spotify", "steelseries", "vantadeck", "videolan", "winrar", "wsl",
    "xboxservice", "zoom",
];
const VENDOR_PREFIXES: &[&str] = &["windows", "microsoft"];
const GAME_VENDOR_PREFIXES: &[&str] = &["microsoftgames", "microsoftstudios"];

// ── Places ───────────────────────────────────────────────────────────────

const PROGRAM_ROOTS: &[&str] = &["program files", "program files (x86)"];
/// Libraries of programming tools: thousands of folders, no games.
const CODE_DIRS: &[&str] = &["node_modules", "site-packages", "__pycache__", ".pnpm-store", "bower_components", "nuget"];
/// Skipped directly in `AppData\Local`.
const LOCAL_CACHES: &[&str] = &["temp", "packages", "microsoft", "package cache"];
/// Skipped directly on a drive, besides the scanner's own system folders.
const DRIVE_DIRS: &[&str] = &["$sysreset", "$winreagent", "esd", "inetpub", "onedrivetemp"];

/// What kind of place a folder lies in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Where programs install themselves for one user, and keep their data.
    AppData,
    /// Program Files and ProgramData.
    Program,
    Elsewhere,
}

/// The names in `dir` below its drive, lower-case.
fn parts(dir: &Path) -> Vec<String> {
    dir.components()
        .filter_map(|c| match c {
            Component::Normal(name) => Some(name.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect()
}

pub fn place_of(dir: &Path) -> Place {
    let parts = parts(dir);
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    match parts.as_slice() {
        // Unpacked archives, and itch's own games.
        ["users", _, "appdata", "local", "temp", ..] | ["users", _, "appdata", _, "itch", ..] => Place::Elsewhere,
        ["users", _, "appdata", ..] => Place::AppData,
        [first, ..] if *first == "programdata" || PROGRAM_ROOTS.contains(first) => Place::Program,
        _ => Place::Elsewhere,
    }
}

/// Whether `dir` is, or lies in, the folder of a maker of programs.
fn is_in_vendor_folder(dir: &Path) -> bool {
    let parts = parts(dir);
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let holds_vendors = |above: &[&str]| match above {
        [root] => PROGRAM_ROOTS.contains(root),
        ["users", _, "appdata", "local" | "roaming"] | ["users", _, "appdata", "local" | "roaming", "programs"] => true,
        _ => false,
    };
    parts.iter().enumerate().any(|(i, name)| {
        let key = folder_key(name);
        let starts = |prefixes: &[&str]| prefixes.iter().any(|p| key.starts_with(p));
        holds_vendors(&parts[..i]) && (VENDORS.contains(&key.as_str()) || (starts(VENDOR_PREFIXES) && !starts(GAME_VENDOR_PREFIXES)))
    })
}

/// Folders the scan does not look for games in. Asked only while it looks for
/// them, never about a folder that is to be moved or deleted.
pub fn is_not_entered(dir: &Path) -> bool {
    let parts = parts(dir);
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    match parts.as_slice() {
        [.., name] if CODE_DIRS.contains(name) || *name == "windowsapps" => true,
        ["users", _, "appdata", "local", name] => LOCAL_CACHES.contains(name),
        [name] => DRIVE_DIRS.contains(name),
        _ => false,
    }
}

// ── Marks ────────────────────────────────────────────────────────────────

/// One entry of a folder. Links are left out by whoever lists it.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Lower-case.
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

/// Everything found in one candidate that tells a game from a program.
#[derive(Debug, Clone, Default)]
pub struct Evidence {
    marks: HashSet<Mark>,
    assets: usize,
    /// A program is written in the folder itself.
    source: bool,
    editor: bool,
}

/// Whether an entry of this (lower-case) name says "a program is written here".
/// Not `package.json`: RPG Maker and nw.js games ship one.
pub fn is_source_mark(name: &str) -> bool {
    matches!(name, ".git" | "cargo.toml" | "go.mod") || name.rsplit_once('.').is_some_and(|(_, ext)| PROJECT_FILES.contains(&ext))
}

impl Evidence {
    /// Notes the entries of the folder `depth` levels below the candidate.
    pub fn note_folder(&mut self, entries: &[Entry], depth: usize) {
        let mut stems: HashMap<&str, (bool, bool)> = HashMap::new();
        for Entry { name, is_dir, size } in entries {
            self.source |= depth == 0 && is_source_mark(name);
            if *is_dir {
                if GAME_DIRS.contains(&name.as_str()) {
                    self.marks.insert(Mark::Engine);
                }
                if REDIST_DIRS.contains(&name.as_str()) {
                    self.marks.insert(Mark::Play);
                }
                continue;
            }
            if let Some(patterns) = FILE_PATTERNS.as_ref().filter(|_| !name.starts_with(UNREAL_LOOKALIKE)) {
                self.marks.extend(patterns.matches(name).into_iter().filter_map(|i| FILE_MARKS.get(i)).map(|(mark, _)| *mark));
            }
            let Some((stem, ext)) = name.rsplit_once('.') else { continue };
            self.assets += usize::from(ASSET_EXTENSIONS.contains(&ext));
            match ext {
                "pak" if *size >= BIG_PAK_BYTES => {
                    self.marks.insert(Mark::BigPak);
                }
                "exe" => stems.entry(stem).or_default().0 = true,
                "pck" => stems.entry(stem).or_default().1 = true,
                _ => {}
            }
        }
        // Godot: the game's data beside the exe it is named after.
        if stems.values().any(|&(exe, pck)| exe && pck) {
            self.marks.insert(Mark::Engine);
        }
    }

    /// Notes one exe of the candidate, by its file stem.
    pub fn note_exe(&mut self, stem: &str, engine: EngineHint) {
        let stem = stem.to_lowercase();
        self.editor |= EDITORS.contains(&stem.as_str());
        if engine != EngineHint::None && !stem.starts_with(UNREAL_LOOKALIKE) {
            self.marks.insert(Mark::Engine);
        }
    }

    /// Adds what was found in another part of the same game.
    pub fn absorb(&mut self, part: &Self) {
        self.marks.extend(&part.marks);
        self.assets += part.assets;
        self.source |= part.source;
        self.editor |= part.editor;
    }

    /// An engine's mark: no other file changes the verdict any more.
    pub fn has_engine(&self) -> bool {
        self.marks.contains(&Mark::Engine)
    }

    fn hints(&self) -> usize {
        self.marks.iter().filter(|m| m.is_hint()).count() + usize::from(self.assets >= MANY_ASSETS)
    }
}

/// Whether the candidate `dir`, whose best exe is `best_stem`, is a game.
/// `source_above` (a program is written in a folder above it) and `is_console`
/// (the best exe is a console program) are asked only when the rest leaves it open.
/// With `Unsure`: whether its name may still tell (`name_check`). It may not
/// where something speaks for a program: a program's name is often a game's too.
pub fn weigh(
    evidence: &Evidence,
    dir: &Path,
    best_stem: &str,
    source_above: impl FnOnce() -> bool,
    is_console: impl FnOnce() -> bool,
) -> (Verdict, bool) {
    let best = folder_key(best_stem);
    if evidence.editor || BESIDE_GAMES.contains(&best.as_str()) {
        return (Verdict::Unsure, false);
    }
    let has = |mark: Mark| evidence.marks.contains(&mark);
    let place = place_of(dir);
    let in_app_data = place == Place::AppData;
    let browser = has(Mark::Browser);

    // Launchers and overlays live in AppData and ship the files stores leave.
    let made_as_game = evidence.has_engine() || (!in_app_data && has(Mark::Release));
    let strong = made_as_game || is_in_steam_library(dir) || (!in_app_data && has(Mark::Api) && !browser);
    let store_hint = if in_app_data { has(Mark::Release) || has(Mark::Api) } else { has(Mark::Api) && browser };
    let hints = evidence.hints() + usize::from(store_hint);

    if PROGRAMS.contains(&best.as_str()) && !made_as_game {
        // Steam sells programs as well.
        return (if strong { Verdict::Unsure } else { Verdict::No }, false);
    }
    if strong || (hints >= 2 && !browser && !in_app_data) {
        return (Verdict::Sure, false);
    }
    if evidence.source || source_above() {
        return (if hints > 0 { Verdict::Unsure } else { Verdict::No }, false);
    }
    let like_program = browser || (place != Place::Elsewhere && is_in_vendor_folder(dir));
    let like_program = like_program || is_console();
    if place != Place::Elsewhere && hints == 0 && like_program {
        return (Verdict::No, false);
    }
    (Verdict::Unsure, !like_program)
}

/// Directly in `steamapps\common`.
fn is_in_steam_library(dir: &Path) -> bool {
    matches!(parts(dir).as_slice(), [.., steamapps, common, _] if steamapps == "steamapps" && common == "common")
}

/// Whether Windows opens a console for this program. Reads its header only
/// (under 200 bytes); `None`: unreadable, or no Windows program.
pub fn is_console_exe(path: &Path) -> Option<bool> {
    const CONSOLE: u16 = 3;
    /// The subsystem field, counted from the PE signature (32 and 64 bit alike).
    const SUBSYSTEM_AT: usize = 24 + 68;
    let mut file = File::open(path).ok()?;
    let mut dos = [0u8; 64];
    file.read_exact(&mut dos).ok()?;
    let [b'M', b'Z', .., a, b, c, d] = dos else { return None };
    file.seek(SeekFrom::Start(u64::from(u32::from_le_bytes([a, b, c, d])))).ok()?;
    let mut header = [0u8; SUBSYSTEM_AT + 2];
    file.read_exact(&mut header).ok()?;
    let [b'P', b'E', 0, 0, .., low, high] = header else { return None };
    Some(u16::from_le_bytes([low, high]) == CONSOLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(evidence: &Evidence, dir: &Path, best: &str, source_above: impl FnOnce() -> bool, is_console: impl FnOnce() -> bool) -> Verdict {
        weigh(evidence, dir, best, source_above, is_console).0
    }

    #[test]
    fn a_name_may_tell_only_where_nothing_speaks_for_a_program() {
        let asks = |dir: &str, files: &[&str]| {
            let best = files.first().and_then(|f| f.strip_suffix(".exe")).unwrap_or_default();
            weigh(&evidence_of(files), Path::new(dir), best, || false, || false)
        };
        for place in PLACES {
            assert_eq!(asks(place, &["Tiny.exe"]), (Verdict::Unsure, true));
            assert_eq!(asks(place, &["Tiny.exe", "mss32.dll"]), (Verdict::Unsure, true));
            for files in [&["Dolphin.exe"][..], &["Unity.exe"], &["blender.exe", "steam_api64.dll"], &["Overlay.exe", "libcef.dll", "steam_api64.dll"]] {
                assert_eq!(asks(place, files), (Verdict::Unsure, false), "{files:?}");
            }
        }
        assert_eq!(asks(r"D:\Apps\Notes", &["Notes.exe", "app.asar"]), (Verdict::Unsure, false), "an Electron program");
        assert_eq!(asks(r"D:\Code\X", &["x.exe", "X.sln", "fmod.dll"]), (Verdict::Unsure, false), "someone's own game");
        assert_eq!(asks(r"C:\Program Files\Razer\X", &["x.exe", "mss32.dll"]), (Verdict::Unsure, false), "a vendor of programs");
        assert_eq!(asks(r"D:\Games\X", &["x.exe", "UnityPlayer.dll"]), (Verdict::Sure, false));
        let rustup = weigh(&evidence_of(&["rustup-init.exe"]), Path::new(r"D:\Tools\Rust"), "rustup-init", || false, || true);
        assert_eq!(rustup, (Verdict::Unsure, false), "a console program, named like a game");
    }

    /// A layout that exists only as a list of paths (`paks/` = a folder; `x.pak*` = a big file).
    fn evidence_of(files: &[&str]) -> Evidence {
        let mut folders: std::collections::BTreeMap<String, Vec<Entry>> = std::collections::BTreeMap::new();
        for file in files {
            let (path, size) = file.strip_suffix('*').map_or((*file, 1), |path| (path, BIG_PAK_BYTES));
            let path = path.to_lowercase();
            let names: Vec<&str> = path.split('/').collect();
            for (i, name) in names.iter().enumerate().filter(|(_, name)| !name.is_empty()) {
                let is_dir = i + 1 < names.len();
                let entries = folders.entry(names[..i].join("/")).or_default();
                if !entries.iter().any(|e| e.name == *name) {
                    entries.push(Entry { name: (*name).to_owned(), is_dir, size });
                }
            }
        }
        let mut evidence = Evidence::default();
        for (folder, entries) in &folders {
            evidence.note_folder(entries, if folder.is_empty() { 0 } else { folder.split('/').count() });
            for exe in entries.iter().filter_map(|e| e.name.strip_suffix(".exe")) {
                let unity = entries.iter().any(|e| e.is_dir && e.name == format!("{exe}_data"));
                let unreal = exe.ends_with("-win64-shipping");
                evidence.note_exe(exe, if unreal { EngineHint::UnrealShipping } else if unity { EngineHint::UnityPlayer } else { EngineHint::None });
            }
        }
        evidence
    }

    /// The verdict on `files` in `dir`, whose first file is the best exe.
    fn judge_as(dir: &str, files: &[&str], console: bool) -> Verdict {
        let best = files.first().and_then(|f| f.rsplit('/').next()).and_then(|f| f.rsplit_once('.')).map_or("", |(stem, _)| stem);
        verdict(&evidence_of(files), Path::new(dir), best, || false, || console)
    }

    fn judge(dir: &str, files: &[&str]) -> Verdict {
        judge_as(dir, files, false)
    }

    const PLACES: [&str; 2] = [r"D:\Games\X", r"C:\Program Files (x86)\X"];

    #[test]
    fn every_pattern_compiles() {
        assert!(FILE_PATTERNS.as_ref().is_some_and(|p| p.len() == FILE_MARKS.len()));
    }

    #[test]
    fn every_engine_leaves_a_mark() {
        let layouts: &[(&str, &[&str])] = &[
            ("Unity", &["Moon.exe", "Moon_Data/data.unity3d", "UnityPlayer.dll"]),
            ("Unity 2017", &["Old.exe", "Old_Data/globalgamemanagers"]),
            ("Unity by its data folder", &["Old.exe", "Old_Data/x.dll"]),
            ("Unreal", &["Stray.exe", "Engine/Binaries/x.dll", "Hk/Binaries/Win64/Hk-Win64-Shipping.exe"]),
            ("Unreal, 32 bit", &["Hk/Binaries/Win32/Hk-Win32-Shipping.exe"]),
            ("Unreal, development build", &["MyGame.exe", "MyGame/Content/Paks/MyGame.pak"]),
            ("Unreal 3", &["Binaries/Win32/Mirror.exe", "TdGame/CookedPC/a.upk"]),
            ("GameMaker", &["UNDERTALE.exe", "data.win", "options.ini"]),
            ("RPG Maker 2003", &["RPG_RT.exe", "RPG_RT.ldb"]),
            ("RPG Maker VX Ace", &["Game.exe", "Game.rgss3a", "System/RGSS301.dll"]),
            ("RPG Maker MV", &["Game.exe", "nw.dll", "package.json", "www/js/rpg_core.js"]),
            ("RPG Maker MZ", &["Game.exe", "nw.dll", "package.json", "js/rmmz_core.js"]),
            ("Ren'Py", &["Novel.exe", "Novel.py", "renpy/x.py", "lib/py3-windows-x86_64/python.exe"]),
            ("Godot", &["Brotato.exe", "Brotato.pck"]),
            ("LÖVE", &["Balatro.exe", "love.dll", "SDL2.dll"]),
            ("FNA", &["Celeste.exe", "FNA.dll", "Content/a.xnb"]),
            ("MonoGame", &["Stardew Valley.exe", "MonoGame.Framework.dll"]),
            ("Diablo II", &["Diablo II.exe", "Game.exe", "d2data.mpq"]),
            ("Age of Empires II", &["EMPIRES2.EXE", "Data/graphics.drs"]),
            ("Source", &["hl2.exe", "hl2/gameinfo.txt"]),
            ("CS 1.6", &["hl.exe", "cstrike/liblist.gam", "valve/maps/c1.bsp"]),
            ("Metin2", &["metin2.exe", "granny2.dll", "pack/item.epk"]),
            ("Silkroad", &["Silkroad.exe", "Media.pk2"]),
            ("League of Legends", &["LeagueClient.exe", "libcef.dll", "Game/DATA/FINAL/Global.wad.client"]),
            ("GOG", &["start.exe", "goggame-1207658924.info"]),
            ("Epic", &["start.exe", ".egstore/x.mancpn"]),
            ("a crack", &["start.exe", "CODEX.ini"]),
            ("Steam's API", &["start.exe", "steam_api64.dll"]),
            ("Heroes III", &["Heroes3.exe", "data/H3bitmap.lod", "MSS32.DLL", "BINKW32.DLL"]),
            ("Red Alert 2", &["RA2.exe", "ra2.mix", "cnc-ddraw.ini"]),
        ];
        for (name, files) in layouts {
            for place in PLACES {
                assert_eq!(judge(place, files), Verdict::Sure, "{name} in {place}");
            }
        }
    }

    #[test]
    fn games_without_a_mark_are_shown_not_lost() {
        let layouts: &[&[&str]] = &[&["Tiny.exe"], &["PRINCE.EXE", "PRINCE.DAT"], &["bin/x64/factorio.exe", "data/base/info.json"], &["Slay.exe", "desktop-1.0.jar"]];
        for files in layouts {
            for place in PLACES {
                assert_eq!(judge(place, files), Verdict::Unsure, "{files:?} in {place}");
            }
        }
    }

    #[test]
    fn store_files_in_appdata_are_only_a_hint() {
        let blitz = ["Blitz.exe", "steam_api64.dll", "chrome_100_percent.pak"];
        let red = ["REDlauncherX.exe", "EOSSDK-Win64-Shipping.dll", "Galaxy64.dll", "steam_api64.dll", "steam_appid.txt"];
        assert_eq!(judge(r"C:\Users\X\AppData\Local\Programs\Blitz", &blitz), Verdict::Unsure);
        assert_eq!(judge(r"C:\Users\X\AppData\Local\GOG.com\Red", &red), Verdict::Unsure);
        assert_eq!(judge(r"C:\Users\X\AppData\Local\Red", &["a.exe", "steam_api.dll", "bass.dll"]), Verdict::Unsure, "nor with another hint");
        assert_eq!(judge(r"C:\Users\X\AppData\Local\Moon", &["Moon.exe", "UnityPlayer.dll"]), Verdict::Sure, "an engine is one anywhere");
    }

    #[test]
    fn a_browser_app_with_steam_api_is_not_sure() {
        for place in PLACES {
            assert_eq!(judge(place, &["Overlay.exe", "libcef.dll", "steam_api64.dll"]), Verdict::Unsure);
            assert_eq!(judge(place, &["Overlay.exe", "libcef.dll", "steam_api64.dll", "mss32.dll", "a.big"]), Verdict::Unsure, "hints weigh less beside a browser");
            assert_eq!(judge(place, &["Overlay.exe", "libcef.dll", "steam_appid.txt"]), Verdict::Sure, "a release does not");
        }
    }

    #[test]
    fn eos_overlay_is_no_unreal_game() {
        let files = ["EpicOnlineServices.exe", "managedArtifacts/98bc/EOSOverlayRenderer-Win64-Shipping.exe"];
        assert!(!evidence_of(&files).has_engine());
        assert_eq!(judge(r"D:\Epic", &files), Verdict::Unsure);
    }

    #[test]
    fn an_editor_is_never_ticked_whatever_its_best_exe() {
        let unreal = ["Engine/Binaries/Win64/ShaderCompileWorker.exe", "Engine/Binaries/Win64/UnrealEditor.exe", "Engine/Binaries/Win64/EOSSDK-Win64-Shipping.dll"];
        let unity = ["Editor/Other.exe", "Editor/Unity.exe", "Editor/Data/PlaybackEngines/UnityPlayer.dll"];
        for place in PLACES {
            assert_eq!(judge(place, &unreal), Verdict::Unsure);
            assert_eq!(judge(place, &unity), Verdict::Unsure);
        }
    }

    #[test]
    fn marks_are_files_not_folders() {
        let files = ["Notes.exe", "chrome_100_percent.pak", "dist/chunks/mermaid.esm/chunk.mjs", "steam_api64.dll/x", "data.big/x"];
        assert_eq!(judge(r"D:\Apps\Notes", &files), Verdict::Unsure);
        assert_eq!(judge(r"C:\Program Files\Notes", &files), Verdict::No);
        assert_eq!(judge(r"D:\Games\X", &["a.exe", "_CommonRedist/", "mss32.dll"]), Verdict::Sure, "stores make this folder: a hint like any other");
    }

    #[test]
    fn source_maps_are_no_game_data() {
        let maps: Vec<String> = std::iter::once("App.exe".to_owned()).chain((0..100).map(|i| format!("js/{i}.map"))).chain((0..100).map(|i| format!("js/{i}.lua"))).collect();
        let files: Vec<&str> = maps.iter().map(String::as_str).chain(["mss32.dll"]).collect();
        assert_eq!(judge(r"D:\Apps\X", &files), Verdict::Unsure);
        let art: Vec<String> = std::iter::once("App.exe".to_owned()).chain((0..MANY_ASSETS).map(|i| format!("art/{i}.dds"))).collect();
        let files: Vec<&str> = art.iter().map(String::as_str).chain(["mss32.dll"]).collect();
        assert_eq!(judge(r"D:\Apps\X", &files), Verdict::Sure, "textures are");
    }

    #[test]
    fn codex_exe_is_no_crack_mark() {
        assert_eq!(judge(r"D:\Apps\Codex", &["codex.exe", "codex"]), Verdict::Unsure);
        assert_eq!(judge(r"D:\Games\X", &["x.exe", "codex.cfg"]), Verdict::Sure);
    }

    #[test]
    fn everyday_documents_are_no_marks() {
        assert_eq!(judge(r"D:\Apps\Muhasebe", &["Muhasebe.exe", "vfp9r.dll", "data/cari.dbf", "data/cari.cdx"]), Verdict::Unsure, "a FoxPro index");
        assert_eq!(judge(r"D:\Apps\Lab", &["Lab.exe", "samples/benzene.cdx"]), Verdict::Unsure, "a ChemDraw drawing");
        assert_eq!(judge(r"D:\Games\X", &["x.exe", "steam_api64.cdx"]), Verdict::Sure, "a crack's copy of Steam's library");
        assert_eq!(judge(r"D:\Apps\Notlar", &["Notlar.exe", "Aksoy Ltd.docx", "ddraw.dll"]), Verdict::Unsure);
        assert_eq!(judge(r"D:\Games\X", &["x.exe", "AkSoundEngine.dll", "ddraw.dll"]), Verdict::Sure);
    }

    #[test]
    fn a_name_is_compared_with_all_its_letters() {
        for stem in ["Çcode.exe", "Гитgit.exe", "vlcé.exe"] {
            assert_eq!(judge(r"D:\Games\X", &[stem]), Verdict::Unsure, "{stem}");
        }
        for stem in ["Notepad++.exe", "CPU-Z_x64.exe", "OBS64.exe"] {
            assert_eq!(judge(r"D:\Apps\X", &[stem]), Verdict::No, "{stem}");
        }
    }

    #[test]
    fn two_hints_are_sure_one_is_not() {
        for place in PLACES {
            assert_eq!(judge(place, &["play.exe", "binkw32.dll", "fmodex.dll"]), Verdict::Sure);
            assert_eq!(judge(place, &["play.exe", "fmodex.dll", "mss32.dll", "music.bank"]), Verdict::Unsure, "three of one kind are one hint");
            assert_eq!(judge(place, &["play.exe", "data.pak*", "fmodex.dll"]), Verdict::Sure);
            assert_eq!(judge(place, &["play.exe", "resources.pak", "fmodex.dll"]), Verdict::Unsure, "a small pak is a browser's");
        }
    }

    #[test]
    fn package_json_is_no_source_code() {
        assert_eq!(judge(r"D:\Games\CrossCode", &["CrossCode.exe", "nw.dll", "package.json"]), Verdict::Unsure);
        assert_eq!(judge(r"D:\Code\X", &["x.exe", "Cargo.toml"]), Verdict::No);
        assert_eq!(judge(r"D:\Code\X", &["x.exe", "X.sln", "fmod.dll"]), Verdict::Unsure, "someone writes a game there");
        assert_eq!(judge(r"D:\Code\X", &["x.exe", "sub/X.sln"]), Verdict::Unsure, "only beside the exe or above");
        let above = |files: &[&str]| verdict(&evidence_of(files), Path::new(r"D:\Code\X\out"), "x", || true, || false);
        assert_eq!(above(&["x.exe"]), Verdict::No);
        assert_eq!(above(&["x.exe", "UnityPlayer.dll"]), Verdict::Sure, "a built game");
    }

    #[test]
    fn emulators_are_never_ticked() {
        for files in [
            &["Dolphin.exe", "Sys/a.ini", "SDL2.dll"][..],
            &["retroarch.exe", "discord_game_sdk.dll", "ffx_fsr.dll", "bass.dll"],
            &["pcsx2-qt.exe", "UnityPlayer.dll"],
        ] {
            for place in PLACES.into_iter().chain([r"D:\Steam\steamapps\common\X"]) {
                assert_eq!(judge(place, files), Verdict::Unsure, "{files:?} in {place}");
            }
        }
    }

    #[test]
    fn known_programs_are_not_listed_unless_something_says_game() {
        assert_eq!(judge(r"D:\Apps\Blender", &["blender.exe"]), Verdict::No);
        assert_eq!(judge(r"D:\Apps\Blender", &["blender.exe", "fmod.dll", "ddraw.dll"]), Verdict::No);
        assert_eq!(judge(r"D:\Steam\steamapps\common\Blender", &["blender.exe"]), Verdict::Unsure, "Steam sells programs");
        assert_eq!(judge(r"D:\Apps\Blender", &["blender.exe", "steam_api64.dll"]), Verdict::Unsure);
        assert_eq!(judge(r"D:\Games\Everything", &["Everything.exe", "E/Binaries/Win64/E-Win64-Shipping.exe"]), Verdict::Sure, "a game of that name");
        assert_eq!(judge(r"D:\Games\Everything", &["Everything.exe", "goggame-1.info"]), Verdict::Sure);
    }

    #[test]
    fn a_vendor_folder_is_no_but_a_game_in_it_is_sure() {
        for dir in [r"C:\Program Files\NVIDIA Corporation\Tool", r"C:\Program Files\Microsoft Office", r"C:\Users\X\AppData\Local\Programs\Microsoft VS Code"] {
            assert_eq!(judge(dir, &["thing.exe"]), Verdict::No, "{dir}");
            assert_eq!(judge(dir, &["thing.exe", "UnityPlayer.dll"]), Verdict::Sure, "{dir}");
            assert_eq!(judge(dir, &["thing.exe", "mss32.dll"]), Verdict::Unsure, "{dir}: a hint keeps it in sight");
        }
        assert_eq!(judge(r"D:\Games\Razer", &["thing.exe"]), Verdict::Unsure, "only where programs install themselves");
        assert_eq!(judge(r"C:\Program Files\Studio\Razer", &["thing.exe"]), Verdict::Unsure);
    }

    #[test]
    fn microsoft_games_is_no_vendor() {
        for dir in [r"C:\Program Files (x86)\Microsoft Games\Age of Empires III", r"C:\Program Files\Microsoft Studios\X"] {
            assert_eq!(judge(dir, &["age3.exe"]), Verdict::Unsure, "{dir}");
        }
        assert_eq!(judge(r"C:\Program Files\Microsoft GameInput", &["x.exe"]), Verdict::No);
    }

    #[test]
    fn a_console_program_is_no_game_only_where_programs_live() {
        assert_eq!(judge_as(r"C:\Program Files\X", &["x.exe"], true), Verdict::No);
        assert_eq!(judge_as(r"C:\ProgramData\X", &["x.exe"], true), Verdict::No);
        assert_eq!(judge_as(r"C:\Program Files\X", &["x.exe", "ddraw.dll"], true), Verdict::Unsure);
        assert_eq!(judge_as(r"D:\Games\X", &["x.exe"], true), Verdict::Unsure);
    }

    #[test]
    fn temp_is_no_program_place() {
        assert_eq!(place_of(Path::new(r"C:\Users\X\AppData\Local\Temp\abc\Hades")), Place::Elsewhere);
        assert_eq!(place_of(Path::new(r"C:\Users\X\AppData\Roaming\itch\apps\Hades")), Place::Elsewhere);
        assert_eq!(place_of(Path::new(r"C:\Users\X\AppData\Local\Hades")), Place::AppData);
        assert_eq!(place_of(Path::new(r"C:\Program Files (x86)\Hades")), Place::Program);
        assert_eq!(place_of(Path::new("d:/program files/Hades")), Place::Program);
        assert_eq!(place_of(Path::new(r"C:\ProgramData\Hades")), Place::Program);
        assert_eq!(place_of(Path::new(r"D:\Games\Program Files\Hades")), Place::Elsewhere);
    }

    #[test]
    fn folders_without_games_are_known_by_name_and_place() {
        for dir in [
            r"D:\code\node_modules",
            r"D:\py\site-packages",
            r"C:\Program Files\WindowsApps",
            r"C:\Users\X\AppData\Local\Temp",
            r"C:\Users\X\AppData\Local\Package Cache",
            r"C:\ESD",
            r"C:\$WinREAgent",
        ] {
            assert!(is_not_entered(Path::new(dir)), "{dir}");
        }
        for dir in [r"D:\Games\Packages", r"D:\Games\ESD", r"D:\Microsoft", r"C:\Program Files\NVIDIA Corporation", r"C:\Users\X\AppData\Roaming\Microsoft", r"D:\"] {
            assert!(!is_not_entered(Path::new(dir)), "{dir}");
        }
    }

    #[test]
    fn a_console_program_is_told_by_its_header() -> std::io::Result<()> {
        let path = std::env::temp_dir().join(format!("vanta-pe-{}.exe", uuid::Uuid::new_v4()));
        let exe = |subsystem: u8| {
            let mut bytes = vec![0u8; 256];
            bytes[..2].copy_from_slice(b"MZ");
            bytes[60] = 128;
            bytes[128..132].copy_from_slice(b"PE\0\0");
            bytes[128 + 24 + 68] = subsystem;
            bytes
        };
        let read = |bytes: &[u8]| std::fs::write(&path, bytes).map(|()| is_console_exe(&path));
        let answers = [read(&exe(3))?, read(&exe(2))?, read(b"MZ")?, read(&[0; 200])?];
        std::fs::remove_file(&path)?;
        assert_eq!(answers, [Some(true), Some(false), None, None]);
        assert_eq!(is_console_exe(&path), None, "gone");
        Ok(())
    }
}
