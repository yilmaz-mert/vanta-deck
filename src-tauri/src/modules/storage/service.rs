//! Orchestration of the storage module: drives (sysinfo), cached game
//! folder sizes, and the cancellable folder analyser. Read-only: the only
//! thing it ever does to a folder is show it in Explorer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};

use super::drives::{breakdown, drive_of, idle_rank};
use super::model::{Drive, FolderEntry, FolderScan, GameStorage, MAX_ENTRIES, ScanProgress};
use super::repo::{self, GameRow};
use super::walk::{self, Branch, Tally, is_empty_folder};
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::links::is_link;

/// Folder analysis progress (`ScanProgress`), to every window.
pub const SCAN_PROGRESS_EVENT: &str = "vanta://storage-scan-progress";
/// Game and app folders are measured again after this long.
const SIZE_TTL: Duration = Duration::from_secs(30 * 60);
/// Progress events at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(120);
/// The torrent module's default folder inside the user's Downloads.
const DEFAULT_DOWNLOADS_SUBFOLDER: &str = "Vanta Deck";

#[derive(Clone)]
pub struct Storage {
    inner: Arc<Inner>,
}

struct Inner {
    app: AppHandle,
    db: Db,
    data_dir: PathBuf,
    /// Measured folder sizes (lowercased path → size, when).
    sizes: Mutex<HashMap<String, (u64, Instant)>>,
    /// The running analysis' stop flag; a new analysis stops the previous one.
    scan: Mutex<Arc<AtomicBool>>,
    /// One measurement at a time: a second caller waits and reads the cache
    /// instead of walking the same game folders twice.
    measuring: tokio::sync::Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Storage {
    pub fn new(app: AppHandle, db: Db, data_dir: PathBuf) -> Self {
        Self {
            inner: Arc::new(Inner {
                app,
                db,
                data_dir,
                sizes: Mutex::new(HashMap::new()),
                scan: Mutex::new(Arc::new(AtomicBool::new(false))),
                measuring: tokio::sync::Mutex::new(()),
            }),
        }
    }

    // ── Drives ───────────────────────────────────────────────────────────

    /// The fixed drives; with `detailed`, also what fills them (games,
    /// downloads, app data — measured in parallel and cached).
    pub async fn drives(&self, detailed: bool, refresh: bool) -> AppResult<Vec<Drive>> {
        let mut drives = blocking(fixed_drives).await?;
        if !detailed {
            return Ok(drives);
        }
        let games = self.game_sizes(refresh).await?;
        let downloads = self.downloads_dir().await?;
        let (downloads_bytes, app_data_bytes) = {
            let measured = self.measure(vec![downloads.clone(), self.inner.data_dir.clone()], refresh).await;
            (measured[0].unwrap_or(0), measured[1].unwrap_or(0))
        };
        for drive in &mut drives {
            let on = |path: &Path| drive_of(path).is_some_and(|d| d.eq_ignore_ascii_case(&drive.mount));
            let games_bytes: u64 = games.iter().filter(|(g, _)| on(Path::new(&g.install_dir))).filter_map(|(_, s)| *s).sum();
            let dl = if on(&downloads) { downloads_bytes } else { 0 };
            let app = if on(&self.inner.data_dir) { app_data_bytes } else { 0 };
            drive.breakdown = Some(breakdown(drive.total_bytes, drive.free_bytes, games_bytes, dl, app));
        }
        Ok(drives)
    }

    async fn downloads_dir(&self) -> AppResult<PathBuf> {
        match self.inner.db.run(|c| repo::download_dir(c)).await? {
            Some(dir) => Ok(PathBuf::from(dir)),
            None => Ok(self.inner.app.path().download_dir()?.join(DEFAULT_DOWNLOADS_SUBFOLDER)),
        }
    }

    // ── Games ────────────────────────────────────────────────────────────

    /// Library games with their folder size, biggest and longest unplayed first.
    pub async fn games(&self, refresh: bool) -> AppResult<Vec<GameStorage>> {
        let now = unix_now();
        let mut ranked: Vec<(f64, GameStorage)> = self
            .game_sizes(refresh)
            .await?
            .into_iter()
            .map(|(g, size)| {
                let rank = idle_rank(size.unwrap_or(0), g.last_played_at, g.added_at, now);
                let drive = drive_of(Path::new(&g.install_dir));
                (rank, GameStorage {
                    game_id: g.id,
                    title: g.title,
                    install_dir: g.install_dir,
                    drive,
                    size_bytes: size,
                    last_played_at: g.last_played_at,
                    total_playtime_secs: g.total_playtime_secs,
                    cover_path: g.cover_path,
                })
            })
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        Ok(ranked.into_iter().map(|(_, g)| g).collect())
    }

    async fn game_sizes(&self, refresh: bool) -> AppResult<Vec<(GameRow, Option<u64>)>> {
        let games = self.inner.db.run(|c| repo::games(c)).await?;
        let sizes = self.measure(games.iter().map(|g| PathBuf::from(&g.install_dir)).collect(), refresh).await;
        Ok(games.into_iter().zip(sizes).collect())
    }

    /// Sizes of `dirs` (`None` = missing), from the cache unless stale or
    /// `refresh`; the rest are measured in parallel.
    async fn measure(&self, dirs: Vec<PathBuf>, refresh: bool) -> Vec<Option<u64>> {
        let _one_at_a_time = self.inner.measuring.lock().await;
        let key = |p: &Path| p.to_string_lossy().to_lowercase();
        let now = Instant::now();
        let cached: Vec<Option<u64>> = {
            let sizes = lock(&self.inner.sizes);
            dirs.iter()
                .map(|d| if refresh { None } else { sizes.get(&key(d)).filter(|(_, at)| now.duration_since(*at) < SIZE_TTL).map(|(s, _)| *s) })
                .collect()
        };
        let todo: Vec<PathBuf> = dirs.iter().zip(&cached).filter(|(_, c)| c.is_none()).map(|(d, _)| d.clone()).collect();
        let measured = tauri::async_runtime::spawn_blocking(move || {
            let present: Vec<bool> = todo.iter().map(|d| d.is_dir()).collect();
            let tallies = walk::sizes(&todo, &Arc::new(AtomicBool::new(false)), &|_, _| {});
            todo.into_iter().zip(present).zip(tallies).map(|((d, here), t)| (d, here.then_some(t.bytes))).collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let mut fresh: HashMap<String, Option<u64>> = HashMap::new();
        {
            let mut sizes = lock(&self.inner.sizes);
            for (dir, size) in measured {
                if let Some(size) = size {
                    sizes.insert(key(&dir), (size, Instant::now()));
                }
                fresh.insert(key(&dir), size);
            }
        }
        dirs.iter().zip(cached).map(|(d, c)| c.or_else(|| fresh.get(&key(d)).copied().flatten())).collect()
    }

    // ── Folder analyser ──────────────────────────────────────────────────

    /// The children of `path` by size (biggest first), measured in parallel.
    /// Read-only; links are not followed; progress goes out as events. A new
    /// analysis (or [`Self::cancel_scan`]) stops the running one.
    pub async fn scan_folder(&self, path: String) -> AppResult<FolderScan> {
        let dir = checked_dir(&path)?;
        let cancel = {
            let mut current = lock(&self.inner.scan);
            current.store(true, Ordering::Relaxed);
            *current = Arc::new(AtomicBool::new(false));
            current.clone()
        };
        let app = self.inner.app.clone();
        blocking(move || Ok(analyse(&dir, &cancel, &|p| {
            if let Err(err) = app.emit(SCAN_PROGRESS_EVENT, p) {
                tracing::debug!(error = %err, "could not emit storage-scan-progress");
            }
        })))
        .await
    }

    pub fn cancel_scan(&self) {
        lock(&self.inner.scan).store(true, Ordering::Relaxed);
    }

    /// Shows a folder in Explorer. Only an existing folder (never a file, so
    /// nothing is ever run).
    pub async fn open_folder(&self, path: String) -> AppResult<()> {
        let dir = checked_dir(&path)?;
        blocking(move || {
            tauri_plugin_opener::open_path(dir, None::<&str>).map_err(|_| AppError::Remote("Klasör açılamadı".into()))
        })
        .await
    }
}

/// An absolute path to an existing folder that is not a link.
fn checked_dir(raw: &str) -> AppResult<PathBuf> {
    let path = PathBuf::from(raw.trim());
    if !path.is_absolute() || path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(AppError::InvalidInput("Klasör yolu mutlak olmalı".into()));
    }
    let meta = std::fs::symlink_metadata(&path).map_err(|_| AppError::NotFound("Klasör".into()))?;
    // A link (junction, symlink) is not entered, like inside the walk.
    if !meta.is_dir() || is_link(&meta) {
        return Err(AppError::InvalidInput("Yalnızca bir klasör analiz edilebilir".into()));
    }
    Ok(path)
}

/// Measures every child of `dir` (folders in parallel; the files directly
/// inside it as one entry). Pure apart from the file system.
fn analyse(dir: &Path, cancel: &Arc<AtomicBool>, progress: &(dyn Fn(ScanProgress) + Sync)) -> FolderScan {
    let mut folders: Vec<(String, PathBuf)> = Vec::new();
    let mut loose = Tally::default();
    let mut skipped = 0;
    match std::fs::read_dir(dir) {
        Ok(entries) => {
            for entry in entries {
                let Ok((name, path, meta)) = entry.and_then(|e| e.metadata().map(|m| (e.file_name().to_string_lossy().into_owned(), e.path(), m))) else {
                    skipped += 1;
                    continue;
                };
                if is_link(&meta) {
                    skipped += 1;
                } else if meta.is_dir() {
                    folders.push((name, path));
                } else {
                    loose.files += 1;
                    loose.bytes += meta.len();
                }
            }
        }
        Err(_) => skipped += 1,
    }
    let total = u32::try_from(folders.len()).unwrap_or(u32::MAX);
    let done = std::sync::atomic::AtomicU32::new(0);
    let last = Mutex::new(Instant::now() - PROGRESS_EVERY);
    let paths: Vec<PathBuf> = folders.iter().map(|(_, p)| p.clone()).collect();
    let measured = walk::trees(&paths, NEST_DEPTH, cancel, &|index, _| {
        let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
        let mut last = lock(&last);
        if finished == total || last.elapsed() >= PROGRESS_EVERY {
            *last = Instant::now();
            progress(ScanProgress { done: finished, total, current: folders[index].0.clone() });
        }
    });
    let cancelled = cancel.load(Ordering::Relaxed);
    let skipped = skipped + measured.iter().map(|(t, _)| t.skipped).sum::<u64>();
    let mut entries: Vec<(FolderEntry, Option<Branch>)> = folders
        .into_iter()
        .zip(measured)
        .map(|((name, path), (t, branch))| {
            let entry = FolderEntry {
                hidden: is_empty_folder(t.bytes, cancelled),
                name,
                path: path.to_string_lossy().into_owned(),
                bytes: t.bytes,
                files: t.files,
                is_dir: true,
                chain: Vec::new(),
                children: Vec::new(),
            };
            (entry, Some(branch))
        })
        .collect();
    if loose.files > 0 {
        entries.push((loose_entry(dir, loose.bytes, loose.files), None));
    }
    entries.sort_by(|(a, _), (b, _)| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    let (total_bytes, total_files) = entries.iter().fold((0, 0), |(b, f), (e, _)| (b + e.bytes, f + e.files));
    let mut entries: Vec<FolderEntry> = entries
        .into_iter()
        .map(|(mut entry, branch)| {
            // Only a big one opens up in the map: the rest would carry children for nothing.
            if let Some(branch) = branch.filter(|_| entry.bytes.saturating_mul(NEST_SHARE_DIV) >= total_bytes && total_bytes > 0) {
                (entry.chain, entry.children) = nested(Path::new(&entry.path), &branch);
            }
            entry
        })
        .collect();
    let more = u32::try_from(entries.len().saturating_sub(MAX_ENTRIES)).unwrap_or(u32::MAX);
    entries.truncate(MAX_ENTRIES);
    FolderScan {
        path: dir.to_string_lossy().into_owned(),
        parent: dir.parent().map(|p| p.to_string_lossy().into_owned()),
        total_bytes,
        total_files,
        entries,
        more,
        skipped,
        cancelled,
    }
}

/// Levels under each child the scan keeps apart for the map's nesting:
/// `SteamLibrary › steamapps › common › <game>`.
const NEST_DEPTH: usize = 3;
/// A child holding at least 1/`NEST_SHARE_DIV` of the folder carries its nesting.
const NEST_SHARE_DIV: u64 = 10;
/// A sub-folder holding this share (%) of its parent is folded into a chain.
const CHAIN_PERCENT: u64 = 97;
/// Children a nested folder shows at most.
const NESTED_MAX: usize = 16;

fn loose_entry(dir: &Path, bytes: u64, files: u64) -> FolderEntry {
    FolderEntry {
        name: "Bu klasördeki dosyalar".into(),
        path: dir.to_string_lossy().into_owned(),
        bytes,
        files,
        is_dir: false,
        hidden: false,
        chain: Vec::new(),
        children: Vec::new(),
    }
}

/// What a big folder shows inside the map: the single-child folders under
/// it folded into a chain (one holding ≥ [`CHAIN_PERCENT`] of its parent and
/// measured further down), then the biggest of what lies in the last of
/// them, with its own loose files as one entry. Pure.
fn nested(path: &Path, branch: &Branch) -> (Vec<String>, Vec<FolderEntry>) {
    let mut node = branch;
    let mut at = path.to_path_buf();
    let mut chain = Vec::new();
    while let Some(first) = node.branches.first() {
        let holds_all = node.bytes > 0 && first.bytes.saturating_mul(100) >= node.bytes.saturating_mul(CHAIN_PERCENT);
        if !holds_all || first.branches.is_empty() {
            break;
        }
        at.push(&first.name);
        chain.push(first.name.clone());
        node = first;
    }
    let mut children: Vec<FolderEntry> = node
        .branches
        .iter()
        .filter(|b| b.bytes > 0)
        .take(NESTED_MAX)
        .map(|b| FolderEntry {
            name: b.name.clone(),
            path: at.join(&b.name).to_string_lossy().into_owned(),
            bytes: b.bytes,
            files: b.files,
            is_dir: true,
            hidden: false,
            chain: Vec::new(),
            children: Vec::new(),
        })
        .collect();
    if node.own_files > 0 && node.own_bytes > 0 {
        children.push(loose_entry(&at, node.own_bytes, node.own_files));
        children.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    }
    (chain, children)
}

/// Fixed (non-removable) drives with a drive-letter mount point.
fn fixed_drives() -> AppResult<Vec<Drive>> {
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let refresh = sysinfo::DiskRefreshKind::nothing().with_storage().with_kind();
    let disks = sysinfo::Disks::new_with_refreshed_list_specifics(refresh).map_err(|_| AppError::Remote("Sürücüler okunamadı".into()))?;
    let mut seen = std::collections::HashSet::new();
    let mut drives: Vec<Drive> = disks
        .iter()
        .filter(|d| !d.is_removable())
        .filter_map(|d| {
            let mount = drive_of(d.mount_point())?;
            seen.insert(mount.clone()).then(|| Drive {
                is_system: mount.trim_end_matches('\\').eq_ignore_ascii_case(system.trim_end_matches('\\')),
                label: d.name().to_string_lossy().into_owned(),
                mount,
                total_bytes: d.total_space(),
                free_bytes: d.available_space(),
                breakdown: None,
            })
        })
        .filter(|d| d.total_bytes > 0)
        .collect();
    drives.sort_by(|a, b| b.is_system.cmp(&a.is_system).then_with(|| a.mount.cmp(&b.mount)));
    Ok(drives)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::{junction, scratch};

    #[test]
    fn a_folder_is_analysed_biggest_first_without_following_links() -> AppResult<()> {
        let root = scratch("analyse")?;
        let outside = scratch("analyse-out")?;
        std::fs::write(outside.join("huge.bin"), vec![0u8; 9_000])?;
        for (name, bytes) in [("small", 10_usize), ("big", 300), ("mid", 50)] {
            std::fs::create_dir_all(root.join(name).join("sub"))?;
            std::fs::write(root.join(name).join("sub").join("f"), vec![0u8; bytes])?;
        }
        std::fs::write(root.join("loose.txt"), vec![0u8; 20])?;
        junction(&root.join("elsewhere"), &outside)?;

        let events = Mutex::new(Vec::new());
        let scan = analyse(&root, &Arc::new(AtomicBool::new(false)), &|p| lock(&events).push(p));
        let names: Vec<&str> = scan.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["big", "mid", "Bu klasördeki dosyalar", "small"]);
        assert_eq!((scan.total_bytes, scan.total_files, scan.skipped), (380, 4, 1), "the junction is skipped, not counted");
        assert!(!scan.cancelled);
        assert_eq!(lock(&events).last().map(|p| (p.done, p.total)), Some((3, 3)), "the last progress says done");

        let stopped = analyse(&root, &Arc::new(AtomicBool::new(true)), &|_| {});
        assert!(stopped.cancelled && stopped.total_bytes <= 20);

        std::fs::remove_dir(root.join("elsewhere"))?;
        std::fs::remove_dir_all(&root)?;
        std::fs::remove_dir_all(&outside)?;
        Ok(())
    }

    fn branch(name: &str, own: u64, branches: Vec<Branch>) -> Branch {
        let (bytes, files) = branches.iter().fold((own, u64::from(own > 0)), |(b, f), x| (b + x.bytes, f + x.files));
        Branch { name: name.into(), bytes, files, own_bytes: own, own_files: u64::from(own > 0), branches }
    }

    #[test]
    fn a_single_child_chain_folds_and_its_end_shows_its_biggest() {
        let games = vec![branch("Baldur's Gate 3", 148, vec![]), branch("Stellaris", 26, vec![]), branch("Empty", 0, vec![])];
        let library = branch("SteamLibrary", 0, vec![branch("steamapps", 2, vec![branch("common", 0, games)])]);
        let (chain, children) = nested(Path::new(r"D:\SteamLibrary"), &library);
        assert_eq!(chain, ["steamapps", "common"], "steamapps holds 100%, common 176 of 176+2 (98.9%)");
        let shown: Vec<(&str, &str, u64)> = children.iter().map(|c| (c.name.as_str(), c.path.as_str(), c.bytes)).collect();
        assert_eq!(shown, [("Baldur's Gate 3", r"D:\SteamLibrary\steamapps\common\Baldur's Gate 3", 148), ("Stellaris", r"D:\SteamLibrary\steamapps\common\Stellaris", 26)], "an empty folder is left out");
    }

    #[test]
    fn no_chain_when_no_child_holds_nearly_all_and_loose_files_show_as_one() {
        let local = branch("Local", 30, vec![branch("Temp", 50, vec![]), branch("Google", 20, vec![])]);
        let (chain, children) = nested(Path::new(r"C:\Local"), &local);
        assert!(chain.is_empty());
        let shown: Vec<(&str, bool, u64)> = children.iter().map(|c| (c.name.as_str(), c.is_dir, c.bytes)).collect();
        assert_eq!(shown, [("Temp", true, 50), ("Bu klasördeki dosyalar", false, 30), ("Google", true, 20)]);
        // A dominant child measured no further (the depth ran out) is shown, not folded into.
        let deep = branch("Game", 0, vec![branch("Content", 900, vec![])]);
        let (chain, children) = nested(Path::new(r"D:\Game"), &deep);
        assert!(chain.is_empty());
        assert_eq!(children.len(), 1);
    }

    #[test]
    fn only_a_big_child_carries_its_nesting() -> AppResult<()> {
        let root = scratch("analyse-nest")?;
        let common = root.join("SteamLibrary").join("steamapps").join("common");
        for (game, bytes) in [("a", 600_usize), ("b", 300)] {
            std::fs::create_dir_all(common.join(game).join("bin"))?;
            std::fs::write(common.join(game).join("bin").join("data"), vec![0u8; bytes])?;
        }
        std::fs::create_dir_all(root.join("Small").join("inner"))?;
        std::fs::write(root.join("Small").join("inner").join("f"), vec![0u8; 50])?;
        let scan = analyse(&root, &Arc::new(AtomicBool::new(false)), &|_| {});
        let steam = scan.entries.iter().find(|e| e.name == "SteamLibrary");
        let small = scan.entries.iter().find(|e| e.name == "Small");
        assert_eq!(steam.map(|e| (e.chain.clone(), e.children.iter().map(|c| (c.name.clone(), c.bytes)).collect::<Vec<_>>())), Some((vec!["steamapps".to_string(), "common".to_string()], vec![("a".to_string(), 600), ("b".to_string(), 300)])));
        assert_eq!(small.map(|e| (e.chain.len(), e.children.len())), Some((0, 0)), "50 of 950 is under a tenth");
        assert_eq!(scan.total_bytes, 950, "the totals are the same as before");
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn every_empty_folder_is_flagged_hidden_and_real_ones_are_not() -> AppResult<()> {
        let root = scratch("analyse-hidden")?;
        std::fs::create_dir_all(root.join("$RECYCLE.BIN"))?;
        std::fs::create_dir_all(root.join("System Volume Information"))?;
        std::fs::create_dir_all(root.join("Empty Games"))?;
        std::fs::create_dir_all(root.join("Recovery"))?;
        std::fs::write(root.join("Recovery").join("winre.wim"), vec![0u8; 64])?;
        std::fs::create_dir_all(root.join("Steam"))?;
        std::fs::write(root.join("Steam").join("a.bin"), vec![0u8; 8])?;

        let scan = analyse(&root, &Arc::new(AtomicBool::new(false)), &|_| {});
        let mut hidden: Vec<&str> = scan.entries.iter().filter(|e| e.hidden).map(|e| e.name.as_str()).collect();
        hidden.sort_unstable();
        assert_eq!(hidden, ["$RECYCLE.BIN", "Empty Games", "System Volume Information"]);
        let shown: Vec<&str> = scan.entries.iter().filter(|e| !e.hidden).map(|e| e.name.as_str()).collect();
        assert_eq!(shown, ["Recovery", "Steam"], "only folders with content stay visible");
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn only_absolute_existing_folders_are_analysed() -> AppResult<()> {
        let root = scratch("checked")?;
        std::fs::write(root.join("file.exe"), b"x")?;
        assert!(checked_dir(&root.to_string_lossy()).is_ok());
        assert!(checked_dir("relative\\dir").is_err());
        assert!(checked_dir(&root.join("file.exe").to_string_lossy()).is_err(), "a file is never opened");
        assert!(checked_dir(&format!("{}\\..\\x", root.display())).is_err());
        assert!(matches!(checked_dir(&root.join("missing").to_string_lossy()), Err(AppError::NotFound(_))));
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }
}
