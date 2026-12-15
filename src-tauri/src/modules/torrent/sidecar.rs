//! The `arc-unpack-vanta` sidecar (Step 4.6c): where its binary is, proof
//! that it is the pinned one, its non-elevated `probe`, and the per-run
//! folder its events go to.
//!
//! # Interface
//! - [`locate`]: `arc-unpack-vanta.exe` next to Vanta Deck (Tauri puts the
//!   `externalBin` there, also in dev); a debug build may be pointed at a
//!   local build with `VANTA_ARC_UNPACK_PATH` (no hash check, loud warning).
//! - [`LockedBinary::open`]: opens it shared for **reading only** and checks
//!   the SHA-256 of what that handle reads against the pin `build.rs` took
//!   from `sidecars/arc-unpack.lock.json`. While it is held, nobody can
//!   write, delete or rename the file, so the program Windows starts (UAC
//!   included) is the one checked. Keep it until the start is confirmed. A
//!   mismatch is `AppError::Integrity`: nothing is run, no UAC prompt.
//! - [`probe`]: `probe <repack> --target <t>` as the user, no window,
//!   stdout ≤ 1 MiB, ended after 60 s; [`parse_probe`] reads its JSON.
//! - [`RunDir`]: `$APPLOCALDATA/install-runs/<run>/` (fresh, never a link):
//!   the engine's `events.jsonl`, the `cancel` file, Vanta's `run.json`
//!   and its `ended` mark. [`RunDir::prune`] keeps the last 5;
//!   [`RunDir::unfinished`] finds a run that ended while nobody watched.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::model::ProbeReport;
use crate::core::error::{AppError, AppResult};
use crate::core::links::is_link;

/// The sidecar's file name next to Vanta Deck (Tauri drops the target triple).
pub const BINARY: &str = "arc-unpack-vanta.exe";
/// The pinned SHA-256 (lower-case hex), from the lock file via `build.rs`.
const PINNED_SHA256: &str = env!("VANTA_ARC_UNPACK_SHA256");
/// `FILE_SHARE_READ`: others may read (and execute) the file, nothing else.
const FILE_SHARE_READ: u32 = 0x0000_0001;
/// `CREATE_NO_WINDOW`.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The probe's JSON is a few KiB; more is not ours.
const MAX_PROBE_OUTPUT: u64 = 1024 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);
/// The probe output format this version reads.
const PROBE_SCHEMA: u32 = 1;
/// Lists from the probe are cut here before they reach the webview.
const MAX_LISTED: usize = 512;
const MAX_TEXT: usize = 500;
/// Run folders kept (the newest).
pub const RUNS_KEPT: usize = 5;
/// `$APPLOCALDATA/install-runs`.
pub const RUNS_DIR: &str = "install-runs";

const EVENTS_FILE: &str = "events.jsonl";
const CANCEL_FILE: &str = "cancel";
const META_FILE: &str = "run.json";
const ENDED_FILE: &str = "ended";
/// An events file past this is not read back on restore.
const MAX_EVENTS_BYTES: u64 = 16 * 1024 * 1024;

/// The sidecar binary to run.
#[derive(Debug, Clone)]
pub struct EngineBinary {
    pub path: PathBuf,
    /// The SHA-256 it must have; `None` only for a debug build's override.
    expected: Option<String>,
}

/// Finds the sidecar: next to Vanta Deck, else (debug) where `build.rs`
/// checked it. `NotFound` when it is not there.
pub fn locate() -> AppResult<EngineBinary> {
    if let Some(path) = std::env::var_os("VANTA_ARC_UNPACK_PATH") {
        #[cfg(debug_assertions)]
        {
            tracing::warn!(path = ?path, "VANTA_ARC_UNPACK_PATH: using an unpinned local engine build (debug only, no hash check)");
            return Ok(EngineBinary { path: PathBuf::from(path), expected: None });
        }
        #[cfg(not(debug_assertions))]
        tracing::warn!(path = ?path, "VANTA_ARC_UNPACK_PATH is ignored outside debug builds");
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        candidates.push(dir.join(BINARY));
    }
    #[cfg(debug_assertions)]
    candidates.push(PathBuf::from(env!("VANTA_ARC_UNPACK_DEV_PATH")));
    candidates
        .into_iter()
        .find(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_file()))
        .map(|path| EngineBinary { path, expected: Some(PINNED_SHA256.to_owned()) })
        .ok_or_else(|| AppError::NotFound("Vanta kurulum motoru (arc-unpack-vanta.exe)".into()))
}

