//! Keeps the engine in step with three files in one folder
//! (`%ProgramData%\Vanta Deck\dpi\` for the service):
//! - `config.json`, written by Vanta Deck, followed while running;
//! - `auto-learned.json`, added to here, edited by Vanta Deck;
//! - `status.json`, written here, read by Vanta Deck.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Instant, SystemTime};

use serde::{Deserialize, Serialize};

use crate::auto_list::AutoList;
use crate::config::{Config, Policy};
use crate::detector::Detected;
use crate::domains::ScopeMode;
use crate::engine::Engine;
use crate::error::{DpiError, DpiResult, ReportedError};
use crate::filter::filter_for;
use crate::profiles::Profile;

pub const AUTO_LIST_FILE: &str = "auto-learned.json";
pub const STATUS_FILE: &str = "status.json";
pub const CONFIG_FILE: &str = "config.json";
/// `FILE_FLAG_OPEN_REPARSE_POINT`: open a link itself, not what it points to.
#[cfg(windows)]
const OPEN_THE_LINK: u32 = 0x0020_0000;
/// More than either file may hold; the parsers refuse what is cut off.
const MAX_READ: u64 = 2 * 1024 * 1024;

/// `status.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Unix seconds.
    pub started_at: u64,
    pub active_profile: Profile,
    pub scope_mode: ScopeMode,
    pub bypassed_connections: u64,
    pub auto_learned_count: usize,
    pub excluded_skipped: u64,
    pub last_error: Option<ReportedError>,
}

pub struct Runtime {
    config: Config,
    /// Without the learned names; [`Self::apply`] adds them.
    policy: Policy,
    auto: AutoList,
    /// Found, bypassed, but not in the file yet.
    unsaved: Vec<(Detected, u64)>,
    engine: Arc<Mutex<Engine>>,
    config_file: WatchedFile,
    auto_file: WatchedFile,
    status_path: PathBuf,
    written_status: Option<Status>,
    started_at: u64,
    config_error: Option<ReportedError>,
    list_error: Option<ReportedError>,
    capture_error: Option<ReportedError>,
}

impl Runtime {
    /// A missing config means the defaults. A broken one is an error: running
    /// on would ignore the names the user excluded.
    pub fn open(config_path: &Path, unix_now: u64) -> DpiResult<Self> {
        let dir = data_dir(config_path)?;
        let mut config_file = WatchedFile::new(config_path.to_owned());
        let config = match config_file.poll().map_err(DpiError::ReadConfig)? {
            Change::Content(bytes) => Config::parse(&bytes)?,
            Change::Same | Change::Removed => Config::default(),
        };
        let policy = config.policy()?;
        let mut runtime = Self {
            engine: Arc::new(Mutex::new(Engine::new(policy.clone()))),
            config,
            policy,
            auto: AutoList::default(),
            unsaved: Vec::new(),
            config_file,
            auto_file: WatchedFile::new(dir.join(AUTO_LIST_FILE)),
            status_path: dir.join(STATUS_FILE),
            written_status: None,
            started_at: unix_now,
            config_error: None,
            list_error: None,
            capture_error: None,
        };
        runtime.follow_auto_list();
        runtime.apply();
        Ok(runtime)
    }

    pub fn engine(&self) -> Arc<Mutex<Engine>> {
        Arc::clone(&self.engine)
    }

    /// The kernel filter the current config needs.
    pub fn filter(&self) -> String {
        filter_for(&self.policy)
    }

