//! What installing, starting, changing and undoing mean. Blocking; this
//! computer is behind [`Machine`], so all of it is tested without a service.
//!
//! The profiles live in the database; the service's `config.json` follows
//! them and always names the profile the user chose. A profile an automation
//! rule uses ([`Engine::automation`]) is only told to the running service:
//! going back is making it read its file again. What the user does by hand
//! meanwhile wins: the rule then has nothing left to undo.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use vanta_hw_service::config::Config;
use vanta_hw_service::error::{HwError, ReportedError};
use vanta_hw_service::files::{CONFIG_FILE, LAST_ERROR_FILE, write_json};
use vanta_hw_service::model::FanId;
use vanta_hw_service::pins::Pins;
use vanta_hw_service::protocol::{Request, Snapshot};

use super::installer;
use super::lock::{self, Downloads};
use super::machine::{InstalledFiles, Machine, SERVICE};
use super::model::{FanChanges, HardwareError, HardwareState, UninstallReport};
use super::repo;
use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::FanCommand;
use crate::core::service_status::ServiceStatus;
use crate::core::setup_files::{BLOCKED_CODES, Checked};
use crate::core::win_service::{ERROR_ACCESS_DENIED, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_NOT_ACTIVE, Found, StartMode, UserSid};

const POLL: Duration = Duration::from_millis(150);
/// Stopping gives every fan back first, starting looks for the chip.
pub const SERVICE_WAIT: Duration = Duration::from_secs(20);
/// Reading and hashing the installed files on every look would be waste.
const FILES_FRESH: Duration = Duration::from_secs(20);
/// How often a rule's profile is undone again when the service does not answer.
const RESTORE_TRIES: u32 = 3;
const RESTORE_PAUSE: Duration = Duration::from_secs(2);
/// Below the service's own folder; the only place the user may write to.
const CONFIG_DIR: &str = "config";

