//! Repack installer assistant (FitGirl and other Inno Setup repacks): the
//! rules and file work behind "Kurulumu başlat". Nothing here starts a
//! process — the service does, only after the user's click.
//!
//! # Interface
//! - [`find_setups`]: the installers in a finished download's folder or one
//!   folder below: `setup.exe` (any case), else every `setup_*.exe` and the
//!   like, the biggest first; with the MD5 manifests next to it (`MD5\*.md5`)
//!   and whether Inno Setup made it. [`is_game_program`] and
//!   [`is_support_folder`] tell a game's own program from the rest.
//! - [`parse_manifest`] + [`resolve_entry`] + [`verify`]: a pure-Rust MD5
//!   check of the files a manifest lists, streamed (1 MiB buffer). An entry
//!   that would leave the download's folder (`..` past it, absolute paths,
//!   drive letters, alternate data streams) is refused, never read.
//! - [`inno_args`]: the only argument line an installer is ever given (its
//!   own wizard, folder set, no shortcuts, no restart), and only one that is
//!   known to be Inno Setup's.
//! - [`classify`]: how a run ended, from the exit code and what it left in
//!   the folder ([`fresh_uninstaller`]); [`helper_kind`] names the redist
//!   installers and the file checker a repack may start meanwhile.
//! - [`redist_components`]: the redistributables among the components the
//!   installer wrote to its uninstall record (`core::inno`).
//! - [`installed_manifests`]: the MD5 lists an installed repack keeps
//!   (`_Redist\*.md5`, `MD5\*.md5`), for [`verify`] against the game folder.
//! - [`check_target`]: where a game may be installed (absolute, no `..`, not
//!   a drive root, not a system folder); [`check_new_target`]: before one is
//!   put there.
//! - [`suggested_name`]: a game folder name from a repack title.
//! - [`delete_listed`]: removes exactly the files the torrent downloaded, and
//!   the folders they came in once those are empty (the installed game is never
//!   touched); [`ensure_closed`] first refuses
//!   while an installer among them is still open.
//! - [`is_fresh_target`] + [`remove_partial`]: an engine run that did not
//!   finish may have its files removed, only when its folder was new or
//!   empty before it (nothing of the user's can be in it).
//!   [`changed_since`]: whether something else came into it later.
//!
//! Links and junctions are never followed by any walk here.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use md5::{Digest, Md5};
use serde::Serialize;

use super::model::{CompletedFile, InstallPhase};
use super::paths::{self, Forbidden};
use super::played::parts;
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::folder_move::{MoveError, drive_is_there};
use crate::core::folder_remove::{Removal, remove_file, remove_folder, remove_tree};
use crate::core::inno::UNINSTALL_DIR;
use crate::core::links::is_link;
use crate::core::store_roots::place_of;

/// File name of an Inno Setup repack's installer (compared ignoring case).
const SETUP_NAME: &str = "setup.exe";
/// Folder holding the MD5 manifests (compared ignoring case).
const MD5_DIR: &str = "md5";
/// A manifest larger than this is not a manifest.
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const READ_BUFFER: usize = 1024 * 1024;
/// How far into an installer its maker is looked for (measured: within the
/// first 150 KB; icons can push it further back).
const MAKER_WITHIN: u64 = 4 * 1024 * 1024;
/// Inno Setup's own name in its installers: the manifest, or the data's header.
const INNO_MARKS: [&[u8]; 2] = [b"JR.Inno.Setup", b"Inno Setup Setup Data"];
/// Progress is reported at most every this many bytes within a file.
const PROGRESS_EVERY: u64 = 32 * 1024 * 1024;
/// Names in a verify report are capped so a broken repack cannot flood IPC.
const MAX_LISTED: usize = 50;
/// What Windows answers whoever wants to write to a program that runs.
const SHARING_VIOLATION: i32 = 32;
/// Folders of an installed repack holding its MD5 lists (ignoring case).
const INSTALLED_MD5_DIRS: [&str; 2] = ["_redist", "md5"];
/// Inno Setup exit codes: cancelled before / during the installation.
const INNO_CANCELLED_BEFORE: i32 = 2;
const INNO_CANCELLED_DURING: i32 = 5;
/// File times may be rounded (FAT: 2 s); an uninstall log this much older
/// than the start still counts as written by this run.
const FRESH_SLACK_SECS: i64 = 2;

/// An installer in a finished download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupLocation {
    pub setup: PathBuf,
    /// `*.md5` files in the `MD5` folder next to it.
    pub manifests: Vec<PathBuf>,
    /// Made with Inno Setup: it understands [`inno_args`].
    pub inno: bool,
    /// Its own size and that of its parts (`<name>-1.bin`).
    pub bytes: u64,
}

impl SetupLocation {
    fn new(setup: PathBuf, bytes: u64) -> Self {
        let manifests = setup.parent().map(|dir| manifests_in(dir, &[MD5_DIR])).unwrap_or_default();
        Self { inno: is_inno(&setup), manifests, setup, bytes }
    }

    /// A plain `setup.exe`.
    pub fn is_repack(&self) -> bool {
        self.setup.file_name().is_some_and(|name| name.eq_ignore_ascii_case(SETUP_NAME))
    }

    /// Its path inside the download's folder.
    pub fn relative_to(&self, root: &Path) -> String {
        self.setup.strip_prefix(root).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// Whether Inno Setup made this installer. Reads only its beginning.
fn is_inno(setup: &Path) -> bool {
    let Ok(file) = fs::File::open(setup) else { return false };
    let mut head = Vec::new();
    if file.take(MAKER_WITHIN).read_to_end(&mut head).is_err() {
        return false;
    }
    INNO_MARKS.iter().any(|mark| head.windows(mark.len()).any(|part| part == *mark))
}

/// The entries of a folder that are real files or folders, never links, by name.
pub fn entries(dir: &Path) -> Vec<(PathBuf, String, fs::Metadata)> {
    let Ok(read) = fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(PathBuf, String, fs::Metadata)> = read
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            if is_link(&meta) {
                return None;
            }
            Some((entry.path(), entry.file_name().to_string_lossy().into_owned(), meta))
        })
        .collect();
    found.sort_by_key(|a| a.1.to_lowercase());
    found
}

/// `setup.exe` in this folder.
fn setup_in(dir: &Path) -> Option<SetupLocation> {
    let found = entries(dir).into_iter().find(|(_, name, meta)| meta.is_file() && name.eq_ignore_ascii_case(SETUP_NAME));
    found.map(|(path, _, meta)| SetupLocation::new(path, meta.len()))
}

/// The installers in this folder that are named after what they install.
fn named_setups_in(dir: &Path) -> Vec<SetupLocation> {
    let files: Vec<(PathBuf, String, u64)> =
        entries(dir).into_iter().filter(|(_, _, meta)| meta.is_file()).map(|(path, name, meta)| (path, name.to_lowercase(), meta.len())).collect();
    let parts = |stem: &str| -> u64 {
        files.iter().filter(|(_, name, _)| name.ends_with(".bin") && name.starts_with(stem)).map(|(_, _, len)| len).sum()
    };
    files
        .iter()
        .filter(|(_, name, _)| is_installer_name(name))
        .map(|(path, name, len)| SetupLocation::new(path.clone(), len.saturating_add(parts(name.trim_end_matches(".exe")))))
        .collect()
}