/// SHA-256 of everything `reader` gives, lower-case hex.
fn sha256_hex(reader: &mut impl Read) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(buffer.get(..read).unwrap_or_default());
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The sidecar, opened so that it cannot change while held, and checked.
#[derive(Debug)]
pub struct LockedBinary {
    /// Held for its sharing: no writer, deleter or renamer can open the file.
    _file: File,
    path: PathBuf,
}

impl LockedBinary {
    /// Opens `binary` shared for reading only and checks the bytes read
    /// through that same handle. `Integrity` on a mismatch.
    pub fn open(binary: &EngineBinary) -> AppResult<Self> {
        use std::os::windows::fs::OpenOptionsExt;
        let mut file = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&binary.path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                AppError::NotFound("Vanta kurulum motoru (arc-unpack-vanta.exe)".into())
            } else {
                tracing::warn!(error = %err, "could not open the install engine for checking");
                AppError::Integrity("Vanta kurulum motoru doğrulama için açılamadı (başka bir program kullanıyor olabilir)".into())
            }
        })?;
        if !file.metadata()?.is_file() {
            return Err(AppError::Integrity("Vanta kurulum motoru bir dosya değil".into()));
        }
        if let Some(expected) = &binary.expected {
            let actual = sha256_hex(&mut file)?;
            if !actual.eq_ignore_ascii_case(expected) {
                tracing::warn!(%actual, %expected, "the install engine does not match its pinned SHA-256; not running it");
                return Err(AppError::Integrity(
                    "Vanta kurulum motoru doğrulanamadı (SHA-256 uyuşmuyor); uygulamayı yeniden kurun".into(),
                ));
            }
        }
        Ok(Self { _file: file, path: binary.path.clone() })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Reads the probe's JSON: schema 1 only, lists and texts cut to size.
pub fn parse_probe(bytes: &[u8]) -> AppResult<ProbeReport> {
    let mut report: ProbeReport = serde_json::from_slice(bytes).map_err(|err| {
        tracing::warn!(error = %err, "the install engine's probe answer could not be read");
        AppError::Remote("Kurulum motorunun yanıtı okunamadı".into())
    })?;
    if report.schema != PROBE_SCHEMA {
        return Err(AppError::Remote(format!("Kurulum motorunun yanıt biçimi desteklenmiyor (şema {})", report.schema)));
    }
    let clip = |text: &mut String| {
        if text.chars().count() > MAX_TEXT {
            *text = text.chars().take(MAX_TEXT).collect();
        }
    };
    report.components.truncate(MAX_LISTED);
    report.runtimes.truncate(MAX_LISTED);
    report.missing_archives.truncate(MAX_LISTED);
    for component in &mut report.components {
        clip(&mut component.name);
        clip(&mut component.description);
    }
    for runtime in &mut report.runtimes {
        clip(&mut runtime.id);
        clip(&mut runtime.label);
    }
    report.missing_archives.iter_mut().for_each(clip);
    for text in [&mut report.reason, &mut report.game, &mut report.inno_version].into_iter().flatten() {
        clip(text);
    }
    clip(&mut report.engine_version);
    Ok(report)
}

