//! Repack installer assistant (FitGirl and other Inno Setup repacks): the
//! rules and file work behind "Kurulumu Başlat". Nothing here starts a
//! process — the service does, only after the user's click.
//!
//! # Interface
//! - [`find_setup`]: `setup.exe` (any case) in a finished download's folder
//!   or one folder below, and the MD5 manifests next to it (`MD5\*.md5`).
//! - [`parse_manifest`] + [`resolve_entry`] + [`verify`]: a pure-Rust MD5
//!   check of the files a manifest lists, streamed (1 MiB buffer). An entry
//!   that would leave the download's folder (`..` past it, absolute paths,
//!   drive letters, alternate data streams) is refused, never read.
//! - [`inno_args`]: the only two argument lines `setup.exe` is ever given.
//! - [`check_target`]: where a game may be installed (absolute, no `..`, not
//!   a drive root, not a system folder).
//! - [`suggested_name`]: a game folder name from a repack title.
//! - [`delete_listed`]: removes exactly the files the torrent downloaded
//!   (the installed game is never touched).
//!
//! Links and junctions are never followed by any walk here.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};

use super::model::CompletedFile;
use super::paths::{self, Forbidden};
use crate::core::error::{AppError, AppResult};
use crate::core::links::is_link;

/// File name of an Inno Setup repack's installer (compared ignoring case).
const SETUP_NAME: &str = "setup.exe";
/// Folder holding the MD5 manifests (compared ignoring case).
const MD5_DIR: &str = "md5";
/// A manifest larger than this is not a manifest.
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const READ_BUFFER: usize = 1024 * 1024;
/// Progress is reported at most every this many bytes within a file.
const PROGRESS_EVERY: u64 = 32 * 1024 * 1024;
/// Names in a verify report are capped so a broken repack cannot flood IPC.
const MAX_LISTED: usize = 50;

/// Where a repack's installer is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupLocation {
    pub setup: PathBuf,
    /// `*.md5` files in the `MD5` folder next to `setup.exe`.
    pub manifests: Vec<PathBuf>,
}

/// A folder entry that is a real file or folder, never a link.
fn entries(dir: &Path) -> Vec<(PathBuf, String, fs::FileType)> {
    let Ok(read) = fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(PathBuf, String, fs::FileType)> = read
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            if is_link(&meta) {
                return None;
            }
            Some((entry.path(), entry.file_name().to_string_lossy().into_owned(), meta.file_type()))
        })
        .collect();
    found.sort_by_key(|a| a.1.to_lowercase());
    found
}

fn setup_in(dir: &Path) -> Option<PathBuf> {
    entries(dir).into_iter().find(|(_, name, kind)| kind.is_file() && name.eq_ignore_ascii_case(SETUP_NAME)).map(|e| e.0)
}

fn manifests_in(dir: &Path) -> Vec<PathBuf> {
    entries(dir)
        .into_iter()
        .filter(|(_, name, kind)| kind.is_dir() && name.eq_ignore_ascii_case(MD5_DIR))
        .flat_map(|(md5_dir, _, _)| entries(&md5_dir))
        .filter(|(path, _, kind)| kind.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md5")))
        .map(|e| e.0)
        .collect()
}

/// `setup.exe` in `root` itself, else in one of its folders (alphabetical).
pub fn find_setup(root: &Path) -> Option<SetupLocation> {
    let meta = fs::symlink_metadata(root).ok()?;
    if !meta.is_dir() || is_link(&meta) {
        return None;
    }
    let below = entries(root).into_iter().filter(|(_, _, kind)| kind.is_dir()).map(|e| e.0);
    std::iter::once(root.to_path_buf()).chain(below).find_map(|dir| {
        let setup = setup_in(&dir)?;
        Some(SetupLocation { setup, manifests: manifests_in(&dir) })
    })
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
/// download's folder; entries leaving it are counted as rejected. Blocking.
pub fn verify(root: &Path, manifests: &[PathBuf], mut on_progress: impl FnMut(&VerifyProgress)) -> AppResult<VerifyReport> {
    let mut report = VerifyReport { no_manifest: manifests.is_empty(), ..VerifyReport::default() };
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

/// How `setup.exe` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallMode {
    /// Recommended: the installer's own window, folder already chosen.
    Standard,
    /// Experimental: no wizard; the installer may still show its own dialogs.
    Silent,
}

/// The Inno Setup arguments for installing into `target`.
pub fn inno_args(target: &Path, mode: InstallMode) -> AppResult<String> {
    let dir = target
        .to_str()
        .filter(|t| !t.contains('"') && !t.ends_with('\\') && !t.chars().any(char::is_control))
        .ok_or_else(|| AppError::InvalidInput("Kurulum klasörünün yolu desteklenmiyor".into()))?;
    Ok(match mode {
        InstallMode::Standard => format!(r#"/DIR="{dir}" /NOICONS"#),
        InstallMode::Silent => format!(r#"/SILENT /DIR="{dir}" /NOICONS /NORESTART"#),
    })
}

/// Where a game may be installed: an absolute folder (it may not exist
/// yet; its nearest existing parent is resolved and checked like a
/// download folder), never a drive root or a system folder.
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
    let base = paths::check_destination(&existing.to_string_lossy(), forbidden)
        .map_err(|_| refused("sistem klasörlerine (Windows, Program Files, ProgramData) kurulamaz"))?;
    let target = missing.iter().rev().fold(base, |path, part| path.join(part));
    if !target.components().any(|c| matches!(c, Component::Normal(_))) {
        return Err(refused("sürücünün köküne kurulamaz; bir klasör seç"));
    }
    Ok(target)
}

/// Whether one folder is the other or lies inside it (Windows: case is
/// ignored). An install folder may not overlap the download it comes from,
/// or cleaning the setup files could touch the game.
pub fn overlaps(a: &Path, b: &Path) -> bool {
    let parts = |p: &Path| -> Vec<String> {
        p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect()
    };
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
    let mut total = 0_u64;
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
            }
        }
    }
    total
}