/// `setup_hades_1.38.exe`, `install.exe`, `hades_setup.exe` (lower case);
/// never a redistributable's.
pub fn is_installer_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".exe") else { return false };
    let first = ["setup_", "setup-", "setup ", "install_", "install-"].iter().any(|p| stem.starts_with(p));
    let last = ["_setup", "-setup", " setup", "installer"].iter().any(|s| stem.ends_with(s));
    (first || last || matches!(stem, "setup" | "install")) && helper_kind(name).is_none() && !stem.contains("redist")
}

/// A folder of runtimes or tools, not of the game.
pub fn is_support_folder(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains("redist") || matches!(name.as_str(), "__installer" | "directx" | "dotnet" | "dotnetfx")
}

/// Programs that come with games and repacks but are not the game.
const TOOL_PROGRAMS: &[&str] = &[
    "unins", "unitycrash", "crashreport", "crashhandler", "crashpad", "crashsender", "ueprereq", "ue4prereq", "directx", "dotnet", "patch_",
    "verify", "autorun",
];

/// An `.exe` that can be the game itself.
pub fn is_game_program(name: &str) -> bool {
    let name = name.to_lowercase();
    name.ends_with(".exe")
        && helper_kind(&name).is_none()
        && !is_installer_name(&name)
        && !TOOL_PROGRAMS.iter().any(|tool| name.starts_with(tool))
        && !matches!(name.as_str(), "7z.exe" | "7za.exe" | "winrar.exe" | "unrar.exe")
}

/// `*.md5` files in the folders of `dir` named one of `folders` (any case).
fn manifests_in(dir: &Path, folders: &[&str]) -> Vec<PathBuf> {
    entries(dir)
        .into_iter()
        .filter(|(_, name, kind)| kind.is_dir() && folders.iter().any(|f| name.eq_ignore_ascii_case(f)))
        .flat_map(|(md5_dir, _, _)| entries(&md5_dir))
        .filter(|(path, _, kind)| kind.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md5")))
        .map(|e| e.0)
        .collect()
}

/// The MD5 lists an installed repack keeps next to the game
/// (FitGirl: `_Redist\fitgirl.md5`, paths relative to that folder).
pub fn installed_manifests(target: &Path) -> Vec<PathBuf> {
    manifests_in(target, &INSTALLED_MD5_DIRS)
}

/// `setup.exe` in `root` itself, else in one of its folders (alphabetical);
/// without one, every other installer there, the biggest first.
pub fn find_setups(root: &Path) -> Vec<SetupLocation> {
    if !fs::symlink_metadata(root).is_ok_and(|meta| meta.is_dir() && !is_link(&meta)) {
        return Vec::new();
    }
    let below = entries(root).into_iter().filter(|(_, name, kind)| kind.is_dir() && !is_support_folder(name)).map(|e| e.0);
    let dirs: Vec<PathBuf> = std::iter::once(root.to_path_buf()).chain(below).collect();
    if let Some(setup) = dirs.iter().find_map(|dir| setup_in(dir)) {
        return vec![setup];
    }
    let mut found: Vec<SetupLocation> = dirs.iter().flat_map(|dir| named_setups_in(dir)).collect();
    found.sort_by_key(|setup| std::cmp::Reverse(setup.bytes));
    found
}

/// One line of an MD5 manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestEntry {
    pub md5: [u8; 16],
    /// As written, relative to the manifest's folder.
    pub path: String,
}

fn hex_digest(text: &str) -> Option<[u8; 16]> {
    if text.len() != 32 || !text.is_ascii() {
        return None;
    }
    let mut out = [0_u8; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Reads `<32 hex> *<path>` / `<32 hex>  <path>` lines; blank lines and
/// `;` / `#` comments are skipped, anything else malformed is ignored.
pub fn parse_manifest(text: &str) -> Vec<ManifestEntry> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                return None;
            }
            let (hash, rest) = line.split_at_checked(32)?;
            if !rest.starts_with([' ', '\t']) {
                return None;
            }
            let path = rest.trim_start().trim_start_matches('*').trim();
            if path.is_empty() {
                return None;
            }
            Some(ManifestEntry { md5: hex_digest(hash)?, path: path.to_owned() })
        })
        .collect()
}

/// The file a manifest entry names: `rel` read from `base` (the manifest's
/// folder), which must lie inside `root`. `None` when the entry would leave
/// `root` or is not a plain relative path.
pub fn resolve_entry(root: &Path, base: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains(':') || rel.starts_with(['\\', '/']) {
        return None;
    }
    let mut stack: Vec<String> = Vec::new();
    for part in base.strip_prefix(root).ok()?.components() {
        match part {
            Component::Normal(name) => stack.push(name.to_string_lossy().into_owned()),
            _ => return None,
        }
    }
    for part in rel.split(['\\', '/']) {
        match part {
            "" | "." => {}
            ".." => {
                stack.pop()?;
            }
            name if paths::is_safe_part(name) => stack.push(name.to_owned()),
            _ => return None,
        }
    }
    if stack.is_empty() {
        return None;
    }
    Some(stack.iter().fold(root.to_path_buf(), |path, part| path.join(part)))
}

/// Live progress of a verification (`vanta://install-verify`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyProgress {
    pub files_done: u32,
    pub files_total: u32,
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// The file being read, as the manifest names it.
    pub current: String,
}

/// Outcome of a verification.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub ok: u32,
    pub corrupt: u32,
    pub missing: u32,
    /// Entries refused because they point outside the download's folder.
    pub rejected: u32,
    /// Names of corrupt and missing files (at most 50).
    pub problems: Vec<String>,
    /// No manifest was found: nothing could be checked.
    pub no_manifest: bool,
}

fn note(report: &mut VerifyReport, name: &str) {
    if report.problems.len() < MAX_LISTED {
        report.problems.push(name.to_owned());
    }
}

/// MD5 of the file at `path`, read in chunks; `progress(bytes)` after each.
fn md5_of(path: &Path, mut progress: impl FnMut(u64)) -> std::io::Result<[u8; 16]> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Md5::new();
    let mut buffer = vec![0_u8; READ_BUFFER];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(buffer.get(..read).unwrap_or_default());
        progress(read as u64);
    }
    Ok(hasher.finalize().into())
}

/// A real file (not a link) and its size.
fn plain_file(path: &Path) -> Option<u64> {
    let meta = fs::symlink_metadata(path).ok()?;
    (meta.is_file() && !is_link(&meta)).then_some(meta.len())
}