/// Runs `probe <repack> --target <target>` as the user (no window) and reads
/// its answer. Blocking; at most [`PROBE_TIMEOUT`].
pub fn probe(binary: &LockedBinary, repack: &Path, target: &Path) -> AppResult<ProbeReport> {
    use std::os::windows::process::CommandExt;
    let mut child = Command::new(binary.path())
        .arg("probe")
        .arg(repack)
        .arg("--target")
        .arg(target)
        .current_dir(repack)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child.stdout.take().ok_or_else(|| AppError::Remote("Kurulum motoru başlatılamadı".into()))?;
    let (send, answer) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.take(MAX_PROBE_OUTPUT + 1).read_to_end(&mut bytes).map(|_| bytes);
        // The receiver may have given up already.
        drop(send.send(read));
    });
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            tracing::warn!("the install engine's probe took too long; ending it");
            if let Err(err) = child.kill() {
                tracing::debug!(error = %err, "could not end the probe");
            }
            drop(child.wait());
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let Some(status) = status else {
        return Err(AppError::Remote("Kurulum motoru repack'i 60 sn içinde inceleyemedi".into()));
    };
    let bytes = answer
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| AppError::Remote("Kurulum motorunun yanıtı okunamadı".into()))??;
    if bytes.len() as u64 > MAX_PROBE_OUTPUT {
        return Err(AppError::Remote("Kurulum motorunun yanıtı beklenenden büyük".into()));
    }
    if !status.success() {
        tracing::warn!(code = ?status.code(), "the install engine's probe failed");
        return Err(AppError::Remote(format!("Kurulum motoru repack'i inceleyemedi (çıkış kodu {:?})", status.code())));
    }
    parse_probe(&bytes)
}

/// What Vanta Deck writes into a run's folder at its start (`run.json`), so
/// a run that ended while it was closed can be shown at the next start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunMeta {
    pub completed_id: i64,
    pub name: String,
    pub target: String,
    pub started_at: i64,
    /// The target did not exist or was empty before the run.
    pub fresh_target: bool,
}

/// One engine run's folder: `$APPLOCALDATA/install-runs/<unix secs>-<random>/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunDir {
    dir: PathBuf,
}

/// A real folder, not a link.
fn plain_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !is_link(&m))
}

impl RunDir {
    /// Makes a new, empty run folder under `root` (made when missing). The
    /// root and the folder must be real folders, never links.
    pub fn create(root: &Path, now: i64) -> AppResult<Self> {
        fs::create_dir_all(root)?;
        if !plain_dir(root) {
            return Err(AppError::Integrity("Kurulum çalışma klasörü bir bağlantı; kullanılmadı".into()));
        }
        let random = uuid::Uuid::new_v4().simple().to_string();
        let dir = root.join(format!("{now:010}-{}", random.get(..12).unwrap_or(&random)));
        fs::create_dir(&dir)?;
        if !plain_dir(&dir) {
            return Err(AppError::Integrity("Kurulum çalışma klasörü bir bağlantı; kullanılmadı".into()));
        }
        Ok(Self { dir })
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// Where the engine writes its events (it makes the file itself).
    pub fn events(&self) -> PathBuf {
        self.dir.join(EVENTS_FILE)
    }

    /// The file whose existence asks the engine to stop.
    pub fn cancel_file(&self) -> PathBuf {
        self.dir.join(CANCEL_FILE)
    }

    pub fn write_meta(&self, meta: &RunMeta) -> AppResult<()> {
        let json = serde_json::to_vec(meta).map_err(|e| AppError::Remote(format!("run.json yazılamadı: {e}")))?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(self.dir.join(META_FILE))?;
        io::Write::write_all(&mut file, &json)?;
        Ok(())
    }

    fn meta(&self) -> Option<RunMeta> {
        let path = self.dir.join(META_FILE);
        if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && !is_link(&m) && m.len() <= 64 * 1024) {
            return None;
        }
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    /// Notes that Vanta Deck saw this run end (or gave up on it).
    pub fn mark_ended(&self) {
        if let Err(err) = OpenOptions::new().write(true).create(true).truncate(true).open(self.dir.join(ENDED_FILE)) {
            tracing::debug!(error = %err, "could not mark an install run as ended");
        }
    }

    fn is_ended(&self) -> bool {
        fs::symlink_metadata(self.dir.join(ENDED_FILE)).is_ok()
    }

    /// The events file's bytes (at most 16 MiB), for a run read back later.
    pub fn read_events(&self) -> Vec<u8> {
        let path = self.events();
        let Ok(meta) = fs::symlink_metadata(&path) else { return Vec::new() };
        if !meta.is_file() || is_link(&meta) {
            return Vec::new();
        }
        let mut bytes = Vec::new();
        if let Ok(file) = File::open(&path) {
            drop(file.take(MAX_EVENTS_BYTES).read_to_end(&mut bytes));
        }
        bytes
    }

    /// The run folders under `root`, newest first (their names start with
    /// the start time).
    fn all(root: &Path) -> Vec<Self> {
        if !plain_dir(root) {
            return Vec::new();
        }
        let Ok(read) = fs::read_dir(root) else { return Vec::new() };
        let mut dirs: Vec<Self> = read
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| plain_dir(&e.path()))
            .map(|e| Self { dir: e.path() })
            .collect();
        dirs.sort_by(|a, b| b.dir.file_name().cmp(&a.dir.file_name()));
        dirs
    }