    pub fn auto_learned_count(&self) -> usize {
        self.auto.domains.len()
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn set_capture_error(&mut self, error: Option<&DpiError>) {
        self.capture_error = error.map(DpiError::report);
    }

    pub fn last_error(&self) -> Option<&ReportedError> {
        self.capture_error.as_ref().or(self.config_error.as_ref()).or(self.list_error.as_ref())
    }

    /// Once a second: follow both files, write down what was learned. `true`
    /// when a new config is in force (or was refused).
    pub fn tick(&mut self, now: Instant, unix_now: u64) -> bool {
        let refused = self.config_error.clone();
        let config_changed = self.follow_config();
        let list_changed = self.follow_auto_list();
        let detected = self.lock_engine().take_detected(now);
        let learned = !detected.is_empty();
        self.unsaved.extend(detected.into_iter().map(|detected| (detected, unix_now)));
        self.save_learned();
        if config_changed || list_changed || learned {
            self.apply();
        }
        config_changed || self.config_error != refused
    }

    /// Writes `status.json`, unless it already says the same. A failure is
    /// tried again at the next call.
    pub fn write_status(&mut self) {
        let counters = self.lock_engine().counters();
        let status = Status {
            started_at: self.started_at,
            active_profile: self.config.profile,
            scope_mode: self.config.scope_mode,
            bypassed_connections: counters.bypassed_connections,
            auto_learned_count: self.auto_learned_count(),
            excluded_skipped: counters.excluded_skipped,
            last_error: self.last_error().cloned(),
        };
        if self.written_status.as_ref() != Some(&status) && write_status(&self.status_path, &status).is_ok() {
            self.written_status = Some(status);
        }
    }

    fn lock_engine(&self) -> MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hands the engine policy and learned names in one step.
    fn apply(&mut self) {
        let mut policy = self.policy.clone();
        if policy.auto_learn {
            let saved = self.auto.domains.iter().map(|entry| entry.domain.clone());
            let unsaved = self.unsaved.iter().map(|(detected, _)| detected.domain.clone());
            policy.matcher.set_auto_learned(saved.chain(unsaved));
        }
        self.lock_engine().set_policy(policy);
    }

    /// A config that cannot be used changes nothing but `lastError`.
    fn follow_config(&mut self) -> bool {
        let loaded = match self.config_file.poll() {
            Ok(Change::Content(bytes)) => Config::parse(&bytes).and_then(|config| Ok((config.policy()?, config))),
            Ok(Change::Same | Change::Removed) => return false,
            Err(err) => Err(DpiError::ReadConfig(err)),
        };
        match loaded {
            Ok((policy, config)) => {
                (self.policy, self.config) = (policy, config);
                self.config_error = None;
                true
            }
            Err(err) => {
                self.config_error = Some(err.report());
                false
            }
        }
    }

    fn follow_auto_list(&mut self) -> bool {
        let loaded = match self.auto_file.poll() {
            Ok(Change::Content(bytes)) => AutoList::parse(&bytes).map_err(|err| err.to_string()),
            Ok(Change::Removed) => Ok(AutoList::default()),
            Ok(Change::Same) => return false,
            Err(err) => Err(err.to_string()),
        };
        match loaded {
            Ok(list) => {
                self.auto = list;
                self.list_error = None;
                true
            }
            Err(err) => {
                self.list_error = Some(DpiError::ReadAutoList(err).report());
                false
            }
        }
    }

    fn save_learned(&mut self) {
        if self.unsaved.is_empty() {
            return;
        }
        let mut list = self.auto.clone();
        for (detected, at) in &self.unsaved {
            list.add(detected, *at);
        }
        match write_json(&self.auto_file.path, &list) {
            Ok(bytes) => {
                self.auto_file.wrote(bytes);
                self.auto = list;
                self.unsaved.clear();
                self.list_error = None;
            }
            Err(err) => self.list_error = Some(DpiError::WriteAutoList(err).report()),
        }
    }
}

/// The reason a start failed, for the UI: there is no [`Runtime`] to say it.
pub fn write_failed_start(config_path: &Path, unix_now: u64, error: &DpiError) {
    if let Ok(dir) = data_dir(config_path) {
        let config = Config::default();
        let status = Status {
            started_at: unix_now,
            active_profile: config.profile,
            scope_mode: config.scope_mode,
            bypassed_connections: 0,
            auto_learned_count: 0,
            excluded_skipped: 0,
            last_error: Some(error.report()),
        };
        // Nowhere left to report a failure to; the service's exit code stays.
        let _ = write_status(&dir.join(STATUS_FILE), &status);
    }
}

/// The config's folder, created if missing. The service writes there as
/// LocalSystem, so a link planted in its place would let an ordinary user
/// point those writes anywhere.
fn data_dir(config_path: &Path) -> DpiResult<&Path> {
    let dir = match config_path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    for folder in dir.ancestors().take(2) {
        // `is_symlink` is also true for junctions.
        if fs::symlink_metadata(folder).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(DpiError::UnsafeDataDir(format!("{} bir bağlantı", folder.display())));
        }
    }
    fs::create_dir_all(dir).map_err(DpiError::ReadConfig)?;
    Ok(dir)
}