/// Checks every file the manifests list against its MD5. `root` is the
/// download's folder; entries leaving it are counted as rejected. Files that
/// are not in `chosen` were never downloaded (the user left them out): they
/// are neither read nor counted. An empty `chosen` checks every entry.
/// Blocking.
pub fn verify(root: &Path, manifests: &[PathBuf], chosen: &[CompletedFile], mut on_progress: impl FnMut(&VerifyProgress)) -> AppResult<VerifyReport> {
    let mut report = VerifyReport { no_manifest: manifests.is_empty(), ..VerifyReport::default() };
    let chosen: HashSet<String> = chosen.iter().map(|file| file.path.to_lowercase()).collect();
    let mut jobs: Vec<(String, Option<PathBuf>, [u8; 16])> = Vec::new();
    for manifest in manifests {
        let Some(size) = plain_file(manifest) else { continue };
        if size > MAX_MANIFEST_BYTES {
            continue;
        }
        let bytes = fs::read(manifest)?;
        let base = manifest.parent().unwrap_or(root);
        for entry in parse_manifest(&String::from_utf8_lossy(&bytes)) {
            let target = resolve_entry(root, base, &entry.path);
            if target.is_none() {
                report.rejected += 1;
                continue;
            }
            let within = target.as_deref().and_then(|path| path.strip_prefix(root).ok());
            let within = within.map(|path| path.to_string_lossy().replace('\\', "/").to_lowercase());
            if !chosen.is_empty() && within.is_some_and(|path| !chosen.contains(&path)) {
                continue;
            }
            jobs.push((entry.path, target, entry.md5));
        }
    }
    let files_total = u32::try_from(jobs.len()).unwrap_or(u32::MAX);
    let bytes_total = jobs.iter().filter_map(|(_, path, _)| path.as_deref().and_then(plain_file)).sum();
    let mut progress = VerifyProgress { files_done: 0, files_total, bytes_done: 0, bytes_total, current: String::new() };
    for (name, path, expected) in jobs {
        progress.current = name.clone();
        on_progress(&progress);
        let Some(path) = path.filter(|p| plain_file(p).is_some()) else {
            report.missing += 1;
            note(&mut report, &name);
            progress.files_done += 1;
            continue;
        };
        let mut since_report = 0_u64;
        let actual = md5_of(&path, |read| {
            progress.bytes_done += read;
            since_report += read;
            if since_report >= PROGRESS_EVERY {
                since_report = 0;
                on_progress(&progress);
            }
        });
        match actual {
            Ok(actual) if actual == expected => report.ok += 1,
            _ => {
                report.corrupt += 1;
                note(&mut report, &name);
            }
        }
        progress.files_done += 1;
    }
    progress.current.clear();
    on_progress(&progress);
    Ok(report)
}

/// The Inno Setup arguments for installing into `target`: the installer's
/// own wizard (its component page is where redistributables are unticked),
/// no Start menu folder, no optional tasks (desktop / Quick Launch
/// shortcuts), no restart.
pub fn inno_args(target: &Path) -> AppResult<String> {
    let dir = target
        .to_str()
        .filter(|t| !t.contains('"') && !t.ends_with('\\') && !t.chars().any(char::is_control))
        .ok_or_else(|| AppError::InvalidInput("Kurulum klasörünün yolu desteklenmiyor".into()))?;
    Ok(format!(r#"/DIR="{dir}" /NOICONS /TASKS="" /NORESTART"#))
}

/// How an installer run ended. `exit` is its exit code when it could be
/// read; `fresh_uninstaller` says the run left an uninstall log in the
/// folder; `written` is the folder's size afterwards. A repack that cancels
/// from its own code may exit with 0, but it rolls back through its
/// uninstaller, which takes the log with it.
pub fn classify(exit: Option<i32>, fresh_uninstaller: bool, written: u64) -> InstallPhase {
    match exit {
        Some(INNO_CANCELLED_BEFORE | INNO_CANCELLED_DURING) => InstallPhase::Cancelled,
        Some(code) if code != 0 => InstallPhase::Failed,
        _ if fresh_uninstaller => InstallPhase::Completed,
        _ if written == 0 => InstallPhase::Cancelled,
        _ => InstallPhase::Uncertain,
    }
}

/// A file modified at `modified` counts as written by a run begun at
/// `started_at` (Unix seconds), within the rounding slack.
fn written_since(modified: i64, started_at: i64) -> bool {
    modified >= started_at.saturating_sub(FRESH_SLACK_SECS)
}

/// Whether `target` holds an Inno uninstall log (`unins*.dat`, not a link)
/// written since `started_at`: directly, or in its `Uninstall` folder, where
/// DODI's installers put it. Blocking.
pub fn fresh_uninstaller(target: &Path, started_at: i64) -> bool {
    let fresh_log = |path: &Path, name: &str, kind: &fs::Metadata| {
        let name = name.to_ascii_lowercase();
        kind.is_file()
            && name.starts_with("unins")
            && name.ends_with(".dat")
            && fs::symlink_metadata(path)
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .and_then(|since| i64::try_from(since.as_secs()).ok())
                .is_some_and(|modified| written_since(modified, started_at))
    };
    entries(target).into_iter().any(|(path, name, kind)| {
        fresh_log(&path, &name, &kind)
            || (kind.is_dir()
                && name.eq_ignore_ascii_case(UNINSTALL_DIR)
                && entries(&path).iter().any(|(path, name, kind)| fresh_log(path, name, kind)))
    })
}

/// A program a repack installer starts while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Helper {
    /// A DirectX / Visual C++ / .NET / XNA / OpenAL redistributable.
    Redist,
    /// QuickSFV, the after-install file check.
    FileCheck,
}

/// Executable name prefixes of redistributable installers.
const REDIST_PROCESSES: &[&str] = &["vc_redist", "vcredist", "dxsetup", "dxwebsetup", "oalinst", "xnafx", "dotnetfx", "ndp4"];

/// What a process is, by its executable name (`vc_redist.x64.exe`, …).
pub fn helper_kind(process_name: &str) -> Option<Helper> {
    let name = process_name.to_ascii_lowercase();
    let stem = name.strip_suffix(".exe")?;
    if stem == "quicksfv" {
        return Some(Helper::FileCheck);
    }
    REDIST_PROCESSES.iter().any(|prefix| stem.starts_with(prefix)).then_some(Helper::Redist)
}

/// Component name parts that mean a redistributable.
const REDIST_COMPONENTS: &[&str] = &["directx", "dx", "vc", "msvc", "physx", "xna", "dotnet", "net", "openal"];

/// The components among `names` that install a redistributable
/// (`directx`, `redist\vcredist`, `vc2015`, …), as written.
pub fn redist_components(names: &[String]) -> Vec<String> {
    let is_redist = |part: &str| {
        let part = part.to_ascii_lowercase();
        part.contains("redist")
            || REDIST_COMPONENTS.contains(&part.as_str())
            || ["directx", "physx", "dotnet", "vc20", "vc_", "msvc"].iter().any(|p| part.starts_with(p))
    };
    names.iter().filter(|name| name.split(['\\', '/']).any(is_redist)).cloned().collect()
}

/// Where a game may be installed: an absolute folder (it may not exist
/// yet; its nearest existing parent is resolved and checked like a
/// download folder), never a drive root or a system folder. A new folder on
/// the system drive is fine (`C:\Oyunlar\Oyun`): only the root itself is not.
pub fn check_target(raw: &str, forbidden: &Forbidden) -> AppResult<PathBuf> {
    let refused = |why: &str| AppError::InvalidInput(format!("Kurulum klasörü kullanılamaz: {why}"));
    let path = PathBuf::from(raw.trim());
    if !path.is_absolute() {
        return Err(refused("tam bir yol olmalı (ör. D:\\Oyunlar\\Oyun)"));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return Err(refused("yolda \"..\" olamaz"));
    }
    let mut existing = path.clone();
    let mut missing: Vec<String> = Vec::new();
    while !existing.exists() {
        let name = existing.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| refused("sürücü bulunamadı"))?;
        if !paths::is_safe_part(&name) {
            return Err(refused("klasör adı Windows'ta geçersiz"));
        }
        missing.push(name);
        existing = existing.parent().map(Path::to_path_buf).ok_or_else(|| refused("sürücü bulunamadı"))?;
    }
    let meta = fs::symlink_metadata(&existing)?;
    if is_link(&meta) || !meta.is_dir() {
        return Err(refused("bir klasör değil ya da bağlantı"));
    }
    let system = || refused("sistem klasörlerine (Windows, Program Files, ProgramData) kurulamaz");
    let around = Forbidden { exactly: if missing.is_empty() { forbidden.exactly.clone() } else { Vec::new() }, trees: forbidden.trees.clone() };
    let base = paths::check_destination(&existing.to_string_lossy(), &around).map_err(|_| system())?;
    let target = missing.iter().rev().fold(base, |path, part| path.join(part));
    // Also a system folder that is not there yet: as written, then as the
    // folder it really is (a short name, `RUNNER~1`, would hide it from one).
    if [&path, &target].into_iter().any(|at| paths::is_forbidden(at, forbidden, Path::to_path_buf)) {
        return Err(system());
    }
    if !target.components().any(|c| matches!(c, Component::Normal(_))) {
        return Err(refused("sürücünün köküne kurulamaz; bir klasör seç"));
    }
    Ok(target)
}