pub struct Engine<M> {
    db: Db,
    machine: M,
    /// The service's folder in ProgramData.
    data: PathBuf,
    staging: PathBuf,
    /// For the service to start or to stop. Shorter in tests.
    wait: Duration,
    /// The profile an automation rule uses and nobody has undone yet.
    held: Mutex<Option<String>>,
    files: Mutex<Option<(Instant, InstalledFiles)>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<M: Machine> Engine<M> {
    /// `staging` is a folder of its own under the app's local data.
    pub fn new(db: Db, machine: M, data: PathBuf, staging: PathBuf, wait: Duration) -> Self {
        Self { db, machine, data, staging, wait, held: Mutex::default(), files: Mutex::default() }
    }

    fn files(&self) -> InstalledFiles {
        let mut cached = lock(&self.files);
        match cached.as_ref() {
            Some((read_at, files)) if read_at.elapsed() < FILES_FRESH => files.clone(),
            _ => {
                let files = self.machine.files();
                *cached = Some((Instant::now(), files.clone()));
                files
            }
        }
    }

    fn forget_files(&self) {
        *lock(&self.files) = None;
    }

    // ── Reading ──────────────────────────────────────────────────────────

    pub fn state(&self) -> AppResult<HardwareState> {
        let found = self.machine.find();
        let (active_profile, profiles, fans) = self.db.run_blocking(|c| Ok((repo::active_profile(c)?, repo::profiles(c)?, repo::labels(c)?)))?;
        let files = if found == Found::NotInstalled { InstalledFiles::default() } else { self.files() };
        Ok(HardwareState {
            status: self.describe(found),
            active_profile,
            held_profile: lock(&self.held).clone(),
            profiles,
            fans,
            start_on_boot: self.starts_with_windows(),
            files_missing: files.missing,
            service_version: vanta_hw_service::VERSION,
            update_available: lock::service_sha256().is_some_and(|ours| files.service_sha256.as_deref().is_some_and(|theirs| theirs != ours)),
            pawnio_version: self.machine.pawnio(),
        })
    }

    fn starts_with_windows(&self) -> bool {
        self.machine.starts_with_windows().unwrap_or(false)
    }

    pub fn has_pawnio(&self) -> bool {
        self.machine.pawnio().is_some()
    }

    fn describe(&self, found: Found) -> ServiceStatus {
        match found {
            Found::NotInstalled => ServiceStatus::NotInstalled,
            Found::Denied => ServiceStatus::NeedsElevation,
            Found::Starting | Found::Running => ServiceStatus::Running,
            Found::Stopping | Found::Stopped => ServiceStatus::Stopped,
            Found::Failed => {
                let reason = self.failure();
                ServiceStatus::Error { code: reason.code().code, message: reason.to_string() }
            }
        }
    }

    /// Why the service stopped, in its own words when it left any.
    fn failure(&self) -> HardwareError {
        let left = fs::read(self.data.join(LAST_ERROR_FILE)).ok().and_then(|bytes| serde_json::from_slice::<Option<ReportedError>>(&bytes).ok());
        left.flatten().map_or_else(|| HwError::Service("beklenmedik biçimde durdu".into()).into(), HardwareError::from)
    }

    /// What the running service measures and does; `None` when there is
    /// nobody to ask.
    pub fn snapshot(&self) -> Option<Snapshot> {
        (self.machine.find() == Found::Running).then(|| self.machine.ask(&Request::Status).ok()).flatten()
    }

    // ── The config file ──────────────────────────────────────────────────

    fn config_path(&self) -> PathBuf {
        self.data.join(CONFIG_DIR).join(CONFIG_FILE)
    }

    fn written_config(&self) -> Option<Config> {
        Config::parse(&fs::read(self.config_path()).ok()?).ok()
    }

    /// Writes the config unless it is in place. Nothing to do without a service.
    fn write_config(&self) -> AppResult<()> {
        if self.machine.find() == Found::NotInstalled {
            return Ok(());
        }
        let wanted = self.db.run_blocking(|c| repo::config(c))?;
        if self.written_config().as_ref() != Some(&wanted) {
            write_json(&self.config_path(), &wanted).map_err(|err| {
                tracing::warn!(error = %err, "could not write the hardware service's config");
                HardwareError::ConfigNotWritten
            })?;
        }
        Ok(())
    }

    /// The running service takes the file over; a rule's profile stays.
    fn follow_config(&self) -> AppResult<Option<Snapshot>> {
        self.write_config()?;
        if self.machine.find() != Found::Running {
            return Ok(None);
        }
        let after = self.machine.ask(&Request::ReloadConfig)?;
        let held = lock(&self.held).clone();
        match held {
            Some(profile) if !after.engine.paused => Ok(Some(self.machine.ask(&Request::SetProfile { profile })?)),
            _ => Ok(Some(after)),
        }
    }

    // ── Installing ───────────────────────────────────────────────────────

    /// Installs, repairs or updates: the same script does all three. One UAC
    /// prompt; a declined one changes nothing.
    pub fn install(&self, downloads: &Downloads, pins: &Pins, service: &Checked) -> AppResult<()> {
        let sid = self.machine.user().ok_or(HardwareError::UserUnknown)?;
        let staging = lock::unpack(downloads, pins, &self.staging)?;
        let files: Vec<&Checked> = std::iter::once(service).chain(staging.files()).collect();
        self.run_install(&files, &sid, &staging.script_path())
    }

    fn run_install(&self, files: &[&Checked], sid: &UserSid, script_path: &Path) -> AppResult<()> {
        let was_running = matches!(self.machine.find(), Found::Running | Found::Starting);
        // A first installation waits for the user; a repair keeps what they chose.
        let mode = StartMode::from_setting(self.starts_with_windows());
        let script = installer::install_script(files, sid, &self.db.run_blocking(|c| repo::config(c))?, mode)?;
        let code = self.machine.run_elevated(&script, Some(script_path))?;
        self.forget_files();
        if code != 0 {
            tracing::warn!(code, "the hardware installation script did not finish");
        }
        installer::installed(code)?;
        // An antivirus may take a file a moment after it was copied.
        if self.files().missing {
            return Err(HardwareError::Antivirus.into());
        }
        tracing::info!("hardware service installed");
        if was_running { self.start() } else { Ok(()) }
    }

    /// The service, its files and its folder. Profiles and names in the
    /// database stay for a later installation; PawnIO stays because other
    /// programs use it.
    pub fn uninstall(&self) -> AppResult<UninstallReport> {
        fs::create_dir_all(&self.staging)?;
        let path = self.staging.join(format!("{}.ps1", uuid::Uuid::new_v4().simple()));
        let code = self.machine.run_elevated(installer::UNINSTALL, Some(&path));
        if let Err(err) = fs::remove_file(&path) {
            tracing::debug!(error = %err, "left the hardware uninstall script for the next start");
        }
        self.forget_files();
        let restart_needed = installer::uninstalled(code?)?;
        *lock(&self.held) = None;
        let pawnio_left = self.has_pawnio();
        tracing::info!(pawnio_left, restart_needed, "hardware service removed");
        Ok(UninstallReport { pawnio_left, restart_needed })
    }

    // ── Starting and stopping ────────────────────────────────────────────

    /// Whether Windows starts the service by itself. One UAC prompt, and none
    /// when nothing would change.
    pub fn set_start_on_boot(&self, on: bool) -> AppResult<()> {
        match self.machine.starts_with_windows() {
            None => return Err(HardwareError::NotInstalled.into()),
            Some(now) if now == on => return Ok(()),
            Some(_) => {}
        }
        match self.machine.run_elevated(&SERVICE.start_mode_script(StartMode::from_setting(on)), None)? {
            0 => {
                tracing::info!(on, "the hardware service's start with Windows was changed");
                Ok(())
            }
            code => Err(HardwareError::BootNotChanged(code).into()),
        }
    }

    /// No UAC prompt: the installation gave this user the right.
    pub fn start(&self) -> AppResult<()> {
        match self.machine.find() {
            Found::NotInstalled => return Err(HardwareError::NotInstalled.into()),
            Found::Denied => return Err(HardwareError::Denied.into()),
            _ => {}
        }
        *lock(&self.held) = None;
        self.write_config()?;
        match self.machine.start() {
            Ok(()) | Err(ERROR_SERVICE_ALREADY_RUNNING) => {}
            Err(code) => {
                self.forget_files();
                return Err(match code {
                    ERROR_ACCESS_DENIED => HardwareError::Denied,
                    code if BLOCKED_CODES.contains(&code) || self.files().missing => HardwareError::Antivirus,
                    code => HardwareError::StartFailed(code),
                }
                .into());
            }
        }
        let deadline = Instant::now() + self.wait;
        loop {
            match self.machine.find() {
                Found::Running => {
                    tracing::info!("hardware service running");
                    return Ok(());
                }
                Found::Failed | Found::Stopped => {
                    let reason = self.failure();
                    tracing::warn!(code = %reason.code().code, "the hardware service did not start");
                    return Err(reason.into());
                }
                Found::NotInstalled => return Err(HardwareError::NotInstalled.into()),
                Found::Denied | Found::Starting | Found::Stopping if Instant::now() < deadline => std::thread::sleep(POLL.min(self.wait)),
                Found::Denied | Found::Starting | Found::Stopping => return Err(HardwareError::Timeout.into()),
            }
        }
    }

    /// Every fan is the BIOS's again before the service is gone.
    pub fn stop(&self) -> AppResult<()> {
        if self.machine.find() == Found::NotInstalled {
            return Err(HardwareError::NotInstalled.into());
        }
        *lock(&self.held) = None;
        match self.machine.stop() {
            Ok(()) | Err(ERROR_SERVICE_NOT_ACTIVE) => {}
            Err(ERROR_ACCESS_DENIED) => return Err(HardwareError::Denied.into()),
            Err(code) => return Err(HardwareError::StopFailed(code).into()),
        }
        let deadline = Instant::now() + self.wait;
        while matches!(self.machine.find(), Found::Running | Found::Starting | Found::Stopping) {
            if Instant::now() >= deadline {
                return Err(HardwareError::Timeout.into());
            }
            std::thread::sleep(POLL.min(self.wait));
        }
        tracing::info!("hardware service stopped");
        Ok(())
    }

    // ── Profiles and fans ────────────────────────────────────────────────

    /// The user's own choice: it also ends a rule's profile and a pause.
    pub fn set_profile(&self, id: &str) -> AppResult<Option<Snapshot>> {
        self.db.run_blocking(|c| repo::set_active_profile(c, id))?;
        *lock(&self.held) = None;
        match self.follow_config()? {
            Some(_) => Ok(Some(self.machine.ask(&Request::SetProfile { profile: id.to_owned() })?)),
            None => Ok(None),
        }
    }

    /// One fan or all of them: saved at once, and the service reads its file once.
    pub fn set_fans(&self, profile: &str, changes: &FanChanges) -> AppResult<Option<Snapshot>> {
        self.db.run_blocking(|c| repo::set_fans(c, profile, changes))?;
        self.follow_config()
    }

    pub fn set_label(&self, fan: &str, name: Option<&str>, hidden: bool) -> AppResult<()> {
        self.db.run_blocking(|c| repo::set_label(c, fan, name, hidden))
    }

    pub fn set_order(&self, fans: &[FanId]) -> AppResult<()> {
        self.db.run_blocking(|c| repo::set_order(c, fans))
    }

    /// The running service follows at once: the fan may stand still right now.
    pub fn set_protected(&self, fan: &str, on: bool) -> AppResult<Option<Snapshot>> {
        self.db.run_blocking(|c| repo::set_protected(c, fan, on))?;
        self.follow_config()
    }

    // ── What passes by itself ────────────────────────────────────────────

    fn tell(&self, request: &Request) -> AppResult<Option<Snapshot>> {
        match self.machine.find() {
            Found::Running => Ok(Some(self.machine.ask(request)?)),
            Found::NotInstalled => Err(HardwareError::NotInstalled.into()),
            _ => Err(HardwareError::NotRunning.into()),
        }
    }

    /// 0 ends it.
    pub fn boost(&self, seconds: u32) -> AppResult<Option<Snapshot>> {
        self.tell(&Request::Boost { seconds })
    }

    pub fn identify(&self, fan: FanId) -> AppResult<Option<Snapshot>> {
        self.tell(&Request::IdentifyFan { fan })
    }

    /// An empty list ends a running calibration.
    pub fn calibrate(&self, fans: Vec<FanId>) -> AppResult<Option<Snapshot>> {
        self.tell(&Request::Calibrate { fans })
    }

    // ── Automation ───────────────────────────────────────────────────────

    /// An automation rule's request. Without a running service there is nothing
    /// to do and no error; nor while it is paused, which an older Vanta Deck
    /// could ask of it: only a profile the user picks ends that.
    pub fn automation(&self, command: &FanCommand) -> AppResult<Option<Snapshot>> {
        match command {
            FanCommand::Restore => self.restore(true),
            FanCommand::UseProfile(profile) => match self.snapshot() {
                Some(now) if !now.engine.paused => {
                    let after = self.machine.ask(&Request::SetProfile { profile: profile.clone() });
                    // Without an answer the service may have done it all the same.
                    if matches!(after, Ok(_) | Err(HardwareError::Timeout | HardwareError::Unreachable)) {
                        *lock(&self.held) = Some(profile.clone());
                    }
                    Ok(Some(after?))
                }
                _ => {
                    tracing::debug!("the hardware service does not run or is paused; the rule has nothing to do");
                    Ok(None)
                }
            },
        }
    }

    /// Undoes what a rule did. With `wait: false` (the app is closing) a service
    /// that lets us wait is not asked twice. When it never answers,
    /// [`Self::settle`] does it at the next start of the app.
    pub fn restore(&self, wait: bool) -> AppResult<Option<Snapshot>> {
        if lock(&self.held).is_none() {
            return Ok(None);
        }
        let mut tries = 1;
        let after = loop {
            if self.machine.find() != Found::Running {
                break Ok(None); // it starts with the user's own profile
            }
            match self.machine.ask(&Request::ReloadConfig) {
                Ok(after) => break Ok(Some(after)),
                Err(err) if tries == RESTORE_TRIES || (!wait && err == HardwareError::Timeout) => break Err(err.into()),
                Err(err) => tracing::debug!(error = %err, "a rule's fan profile is not undone yet"),
            }
            tries += 1;
            std::thread::sleep(if wait { RESTORE_PAUSE } else { POLL }.min(self.wait));
        };
        *lock(&self.held) = None;
        after
    }

    /// At start-up: puts right what a crash, another program or another
    /// version left behind. Never installs and never asks for a UAC prompt.
    pub fn settle(&self) -> AppResult<()> {
        if self.staging.exists() {
            fs::remove_dir_all(&self.staging)?;
        }
        self.write_config()?;
        let active = self.db.run_blocking(|c| repo::active_profile(c))?;
        if self.snapshot().is_some_and(|now| now.profile != active) {
            tracing::info!("the hardware service goes back to the chosen profile");
            self.machine.ask(&Request::ReloadConfig)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vanta_hw_service::config::{FanMode, FanSettings};
    use vanta_hw_service::profiles::{BALANCED, BIOS, GAMING, MAX, SILENT};

    use super::*;
    use crate::core::error::AppError;
    use crate::core::setup_files::tests::checked;
    use crate::core::test_support::scratch;

    /// A computer whose service only remembers: it reads the same config file
    /// the real one would and answers with its profile and pause.
    struct Fake {
        found: Mutex<Found>,
        /// What a start leads to.
        starts_as: Mutex<Result<Found, i32>>,
        files: Mutex<InstalledFiles>,
        answer: Mutex<fn() -> AppResult<i32>>,
        scripts: Mutex<Vec<String>>,
        /// Only means something while there is a service.
        with_windows: Mutex<bool>,
        pawnio: Mutex<Option<String>>,
        config: PathBuf,
        live: Mutex<Snapshot>,
        asked: Mutex<Vec<Request>>,
        /// What the next changes end in; `true`: they are made all the same.
        trouble: Mutex<Vec<(HardwareError, bool)>>,
    }

    impl Fake {
        fn config(&self) -> Result<Config, HwError> {
            Config::parse(&fs::read(&self.config).map_err(HwError::ReadConfig)?)
        }
    }

    impl Machine for Arc<Fake> {
        fn find(&self) -> Found {
            *lock(&self.found)
        }

        fn start(&self) -> Result<(), i32> {
            let found = (*lock(&self.starts_as))?;
            *lock(&self.found) = found;
            let config = self.config().unwrap_or_default();
            *lock(&self.live) = Snapshot { profile: config.active_profile, ..Snapshot::default() };
            Ok(())
        }

        fn stop(&self) -> Result<(), i32> {
            match std::mem::replace(&mut *lock(&self.found), Found::Stopped) {
                Found::Running => Ok(()),
                _ => Err(ERROR_SERVICE_NOT_ACTIVE),
            }
        }

        fn starts_with_windows(&self) -> Option<bool> {
            (self.find() != Found::NotInstalled).then(|| *lock(&self.with_windows))
        }

        fn files(&self) -> InstalledFiles {
            lock(&self.files).clone()
        }

        fn pawnio(&self) -> Option<String> {
            lock(&self.pawnio).clone()
        }

        fn user(&self) -> Option<UserSid> {
            UserSid::parse("S-1-5-21-1-2-3-1001")
        }

        fn run_elevated(&self, script: &str, at: Option<&Path>) -> AppResult<i32> {
            if let Some(path) = at {
                fs::write(path, script)?;
            }
            let code = (*lock(&self.answer))()?;
            lock(&self.scripts).push(script.to_owned());
            if code != 0 {
                return Ok(code);
            }
            if script.contains("New-Service") {
                (*lock(&self.found), *lock(&self.with_windows)) = (Found::Stopped, script.contains("$mode = 'Automatic'"));
            } else if script.contains(" start= ") {
                *lock(&self.with_windows) = script.contains(" start= auto");
            } else {
                *lock(&self.found) = Found::NotInstalled;
            }
            Ok(code)
        }

        fn ask(&self, request: &Request) -> Result<Snapshot, HardwareError> {
            lock(&self.asked).push(request.clone());
            let trouble = if *request == Request::Status { None } else { lock(&self.trouble).pop() };
            if let Some((err, false)) = trouble {
                return Err(err);
            }
            let mut live = lock(&self.live);
            match request {
                Request::SetProfile { profile } => {
                    self.config()?.profile(profile)?;
                    (live.profile, live.engine.paused) = (profile.clone(), false);
                }
                Request::ReloadConfig => live.profile = self.config()?.active_profile,
                Request::Boost { seconds } => live.engine.boost_secs_left = *seconds,
                Request::IdentifyFan { fan } => return Err(HwError::UnknownFan(fan.clone()).into()),
                _ => {}
            }
            trouble.map_or_else(|| Ok(live.clone()), |(err, _)| Err(err))
        }
    }

    struct World {
        root: PathBuf,
        pc: Arc<Fake>,
        engine: Engine<Arc<Fake>>,
    }

    impl World {
        fn new(found: Found) -> AppResult<Self> {
            let root = scratch("hw-engine")?;
            fs::create_dir_all(root.join("data").join(CONFIG_DIR))?;
            let pc = Arc::new(Fake {
                found: Mutex::new(found),
                starts_as: Mutex::new(Ok(Found::Running)),
                files: Mutex::default(),
                answer: Mutex::new(|| Ok(0)),
                scripts: Mutex::default(),
                with_windows: Mutex::default(),
                pawnio: Mutex::default(),
                config: root.join("data").join(CONFIG_DIR).join(CONFIG_FILE),
                live: Mutex::new(Snapshot { profile: BIOS.into(), ..Snapshot::default() }),
                asked: Mutex::default(),
                trouble: Mutex::default(),
            });
            let engine = Engine::new(Db::open_in_memory()?, pc.clone(), root.join("data"), root.join("staging"), Duration::from_millis(40));
            Ok(Self { root, pc, engine })
        }

        fn status(&self) -> AppResult<ServiceStatus> {
            Ok(self.engine.state()?.status)
        }

        /// What the service uses now.
        fn used(&self) -> String {
            lock(&self.pc.live).profile.clone()
        }

        fn chosen(&self) -> AppResult<(String, Option<String>)> {
            let state = self.engine.state()?;
            Ok((state.active_profile, state.held_profile))
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.root));
        }
    }

    fn code<T>(result: AppResult<T>) -> Option<String> {
        result.err().and_then(|e| e.code()).map(|c| c.code)
    }

    fn fixed(duty: u8) -> FanSettings {
        FanSettings { mode: FanMode::Fixed { duty }, ..FanSettings::default() }
    }

    fn changes(fans: &[&str], duty: u8) -> FanChanges {
        fans.iter().map(|fan| ((*fan).to_owned(), Some(fixed(duty)))).collect()
    }

    fn rule(profile: &str) -> FanCommand {
        FanCommand::UseProfile(profile.into())
    }

    #[test]
    fn without_a_service_choices_are_kept_and_nothing_is_written_or_asked() -> AppResult<()> {
        let w = World::new(Found::NotInstalled)?;
        assert_eq!(w.status()?, ServiceStatus::NotInstalled);
        assert!(w.engine.snapshot().is_none());
        assert_eq!(code(w.engine.start()).as_deref(), Some("hardware.notInstalled"));
        assert_eq!(code(w.engine.stop()).as_deref(), Some("hardware.notInstalled"));
        assert_eq!(code(w.engine.boost(60)).as_deref(), Some("hardware.notInstalled"));
        w.engine.set_profile(SILENT)?;
        w.engine.settle()?;
        assert_eq!(w.chosen()?.0, SILENT);
        assert!(!w.pc.config.exists() && lock(&w.pc.asked).is_empty() && lock(&w.pc.scripts).is_empty(), "no file, no request, no UAC prompt");
        Ok(())
    }

    #[test]
    fn starting_and_stopping_need_no_prompt_and_bring_the_config_along() -> AppResult<()> {
        let w = World::new(Found::Stopped)?;
        w.engine.set_profile(GAMING)?;
        w.engine.start()?;
        assert_eq!((w.status()?, w.used().as_str()), (ServiceStatus::Running, GAMING));
        w.engine.stop()?;
        assert_eq!(w.status()?, ServiceStatus::Stopped);
        assert_eq!(code(w.engine.boost(60)).as_deref(), Some("hardware.notRunning"));
        assert!(lock(&w.pc.scripts).is_empty());
        Ok(())
    }

    #[test]
    fn a_failed_start_says_why() -> AppResult<()> {
        let w = World::new(Found::Stopped)?;
        for (windows, expected) in [(5, "hardware.denied"), (225, "hardware.antivirus"), (1058, "hardware.startFailed")] {
            *lock(&w.pc.starts_as) = Err(windows);
            assert_eq!(code(w.engine.start()).as_deref(), Some(expected), "{windows}");
        }
        *lock(&w.pc.starts_as) = Ok(Found::Failed);
        assert_eq!(code(w.engine.start()).as_deref(), Some("hardware.serviceFailed"));
        fs::write(w.root.join("data").join(LAST_ERROR_FILE), r#"{"code":"hardware.configInvalid","message":"x"}"#)?;
        assert_eq!(code(w.engine.start()).as_deref(), Some("hardware.configInvalid"), "the service's own reason");
        assert!(matches!(w.status()?, ServiceStatus::Error { code, .. } if code == "hardware.configInvalid"));
        *lock(&w.pc.starts_as) = Ok(Found::Starting);
        assert_eq!(code(w.engine.start()).as_deref(), Some("hardware.timeout"));
        Ok(())
    }

    #[test]
    fn a_profile_and_a_changed_fan_reach_the_running_service() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.set_profile(SILENT)?;
        assert_eq!(w.used(), SILENT);
        let asked = lock(&w.pc.asked).len();
        w.engine.set_fans(SILENT, &changes(&["a/1", "a/2"], 45))?;
        let silent = w.pc.config().and_then(|c| c.profile(SILENT)).map_err(HardwareError::from)?;
        assert_eq!((silent.fan("a/1"), silent.fan("a/2")), (&fixed(45), &fixed(45)));
        assert_eq!(lock(&w.pc.asked).get(asked..), Some(&[Request::ReloadConfig][..]), "two fans, one request");
        assert_eq!(code(w.engine.set_fans(BIOS, &changes(&["a/1"], 45))).as_deref(), Some("hardware.profileFixed"));
        assert_eq!(code(w.engine.set_profile("turbo")).as_deref(), Some("hardware.unknownProfile"));
        assert_eq!(w.used(), SILENT);
        assert_eq!(code(w.engine.identify("a/9".into())).as_deref(), Some("hardware.unknownFan"), "the service's own answer");
        Ok(())
    }

    #[test]
    fn a_config_folder_that_is_gone_is_said_so() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        fs::remove_dir_all(w.root.join("data"))?;
        assert_eq!(code(w.engine.set_profile(SILENT)).as_deref(), Some("hardware.configNotWritten"));
        Ok(())
    }