/// Readers see the old file or the new one, never half of it, and what is
/// written is on the disk before this returns: a power cut must not leave an
/// empty config or learned list. Returns what was written.
pub fn write_json(path: &Path, value: &impl Serialize) -> io::Result<Vec<u8>> {
    replace(path, value, fs::File::sync_all)
}

/// As [`write_json`], without the disk's part: every two seconds would be too
/// often, and an old status is worth nothing after a power cut.
fn write_status(path: &Path, status: &Status) -> io::Result<Vec<u8>> {
    replace(path, status, |_| Ok(()))
}

/// The temporary file is always a new one: this runs as LocalSystem in a folder
/// the user may write to, and a link left there under its name must not be
/// followed.
fn replace(path: &Path, value: &impl Serialize, settle: impl FnOnce(&fs::File) -> io::Result<()>) -> io::Result<Vec<u8>> {
    let bytes = serde_json::to_vec_pretty(value)?;
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    match fs::remove_file(&temporary) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
    let written = file.write_all(&bytes).and_then(|()| settle(&file));
    drop(file);
    written.and_then(|()| fs::rename(&temporary, path)).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })?;
    Ok(bytes)
}

/// Opens a data file for reading; a link in its place is an error.
pub fn open_data_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(OPEN_THE_LINK);
    }
    let file = options.open(path)?;
    if file.metadata()?.is_file() { Ok(file) } else { Err(io::Error::other("a link, not a file")) }
}

enum Change {
    Same,
    Content(Vec<u8>),
    Removed,
}

/// Notices changes without reading the file every second: first time and size,
/// then the content.
struct WatchedFile {
    path: PathBuf,
    stamp: Option<(SystemTime, u64)>,
    content: Vec<u8>,
}

impl WatchedFile {
    fn new(path: PathBuf) -> Self {
        Self { path, stamp: None, content: Vec::new() }
    }

