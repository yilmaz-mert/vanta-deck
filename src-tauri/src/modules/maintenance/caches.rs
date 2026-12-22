//! The safe cache cleaner. Only fixed folders are ever touched: rebuildable
//! ones — shader caches the GPU driver regenerates, the launchers' web caches
//! (Steam `htmlcache`, Epic `webcache*`, Discord `Cache` / `Code Cache`) —,
//! the user's own `%TEMP%` (files older than a day) and Vanta Deck's own
//! restore backups older than 7 days, which nothing rebuilds. The webview
//! sends target ids; every path is built here.
//!
//! Guarantees:
//! - a target folder must lie strictly inside its known base folder
//!   (`%LOCALAPPDATA%`, `%APPDATA%`, `LocalLow`, the app's data folder) —
//!   never a drive root, never the base itself;
//! - links, junctions and other reparse points are neither followed nor
//!   removed, so the walk never leaves the target;
//! - only files are deleted, one by one; a file in use, read-only or
//!   refusing access is skipped and counted, never fatal; empty folders left
//!   behind go, the target folder itself stays;
//! - where an age counts, it is the time on this disk, not the date a file
//!   was unpacked with, and a folder needs it too; unsure = left alone;
//! - game saves and system folders are not among the targets at all.

use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::walk_files::{self, Visit};
use crate::core::links::is_link;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CacheId {
    DirectXShader,
    NvidiaDx,
    NvidiaGl,
    AmdDx,
    UserTemp,
    RestoreBackups,
    SteamHtml,
    EpicWeb,
    DiscordCache,
}

pub const ALL: [CacheId; 9] = [
    CacheId::DirectXShader,
    CacheId::NvidiaDx,
    CacheId::NvidiaGl,
    CacheId::AmdDx,
    CacheId::UserTemp,
    CacheId::RestoreBackups,
    CacheId::SteamHtml,
    CacheId::EpicWeb,
    CacheId::DiscordCache,
];

/// How the page groups a target: ordinary cleanup, or a GPU shader cache
/// (games rebuild it on the next launch, so it starts unchecked).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CacheGroup {
    Safe,
    Shader,
}

impl CacheId {
    pub fn group(self) -> CacheGroup {
        match self {
            Self::DirectXShader | Self::NvidiaDx | Self::NvidiaGl | Self::AmdDx => CacheGroup::Shader,
            Self::UserTemp | Self::RestoreBackups | Self::SteamHtml | Self::EpicWeb | Self::DiscordCache => CacheGroup::Safe,
        }
    }
}

/// Its name and description are the frontend's (`maintenance.care.caches`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheTarget {
    pub id: CacheId,
    pub group: CacheGroup,
    /// The first existing folder (for display); `None` = nothing here on this PC.
    pub path: Option<String>,
    /// What a clean would remove now.
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cleaned {
    pub freed_bytes: u64,
    pub removed_files: u64,
    /// In use, read-only or refusing access: left as they are.
    pub skipped_files: u64,
}