    /// Deletes all but the newest `keep` run folders: only the files Vanta
    /// and the engine put there; a folder with anything else stays.
    pub fn prune(root: &Path, keep: usize) {
        for old in Self::all(root).into_iter().skip(keep) {
            for name in [EVENTS_FILE, CANCEL_FILE, META_FILE, ENDED_FILE] {
                let file = old.dir.join(name);
                if fs::symlink_metadata(&file).is_ok_and(|m| m.is_file() || is_link(&m)) {
                    drop(fs::remove_file(&file));
                }
            }
            if let Err(err) = fs::remove_dir(&old.dir) {
                tracing::debug!(error = %err, "left an old install run folder in place");
            }
        }
    }

    /// The newest run Vanta Deck did not see end (it was closed or cut off
    /// meanwhile), with what it wrote at the start.
    pub fn unfinished(root: &Path) -> Option<(Self, RunMeta)> {
        let newest = Self::all(root).into_iter().next()?;
        if newest.is_ended() {
            return None;
        }
        let meta = newest.meta()?;
        Some((newest, meta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::elevate::StartPriority;
    use crate::core::test_support::scratch;

    fn binary(path: PathBuf, expected: &[u8]) -> AppResult<EngineBinary> {
        Ok(EngineBinary { path, expected: Some(sha256_hex(&mut io::Cursor::new(expected))?) })
    }

    #[test]
    fn a_binary_that_differs_from_its_pin_is_refused() -> AppResult<()> {
        let dir = scratch("locked-binary")?;
        let exe = dir.join(BINARY);
        fs::write(&exe, b"the pinned engine")?;
        assert!(LockedBinary::open(&binary(exe.clone(), b"the pinned engine")?).is_ok());
        fs::write(&exe, b"the pinned engine plus one byte")?;
        let refused = LockedBinary::open(&binary(exe.clone(), b"the pinned engine")?);
        assert!(matches!(refused, Err(AppError::Integrity(_))), "{refused:?}");
        let missing = LockedBinary::open(&binary(dir.join("gone.exe"), b"x")?);
        assert!(matches!(missing, Err(AppError::NotFound(_))));
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_checked_binary_cannot_change_while_it_is_held() -> AppResult<()> {
        let dir = scratch("locked-hold")?;
        let exe = dir.join(BINARY);
        fs::write(&exe, b"engine")?;
        let locked = LockedBinary::open(&binary(exe.clone(), b"engine")?)?;
        assert!(OpenOptions::new().write(true).open(&exe).is_err(), "no writer");
        assert!(OpenOptions::new().append(true).open(&exe).is_err());
        assert!(fs::remove_file(&exe).is_err(), "no delete");
        assert!(fs::rename(&exe, dir.join("other.exe")).is_err(), "no rename");
        assert_eq!(fs::read(&exe)?, b"engine", "readers (and Windows starting it) are fine");
        assert!(LockedBinary::open(&binary(exe.clone(), b"engine")?).is_ok(), "a second check may read along");
        drop(locked);
        fs::write(&exe, b"changed")?;
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn the_probe_answer_is_read_with_its_new_fields() -> AppResult<()> {
        // As `arc-unpack-vanta probe` prints it (schema 1).
        let json = br#"{"schema":1,"engineVersion":"1.0.16+vanta.1","supported":true,"game":"Hollow Knight: Silksong","innoVersion":"5.5.0.ee2 (u)",
            "components":[
              {"name":"text","description":"Base game","defaultOn":true,"archivePresent":true,"base":true,"exclusive":false},
              {"name":"local\\eng","description":"English","defaultOn":true,"archivePresent":true,"base":false,"exclusive":true},
              {"name":"local\\fra","description":"French","defaultOn":false,"archivePresent":false,"base":false,"exclusive":true}],
            "runtimes":[{"id":"directx","label":"DirectX","installed":true}],
            "outputBytes":9870000000,"steps":11,"missingArchives":["fg-selective-french.bin"],"futureField":{"x":1}}"#;
        let report = parse_probe(json)?;
        assert!(report.supported);
        assert_eq!(report.components.len(), 3);
        assert!(report.components.get(1).is_some_and(|c| c.exclusive && c.archive_present));
        assert!(report.components.get(2).is_some_and(|c| c.exclusive && !c.archive_present && !c.default_on));
        assert_eq!(report.missing_archives, ["fg-selective-french.bin"]);
        assert_eq!((report.output_bytes, report.steps), (Some(9_870_000_000), 11));
        assert_eq!(report.memory.total_bytes, 0, "filled in by Vanta, never by the engine");

        let unsupported = parse_probe(br#"{"schema":1,"engineVersion":"x","supported":false,"reason":"no setup.exe in the repack folder","game":null,"innoVersion":null,"components":[],"runtimes":[],"steps":0,"missingArchives":[]}"#)?;
        assert!(!unsupported.supported);
        assert_eq!(unsupported.reason.as_deref(), Some("no setup.exe in the repack folder"));
        assert!(parse_probe(br#"{"schema":2,"engineVersion":"x","supported":true}"#).is_err(), "another schema");
        assert!(parse_probe(b"not json").is_err());
        let long = format!(r#"{{"schema":1,"engineVersion":"x","supported":false,"reason":"{}"}}"#, "r".repeat(2000));
        assert_eq!(parse_probe(long.as_bytes())?.reason.map(|r| r.chars().count()), Some(500));
        Ok(())
    }

    #[test]
    fn run_folders_are_fresh_kept_to_five_and_read_back() -> AppResult<()> {
        let root = scratch("install-runs")?.join(RUNS_DIR);
        let mut runs = Vec::new();
        for i in 0..7 {
            let run = RunDir::create(&root, 1_000 + i)?;
            run.write_meta(&RunMeta {
                completed_id: i,
                name: "Game".into(),
                target: r"D:\Games\Game".into(),
                started_at: 1_000 + i,
                fresh_target: true,
            })?;
            assert!(run.write_meta(&RunMeta { completed_id: 0, name: String::new(), target: String::new(), started_at: 0, fresh_target: false }).is_err(), "run.json is written once");
            runs.push(run);
        }
        RunDir::prune(&root, RUNS_KEPT);
        let left = RunDir::all(&root);
        assert_eq!(left.len(), RUNS_KEPT);
        assert_eq!(left.first().map(|r| r.path().to_path_buf()), runs.last().map(|r| r.path().to_path_buf()), "newest first");
        assert!(!runs[0].path().exists() && !runs[1].path().exists());

        // The newest run, not marked ended: it ended while nobody watched.
        let (unfinished, meta) = RunDir::unfinished(&root).ok_or_else(|| AppError::NotFound("run".into()))?;
        assert_eq!(meta.completed_id, 6);
        fs::write(unfinished.events(), b"{\"v\":1}\n")?;
        assert_eq!(unfinished.read_events(), b"{\"v\":1}\n");
        unfinished.mark_ended();
        assert!(RunDir::unfinished(&root).is_none(), "shown once");

        // A folder holding something else is left alone by the pruning.
        let keep = RunDir::create(&root, 0)?;
        fs::write(keep.path().join("user-file.txt"), b"x")?;
        RunDir::prune(&root, RUNS_KEPT);
        assert!(keep.path().join("user-file.txt").exists());
        if let Some(base) = root.parent() {
            fs::remove_dir_all(base)?;
        }
        Ok(())
    }

    #[test]
    fn a_junction_is_never_a_run_folder() -> AppResult<()> {
        let base = scratch("runs-junction")?;
        let real = base.join("real");
        fs::create_dir(&real)?;
        let root = base.join(RUNS_DIR);
        crate::core::test_support::junction(&root, &real)?;
        assert!(matches!(RunDir::create(&root, 1), Err(AppError::Integrity(_))));
        assert!(RunDir::all(&root).is_empty());
        fs::remove_dir(&root)?;
        fs::remove_dir_all(base)?;
        Ok(())
    }

    /// The real engine's probe of a real repack, non-elevated:
    /// `VANTA_TEST_REPACK=<repack folder> cargo test -- --ignored real_probe`.
    #[test]
    #[ignore = "needs a downloaded repack (VANTA_TEST_REPACK)"]
    fn real_probe_reads_a_downloaded_repack() -> AppResult<()> {
        let Some(repack) = std::env::var_os("VANTA_TEST_REPACK").map(PathBuf::from) else { return Ok(()) };
        let target = scratch("probe-target")?.join("Game");
        let locked = LockedBinary::open(&EngineBinary { path: env!("VANTA_ARC_UNPACK_DEV_PATH").into(), expected: Some(PINNED_SHA256.to_owned()) })?;
        let started = Instant::now();
        let report = probe(&locked, &repack, &target)?;
        println!("{:.1} s: {report:#?}", started.elapsed().as_secs_f64());
        assert_eq!(report.schema, PROBE_SCHEMA);
        assert!(report.supported, "{:?}", report.reason);
        assert!(!report.components.is_empty() && report.steps > 0);
        assert!(!target.exists(), "the probe changes nothing");
        Ok(())
    }

    /// Step 4.6c user requirement: the read-share lock must hold through the
    /// real `ShellExecuteExW("runas")` path (PowerShell `Verb = 'runas'`),
    /// not only `CreateProcess`. Needs an admin account (a UAC prompt may
    /// appear): `cargo test -- --ignored uac`.
    #[test]
    #[ignore = "starts the engine through the real UAC path"]
    fn uac_starts_the_locked_engine_and_it_reads_the_parent_start_time() -> AppResult<()> {
        let dir = scratch("uac-locked")?;
        let exe = dir.join(BINARY);
        fs::copy(env!("VANTA_ARC_UNPACK_DEV_PATH"), &exe)?;
        let locked = LockedBinary::open(&EngineBinary { path: exe.clone(), expected: Some(PINNED_SHA256.to_owned()) })?;
        assert!(fs::remove_file(&exe).is_err() && OpenOptions::new().write(true).open(&exe).is_err());

        // `--version` through UAC while the lock is held.
        let started = crate::core::elevate::spawn_elevated_waiting(locked.path(), &dir, "--version", StartPriority::Normal)?;
        assert!(fs::rename(&exe, dir.join("x.exe")).is_err(), "still locked after the start");
        assert_eq!(started.wait(), Some(0));

        // An install with the parent's start time read by the elevation
        // script: a wrong one would be a cancel (4); a missing repack is a
        // plain failure (1) reported through the events file.
        let run = RunDir::create(&dir.join(RUNS_DIR), 1)?;
        let args = format!(
            "install {} {} --events-file {} --cancel-file {}",
            super::super::engine::quote_arg(&dir.join("no-repack").to_string_lossy())?,
            super::super::engine::quote_arg(&dir.join("target").to_string_lossy())?,
            super::super::engine::quote_arg(&run.events().to_string_lossy())?,
            super::super::engine::quote_arg(&run.cancel_file().to_string_lossy())?,
        );
        let started = crate::core::elevate::spawn_elevated_engine(locked.path(), &dir, &args, std::process::id(), StartPriority::BelowNormal)?;
        drop(locked);
        let code = started.wait();
        let events = String::from_utf8_lossy(&run.read_events()).into_owned();
        assert_eq!(code, Some(1), "{events}");
        assert!(events.contains(r#""kind":"hello""#) && events.contains(r#""kind":"done""#), "{events}");
        assert!(!events.contains("is gone"), "the parent check passed: {events}");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