    #[test]
    fn installing_is_one_prompt_and_updating_starts_the_service_again() -> AppResult<()> {
        let w = World::new(Found::NotInstalled)?;
        let file = checked(w.root.join("service.exe"))?;
        let sid = w.pc.user().ok_or(HardwareError::UserUnknown)?;
        let install = |w: &World| w.engine.run_install(&[&file], &sid, &w.root.join("setup.ps1"));
        *lock(&w.pc.answer) = || Err(AppError::ElevationCancelled);
        assert!(matches!(install(&w), Err(AppError::ElevationCancelled)));
        *lock(&w.pc.answer) = || Ok(19);
        assert_eq!(code(install(&w)).as_deref(), Some("hardware.pawnioFailed"));
        assert_eq!(w.status()?, ServiceStatus::NotInstalled);

        *lock(&w.pc.answer) = || Ok(0);
        install(&w)?;
        assert_eq!(w.status()?, ServiceStatus::Stopped, "a fresh one waits for the user");
        w.engine.start()?;
        install(&w)?;
        assert_eq!(w.status()?, ServiceStatus::Running);
        lock(&w.pc.files).missing = true;
        assert_eq!(code(install(&w)).as_deref(), Some("hardware.antivirus"), "taken away right after the copy");
        Ok(())
    }