impl Cleaned {
    fn add(&mut self, other: Cleaned) {
        self.freed_bytes += other.freed_bytes;
        self.removed_files += other.removed_files;
        self.skipped_files += other.skipped_files;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetCleaned {
    pub id: CacheId,
    #[serde(flatten)]
    pub cleaned: Cleaned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanReport {
    pub total: Cleaned,
    pub targets: Vec<TargetCleaned>,
}

/// The current user's known folders the targets are built from.
#[derive(Debug, Clone)]
pub struct Roots {
    /// `%LOCALAPPDATA%`
    pub local: PathBuf,
    /// `%USERPROFILE%\AppData\LocalLow`
    pub local_low: PathBuf,
    /// `%APPDATA%` (Roaming).
    pub roaming: PathBuf,
    /// `%TEMP%`
    pub temp: PathBuf,
    /// The app's own data folder (`$APPDATA`).
    pub data_dir: PathBuf,
}

impl Roots {
    pub fn of_this_user(data_dir: &Path) -> Option<Self> {
        let local = dirs::data_local_dir()?;
        let local_low = local.parent()?.join("LocalLow");
        Some(Self { local, local_low, roaming: dirs::data_dir()?, temp: std::env::temp_dir(), data_dir: data_dir.to_path_buf() })
    }
}

/// One folder of a target and the base it must stay inside.
struct Folder {
    path: PathBuf,
    within: PathBuf,
}

struct Target {
    id: CacheId,
    folders: Vec<Folder>,
    /// Only files at least this old are removed.
    min_age: Duration,
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

fn target(id: CacheId, roots: &Roots) -> Target {
    let local = |parts: &[&str]| Folder { path: parts.iter().fold(roots.local.clone(), |p, s| p.join(s)), within: roots.local.clone() };
    let low = |parts: &[&str]| Folder { path: parts.iter().fold(roots.local_low.clone(), |p, s| p.join(s)), within: roots.local_low.clone() };
    let roaming = |parts: &[&str]| Folder { path: parts.iter().fold(roots.roaming.clone(), |p, s| p.join(s)), within: roots.roaming.clone() };
    let (folders, min_age) = match id {
        CacheId::DirectXShader => (vec![local(&["D3DSCache"])], Duration::ZERO),
        CacheId::NvidiaDx => (vec![local(&["NVIDIA", "DXCache"]), low(&["NVIDIA", "PerDriverVersion", "DXCache"])], Duration::ZERO),
        CacheId::NvidiaGl => (vec![local(&["NVIDIA", "GLCache"]), low(&["NVIDIA", "PerDriverVersion", "GLCache"])], Duration::ZERO),
        CacheId::AmdDx => (vec![local(&["AMD", "DxCache"]), local(&["AMD", "DxcCache"])], Duration::ZERO),
        CacheId::UserTemp => (vec![Folder { path: roots.temp.clone(), within: roots.local.clone() }], DAY),
        CacheId::SteamHtml => (vec![local(&["Steam", "htmlcache"])], Duration::ZERO),
        CacheId::EpicWeb => (epic_webcaches(roots), Duration::ZERO),
        CacheId::DiscordCache => (vec![roaming(&["discord", "Cache"]), roaming(&["discord", "Code Cache"])], Duration::ZERO),
        CacheId::RestoreBackups => (vec![Folder { path: roots.data_dir.join("restore-backups"), within: roots.data_dir.clone() }], DAY * 7),
    };
    Target { id, folders, min_age }
}

/// The Epic Games Launcher keeps one web cache per client build:
/// `EpicGamesLauncher\Saved\webcache`, `webcache_4147`, … Only real folders
/// of that name are returned (a link is never listed).
fn epic_webcaches(roots: &Roots) -> Vec<Folder> {
    let saved = roots.local.join("EpicGamesLauncher").join("Saved");
    let Ok(entries) = std::fs::read_dir(&saved) else { return Vec::new() };
    let mut names: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|e| is_webcache_name(&e.file_name().to_string_lossy()) && e.metadata().is_ok_and(|m| m.is_dir() && !is_link(&m)))
        .map(|e| e.path())
        .collect();
    names.sort();
    names.into_iter().map(|path| Folder { path, within: roots.local.clone() }).collect()
}

/// `webcache` or `webcache_<anything>`, any case — not `webcachefoo`.
fn is_webcache_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower == "webcache" || lower.starts_with("webcache_")
}

/// `folder` lies strictly inside `within`, both absolute, no `..`, and is
/// not a drive root or other top-level folder.
pub fn safe_root(folder: &Path, within: &Path) -> bool {
    let plain = |p: &Path| p.is_absolute() && !p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir));
    let depth = folder.components().filter(|c| matches!(c, Component::Normal(_))).count();
    plain(folder) && plain(within) && depth >= 3 && folder != within && starts_with_ignoring_case(folder, within)
}

fn starts_with_ignoring_case(path: &Path, base: &Path) -> bool {
    let lower = |p: &Path| p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>();
    let (path, base) = (lower(path), lower(base));
    path.len() > base.len() && path[..base.len()] == base[..]
}

fn old_enough(since: Option<SystemTime>, min_age: Duration, now: SystemTime) -> bool {
    min_age.is_zero() || since.is_some_and(|s| now.duration_since(s).is_ok_and(|age| age >= min_age))
}

/// What cleaning `root` would remove (files old enough). Read-only.
pub fn measure(root: &Path, min_age: Duration, now: SystemTime) -> Cleaned {
    let mut found = Cleaned::default();
    walk_files::visit(root, &mut |visit| {
        if let Visit::File { since, len, .. } = visit
            && old_enough(since, min_age, now)
        {
            found.freed_bytes += len;
            found.removed_files += 1;
        }
    });
    found
}