/// [`check_target`] for a game that is about to go there: not Steam's own
/// games folder either. Steam does not know the game, and the library would
/// leave moving and removing it to Steam.
pub fn check_new_target(raw: &str, forbidden: &Forbidden) -> AppResult<PathBuf> {
    let target = check_target(raw, forbidden)?;
    // Asked for something in the target, so `steamapps\common` itself counts too.
    if place_of(&target.join("game")).is_some() { Err(MoveError::TargetSteam.into()) } else { Ok(target) }
}

/// Whether one folder is the other or lies inside it (Windows: case is
/// ignored). An install folder may not overlap the download it comes from,
/// or cleaning the setup files could touch the game. The places they really
/// are count: a short name (`RUNNER~1`) or a link leads to the same folder.
/// Blocking.
pub fn overlaps(a: &Path, b: &Path) -> bool {
    let (a, b) = (parts(a), parts(b));
    let shared = a.len().min(b.len());
    a[..shared] == b[..shared]
}

/// Words that end a repack title's game name: version, build, extras, groups.
const TITLE_STOPS: &[&str] = &[
    ", v", " v0", " v1", " v2", " v3", " v4", " v5", " v6", " v7", " v8", " v9", " - v", " build ", ", build", " + ",
    " – ", " — ", " - fitgirl", " -fitgirl", " - dodi", " repack", " multi", " update ",
];

/// A folder name for the installed game: `Elden Ring - Shadow of the
/// Erdtree` from `Elden Ring: Shadow of the Erdtree, v1.12 + 5 DLCs [FitGirl Repack]`.
pub fn suggested_name(title: &str) -> String {
    // Bracketed parts go first: `[FitGirl Repack]`, `(2024)`, `{Build 1}`.
    let mut depth = 0_i32;
    let mut plain = String::with_capacity(title.len());
    for c in title.chars() {
        match c {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth = (depth - 1).max(0),
            c if depth == 0 => plain.push(if c == '_' || c == '.' { ' ' } else { c }),
            _ => {}
        }
    }
    let lower = plain.to_lowercase();
    let cut = TITLE_STOPS.iter().filter_map(|stop| lower.find(stop)).filter(|&at| at > 0).min().unwrap_or(plain.len());
    let name = plain.get(..cut).unwrap_or(&plain).replace(':', " -");
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_matches(|c: char| c == '-' || c == ',' || c.is_whitespace());
    paths::folder_name(name, "Oyun")
}

/// Total size of the files under `dir`, links not followed. Blocking.
pub fn dir_size(dir: &Path) -> u64 {
    dir_tally(dir).0
}

/// [`dir_size`] and how many files it counted. Blocking.
pub fn dir_tally(dir: &Path) -> (u64, u64) {
    let mut total = 0_u64;
    let mut files = 0_u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = fs::read_dir(&dir) else { continue };
        for entry in read.filter_map(Result::ok) {
            let Ok(meta) = entry.metadata() else { continue };
            if is_link(&meta) {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
                files += 1;
            }
        }
    }
    (total, files)
}

/// Refuses while one of a download's installers is open: Windows then lets
/// nobody write to it. Whoever started it, it still reads the files around
/// it. Changes nothing. Blocking.
pub fn ensure_closed(setups: &[SetupLocation]) -> AppResult<()> {
    for setup in setups {
        match fs::OpenOptions::new().write(true).open(&setup.setup) {
            Err(err) if err.raw_os_error() == Some(SHARING_VIOLATION) => {
                return Err(AppError::InvalidCoded {
                    message: "Kurulum programı hâlâ açık; kurulum dosyaları silinmedi".into(),
                    code: ErrorCode::new("torrent.setupOpen"),
                });
            }
            _ => {}
        }
    }
    Ok(())
}

/// Deletes the downloaded files listed in `files` from `root`, then the
/// folders they came in, as far as those are empty now. Anything else in the
/// folder stays, also an empty folder of the installed game, and no link is
/// gone through: what lies behind one was put elsewhere by the user. A file
/// that cannot be deleted does not stop the others; the first such error is
/// returned in the end, and so is a drive that is not there: nothing may
/// forget the download then. Returns the bytes freed. Blocking.
pub fn delete_listed(root: &Path, files: &[CompletedFile]) -> AppResult<u64> {
    use std::io::ErrorKind::{DirectoryNotEmpty, NotFound};
    let meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(err) if err.kind() == NotFound => return if drive_is_there(root) { Ok(0) } else { Err(drive_missing()) },
        Err(err) => return Err(err.into()),
    };
    if !meta.is_dir() || is_link(&meta) {
        return Err(AppError::InvalidInput("İndirme klasörü bir klasör değil".into()));
    }
    let mut freed = 0_u64;
    let mut failed: Option<std::io::Error> = None;
    // The folders of the files, and whether each is a real one.
    let mut folders: HashMap<PathBuf, bool> = HashMap::from([(root.to_path_buf(), true)]);
    for file in files {
        let parts: Vec<&str> = file.path.split('/').collect();
        let Some((name, inside)) = parts.split_last().filter(|_| parts.iter().all(|p| paths::is_safe_part(p))) else {
            tracing::warn!("skipped an unsafe path while deleting a download");
            continue;
        };
        let mut dir = root.to_path_buf();
        let reached = inside.iter().all(|part| {
            dir.push(part);
            *folders.entry(dir.clone()).or_insert_with(|| match fs::symlink_metadata(&dir) {
                Ok(meta) => meta.is_dir() && !is_link(&meta),
                Err(err) => {
                    if err.kind() != NotFound {
                        failed.get_or_insert(err);
                    }
                    false
                }
            })
        });
        if !reached {
            continue;
        }
        let path = dir.join(name);
        let removed = match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.is_file() || is_link(&meta) => continue,
            Ok(meta) => remove_file(&path, &meta).map(|()| meta.len()),
            Err(err) => Err(err),
        };
        match removed {
            Ok(bytes) => freed = freed.saturating_add(bytes),
            Err(err) if err.kind() == NotFound => {}
            Err(err) => {
                failed.get_or_insert(err);
            }
        }
    }
    let mut own: Vec<PathBuf> = folders.into_iter().filter_map(|(dir, real)| real.then_some(dir)).collect();
    own.sort_by_key(|dir| std::cmp::Reverse(dir.components().count()));
    for dir in own {
        match remove_folder(&dir) {
            Err(err) if !matches!(err.kind(), NotFound | DirectoryNotEmpty) => tracing::info!(error = %err, "an empty folder of a download stays"),
            _ => {}
        }
    }
    match failed {
        _ if !drive_is_there(root) => Err(drive_missing()),
        Some(err) => Err(err.into()),
        None => Ok(freed),
    }
}