    #[test]
    fn starting_with_windows_is_the_users_choice_and_survives_a_repair() -> AppResult<()> {
        let w = World::new(Found::NotInstalled)?;
        assert_eq!(code(w.engine.set_start_on_boot(true)).as_deref(), Some("hardware.notInstalled"));
        let file = checked(w.root.join("service.exe"))?;
        let sid = w.pc.user().ok_or(HardwareError::UserUnknown)?;
        let install = |w: &World| w.engine.run_install(&[&file], &sid, &w.root.join("setup.ps1"));
        let on = |w: &World| -> AppResult<bool> { Ok(w.engine.state()?.start_on_boot) };
        install(&w)?;
        assert!(!on(&w)?, "off until somebody asks for it");
        w.engine.set_start_on_boot(false)?;
        assert_eq!(lock(&w.pc.scripts).len(), 1, "nothing to change, no prompt");

        *lock(&w.pc.answer) = || Err(AppError::ElevationCancelled);
        assert!(matches!(w.engine.set_start_on_boot(true), Err(AppError::ElevationCancelled)));
        *lock(&w.pc.answer) = || Ok(5);
        assert_eq!(code(w.engine.set_start_on_boot(true)).as_deref(), Some("hardware.bootNotChanged"));
        assert!(!on(&w)?);

        *lock(&w.pc.answer) = || Ok(0);
        w.engine.set_start_on_boot(true)?;
        assert_eq!((on(&w)?, w.status()?), (true, ServiceStatus::Stopped), "from the next start of Windows on");
        install(&w)?;
        assert!(on(&w)?, "a repair or an update keeps it");
        w.engine.uninstall()?;
        install(&w)?;
        assert!(!on(&w)?, "a new installation does not bring it back");
        Ok(())
    }