    fn stamp(&self) -> io::Result<Option<(SystemTime, u64)>> {
        match fs::symlink_metadata(&self.path) {
            Ok(meta) => Ok(Some((meta.modified()?, meta.len()))),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// After an error nothing is remembered: the next call tries again.
    fn poll(&mut self) -> io::Result<Change> {
        let stamp = self.stamp()?;
        if stamp == self.stamp {
            return Ok(Change::Same);
        }
        if stamp.is_none() {
            self.stamp = None;
            self.content.clear();
            return Ok(Change::Removed);
        }
        let mut content = Vec::new();
        open_data_file(&self.path)?.take(MAX_READ).read_to_end(&mut content)?;
        let first_time = self.stamp.is_none();
        self.stamp = stamp;
        if content == self.content && !first_time {
            return Ok(Change::Same);
        }
        self.content.clone_from(&content);
        Ok(Change::Content(content))
    }

    /// Our own write is not a change to follow.
    fn wrote(&mut self, content: Vec<u8>) {
        self.stamp = self.stamp().ok().flatten();
        self.content = content;
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A folder of its own per test, removed afterwards.
    pub struct TestDir(PathBuf);

    impl TestDir {
        pub fn new() -> io::Result<Self> {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!("vanta-dpi-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let path = std::env::temp_dir().join(name);
            fs::create_dir_all(&path)?;
            Ok(Self(path))
        }

        pub fn config(&self) -> PathBuf {
            self.file("config.json")
        }

        pub fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        pub fn json(&self, name: &str) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
            Ok(serde_json::from_slice(&fs::read(self.file(name))?)?)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::testing::TestDir;
    use super::*;
    use crate::engine::Verdict;
    use crate::packet::testing::{Tcp, TestResult, client_hello};

    fn is_bypassed(runtime: &Runtime, host: &str) -> bool {
        let hello = Tcp::default().bytes(&client_hello(host, 0));
        matches!(runtime.lock_engine().process(true, &hello, Instant::now()), Verdict::Replace(_))
    }

    fn block(runtime: &Runtime, host: &str) {
        let mut engine = runtime.lock_engine();
        for local_port in [1, 2] {
            let hello = Tcp { local_port, ..Default::default() }.bytes(&client_hello(host, 0));
            let reset = Tcp { local_port, outbound: false, rst: true, ..Default::default() }.bytes(b"");
            engine.process(true, &hello, Instant::now());
            engine.process(false, &reset, Instant::now());
        }
    }

    #[test]
    fn a_changed_config_is_followed_while_running() -> TestResult {
        let dir = TestDir::new()?;
        let mut runtime = Runtime::open(&dir.config(), 1)?;
        assert!(!is_bypassed(&runtime, "mine.example") && is_bypassed(&runtime, "discord.com"));
        let filter = runtime.filter();

        fs::write(dir.config(), r#"{"include":["mine.example"],"exclude":["discord.com"],"quicDropMode":"all_443"}"#)?;
        runtime.tick(Instant::now(), 2);
        assert!(is_bypassed(&runtime, "mine.example") && !is_bypassed(&runtime, "discord.com"));
        assert_ne!(runtime.filter(), filter);
        Ok(())
    }

    #[test]
    fn a_broken_or_deleted_config_keeps_the_last_good_one() -> TestResult {
        let dir = TestDir::new()?;
        fs::write(dir.config(), r#"{"include":["mine.example"]}"#)?;
        let mut runtime = Runtime::open(&dir.config(), 1)?;

        fs::write(dir.config(), r#"{"include":["mine"#)?;
        runtime.tick(Instant::now(), 2);
        assert!(is_bypassed(&runtime, "mine.example"));
        assert_eq!(runtime.last_error().map(|error| error.code.as_str()), Some("dpi.configInvalid"));

        fs::write(dir.config(), "{}")?;
        runtime.tick(Instant::now(), 3);
        assert!(!is_bypassed(&runtime, "mine.example"));
        assert_eq!(runtime.last_error(), None);

        fs::remove_file(dir.config())?;
        runtime.tick(Instant::now(), 4);
        assert_eq!(runtime.last_error(), None);
        Ok(())
    }

    #[test]
    fn a_broken_config_at_start_is_refused_and_the_reason_is_on_disk() -> TestResult {
        let dir = TestDir::new()?;
        fs::write(dir.config(), r#"{"profile":"nope"}"#)?;
        let Err(error) = Runtime::open(&dir.config(), 1) else {
            return Err("a broken config was accepted".into());
        };
        write_failed_start(&dir.config(), 1, &error);
        assert_eq!(dir.json("status.json")?["lastError"]["code"], "dpi.configInvalid");
        Ok(())
    }

    #[test]
    fn a_learned_name_is_saved_survives_a_restart_and_can_be_removed() -> TestResult {
        let dir = TestDir::new()?;
        let mut runtime = Runtime::open(&dir.config(), 1)?;
        block(&runtime, "blocked.net");
        block(&runtime, "turkiye.gov.tr");
        runtime.tick(Instant::now(), 77);
        let saved = dir.json("auto-learned.json")?;
        assert_eq!(saved, json!({ "domains": [{ "domain": "blocked.net", "learnedAt": 77, "reason": "tcp_reset" }] }));
        assert!(is_bypassed(&runtime, "blocked.net"));

        let mut runtime_after_restart = Runtime::open(&dir.config(), 2)?;
        assert!(is_bypassed(&runtime_after_restart, "blocked.net"));
        fs::write(dir.file("auto-learned.json"), r#"{"domains":[]}"#)?;
        runtime_after_restart.tick(Instant::now(), 78);
        assert!(!is_bypassed(&runtime_after_restart, "blocked.net"));
        fs::remove_file(dir.file("auto-learned.json"))?;
        runtime_after_restart.tick(Instant::now(), 79);
        assert_eq!(runtime_after_restart.last_error(), None);
        Ok(())
    }

    #[test]
    fn a_name_the_user_removed_meanwhile_does_not_come_back_with_the_next_one() -> TestResult {
        let dir = TestDir::new()?;
        let mut runtime = Runtime::open(&dir.config(), 1)?;
        block(&runtime, "one.net");
        runtime.tick(Instant::now(), 2);
        block(&runtime, "two.net");
        fs::write(dir.file("auto-learned.json"), r#"{"domains":[]}"#)?;
        runtime.tick(Instant::now(), 3);
        assert_eq!(dir.json("auto-learned.json")?["domains"][0]["domain"], "two.net");
        assert_eq!(runtime.auto_learned_count(), 1);
        assert!(!is_bypassed(&runtime, "one.net") && is_bypassed(&runtime, "two.net"));
        Ok(())
    }

    #[test]
    fn learned_names_rest_while_auto_learn_is_off() -> TestResult {
        let dir = TestDir::new()?;
        fs::write(dir.file("auto-learned.json"), r#"{"domains":[{"domain":"blocked.net","learnedAt":1,"reason":"no_answer"}]}"#)?;
        fs::write(dir.config(), r#"{"autoLearn":false}"#)?;
        let runtime = Runtime::open(&dir.config(), 1)?;
        assert!(!is_bypassed(&runtime, "blocked.net"));
        Ok(())
    }

    #[test]
    fn the_status_has_its_published_fields_and_is_rewritten_only_on_change() -> TestResult {
        let dir = TestDir::new()?;
        let mut runtime = Runtime::open(&dir.config(), 5)?;
        assert!(is_bypassed(&runtime, "discord.com"));
        runtime.write_status();
        let expected = json!({
            "startedAt": 5, "activeProfile": "turkey_balanced", "scopeMode": "list_only", "bypassedConnections": 1,
            "autoLearnedCount": 0, "excludedSkipped": 0, "lastError": null
        });
        assert_eq!(dir.json("status.json")?, expected);

        fs::remove_file(dir.file("status.json"))?;
        runtime.write_status();
        assert!(!dir.file("status.json").exists());
        runtime.set_capture_error(Some(&DpiError::DriverMissing("WinDivert.dll".into())));
        runtime.write_status();
        assert_eq!(dir.json("status.json")?["lastError"]["code"], "dpi.driverMissing");
        assert_eq!(fs::read_dir(dir.file(""))?.count(), 1, "no temporary file stays");
        Ok(())
    }

    #[test]
    fn what_lies_under_the_temporary_name_is_not_written_through() -> TestResult {
        let dir = TestDir::new()?;
        let (victim, path) = (dir.file("victim.txt"), dir.file("status.json"));
        fs::write(&victim, "precious")?;
        fs::hard_link(&victim, path.with_extension(format!("{}.tmp", std::process::id())))?;
        write_json(&path, &json!({ "a": 1 }))?;
        assert_eq!(fs::read_to_string(&victim)?, "precious");
        assert_eq!(dir.json("status.json")?["a"], 1);
        Ok(())
    }

    #[test]
    fn what_the_disk_did_not_take_replaces_nothing_and_leaves_nothing() -> TestResult {
        let dir = TestDir::new()?;
        let path = dir.file("auto-learned.json");
        write_json(&path, &json!({ "a": 1 }))?;
        assert!(replace(&path, &json!({ "a": 2 }), |_| Err(io::Error::other("no"))).is_err());
        assert_eq!(dir.json("auto-learned.json")?["a"], 1);
        assert_eq!(fs::read_dir(dir.file(""))?.count(), 1, "no temporary file stays");
        Ok(())
    }

    #[test]
    fn a_tick_says_when_a_new_config_is_in_force() -> TestResult {
        let dir = TestDir::new()?;
        let mut runtime = Runtime::open(&dir.config(), 1)?;
        assert!(!runtime.tick(Instant::now(), 2));
        fs::write(dir.config(), r#"{"profile":"turkey_minimal"}"#)?;
        assert!(runtime.tick(Instant::now(), 3));
        assert!(!runtime.tick(Instant::now(), 4));
        fs::write(dir.config(), r#"{"profile":"nope"}"#)?;
        assert!(runtime.tick(Instant::now(), 5), "refused: worth reporting as well");
        assert!(!runtime.tick(Instant::now(), 6));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_in_place_of_the_folder_is_refused() -> TestResult {
        let dir = TestDir::new()?;
        let (target, link) = (dir.file("target"), dir.file("link"));
        fs::create_dir(&target)?;
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&target).output()?;
        assert!(made.status.success());
        assert!(matches!(Runtime::open(&link.join("config.json"), 1), Err(DpiError::UnsafeDataDir(_))));
        assert_eq!(fs::read_dir(&target)?.count(), 0);
        fs::remove_dir(&link)?;
        Ok(())
    }
}