/// Whether an install into `target` starts from nothing: the folder does
/// not exist yet, or is a real (not linked) empty folder. Blocking.
pub fn is_fresh_target(target: &Path) -> bool {
    match fs::symlink_metadata(target) {
        Err(err) => err.kind() == std::io::ErrorKind::NotFound,
        Ok(meta) => meta.is_dir() && !is_link(&meta) && fs::read_dir(target).is_ok_and(|mut d| d.next().is_none()),
    }
}

/// Whether anything was put into `target` after `when`, or it cannot be told.
/// Blocking.
pub fn changed_since(target: &Path, when: SystemTime) -> bool {
    let mut stack = vec![target.to_path_buf()];
    while let Some(path) = stack.pop() {
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return true,
        };
        // A copied file is new here whatever its own date says; one that was
        // moved here is not, but the folder it came into has changed.
        if ![meta.created(), meta.modified()].into_iter().all(|time| time.is_ok_and(|time| time <= when)) {
            return true;
        }
        if meta.is_dir() && !is_link(&meta) {
            let Ok(read) = fs::read_dir(&path) else { return true };
            for entry in read {
                let Ok(entry) = entry else { return true };
                stack.push(entry.path());
            }
        }
    }
    false
}

/// The files may still be on a drive that is not connected: nobody can say
/// that they were deleted.
pub fn drive_missing() -> AppError {
    AppError::InvalidCoded {
        message: "Dosyaların bulunduğu sürücü bağlı değil; sürücüyü bağlayıp yeniden dene".into(),
        code: ErrorCode::new("torrent.driveMissing"),
    }
}