/// Free space on the drive holding `path` (longest matching mount point).
pub fn free_space(path: &Path) -> Option<u64> {
    let text = path.to_string_lossy().to_lowercase();
    let disks = sysinfo::Disks::new_with_refreshed_list_specifics(sysinfo::DiskRefreshKind::nothing().with_storage()).ok()?;
    disks
        .iter()
        .filter(|d| {
            let mount = d.mount_point().to_string_lossy().to_lowercase();
            !mount.is_empty() && text.starts_with(&mount)
        })
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(sysinfo::Disk::available_space)
}

/// Deletes the downloaded files listed in `files` from `root`, then the
/// folders they leave empty. Anything else in the folder (and every link)
/// stays. Returns the bytes freed. Blocking.
pub fn delete_listed(root: &Path, files: &[CompletedFile]) -> AppResult<u64> {
    let meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(err.into()),
    };
    if !meta.is_dir() || is_link(&meta) {
        return Err(AppError::InvalidInput("İndirme klasörü bir klasör değil".into()));
    }
    let mut freed = 0_u64;
    for file in files {
        let parts: Vec<&str> = file.path.split('/').collect();
        if parts.is_empty() || !parts.iter().all(|p| paths::is_safe_part(p)) {
            tracing::warn!("skipped an unsafe path while deleting a download");
            continue;
        }
        let path = parts.iter().fold(root.to_path_buf(), |path, part| path.join(part));
        let Some(size) = plain_file(&path) else { continue };
        match fs::remove_file(&path) {
            Ok(()) => freed = freed.saturating_add(size),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
    }
    match paths::remove_empty_dirs(root) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
        _ => Ok(freed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::scratch;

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
        let found = find_setup(&root).ok_or_else(|| AppError::NotFound("setup".into()))?;
        assert_eq!(found.setup, root.join("SETUP.EXE"));
        assert_eq!(found.manifests, [root.join("MD5").join("fitgirl-bins.md5")]);

        let nested = scratch("setup-nested")?;
        write(&nested.join("Game [FitGirl Repack]").join("setup.exe"), b"x")?;
        let found = find_setup(&nested).ok_or_else(|| AppError::NotFound("setup".into()))?;
        assert!(found.setup.ends_with(r"Game [FitGirl Repack]\setup.exe"));
        assert!(found.manifests.is_empty());

        let deep = scratch("setup-deep")?;
        write(&deep.join("a").join("b").join("setup.exe"), b"x")?;
        assert_eq!(find_setup(&deep), None, "two levels down is not looked at");
        write(&deep.join("setup.exe.txt"), b"x")?;
        assert_eq!(find_setup(&deep), None);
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
        let report = verify(&root, &[root.join("MD5").join("fitgirl-bins.md5")], |p| seen.push(p.clone()))?;
        assert_eq!((report.ok, report.corrupt, report.missing, report.rejected), (2, 1, 1, 1));
        assert_eq!(report.problems, [r"..\fg-02.bin", r"..\fg-03.bin"]);
        let last = seen.last().ok_or_else(|| AppError::NotFound("progress".into()))?;
        assert_eq!((last.files_done, last.files_total), (4, 4));
        assert_eq!(last.bytes_done, last.bytes_total);
        assert!(!report.no_manifest);
        assert!(verify(&root, &[], |_| {})?.no_manifest);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn inno_gets_only_the_folder_and_fixed_switches() -> AppResult<()> {
        let target = Path::new(r"D:\Games\Elden Ring");
        assert_eq!(inno_args(target, InstallMode::Standard)?, r#"/DIR="D:\Games\Elden Ring" /NOICONS"#);
        assert_eq!(inno_args(target, InstallMode::Silent)?, r#"/SILENT /DIR="D:\Games\Elden Ring" /NOICONS /NORESTART"#);
        assert!(inno_args(Path::new("D:\\Games\\a\" /LOG=x"), InstallMode::Standard).is_err(), "no quote can break out");
        assert!(inno_args(Path::new("D:\\Games\\"), InstallMode::Standard).is_err(), "a trailing \\ would escape the quote");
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

    #[test]
    fn folder_size_adds_up_nested_files() -> AppResult<()> {
        let root = scratch("dir-size")?;
        write(&root.join("a.bin"), &[0; 10])?;
        write(&root.join("sub").join("b.bin"), &[0; 32])?;
        assert_eq!(dir_size(&root), 42);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