    #[test]
    fn a_fan_that_must_not_stop_turns_again_at_once() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.set_profile(SILENT)?;
        w.engine.set_fans(SILENT, &changes(&["a/1", "a/2"], 0))?;
        let asked = lock(&w.pc.asked).len();
        assert!(w.engine.set_protected("a/1", true)?.is_some());
        assert_eq!(lock(&w.pc.asked).get(asked..), Some(&[Request::ReloadConfig][..]));
        let silent = w.pc.config().and_then(|c| c.profile(SILENT)).map_err(HardwareError::from)?;
        assert_eq!((&silent.fan("a/1").mode, &silent.fan("a/2").mode), (&FanMode::Fixed { duty: 20 }, &FanMode::Fixed { duty: 0 }));
        // Names and order are the page's business only.
        w.engine.set_order(&["a/2".into(), "a/1".into()])?;
        assert_eq!(lock(&w.pc.asked).len(), asked + 1);
        assert_eq!(w.engine.state()?.fans.iter().map(|f| (f.fan_id.as_str(), f.protected)).collect::<Vec<_>>(), [("a/2", false), ("a/1", true)]);
        Ok(())
    }

    #[test]
    fn a_download_that_is_not_the_official_one_asks_for_no_prompt() -> AppResult<()> {
        let w = World::new(Found::NotInstalled)?;
        let file = checked(w.root.join("service.exe"))?;
        let (mut downloads, pins) = lock::tests::sample(true)?;
        w.engine.install(&downloads, &pins, &file)?;
        assert_eq!(lock(&w.pc.scripts).len(), 1);
        downloads.setup = Some(b"something else".to_vec());
        assert_eq!(code(w.engine.install(&downloads, &pins, &file)).as_deref(), Some("hardware.downloadMismatch"));
        assert_eq!(lock(&w.pc.scripts).len(), 1);
        Ok(())
    }

    #[test]
    fn uninstalling_says_that_the_shared_driver_stayed_and_keeps_the_profiles() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.set_fans(SILENT, &changes(&["a/1"], 45))?;
        *lock(&w.pc.pawnio) = Some("2.2.0".into());
        *lock(&w.pc.answer) = || Ok(18);
        assert_eq!(code(w.engine.uninstall()).as_deref(), Some("hardware.uninstallFailed"));
        *lock(&w.pc.answer) = || Ok(0);
        assert_eq!(w.engine.uninstall()?, UninstallReport { pawnio_left: true, restart_needed: false });
        let state = w.engine.state()?;
        assert_eq!((state.status, state.profiles.iter().filter(|p| !p.fans.is_empty()).count()), (ServiceStatus::NotInstalled, 1));
        assert_eq!(fs::read_dir(w.root.join("staging"))?.count(), 0, "the script goes too");
        Ok(())
    }

    #[test]
    fn a_rule_changes_the_profile_for_the_game_only() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.set_profile(SILENT)?;
        w.engine.automation(&rule(GAMING))?;
        assert_eq!((w.used().as_str(), w.chosen()?), (GAMING, (SILENT.into(), Some(GAMING.into()))));
        // Another curve changed meanwhile leaves the rule's profile alone…
        w.engine.set_fans(SILENT, &changes(&["a/1"], 45))?;
        assert_eq!(w.used(), GAMING);
        w.engine.automation(&FanCommand::Restore)?;
        assert_eq!((w.used().as_str(), w.chosen()?.1), (SILENT, None));
        // …a profile the user picks is theirs, and stays.
        w.engine.automation(&rule(GAMING))?;
        w.engine.set_profile(MAX)?;
        w.engine.automation(&FanCommand::Restore)?;
        assert_eq!((w.used().as_str(), w.chosen()?), (MAX, (MAX.into(), None)));
        Ok(())
    }

    #[test]
    fn a_service_that_does_not_answer_once_still_gives_the_fans_back() -> AppResult<()> {
        for (wait, trouble) in [(true, HardwareError::Timeout), (true, HardwareError::Unreachable), (false, HardwareError::Unreachable)] {
            let w = World::new(Found::Running)?;
            w.engine.set_profile(SILENT)?;
            w.engine.automation(&rule(GAMING))?;
            lock(&w.pc.trouble).push((trouble, false));
            w.engine.restore(wait)?;
            assert_eq!((w.used().as_str(), w.chosen()?.1), (SILENT, None));
        }
        Ok(())
    }

    #[test]
    fn a_service_that_never_answers_is_not_asked_forever() -> AppResult<()> {
        for (wait, asked) in [(true, 3), (false, 1)] {
            let w = World::new(Found::Running)?;
            w.engine.set_profile(SILENT)?;
            w.engine.automation(&rule(GAMING))?;
            *lock(&w.pc.trouble) = vec![(HardwareError::Timeout, false); 9];
            assert_eq!(code(w.engine.restore(wait)).as_deref(), Some("hardware.timeout"));
            assert_eq!((9 - lock(&w.pc.trouble).len(), w.chosen()?.1), (asked, None), "an app that closes does not wait twice");
        }
        Ok(())
    }

    #[test]
    fn a_rules_profile_whose_answer_was_lost_is_undone_too() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.set_profile(SILENT)?;
        lock(&w.pc.trouble).push((HardwareError::Timeout, true));
        assert_eq!(code(w.engine.automation(&rule(GAMING))).as_deref(), Some("hardware.timeout"));
        w.engine.automation(&FanCommand::Restore)?;
        assert_eq!((w.used().as_str(), w.chosen()?.1), (SILENT, None));
        assert_eq!(code(w.engine.automation(&rule("turbo"))).as_deref(), Some("hardware.unknownProfile"));
        assert_eq!(w.chosen()?.1, None, "refused, so not held");
        Ok(())
    }

    #[test]
    fn fans_the_user_left_to_the_bios_stay_there() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.set_profile(BALANCED)?;
        lock(&w.pc.live).engine.paused = true;
        assert!(w.engine.automation(&rule(GAMING))?.is_none());
        assert_eq!((w.used().as_str(), w.chosen()?.1), (BALANCED, None));
        let after = w.engine.set_profile(BALANCED)?;
        assert_eq!(after.map(|s| s.engine.paused), Some(false), "the same profile, picked again");
        Ok(())
    }

    #[test]
    fn a_rule_leaves_a_missing_or_stopped_service_alone() -> AppResult<()> {
        for found in [Found::NotInstalled, Found::Stopped, Found::Denied, Found::Failed] {
            let w = World::new(found)?;
            for command in [rule(GAMING), FanCommand::Restore] {
                assert!(w.engine.automation(&command)?.is_none());
            }
            assert_eq!((w.pc.find(), w.chosen()?.1), (found, None));
            assert!(lock(&w.pc.asked).is_empty() && lock(&w.pc.scripts).is_empty());
        }
        Ok(())
    }

    #[test]
    fn a_profile_a_rule_left_behind_is_undone_at_the_next_start() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.set_profile(SILENT)?;
        w.engine.automation(&rule(GAMING))?;
        // The next run knows only what is on the disk.
        let next = Engine::new(w.engine.db.clone(), w.pc.clone(), w.root.join("data"), w.root.join("staging"), w.engine.wait);
        next.settle()?;
        assert_eq!(w.used(), SILENT);
        let asked = lock(&w.pc.asked).len();
        next.settle()?;
        assert_eq!(lock(&w.pc.asked).len(), asked + 1, "only looked");
        Ok(())
    }

    /// The way a rule takes: the automation module publishes, this one listens.
    #[tokio::test]
    async fn a_rules_request_arrives_over_the_event_bus() -> AppResult<()> {
        use crate::core::event_bus::{DomainEvent, EventBus};
        let w = World::new(Found::Running)?;
        w.engine.set_profile(BALANCED)?;
        let bus = EventBus::new(16);
        let mut rx = bus.subscribe();
        let mut seen = Vec::new();
        for event in [
            DomainEvent::CloudBackupRequested { game_id: "oyun".into() },
            DomainEvent::HardwareFanAutomation { command: rule(GAMING) },
            DomainEvent::HardwareFanAutomation { command: FanCommand::Restore },
        ] {
            bus.publish(event);
            if let Ok(DomainEvent::HardwareFanAutomation { command }) = rx.recv().await {
                w.engine.automation(&command)?;
                seen.push(w.used());
            }
        }
        assert_eq!(seen, [GAMING, BALANCED]);
        Ok(())
    }
}