/// Removes what an unfinished install wrote into `target`: its files, then
/// the folders that became empty, `target` last. Only for a run whose
/// folder was fresh ([`is_fresh_target`] at its start): anything else is
/// refused. Links are never followed or removed (a folder holding one
/// stays). A file that cannot be removed is left, counted and logged
/// (`core::folder_remove`). A drive that is away from the start is an error;
/// one that goes away in the middle is told by [`Removal::drive_gone`], because
/// some of the files are gone by then. Blocking.
pub fn remove_partial(target: &Path, fresh_target: bool) -> AppResult<Removal> {
    if !fresh_target {
        return Err(AppError::Conflict("Klasör kurulumdan önce boş değildi; yarım dosyalar elle silinmeli".into()));
    }
    if !target.is_absolute() || target.components().filter(|c| matches!(c, Component::Normal(_))).count() == 0 {
        return Err(AppError::InvalidInput("Kurulum klasörü silinemez".into()));
    }
    let meta = match fs::symlink_metadata(target) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound && drive_is_there(target) => return Ok(Removal::default()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Err(drive_missing()),
        Err(err) => return Err(err.into()),
    };
    if !meta.is_dir() || is_link(&meta) {
        return Err(AppError::InvalidInput("Kurulum klasörü bir klasör değil ya da bağlantı".into()));
    }
    Ok(remove_tree(target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::folder_remove::tree_size;
    use crate::core::test_support::{drive_away, junction, scratch};

    fn write(path: &Path, bytes: &[u8]) -> AppResult<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        Ok(fs::write(path, bytes)?)
    }

    fn md5_hex(bytes: &[u8]) -> String {
        Md5::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn setup_is_found_in_the_folder_or_one_below_ignoring_case() -> AppResult<()> {
        let root = scratch("setup-root")?;
        write(&root.join("SETUP.EXE"), b"x")?;
        write(&root.join("MD5").join("fitgirl-bins.md5"), b"")?;
        write(&root.join("MD5").join("QuickSFV.exe"), b"")?;
        let found = find_setups(&root).pop().ok_or_else(|| AppError::NotFound("setup".into()))?;
        assert_eq!(found.setup, root.join("SETUP.EXE"));
        assert_eq!(found.manifests, [root.join("MD5").join("fitgirl-bins.md5")]);

        let nested = scratch("setup-nested")?;
        write(&nested.join("Game [FitGirl Repack]").join("setup.exe"), b"x")?;
        let found = find_setups(&nested).pop().ok_or_else(|| AppError::NotFound("setup".into()))?;
        assert!(found.setup.ends_with(r"Game [FitGirl Repack]\setup.exe"));
        assert!(found.manifests.is_empty());

        let deep = scratch("setup-deep")?;
        write(&deep.join("a").join("b").join("setup.exe"), b"x")?;
        assert_eq!(find_setups(&deep), [], "two levels down is not looked at");
        write(&deep.join("setup.exe.txt"), b"x")?;
        assert_eq!(find_setups(&deep), []);
        for dir in [root, nested, deep] {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    #[test]
    fn manifests_are_parsed_in_both_common_layouts() {
        let text = "\u{feff}; generated by QuickSFV\r\n\
                    d41d8cd98f00b204e9800998ecf8427e *..\\fg-01.bin\r\n\
                    0CC175B9C0F1B6A831C399E269772661  ../setup.exe\n\
                    not a line\n\
                    0cc175b9c0f1b6a831c399e26977266 *short.bin\n\
                    \n# comment\n";
        let entries = parse_manifest(text);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path, r"..\fg-01.bin");
        assert_eq!(entries[1].path, "../setup.exe");
        assert_eq!(entries[1].md5[0], 0x0c);
    }

    #[test]
    fn manifest_entries_may_not_leave_the_download_folder() {
        let root = Path::new(r"D:\Downloads\Game");
        let md5 = root.join("MD5");
        assert_eq!(resolve_entry(root, &md5, r"..\fg-01.bin"), Some(root.join("fg-01.bin")));
        assert_eq!(resolve_entry(root, &md5, "data/fg-02.bin"), Some(md5.join("data").join("fg-02.bin")));
        for escape in [r"..\..\Windows\win.ini", r"C:\Windows\win.ini", r"\Windows\win.ini", "fg.bin:stream", "..", r"..\", "", r"a\con\b", "a/b./c"] {
            assert_eq!(resolve_entry(root, &md5, escape), None, "{escape}");
        }
        assert_eq!(resolve_entry(root, Path::new(r"D:\Elsewhere"), "a.bin"), None, "the manifest must be inside");
    }

    #[test]
    fn verification_counts_good_corrupt_missing_and_rejected_files() -> AppResult<()> {
        let root = scratch("verify")?;
        write(&root.join("fg-01.bin"), b"first part")?;
        write(&root.join("fg-02.bin"), b"tampered")?;
        write(&root.join("setup.exe"), b"installer")?;
        let manifest = format!(
            "{} *..\\fg-01.bin\n{} *..\\fg-02.bin\n{} *..\\fg-03.bin\n{} *..\\..\\outside.bin\n{} *..\\setup.exe\n",
            md5_hex(b"first part"),
            md5_hex(b"original"),
            md5_hex(b"gone"),
            md5_hex(b"x"),
            md5_hex(b"installer"),
        );
        write(&root.join("MD5").join("fitgirl-bins.md5"), manifest.as_bytes())?;
        let mut seen = Vec::new();
        let report = verify(&root, &[root.join("MD5").join("fitgirl-bins.md5")], &[], |p| seen.push(p.clone()))?;
        assert_eq!((report.ok, report.corrupt, report.missing, report.rejected), (2, 1, 1, 1));
        assert_eq!(report.problems, [r"..\fg-02.bin", r"..\fg-03.bin"]);
        let last = seen.last().ok_or_else(|| AppError::NotFound("progress".into()))?;
        assert_eq!((last.files_done, last.files_total), (4, 4));
        assert_eq!(last.bytes_done, last.bytes_total);
        assert!(!report.no_manifest);
        assert!(verify(&root, &[], &[], |_| {})?.no_manifest);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn verification_leaves_out_what_the_user_did_not_choose() -> AppResult<()> {
        let root = scratch("verify-chosen")?;
        write(&root.join("FG-01.bin"), b"first part")?;
        // What the engine leaves of a file that was not chosen.
        write(&root.join("fg-optional-french.bin"), b"")?;
        let manifest = format!(
            "{} *..\\fg-01.bin\n{} *..\\fg-optional-french.bin\n{} *..\\fg-optional-german.bin\n{} *..\\fg-02.bin\n",
            md5_hex(b"first part"),
            md5_hex(b"french"),
            md5_hex(b"german"),
            md5_hex(b"second part"),
        );
        let manifest_file = root.join("MD5").join("fitgirl-bins.md5");
        write(&manifest_file, manifest.as_bytes())?;
        let chosen = ["fg-01.bin", "fg-02.bin", "MD5/fitgirl-bins.md5"].map(|path| CompletedFile { path: path.into(), bytes: 1 });
        let mut last = None;
        let report = verify(&root, &[manifest_file], &chosen, |p| last = Some((p.files_done, p.files_total)))?;
        assert_eq!((report.ok, report.corrupt, report.missing, report.rejected), (1, 0, 1, 0));
        assert_eq!(report.problems, [r"..\fg-02.bin"], "a chosen file that is gone is still a problem");
        assert_eq!(last, Some((2, 2)));
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn inno_gets_only_the_folder_and_fixed_switches() -> AppResult<()> {
        let target = Path::new(r"D:\Games\Elden Ring");
        assert_eq!(inno_args(target)?, r#"/DIR="D:\Games\Elden Ring" /NOICONS /TASKS="" /NORESTART"#);
        assert!(inno_args(Path::new("D:\\Games\\a\" /LOG=x")).is_err(), "no quote can break out");
        assert!(inno_args(Path::new("D:\\Games\\")).is_err(), "a trailing \\ would escape the quote");
        assert!(inno_args(Path::new("D:\\Games\\a\nb")).is_err());
        Ok(())
    }

    #[test]
    fn a_run_is_classified_by_exit_code_and_what_it_left() {
        use InstallPhase::{Cancelled, Completed, Failed, Uncertain};
        // Inno's own codes win.
        assert_eq!(classify(Some(2), false, 0), Cancelled, "cancelled on a wizard page");
        assert_eq!(classify(Some(5), true, 9_000), Cancelled, "cancelled while installing");
        for code in [1, 3, 4, 7, 8, -1_073_741_510] {
            assert_eq!(classify(Some(code), true, 9_000), Failed, "{code}");
        }
        // Exit 0 (or unknown) is checked against the folder.
        assert_eq!(classify(Some(0), true, 9_000), Completed);
        assert_eq!(classify(None, true, 9_000), Completed);
        assert_eq!(classify(Some(0), false, 0), Cancelled, "rolled back by the repack's own code");
        assert_eq!(classify(None, false, 0), Cancelled);
        assert_eq!(classify(Some(0), false, 9_000), Uncertain, "files but no uninstall log");
        assert_eq!(classify(None, false, 1), Uncertain);
    }

    #[test]
    fn an_uninstall_log_counts_from_the_start_with_two_seconds_of_slack() -> AppResult<()> {
        assert!(written_since(1_000, 1_000));
        assert!(written_since(998, 1_000), "rounded down by the file system");
        assert!(!written_since(997, 1_000));
        assert!(written_since(5, i64::MIN), "no overflow");

        let root = scratch("fresh-uninstaller")?;
        let now = i64::try_from(std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_err(std::io::Error::other)?.as_secs())
            .map_err(std::io::Error::other)?;
        assert!(!fresh_uninstaller(&root, now), "empty folder");
        write(&root.join("unins000.exe"), b"x")?;
        assert!(!fresh_uninstaller(&root, now), "the exe alone is not the log");
        write(&root.join("UNINS000.DAT"), b"x")?;
        assert!(fresh_uninstaller(&root, now));
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3_600);
        fs::File::options().write(true).open(root.join("UNINS000.DAT"))?.set_modified(old)?;
        assert!(!fresh_uninstaller(&root, now), "left over from an earlier install");
        assert!(fresh_uninstaller(&root, now - 3_601));

        // DODI's place for it: one folder down, and only that folder.
        write(&root.join("uninstall/deeper/unins000.dat"), b"x")?;
        write(&root.join("Other/unins000.dat"), b"x")?;
        write(&root.join("uninstall/unins000.exe"), b"x")?;
        assert!(!fresh_uninstaller(&root, now), "not deeper, not another folder, not the exe alone");
        let log = root.join("uninstall/unins000.dat");
        write(&log, b"x")?;
        assert!(fresh_uninstaller(&root, now));
        fs::File::options().write(true).open(&log)?.set_modified(old)?;
        assert!(!fresh_uninstaller(&root, now), "the same rule for an old one");
        fs::remove_dir_all(root.join("uninstall"))?;
        junction(&root.join("uninstall"), &root.join("Other"))?;
        assert!(!fresh_uninstaller(&root, now), "a junction is never followed");
        fs::remove_dir(root.join("uninstall"))?;
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn redist_installers_and_the_file_checker_are_recognised() {
        for name in ["vc_redist.x64.exe", "VCREDIST_x86_2013_x86.exe", "DXSETUP.exe", "dxwebsetup.exe", "oalinst.exe", "xnafx40_redist.exe", "ndp48-x86-x64-allos-enu.exe"] {
            assert_eq!(helper_kind(name), Some(Helper::Redist), "{name}");
        }
        assert_eq!(helper_kind("QuickSFV.EXE"), Some(Helper::FileCheck));
        for name in ["setup.exe", "setup.tmp", "Phonopolis.exe", "vc_redist", "quicksfv.ini", "explorer.exe"] {
            assert_eq!(helper_kind(name), None, "{name}");
        }
    }

    #[test]
    fn redistributable_components_are_told_apart_from_content() {
        let names: Vec<String> =
            ["text", "directx", "redist\\vcredist", "vc2015", "physx", "voice_en", "dlc\\soundtrack", "net", "network_patch"]
                .iter()
                .map(|n| (*n).to_owned())
                .collect();
        assert_eq!(redist_components(&names), ["directx", "redist\\vcredist", "vc2015", "physx", "net"]);
    }

    #[test]
    fn an_installed_repack_is_verified_from_its_redist_folder() -> AppResult<()> {
        let game = scratch("installed")?;
        write(&game.join("Game_Data").join("level0"), b"level")?;
        write(&game.join("Game.exe"), b"game")?;
        let list = format!("{} *..\\Game_Data\\level0\n{} *..\\Game.exe\n", md5_hex(b"level"), md5_hex(b"game"));
        write(&game.join("_Redist").join("fitgirl.md5"), list.as_bytes())?;
        write(&game.join("_Redist").join("QuickSFV.EXE"), b"x")?;
        let manifests = installed_manifests(&game);
        assert_eq!(manifests, [game.join("_Redist").join("fitgirl.md5")]);
        let report = verify(&game, &manifests, &[], |_| {})?;
        assert_eq!((report.ok, report.corrupt, report.missing, report.rejected), (2, 0, 0, 0));
        assert!(installed_manifests(&game.join("Game_Data")).is_empty());
        fs::remove_dir_all(game)?;
        Ok(())
    }

    #[test]
    fn install_targets_refuse_roots_system_folders_and_dot_dot() -> AppResult<()> {
        let base = scratch("target")?;
        let forbidden = Forbidden { trees: vec![base.join("Windows")], exactly: vec![] };
        fs::create_dir_all(base.join("Windows"))?;
        let fresh = check_target(&base.join("Games").join("Elden Ring").to_string_lossy(), &forbidden)?;
        assert!(fresh.ends_with(r"Games\Elden Ring"), "a folder that does not exist yet is fine");
        assert!(check_target(&base.join("Windows").join("Game").to_string_lossy(), &forbidden).is_err());
        assert!(check_target(&format!(r"{}\Games\..\Windows", base.display()), &forbidden).is_err());
        assert!(check_target("Games\\Relative", &forbidden).is_err());
        assert!(check_target(&base.join("bad|name").to_string_lossy(), &forbidden).is_err());
        let drive = base.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
        assert!(check_target(&format!("{drive}\\"), &forbidden).is_err(), "never a drive root");
        write(&base.join("file.txt"), b"x")?;
        assert!(check_target(&base.join("file.txt").to_string_lossy(), &forbidden).is_err());
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn a_new_folder_on_the_system_drive_takes_games_its_root_does_not() -> AppResult<()> {
        // `base` stands for the system drive; its Program Files (x86) is not there.
        let base = scratch("target-system-drive")?;
        let forbidden = Forbidden { trees: vec![base.join("Program Files (x86)")], exactly: vec![base.clone()] };
        let games = check_target(&base.join("Oyunlar").join("Balatro").to_string_lossy(), &forbidden)?;
        assert!(games.ends_with(r"Oyunlar\Balatro"));
        assert!(check_target(&base.to_string_lossy(), &forbidden).is_err(), "loose in the root");
        assert!(check_target(&base.join("Program Files (x86)").join("Balatro").to_string_lossy(), &forbidden).is_err(), "a system folder that is not there yet");
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn steams_own_games_folder_takes_no_new_game_but_an_old_one_can_be_cleaned() -> AppResult<()> {
        let base = scratch("target-steam")?;
        let forbidden = Forbidden { trees: vec![], exactly: vec![] };
        fs::create_dir_all(base.join("steamapps").join("common"))?;
        let game = base.join("steamapps").join("common").join("Hades II");
        let code = check_new_target(&game.to_string_lossy(), &forbidden).err().and_then(|err| err.code()).map(|code| code.code);
        assert_eq!(code.as_deref(), Some("move.targetSteam"));
        assert!(check_new_target(&base.join("steamapps").join("common").to_string_lossy(), &forbidden).is_err(), "nor loose in it");
        assert!(check_target(&game.to_string_lossy(), &forbidden).is_ok(), "an unfinished install there can still be removed");
        assert!(check_new_target(&base.join("Games").join("Hades II").to_string_lossy(), &forbidden).is_ok());
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn an_install_folder_never_overlaps_its_download() {
        let download = Path::new(r"D:\Torrent\Vanta Deck\Elden Ring");
        assert!(overlaps(Path::new(r"d:\torrent\vanta deck\elden ring\Game"), download), "inside it");
        assert!(overlaps(Path::new(r"D:\Torrent"), download), "around it");
        assert!(overlaps(download, download));
        assert!(!overlaps(Path::new(r"D:\Games\Elden Ring"), download));
        assert!(!overlaps(Path::new(r"D:\Torrent\Vanta Deck\Elden Ring 2"), download), "names are compared whole");
        assert!(!overlaps(Path::new(r"E:\Torrent\Vanta Deck\Elden Ring"), download));
    }

    #[test]
    fn repack_titles_become_clean_folder_names() {
        assert_eq!(
            suggested_name("Elden Ring: Shadow of the Erdtree Deluxe Edition, v1.12 + 5 DLCs [FitGirl Repack]"),
            "Elden Ring - Shadow of the Erdtree Deluxe Edition"
        );
        assert_eq!(suggested_name("Hades II v0.9 (2025) - FitGirl Repack"), "Hades II");
        assert_eq!(suggested_name("Cyberpunk_2077_Build_1234-DODI"), "Cyberpunk 2077");
        assert_eq!(suggested_name("Stardew.Valley"), "Stardew Valley");
        assert_eq!(suggested_name("[FitGirl]"), "Oyun");
        assert_eq!(suggested_name("CON"), "_CON");
    }

    #[test]
    fn deleting_a_download_removes_only_its_own_files() -> AppResult<()> {
        let root = scratch("delete-listed")?;
        write(&root.join("setup.exe"), b"12345")?;
        write(&root.join("MD5").join("a.md5"), b"123")?;
        write(&root.join("mine.txt"), b"keep me")?;
        let files = [
            CompletedFile { path: "setup.exe".into(), bytes: 5 },
            CompletedFile { path: "MD5/a.md5".into(), bytes: 3 },
            CompletedFile { path: "gone.bin".into(), bytes: 9 },
            CompletedFile { path: "../escape.txt".into(), bytes: 1 },
        ];
        assert_eq!(delete_listed(&root, &files)?, 8);
        assert!(!root.join("setup.exe").exists() && !root.join("MD5").exists());
        assert!(root.join("mine.txt").exists(), "a file the torrent did not bring stays");
        assert_eq!(delete_listed(&root.join("missing"), &files)?, 0);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    fn listed(paths: &[&str]) -> Vec<CompletedFile> {
        paths.iter().map(|path| CompletedFile { path: (*path).into(), bytes: 1 }).collect()
    }

    /// The user moved a part of it to another drive and left a link there.
    #[test]
    fn deleting_a_download_does_not_go_through_a_link() -> AppResult<()> {
        let base = scratch("delete-linked")?;
        let (root, elsewhere) = (base.join("X"), base.join("elsewhere"));
        write(&elsewhere.join("Data").join("a.pak"), b"the game")?;
        write(&root.join("b.pak"), b"12")?;
        junction(&root.join("Game"), &elsewhere)?;
        assert_eq!(delete_listed(&root, &listed(&["Game/Data/a.pak", "b.pak"]))?, 2);
        assert_eq!(fs::read(elsewhere.join("Data").join("a.pak"))?, b"the game");
        assert!(fs::symlink_metadata(root.join("Game")).is_ok_and(|meta| is_link(&meta)), "the link stays too");
        assert!(!root.join("b.pak").exists());
        fs::remove_dir(root.join("Game"))?;
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn only_the_folders_of_the_deleted_files_go() -> AppResult<()> {
        let base = scratch("delete-folders")?;
        let root = base.join("X");
        write(&root.join("a").join("b").join("c.bin"), b"1")?;
        write(&root.join("keep").join("deep").join("old.bin"), b"1")?;
        write(&root.join("keep").join("deep").join("mine.txt"), b"1")?;
        fs::create_dir_all(root.join("Game").join("Saves"))?;
        let files = listed(&["a/b/c.bin", "keep/deep/old.bin"]);
        delete_listed(&root, &files)?;
        assert!(!root.join("a").exists(), "the empty branch goes");
        assert!(root.join("keep").join("deep").join("mine.txt").exists());
        assert!(root.join("Game").join("Saves").is_dir(), "an empty folder of the game is not the download's");
        fs::remove_dir_all(root.join("Game"))?;
        fs::remove_file(root.join("keep").join("deep").join("mine.txt"))?;
        delete_listed(&root, &files)?;
        assert!(!root.exists(), "the download's folder goes once it is empty");
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn a_file_that_cannot_go_does_not_keep_the_others_and_is_told() -> AppResult<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let root = scratch("delete-held")?;
        write(&root.join("a.bin"), b"1")?;
        write(&root.join("b.bin"), b"1")?;
        let held = fs::OpenOptions::new().read(true).share_mode(0x1).open(root.join("a.bin"))?;
        assert!(delete_listed(&root, &listed(&["a.bin", "b.bin"])).is_err());
        assert!(root.join("a.bin").exists() && !root.join("b.bin").exists());
        drop(held);
        assert_eq!(delete_listed(&root, &listed(&["a.bin", "b.bin"]))?, 1);
        assert!(!root.exists());
        Ok(())
    }

    #[test]
    fn nothing_is_deleted_on_a_drive_that_is_away() {
        let Some(drive) = drive_away() else { return };
        let code = |err: Option<AppError>| err.and_then(|err| err.code()).map(|code| code.code);
        let folder = drive.join("Downloads").join("Hades");
        assert_eq!(code(delete_listed(&folder, &listed(&["setup.exe"])).err()).as_deref(), Some("torrent.driveMissing"));
        assert_eq!(code(remove_partial(&folder, true).err()).as_deref(), Some("torrent.driveMissing"));
    }

    #[test]
    fn only_a_fresh_target_counts_as_one() -> AppResult<()> {
        let base = scratch("fresh-target")?;
        assert!(is_fresh_target(&base.join("new")), "not there yet");
        fs::create_dir(base.join("empty"))?;
        assert!(is_fresh_target(&base.join("empty")));
        write(&base.join("used").join("save.dat"), b"x")?;
        assert!(!is_fresh_target(&base.join("used")));
        junction(&base.join("link"), &base.join("empty"))?;
        assert!(!is_fresh_target(&base.join("link")), "a junction is never fresh");
        write(&base.join("file"), b"x")?;
        assert!(!is_fresh_target(&base.join("file")));
        fs::remove_dir(base.join("link"))?;
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn partial_files_go_only_from_a_fresh_target_and_links_stay() -> AppResult<()> {
        let base = scratch("remove-partial")?;
        let outside = base.join("outside");
        write(&outside.join("keep.txt"), b"not the game's")?;
        let target = base.join("Game");
        write(&target.join("Game.exe"), &[0; 10])?;
        write(&target.join("Data").join("level0"), &[0; 32])?;
        write(&target.join("Data").join("deep").join("ro.bin"), &[0; 8])?;
        let mut ro = fs::metadata(target.join("Data").join("deep").join("ro.bin"))?.permissions();
        ro.set_readonly(true);
        fs::set_permissions(target.join("Data").join("deep").join("ro.bin"), ro)?;

        assert!(matches!(remove_partial(&target, false), Err(AppError::Conflict(_))), "only a fresh run's folder");
        assert!(target.join("Game.exe").exists(), "nothing touched");
        assert!(remove_partial(Path::new("Game"), true).is_err(), "relative");
        assert!(remove_partial(Path::new("C:\\"), true).is_err(), "a drive root");

        junction(&target.join("Data").join("link"), &outside)?;
        let measured = tree_size(&target);
        let removal = remove_partial(&target, true)?;
        assert_eq!((measured.files, measured.bytes), (removal.files, removal.freed_bytes), "the question names exactly what goes");
        assert_eq!((removal.files, removal.freed_bytes), (3, 50));
        assert!(outside.join("keep.txt").exists(), "a junction is never followed");
        assert!(target.join("Data").join("link").exists(), "…nor removed: its folder stays");
        assert!(!target.join("Game.exe").exists() && !target.join("Data").join("deep").exists());
        assert_eq!((removal.left, removal.links), (0, 1));

        fs::remove_dir(target.join("Data").join("link"))?;
        assert_eq!(remove_partial(&target, true)?.left, 0);
        assert!(!target.exists(), "the emptied folder goes last");
        assert_eq!(remove_partial(&target, true)?, Removal::default(), "already gone");
        let file = base.join("file.bin");
        write(&file, b"x")?;
        assert!(remove_partial(&file, true).is_err(), "not a folder");
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn folder_size_adds_up_nested_files() -> AppResult<()> {
        let root = scratch("dir-size")?;
        write(&root.join("a.bin"), &[0; 10])?;
        write(&root.join("sub").join("b.bin"), &[0; 32])?;
        assert_eq!(dir_size(&root), 42);
        assert_eq!(dir_tally(&root).0, 42);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