/// Removes the files of `root` that are old enough, then the folders left
/// empty that are old enough too (not `root`). Never follows or removes links.
pub fn clean_folder(root: &Path, min_age: Duration, now: SystemTime) -> Cleaned {
    let mut cleaned = Cleaned::default();
    let mut folders = Vec::new();
    walk_files::visit(root, &mut |visit| match visit {
        Visit::File { path, since, len } => {
            if !old_enough(since, min_age, now) || !starts_with_ignoring_case(path, root) {
                return;
            }
            match std::fs::remove_file(path) {
                Ok(()) => {
                    cleaned.freed_bytes += len;
                    cleaned.removed_files += 1;
                }
                Err(_) => cleaned.skipped_files += 1,
            }
        }
        Visit::Folder { path, since } => {
            if old_enough(since, min_age, now) {
                folders.push(path.to_path_buf());
            }
        }
        Visit::Unreadable => cleaned.skipped_files += 1,
    });
    // Deepest first; `remove_dir` refuses a folder that still holds anything.
    folders.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for folder in folders.iter().filter(|f| f.as_path() != root && starts_with_ignoring_case(f, root)) {
        let _ = std::fs::remove_dir(folder);
    }
    cleaned
}

/// Every target with what a clean would free now. Blocking.
pub fn scan(roots: &Roots) -> Vec<CacheTarget> {
    let now = SystemTime::now();
    ALL.iter()
        .map(|id| {
            let t = target(*id, roots);
            let usable: Vec<&Folder> = t.folders.iter().filter(|f| safe_root(&f.path, &f.within) && f.path.is_dir()).collect();
            let mut found = Cleaned::default();
            for folder in &usable {
                found.add(measure(&folder.path, t.min_age, now));
            }
            CacheTarget {
                id: t.id,
                group: t.id.group(),
                path: usable.first().map(|f| f.path.to_string_lossy().into_owned()),
                bytes: found.freed_bytes,
                files: found.removed_files,
            }
        })
        .collect()
}

/// Cleans the chosen targets. Blocking.
pub fn clean(roots: &Roots, ids: &[CacheId]) -> CleanReport {
    let now = SystemTime::now();
    let mut report = CleanReport { total: Cleaned::default(), targets: Vec::new() };
    for id in ALL.iter().filter(|id| ids.contains(id)) {
        let t = target(*id, roots);
        let mut done = Cleaned::default();
        for folder in t.folders.iter().filter(|f| safe_root(&f.path, &f.within) && f.path.is_dir()) {
            done.add(clean_folder(&folder.path, t.min_age, now));
        }
        report.total.add(done);
        report.targets.push(TargetCleaned { id: *id, cleaned: done });
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::{junction, scratch};

    /// A file or folder that has been on the disk, unchanged, for `days`.
    fn age(path: &Path, days: u32) -> AppResult<()> {
        use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        let then = SystemTime::now() - DAY * days;
        // The flag opens folders too.
        let open = std::fs::File::options().write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)?;
        open.set_times(std::fs::FileTimes::new().set_created(then).set_modified(then))?;
        Ok(())
    }

    fn roots_in(base: &Path) -> Roots {
        Roots {
            local: base.join("Local"),
            local_low: base.join("LocalLow"),
            roaming: base.join("Roaming"),
            temp: base.join("Local").join("Temp"),
            data_dir: base.join("data"),
        }
    }

    #[test]
    fn launcher_caches_resolve_to_their_fixed_folders() {
        let roots = Roots {
            local: PathBuf::from(r"C:\Users\Ana\AppData\Local"),
            local_low: PathBuf::from(r"C:\Users\Ana\AppData\LocalLow"),
            roaming: PathBuf::from(r"C:\Users\Ana\AppData\Roaming"),
            temp: PathBuf::from(r"C:\Users\Ana\AppData\Local\Temp"),
            data_dir: PathBuf::from(r"C:\Users\Ana\AppData\Roaming\vanta"),
        };
        let paths = |id| target(id, &roots).folders.into_iter().map(|f| (f.path, f.within)).collect::<Vec<_>>();
        assert_eq!(paths(CacheId::SteamHtml), [(PathBuf::from(r"C:\Users\Ana\AppData\Local\Steam\htmlcache"), roots.local.clone())]);
        assert_eq!(
            paths(CacheId::DiscordCache),
            [
                (PathBuf::from(r"C:\Users\Ana\AppData\Roaming\discord\Cache"), roots.roaming.clone()),
                (PathBuf::from(r"C:\Users\Ana\AppData\Roaming\discord\Code Cache"), roots.roaming.clone()),
            ],
            "Discord lives under %APPDATA%, not %LOCALAPPDATA%"
        );
        for id in [CacheId::SteamHtml, CacheId::DiscordCache] {
            assert!(target(id, &roots).folders.iter().all(|f| safe_root(&f.path, &f.within)), "{id:?} stays inside its base");
        }
        assert_eq!(CacheId::SteamHtml.group(), CacheGroup::Safe);
        assert_eq!(CacheId::DiscordCache.group(), CacheGroup::Safe);
        assert_eq!(CacheId::NvidiaDx.group(), CacheGroup::Shader);
    }

    #[test]
    fn epic_web_caches_are_found_by_name_and_links_are_left_out() -> AppResult<()> {
        assert!(is_webcache_name("webcache") && is_webcache_name("webcache_4147") && is_webcache_name("WebCache_4430"));
        assert!(!is_webcache_name("webcachefoo") && !is_webcache_name("Logs") && !is_webcache_name("mywebcache"));

        let base = scratch("clean-epic")?;
        let outside = scratch("clean-epic-out")?;
        std::fs::write(outside.join("keep.dat"), b"x")?;
        let roots = roots_in(&base);
        let saved = roots.local.join("EpicGamesLauncher").join("Saved");
        for name in ["webcache", "webcache_4147", "Config", "Logs"] {
            std::fs::create_dir_all(saved.join(name))?;
        }
        std::fs::write(saved.join("webcache_4147").join("a.bin"), vec![0u8; 30])?;
        std::fs::write(saved.join("Config").join("settings.ini"), b"keep me")?;
        junction(&saved.join("webcache_9999"), &outside)?;

        let names: Vec<String> = epic_webcaches(&roots).iter().map(|f| f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
        assert_eq!(names, ["webcache", "webcache_4147"], "no Config, no Logs, no junction");
        let report = clean(&roots, &[CacheId::EpicWeb]);
        assert_eq!(report.total.freed_bytes, 30);
        assert!(saved.join("Config").join("settings.ini").is_file() && outside.join("keep.dat").is_file(), "nothing outside the web caches is touched");

        std::fs::remove_dir(saved.join("webcache_9999"))?;
        std::fs::remove_dir_all(&base)?;
        std::fs::remove_dir_all(&outside)?;
        Ok(())
    }

    #[test]
    fn steam_and_discord_caches_are_cleaned_but_nothing_beside_them() -> AppResult<()> {
        let base = scratch("clean-apps")?;
        let roots = roots_in(&base);
        let html = roots.local.join("Steam").join("htmlcache");
        let discord = roots.roaming.join("discord");
        std::fs::create_dir_all(&html)?;
        std::fs::create_dir_all(discord.join("Cache"))?;
        std::fs::create_dir_all(discord.join("Code Cache"))?;
        std::fs::create_dir_all(discord.join("Local Storage"))?;
        std::fs::write(html.join("page"), vec![0u8; 11])?;
        std::fs::write(roots.local.join("Steam").join("config.vdf"), b"login")?;
        std::fs::write(discord.join("Cache").join("c"), vec![0u8; 20])?;
        std::fs::write(discord.join("Code Cache").join("js"), vec![0u8; 5])?;
        std::fs::write(discord.join("Local Storage").join("token"), b"secret")?;

        let found = scan(&roots);
        let size = |id| found.iter().find(|t| t.id == id).map(|t| t.bytes);
        assert_eq!((size(CacheId::SteamHtml), size(CacheId::DiscordCache)), (Some(11), Some(25)));
        let report = clean(&roots, &[CacheId::SteamHtml, CacheId::DiscordCache]);
        assert_eq!(report.total.freed_bytes, 36);
        assert!(roots.local.join("Steam").join("config.vdf").is_file(), "Steam's own files stay");
        assert!(discord.join("Local Storage").join("token").is_file(), "Discord's login data stays");
        std::fs::remove_dir_all(&base)?;
        Ok(())
    }

    #[test]
    fn targets_must_stay_inside_their_base_folder() {
        let local = Path::new(r"C:\Users\Ana\AppData\Local");
        assert!(safe_root(&local.join("D3DSCache"), local));
        assert!(safe_root(Path::new(r"c:\users\ana\appdata\local\Temp"), local), "case does not matter");
        assert!(!safe_root(local, local), "never the base itself");
        assert!(!safe_root(Path::new(r"C:\Temp"), local), "a TEMP outside the profile is refused");
        assert!(!safe_root(Path::new(r"C:\"), Path::new(r"C:\")), "never a drive root");
        assert!(!safe_root(Path::new(r"C:\Users\Ana\AppData\Local\..\..\Documents"), local), "no climbing out");
        assert!(!safe_root(Path::new(r"C:\Users\Ana\AppData\LocalX\a"), local), "a sibling with the same prefix is not inside");
        assert!(!safe_root(Path::new(r"Local\D3DSCache"), Path::new("Local")), "relative paths are refused");
    }

    #[test]
    fn cleaning_removes_old_files_skips_locked_ones_and_never_leaves_the_folder() -> AppResult<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let root = scratch("clean")?;
        let outside = scratch("clean-outside")?;
        std::fs::write(outside.join("save.dat"), b"precious")?;
        std::fs::create_dir_all(root.join("a").join("b"))?;
        std::fs::write(root.join("old.tmp"), vec![0u8; 100])?;
        std::fs::write(root.join("a").join("b").join("old2.tmp"), vec![0u8; 50])?;
        std::fs::write(root.join("new.tmp"), vec![0u8; 7])?;
        std::fs::write(root.join("locked.tmp"), vec![0u8; 9])?;
        for name in ["old.tmp", "locked.tmp"] {
            age(&root.join(name), 3)?;
        }
        age(&root.join("a").join("b").join("old2.tmp"), 3)?;
        age(&root.join("a").join("b"), 3)?;
        age(&root.join("a"), 3)?;
        junction(&root.join("link"), &outside)?;

        let now = SystemTime::now();
        let preview = measure(&root, DAY, now);
        assert_eq!((preview.freed_bytes, preview.removed_files), (159, 3), "only files a day old; nothing behind the link");

        // Held open without sharing: deleting it fails, as with a file in use.
        let lock = std::fs::File::options().read(true).share_mode(0).open(root.join("locked.tmp"))?;
        let cleaned = clean_folder(&root, DAY, now);
        drop(lock);
        assert_eq!(cleaned, Cleaned { freed_bytes: 150, removed_files: 2, skipped_files: 1 });
        assert!(root.join("new.tmp").is_file(), "too new to remove");
        assert!(root.join("locked.tmp").is_file(), "in use: left alone");
        assert!(!root.join("a").exists(), "folders left empty go");
        assert!(root.is_dir(), "the target folder itself stays");
        assert!(root.join("link").exists() && outside.join("save.dat").is_file(), "the link and what it points to are untouched");

        std::fs::remove_dir(root.join("link"))?;
        std::fs::remove_dir_all(&root)?;
        std::fs::remove_dir_all(&outside)?;
        Ok(())
    }

    #[test]
    fn what_an_installer_just_unpacked_stays_whatever_date_it_carries() -> AppResult<()> {
        let root = scratch("clean-fresh")?;
        let helpers = root.join("is-AB12C.tmp");
        std::fs::create_dir_all(helpers.join("empty"))?;
        std::fs::write(helpers.join("unarc.dll"), vec![0u8; 40])?;
        // Unpacked a moment ago with the date it has in the archive.
        std::fs::File::options().write(true).open(helpers.join("unarc.dll"))?.set_modified(SystemTime::now() - DAY * 400)?;

        let now = SystemTime::now();
        assert_eq!(measure(&root, DAY, now), Cleaned::default(), "nothing is offered");
        assert_eq!(clean_folder(&root, DAY, now), Cleaned::default());
        assert!(helpers.join("unarc.dll").is_file(), "fresh on this disk");
        assert!(helpers.join("empty").is_dir(), "a folder just made and not filled yet");

        assert_eq!(clean_folder(&root, Duration::ZERO, now).removed_files, 1, "a cache without an age goes whole");
        assert!(!helpers.exists());
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn only_old_restore_backups_are_offered_and_cleaned() -> AppResult<()> {
        let base = scratch("clean-roots")?;
        let roots = roots_in(&base);
        let backups = roots.data_dir.join("restore-backups").join("Hades [abc]");
        std::fs::create_dir_all(&backups)?;
        std::fs::write(backups.join("old.tar.zst"), vec![0u8; 40])?;
        std::fs::write(backups.join("recent.tar.zst"), vec![0u8; 5])?;
        age(&backups.join("old.tar.zst"), 8)?;
        age(&backups.join("recent.tar.zst"), 2)?;

        let found = scan(&roots);
        let restore = found.iter().find(|t| t.id == CacheId::RestoreBackups).map(|t| (t.bytes, t.files));
        assert_eq!(restore, Some((40, 1)));
        assert!(found.iter().filter(|t| t.id != CacheId::RestoreBackups).all(|t| t.path.is_none()), "nothing else exists here");

        let report = clean(&roots, &[CacheId::RestoreBackups, CacheId::DirectXShader]);
        assert_eq!((report.total.freed_bytes, report.total.removed_files), (40, 1));
        assert!(backups.join("recent.tar.zst").is_file());
        std::fs::remove_dir_all(&base)?;
        Ok(())
    }
}
