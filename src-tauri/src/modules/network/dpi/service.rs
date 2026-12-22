//! What installing, starting, changing and undoing mean. Blocking; this
//! computer is behind [`Machine`], so all of it is tested without a service.
//!
//! The settings live in the database; `config.json` follows them. While an
//! automation rule holds the engine ([`Hold`]) the file may name another
//! profile, or the service be stopped — the settings never change for a rule,
//! so going back is writing the config again or starting the service. What the
//! user does by hand meanwhile wins: the rule then has nothing left to undo.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use vanta_dpi_service::config::Config;
use vanta_dpi_service::domains::{DEFAULT_EXCLUDE, DEFAULT_INCLUDE, Decision, DefaultGroup, normalize_domain};
use vanta_dpi_service::profiles::Profile;

use super::config::{self, DataDir};
use super::installer;
use super::lock;
use super::machine::{InstalledFiles, Machine, SERVICE};
use super::model::{
    DomainEdit, DomainList, DomainRow, DpiCounters, DpiSettings, DpiSetupError, DpiState, LearnedAction, Tier, UninstallReport,
};
use super::repo;
use crate::core::db::Db;
use crate::core::error::{AppResult, ErrorCode};
use crate::core::event_bus::NetworkDpiCommand;
use crate::core::service_status::ServiceStatus;
use crate::core::setup_files::{BLOCKED_CODES, Checked};
use crate::core::win_service::{ERROR_ACCESS_DENIED, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_NOT_ACTIVE, Found, StartMode, UserSid};

const POLL: Duration = Duration::from_millis(150);

/// How long the service may take. Shorter in tests.
#[derive(Debug, Clone, Copy)]
pub struct Waits {
    /// To start or to stop.
    pub service: Duration,
    /// To take a new config (it looks once a second).
    pub config: Duration,
    /// Before a rule's change that could not be undone is tried again.
    pub again: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Self { service: Duration::from_secs(15), config: Duration::from_secs(3), again: Duration::from_secs(2) }
    }
}

/// How often a rule's change is undone again when it does not work at once.
const RESTORE_TRIES: u32 = 3;

/// What an automation rule changed and nobody has undone yet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Hold {
    #[default]
    None,
    /// Also in the database, until the service runs again: neither a crash nor
    /// a failed start must leave it off.
    Stopped,
    Profile(Profile),
}

pub struct Engine<M> {
    db: Db,
    machine: M,
    data: DataDir,
    staging: PathBuf,
    waits: Waits,
    hold: Mutex<Hold>,
    /// The service's hash, read again only when the file was replaced by us.
    files: Mutex<Option<(Instant, InstalledFiles)>>,
    /// The other DPI tools seen running, for the page's warning.
    others: Mutex<Option<(Instant, Vec<String>)>>,
}

/// Reading and hashing the installed files on every look would be waste.
const FILES_FRESH: Duration = Duration::from_secs(20);
/// Listing every process for the page's poll (every 2 s) would be too: a
/// tool started or closed shows within this. Starting the service asks anew.
const OTHERS_FRESH: Duration = Duration::from_secs(10);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_builtin(groups: &[DefaultGroup], domain: &str) -> bool {
    groups.iter().any(|group| group.domains.contains(&domain))
}

impl<M: Machine> Engine<M> {
    /// `staging` is a folder of its own under the app's local data.
    pub fn new(db: Db, machine: M, data: DataDir, staging: PathBuf, waits: Waits) -> Self {
        Self { db, machine, data, staging, waits, hold: Mutex::default(), files: Mutex::default(), others: Mutex::default() }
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

    /// The other DPI tools running, as seen at most [`OTHERS_FRESH`] ago.
    fn other_tools(&self) -> Vec<String> {
        let mut cached = lock(&self.others);
        match cached.as_ref() {
            Some((read_at, names)) if read_at.elapsed() < OTHERS_FRESH => names.clone(),
            _ => self.other_tools_now(&mut cached),
        }
    }

    /// Lists the processes now, and keeps the answer for the poll.
    fn other_tools_now(&self, cached: &mut Option<(Instant, Vec<String>)>) -> Vec<String> {
        let names = self.machine.other_tools();
        *cached = Some((Instant::now(), names.clone()));
        names
    }

    // ── Reading ──────────────────────────────────────────────────────────

    pub fn status(&self) -> ServiceStatus {
        self.describe(self.machine.find())
    }

    pub fn is_running(&self) -> bool {
        matches!(self.machine.find(), Found::Running | Found::Starting)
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
    fn failure(&self) -> DpiSetupError {
        match self.data.status().and_then(|status| status.last_error) {
            Some(error) => DpiSetupError::Service { code: error.code, message: error.message },
            None => DpiSetupError::Service { code: "dpi.serviceFailed".into(), message: "DPI servisi beklenmedik biçimde durdu".into() },
        }
    }

    /// `doh_active` is the caller's: reading Windows' DNS takes a while.
    pub fn state(&self, doh_active: Option<bool>) -> AppResult<DpiState> {
        let found = self.machine.find();
        let (settings, rows) = self.db.run_blocking(|c| Ok((repo::settings(c)?, repo::domains(c)?)))?;
        let status = (found == Found::Running).then(|| self.data.status()).flatten();
        let installed = found != Found::NotInstalled;
        let files = if installed { self.files() } else { InstalledFiles::default() };
        let mut auto_learned = if installed { self.data.learned().domains } else { Vec::new() };
        auto_learned.reverse();
        Ok(DpiState {
            status: self.describe(found),
            active_profile: status.as_ref().map(|s| s.active_profile),
            counters: status.as_ref().map(|s| DpiCounters {
                started_at: s.started_at,
                handled: s.bypassed_connections,
                excluded: s.excluded_skipped,
                learned: s.auto_learned_count as u64,
            }),
            warning: status.and_then(|s| s.last_error).map(|error| ErrorCode::new(&error.code)),
            settings,
            held_by_rule: *lock(&self.hold) != Hold::None,
            auto_learned,
            include: DomainList::of(Tier::Include, DEFAULT_INCLUDE, &rows),
            exclude: DomainList::of(Tier::Exclude, DEFAULT_EXCLUDE, &rows),
            conflicting_processes: self.other_tools(),
            doh_active,
            service_version: vanta_dpi_service::VERSION,
            update_available: lock::service_sha256().is_some_and(|ours| files.service_sha256.as_deref().is_some_and(|theirs| theirs != ours)),
            files_missing: files.missing,
        })
    }

    // ── The config file ──────────────────────────────────────────────────

    /// The settings, with the profile a rule asks for right now.
    fn wanted_config(&self) -> AppResult<Config> {
        let (mut settings, rows) = self.db.run_blocking(|c| Ok((repo::settings(c)?, repo::domains(c)?)))?;
        if let Hold::Profile(profile) = *lock(&self.hold) {
            settings.profile = profile;
        }
        Ok(config::build(&settings, &rows))
    }

    /// Writes the config unless it is in place. Nothing to do without a service.
    fn write_config(&self) -> AppResult<()> {
        if self.machine.find() == Found::NotInstalled {
            return Ok(());
        }
        let wanted = self.wanted_config()?;
        if self.data.config().as_ref() != Some(&wanted) {
            self.data.write_config(&wanted)?;
        }
        Ok(())
    }

    /// Puts `profile` into the config and waits until the running service uses
    /// it; `false` when it did not in time. For the profile search, which ends
    /// with [`Self::leave_trial`].
    pub fn try_profile(&self, profile: Profile) -> AppResult<bool> {
        let config = Config { profile, ..self.wanted_config()? };
        self.data.write_config(&config)?;
        let deadline = Instant::now() + self.waits.config;
        loop {
            if self.data.status().is_some_and(|status| status.active_profile == profile) {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            std::thread::sleep(POLL.min(self.waits.config));
        }
    }

    pub fn leave_trial(&self) -> AppResult<()> {
        self.write_config()
    }

    /// The profile the settings name.
    pub fn chosen_profile(&self) -> AppResult<Profile> {
        Ok(self.db.run_blocking(|c| repo::settings(c))?.profile)
    }

    // ── Installing ───────────────────────────────────────────────────────

    /// Installs, repairs or updates: the same script does all three. One UAC
    /// prompt; a declined one changes nothing.
    pub fn install(&self, archive: &[u8], service: &Checked) -> AppResult<()> {
        let sid = self.machine.user().ok_or(DpiSetupError::UserUnknown)?;
        let settings = self.db.run_blocking(|c| repo::settings(c))?;
        let staging = lock::unpack(archive, &self.staging)?;
        let files: Vec<&Checked> = std::iter::once(service).chain(staging.files()).collect();
        self.run_install(&files, &sid, &settings, &staging.script_path())
    }

    fn run_install(&self, files: &[&Checked], sid: &UserSid, settings: &DpiSettings, script_path: &Path) -> AppResult<()> {
        let was_running = self.is_running();
        let script = installer::install_script(files, sid, &self.wanted_config()?, StartMode::from_setting(settings.start_on_boot))?;
        let code = self.machine.run_elevated(&script, Some(script_path))?;
        self.forget_files();
        if code != 0 {
            tracing::warn!(code, "the DPI installation script did not finish");
        }
        installer::installed(code)?;
        // An antivirus may take a file a moment after it was copied.
        if self.files().missing {
            return Err(DpiSetupError::Antivirus.into());
        }
        tracing::info!("DPI service installed");
        if was_running {
            self.start(true)?;
        }
        Ok(())
    }

    /// The service, its files and its folder. The lists and settings in the
    /// database stay for a later installation.
    pub fn uninstall(&self) -> AppResult<UninstallReport> {
        std::fs::create_dir_all(&self.staging)?;
        let path = self.staging.join(format!("{}.ps1", uuid::Uuid::new_v4().simple()));
        let code = self.machine.run_elevated(&installer::uninstall_script(), Some(&path));
        if let Err(err) = std::fs::remove_file(&path) {
            tracing::debug!(error = %err, "left the DPI uninstall script for the next start");
        }
        self.forget_files();
        let driver_left = installer::uninstalled(code?)?;
        self.let_go()?;
        self.db.run_blocking(|c| {
            let settings = repo::settings(c)?;
            repo::save_settings(c, &DpiSettings { start_on_boot: false, ..settings })
        })?;
        tracing::info!(driver_left, "DPI service removed");
        Ok(UninstallReport { driver_left })
    }

    // ── Starting and stopping ────────────────────────────────────────────

    /// The user starts the service: no UAC prompt, the installation gave this
    /// user the right. Another tool of the kind is named first, unless
    /// `despite_others`.
    pub fn start(&self, despite_others: bool) -> AppResult<()> {
        match self.machine.find() {
            Found::NotInstalled => return Err(DpiSetupError::NotInstalled.into()),
            Found::Denied => return Err(DpiSetupError::Denied.into()),
            _ => {}
        }
        if !despite_others {
            let others = self.other_tools_now(&mut lock(&self.others));
            if !others.is_empty() {
                return Err(DpiSetupError::Conflict(others).into());
            }
        }
        self.let_go()?;
        self.write_config()?;
        self.start_and_wait()
    }

    fn start_and_wait(&self) -> AppResult<()> {
        match self.machine.start() {
            Ok(()) | Err(ERROR_SERVICE_ALREADY_RUNNING) => {}
            Err(code) => {
                self.forget_files();
                return Err(match code {
                    ERROR_ACCESS_DENIED => DpiSetupError::Denied,
                    code if BLOCKED_CODES.contains(&code) || self.files().missing => DpiSetupError::Antivirus,
                    code => DpiSetupError::StartFailed(code),
                }
                .into());
            }
        }
        let deadline = Instant::now() + self.waits.service;
        loop {
            match self.machine.find() {
                Found::Running => {
                    tracing::info!("DPI service running");
                    return Ok(());
                }
                Found::Failed | Found::Stopped => {
                    let reason = self.failure();
                    tracing::warn!(code = %reason.code().code, "the DPI service did not start");
                    return Err(reason.into());
                }
                Found::NotInstalled => return Err(DpiSetupError::NotInstalled.into()),
                Found::Denied | Found::Starting | Found::Stopping if Instant::now() < deadline => std::thread::sleep(POLL),
                Found::Denied | Found::Starting | Found::Stopping => return Err(DpiSetupError::Timeout.into()),
            }
        }
    }

    /// The user stops the service.
    pub fn stop(&self) -> AppResult<()> {
        if self.machine.find() == Found::NotInstalled {
            return Err(DpiSetupError::NotInstalled.into());
        }
        self.let_go()?;
        Ok(self.stop_and_wait()?)
    }

    fn stop_and_wait(&self) -> Result<(), DpiSetupError> {
        match self.machine.stop() {
            Ok(()) | Err(ERROR_SERVICE_NOT_ACTIVE) => {}
            Err(ERROR_ACCESS_DENIED) => return Err(DpiSetupError::Denied),
            Err(code) => return Err(DpiSetupError::StopFailed(code)),
        }
        let deadline = Instant::now() + self.waits.service;
        while matches!(self.machine.find(), Found::Running | Found::Starting | Found::Stopping) {
            if Instant::now() >= deadline {
                return Err(DpiSetupError::Timeout);
            }
            std::thread::sleep(POLL);
        }
        tracing::info!("DPI service stopped");
        Ok(())
    }

    // ── Settings and lists ───────────────────────────────────────────────

    /// Saves the settings; the running service follows within a second. Only a
    /// changed "start with Windows" needs an administrator.
    pub fn update(&self, settings: DpiSettings) -> AppResult<()> {
        if settings.profile == Profile::Custom {
            return Err(DpiSetupError::ProfileInvalid.into());
        }
        let before = self.db.run_blocking(|c| repo::settings(c))?;
        if settings.start_on_boot != before.start_on_boot && self.machine.find() != Found::NotInstalled {
            match self.machine.run_elevated(&SERVICE.start_mode_script(StartMode::from_setting(settings.start_on_boot)), None)? {
                0 => {}
                code => return Err(DpiSetupError::BootNotChanged(code).into()),
            }
        }
        self.db.run_blocking(|c| repo::save_settings(c, &settings))?;
        if settings.profile != before.profile && matches!(*lock(&self.hold), Hold::Profile(_)) {
            *lock(&self.hold) = Hold::None; // the user's own choice, made just now
        }
        self.write_config()
    }

    pub fn edit_domain(&self, raw: &str, tier: Tier, edit: DomainEdit) -> AppResult<()> {
        let domain = normalize_domain(raw).ok_or(DpiSetupError::DomainInvalid)?;
        let groups = match tier {
            Tier::Exclude => DEFAULT_EXCLUDE,
            Tier::Include => DEFAULT_INCLUDE,
        };
        let builtin = is_builtin(groups, &domain);
        let rows = self.db.run_blocking(|c| repo::domains(c))?;
        match edit {
            DomainEdit::Add if builtin => {
                if !rows.iter().any(|r| r.builtin && !r.enabled && r.domain == domain) {
                    return Err(DpiSetupError::DomainBuiltin.into());
                }
                self.db.run_blocking(|c| repo::set_builtin(c, &domain, tier, true))?;
            }
            DomainEdit::Add => {
                if tier == Tier::Include && self.is_protected(&domain, &rows)? {
                    return Err(DpiSetupError::DomainProtected.into());
                }
                self.db.run_blocking(|c| repo::put_own(c, &domain, tier))?;
            }
            DomainEdit::Remove => self.db.run_blocking(|c| repo::remove_own(c, &domain, tier))?,
            DomainEdit::Enable | DomainEdit::Disable if !builtin => return Err(DpiSetupError::DomainInvalid.into()),
            DomainEdit::Enable | DomainEdit::Disable => self.db.run_blocking(|c| repo::set_builtin(c, &domain, tier, edit == DomainEdit::Enable))?,
        }
        self.write_config()
    }

    /// Whether an entry of the `exclude` list (other than this very name)
    /// covers it: it would win, and the new entry do nothing.
    fn is_protected(&self, domain: &str, rows: &[DomainRow]) -> AppResult<bool> {
        let others: Vec<DomainRow> = rows.iter().filter(|r| r.builtin || r.domain != domain).cloned().collect();
        let policy = config::build(&DpiSettings::default(), &others)
            .policy()
            .map_err(|err| DpiSetupError::Service { code: err.code().to_owned(), message: err.to_string() })?;
        Ok(policy.matcher.decide(domain) == Decision::Excluded)
    }

    /// The list first, then the learned file: the name is never on neither.
    pub fn manage_learned(&self, raw: &str, action: LearnedAction) -> AppResult<()> {
        let domain = normalize_domain(raw).ok_or(DpiSetupError::DomainInvalid)?;
        match action {
            LearnedAction::Promote => self.edit_domain(&domain, Tier::Include, DomainEdit::Add)?,
            LearnedAction::Exclude => self.edit_domain(&domain, Tier::Exclude, DomainEdit::Add)?,
            LearnedAction::Remove => {}
        }
        Ok(self.data.forget(&domain)?)
    }

    // ── Automation ───────────────────────────────────────────────────────

    /// The user took over: a rule has nothing left to undo.
    fn let_go(&self) -> AppResult<()> {
        *lock(&self.hold) = Hold::None;
        self.db.run_blocking(|c| repo::set_stopped_by_rule(c, false))
    }

    /// An automation rule's request. A service that is not installed or does
    /// not run is left alone, without an error.
    pub fn automation(&self, command: NetworkDpiCommand) -> AppResult<()> {
        match command {
            NetworkDpiCommand::Restore => self.restore(true),
            _ if !self.is_running() => {
                tracing::debug!("the DPI service does not run; the rule has nothing to do");
                Ok(())
            }
            NetworkDpiCommand::Stop => {
                self.db.run_blocking(|c| repo::set_stopped_by_rule(c, true))?;
                *lock(&self.hold) = Hold::Stopped;
                match self.stop_and_wait() {
                    // It may still stop in a moment, and must come back then too.
                    Err(DpiSetupError::Timeout) => Err(DpiSetupError::Timeout.into()),
                    Err(err) => self.let_go().and(Err(err.into())),
                    Ok(()) => Ok(()),
                }
            }
            NetworkDpiCommand::UseProfile(profile) => {
                *lock(&self.hold) = Hold::Profile(profile);
                self.write_config()
            }
        }
    }

    /// Undoes what a rule did, and what an earlier undoing left. With `wait:
    /// false` (the app is closing) the service is only asked to start, once. A
    /// service that does not start stays marked in the database: the next
    /// undoing or the next start of the app tries again.
    pub fn restore(&self, wait: bool) -> AppResult<()> {
        let held = match *lock(&self.hold) {
            Hold::None if self.db.run_blocking(|c| repo::stopped_by_rule(c))? => Hold::Stopped,
            held => held,
        };
        match held {
            Hold::None => Ok(()),
            Hold::Profile(_) => {
                self.let_go()?; // first: the config holds the rule's profile until then
                self.retried(wait, || self.write_config())
            }
            Hold::Stopped => match self.retried(wait, || if wait { self.start_and_wait() } else { self.ask_to_start() }) {
                Ok(()) => self.let_go(),
                Err(err) => {
                    *lock(&self.hold) = Hold::None; // the game is over all the same
                    Err(err)
                }
            },
        }
    }

    fn retried(&self, wait: bool, work: impl Fn() -> AppResult<()>) -> AppResult<()> {
        for _ in 1..if wait { RESTORE_TRIES } else { 1 } {
            match work() {
                Ok(()) => return Ok(()),
                Err(err) => tracing::debug!(error = %err, "a rule's DPI change is not undone yet"),
            }
            std::thread::sleep(self.waits.again);
        }
        work()
    }

    fn ask_to_start(&self) -> AppResult<()> {
        match self.machine.start() {
            // Windows says the same of a service that is still stopping.
            Err(ERROR_SERVICE_ALREADY_RUNNING) if self.is_running() => Ok(()),
            result => result.map_err(|code| DpiSetupError::StartFailed(code).into()),
        }
    }

    /// At start-up: puts right what a crash, another program or another
    /// version left behind. Never installs and never asks for a UAC prompt.
    pub fn settle(&self) -> AppResult<()> {
        if self.staging.exists() {
            std::fs::remove_dir_all(&self.staging)?;
        }
        let stopped = self.db.run_blocking(|c| repo::stopped_by_rule(c))?;
        if self.machine.find() == Found::NotInstalled {
            return if stopped { self.db.run_blocking(|c| repo::set_stopped_by_rule(c, false)) } else { Ok(()) };
        }
        if let Some(actual) = self.machine.starts_with_windows() {
            self.db.run_blocking(|c| {
                let settings = repo::settings(c)?;
                if settings.start_on_boot == actual { Ok(()) } else { repo::save_settings(c, &DpiSettings { start_on_boot: actual, ..settings }) }
            })?;
        }
        self.write_config()?;
        if stopped {
            tracing::info!("starting the DPI service a rule had stopped in the last run");
            self.restore(true)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;

    use vanta_dpi_service::domains::ScopeMode;
    use vanta_dpi_service::error::ReportedError;
    use vanta_dpi_service::runtime::{AUTO_LIST_FILE, STATUS_FILE, Status};

    use super::*;
    use crate::core::error::AppError;
    use crate::core::setup_files::tests::checked;
    use crate::core::test_support::scratch;

    /// A computer that does what it is asked: scripts and the service are only
    /// remembered.
    struct Fake {
        found: Mutex<Found>,
        /// What a start leads to.
        starts_as: Mutex<Result<Found, i32>>,
        /// The same for the next start only.
        next_start: Mutex<Option<Result<Found, i32>>>,
        /// What a stop leads to.
        stops_as: Mutex<Found>,
        others: Vec<String>,
        files: Mutex<InstalledFiles>,
        answer: Mutex<fn() -> AppResult<i32>>,
        scripts: Mutex<Vec<String>>,
        with_windows: Mutex<bool>,
        starts: Mutex<u32>,
    }

    impl Machine for Arc<Fake> {
        fn find(&self) -> Found {
            *lock(&self.found)
        }

        fn start(&self) -> Result<(), i32> {
            *lock(&self.starts) += 1;
            let found = lock(&self.next_start).take().unwrap_or(*lock(&self.starts_as))?;
            *lock(&self.found) = found;
            Ok(())
        }

        fn stop(&self) -> Result<(), i32> {
            match std::mem::replace(&mut *lock(&self.found), *lock(&self.stops_as)) {
                Found::Running => Ok(()),
                _ => Err(ERROR_SERVICE_NOT_ACTIVE),
            }
        }

        fn starts_with_windows(&self) -> Option<bool> {
            (self.find() != Found::NotInstalled).then(|| *lock(&self.with_windows))
        }

        fn other_tools(&self) -> Vec<String> {
            self.others.clone()
        }

        fn files(&self) -> InstalledFiles {
            lock(&self.files).clone()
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
            if code == 0 || code == 40 {
                if script.contains("New-Service") {
                    *lock(&self.found) = Found::Stopped;
                } else if script.contains("sc delete") {
                    *lock(&self.found) = Found::NotInstalled;
                }
            }
            Ok(code)
        }
    }

    struct World {
        root: PathBuf,
        pc: Arc<Fake>,
        engine: Engine<Arc<Fake>>,
    }

    impl World {
        fn with(found: Found, others: &[&str]) -> AppResult<Self> {
            let root = scratch("dpi-engine")?;
            fs::create_dir(root.join("data"))?;
            let pc = Arc::new(Fake {
                found: Mutex::new(found),
                starts_as: Mutex::new(Ok(Found::Running)),
                next_start: Mutex::default(),
                stops_as: Mutex::new(Found::Stopped),
                others: others.iter().map(|s| (*s).to_owned()).collect(),
                files: Mutex::default(),
                answer: Mutex::new(|| Ok(0)),
                scripts: Mutex::default(),
                with_windows: Mutex::new(false),
                starts: Mutex::new(0),
            });
            let waits = Waits { service: Duration::from_millis(40), config: Duration::from_millis(20), again: Duration::from_millis(20) };
            let engine = Engine::new(Db::open_in_memory()?, pc.clone(), DataDir::new(root.join("data")), root.join("staging"), waits);
            Ok(Self { root, pc, engine })
        }

        fn new(found: Found) -> AppResult<Self> {
            Self::with(found, &[])
        }

        /// The app's next run: it knows only what is on the disk.
        fn next_run(&self) -> Engine<Arc<Fake>> {
            Engine::new(self.engine.db.clone(), self.pc.clone(), DataDir::new(self.root.join("data")), self.root.join("staging"), self.engine.waits)
        }

        /// The profile in `config.json`.
        fn profile(&self) -> Option<Profile> {
            self.engine.data.config().map(|c| c.profile)
        }

        fn settings(&self) -> AppResult<DpiSettings> {
            self.engine.db.run_blocking(|c| repo::settings(c))
        }

        fn report(&self, error: Option<&str>, profile: Profile) -> AppResult<()> {
            let last_error = error.map(|code| ReportedError { code: code.into(), message: "sebep".into() });
            let status = Status { started_at: 5, active_profile: profile, scope_mode: ScopeMode::ListOnly, bypassed_connections: 12, auto_learned_count: 1, excluded_skipped: 3, last_error };
            fs::write(self.root.join("data").join(STATUS_FILE), serde_json::to_vec(&status).unwrap_or_default())?;
            Ok(())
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

    #[test]
    fn a_service_that_is_not_there_is_said_so_and_never_written_to() -> AppResult<()> {
        let w = World::new(Found::NotInstalled)?;
        let state = w.engine.state(Some(true))?;
        assert_eq!((&state.status, state.settings, state.counters), (&ServiceStatus::NotInstalled, DpiSettings::default(), None));
        assert!(state.auto_learned.is_empty() && !state.files_missing && !state.update_available);
        assert_eq!(code(w.engine.start(false)).as_deref(), Some("dpi.notInstalled"));
        assert_eq!(code(w.engine.stop()).as_deref(), Some("dpi.notInstalled"));
        // Choices made before the installation are kept for it.
        w.engine.update(DpiSettings { profile: Profile::TurkeyMinimal, start_on_boot: true, ..DpiSettings::default() })?;
        w.engine.settle()?;
        assert_eq!(w.settings()?.profile, Profile::TurkeyMinimal);
        assert!(w.profile().is_none() && lock(&w.pc.scripts).is_empty(), "no file, no UAC prompt");
        Ok(())
    }

    #[test]
    fn starting_needs_no_prompt_and_brings_the_config_along() -> AppResult<()> {
        let w = World::new(Found::Stopped)?;
        w.engine.start(false)?;
        assert_eq!((w.engine.status(), w.profile()), (ServiceStatus::Running, Some(Profile::TurkeyBalanced)));
        assert!(lock(&w.pc.scripts).is_empty());
        w.report(None, Profile::TurkeyBalanced)?;
        let state = w.engine.state(None)?;
        assert_eq!(state.counters.map(|c| (c.handled, c.excluded, c.learned)), Some((12, 3, 1)));
        assert_eq!(state.active_profile, Some(Profile::TurkeyBalanced));
        w.engine.stop()?;
        assert_eq!((w.engine.status(), w.engine.state(None)?.counters), (ServiceStatus::Stopped, None), "old numbers are not shown as live");
        Ok(())
    }

    #[test]
    fn another_tool_is_named_before_the_service_starts() -> AppResult<()> {
        let w = World::with(Found::Stopped, &["goodbyedpi"])?;
        let refused = w.engine.start(false);
        assert!(refused.as_ref().is_err_and(|e| e.to_string().contains("goodbyedpi")));
        assert_eq!((code(refused).as_deref(), *lock(&w.pc.starts)), (Some("dpi.conflict"), 0));
        assert_eq!(w.engine.state(None)?.conflicting_processes, ["goodbyedpi"]);
        w.engine.start(true)
    }

    #[test]
    fn a_failed_start_says_why() -> AppResult<()> {
        let w = World::new(Found::Stopped)?;
        for (windows, expected) in [(5, "dpi.denied"), (225, "dpi.antivirus"), (1275, "dpi.antivirus"), (1058, "dpi.startFailed")] {
            *lock(&w.pc.starts_as) = Err(windows);
            assert_eq!(code(w.engine.start(false)).as_deref(), Some(expected), "{windows}");
        }
        lock(&w.pc.files).missing = true;
        *lock(&w.pc.starts_as) = Err(2);
        assert_eq!(code(w.engine.start(false)).as_deref(), Some("dpi.antivirus"), "the files were taken away");

        *lock(&w.pc.starts_as) = Ok(Found::Failed);
        assert_eq!(code(w.engine.start(false)).as_deref(), Some("dpi.serviceFailed"));
        w.report(Some("dpi.driverBlocked"), Profile::TurkeyBalanced)?;
        assert_eq!(code(w.engine.start(false)).as_deref(), Some("dpi.driverBlocked"), "the service's own reason");
        assert!(matches!(w.engine.status(), ServiceStatus::Error { code, .. } if code == "dpi.driverBlocked"));
        *lock(&w.pc.starts_as) = Ok(Found::Starting);
        assert_eq!(code(w.engine.start(false)).as_deref(), Some("dpi.timeout"));
        *lock(&w.pc.found) = Found::Denied;
        assert_eq!((code(w.engine.start(false)).as_deref(), w.engine.status()), (Some("dpi.denied"), ServiceStatus::NeedsElevation));
        Ok(())
    }

    #[test]
    fn settings_are_followed_while_running_and_only_the_boot_switch_asks_for_admin() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        let changed = DpiSettings { profile: Profile::TurkeyDisorder, scope_mode: ScopeMode::AllExceptExcluded, ..DpiSettings::default() };
        w.engine.update(changed)?;
        assert_eq!((w.profile(), lock(&w.pc.scripts).len()), (Some(Profile::TurkeyDisorder), 0));

        *lock(&w.pc.answer) = || Err(AppError::ElevationCancelled);
        let boot = DpiSettings { start_on_boot: true, ..changed };
        assert!(matches!(w.engine.update(boot), Err(AppError::ElevationCancelled)));
        assert_eq!(w.settings()?, changed, "a declined prompt changes nothing");
        *lock(&w.pc.answer) = || Ok(0);
        w.engine.update(boot)?;
        assert!(lock(&w.pc.scripts).last().is_some_and(|s| s.contains("config VantaDeckDpi start= auto")));
        assert_eq!(w.settings()?, boot);
        assert_eq!(code(w.engine.update(DpiSettings { profile: Profile::Custom, ..boot })).as_deref(), Some("dpi.profileInvalid"));
        Ok(())
    }

    #[test]
    fn domain_edits_reach_the_config_and_mistakes_are_refused() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        let (add, include, exclude) = (DomainEdit::Add, Tier::Include, Tier::Exclude);
        w.engine.edit_domain(" *.Open.Example ", include, add)?;
        w.engine.edit_domain("ea.com", exclude, DomainEdit::Disable)?;
        let config = w.engine.data.config().unwrap_or_default();
        assert_eq!((config.include, config.disabled_defaults), (vec!["open.example".to_owned()], vec!["ea.com".to_owned()]));
        for (domain, tier, edit, expected) in [
            ("10.0.0.1", include, add, "dpi.domainInvalid"),
            ("a.example'; calc", include, add, "dpi.domainInvalid"),
            ("discord.com", include, add, "dpi.domainBuiltin"),
            ("giris.turkiye.gov.tr", include, add, "dpi.domainProtected"),
            ("open.example", include, DomainEdit::Disable, "dpi.domainInvalid"),
        ] {
            assert_eq!(code(w.engine.edit_domain(domain, tier, edit)).as_deref(), Some(expected), "{domain}");
        }
        // Typing a built-in name that is off switches it on again.
        w.engine.edit_domain("ea.com", exclude, add)?;
        // An own name moves from one list to the other.
        w.engine.edit_domain("open.example", exclude, add)?;
        w.engine.edit_domain("open.example", include, add)?;
        let config = w.engine.data.config().unwrap_or_default();
        assert_eq!((config.include.len(), config.exclude.len(), config.disabled_defaults.len()), (1, 0, 0));
        w.engine.edit_domain("open.example", include, DomainEdit::Remove)?;
        assert!(w.engine.state(None)?.include.own.is_empty());
        Ok(())
    }

    #[test]
    fn a_learned_name_is_promoted_excluded_or_forgotten() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        let learned = r#"{"domains":[{"domain":"a.net","learnedAt":1,"reason":"tcp_reset"},{"domain":"b.net","learnedAt":2,"reason":"no_answer"},{"domain":"c.net","learnedAt":3,"reason":"tcp_reset"}]}"#;
        fs::write(w.root.join("data").join(AUTO_LIST_FILE), learned)?;
        let names = |state: &DpiState| state.auto_learned.iter().map(|d| d.domain.clone()).collect::<Vec<_>>();
        assert_eq!(names(&w.engine.state(None)?), ["c.net", "b.net", "a.net"], "newest first");
        w.engine.manage_learned("a.net", LearnedAction::Promote)?;
        w.engine.manage_learned("b.net", LearnedAction::Exclude)?;
        w.engine.manage_learned("c.net", LearnedAction::Remove)?;
        let state = w.engine.state(None)?;
        assert!(state.auto_learned.is_empty());
        assert_eq!((state.include.own, state.exclude.own), (vec!["a.net".to_owned()], vec!["b.net".to_owned()]));
        Ok(())
    }

    #[test]
    fn installing_is_one_prompt_and_updating_starts_the_service_again() -> AppResult<()> {
        let w = World::new(Found::NotInstalled)?;
        let file = checked(w.root.join("service.exe"))?;
        let sid = w.pc.user().ok_or(DpiSetupError::UserUnknown)?;
        let install = |w: &World| w.engine.run_install(&[&file], &sid, &w.settings()?, &w.root.join("setup.ps1"));
        *lock(&w.pc.answer) = || Err(AppError::ElevationCancelled);
        assert!(matches!(install(&w), Err(AppError::ElevationCancelled)));
        *lock(&w.pc.answer) = || Ok(14);
        assert_eq!(code(install(&w)).as_deref(), Some("dpi.antivirus"));
        assert_eq!(w.engine.status(), ServiceStatus::NotInstalled);

        *lock(&w.pc.answer) = || Ok(0);
        install(&w)?;
        assert_eq!((w.engine.status(), *lock(&w.pc.starts)), (ServiceStatus::Stopped, 0), "a fresh one waits for the user");
        w.engine.start(false)?;
        install(&w)?;
        assert_eq!((w.engine.status(), *lock(&w.pc.starts)), (ServiceStatus::Running, 2));
        lock(&w.pc.files).missing = true;
        assert_eq!(code(install(&w)).as_deref(), Some("dpi.antivirus"), "taken away right after the copy");
        Ok(())
    }

    #[test]
    fn an_archive_that_is_not_the_official_one_asks_for_no_prompt() -> AppResult<()> {
        let w = World::new(Found::NotInstalled)?;
        let file = checked(w.root.join("service.exe"))?;
        assert_eq!(code(w.engine.install(b"PK something else", &file)).as_deref(), Some("dpi.archiveMismatch"));
        assert!(lock(&w.pc.scripts).is_empty());
        Ok(())
    }

    #[test]
    fn uninstalling_says_when_the_shared_driver_stayed_and_keeps_the_lists() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.edit_domain("open.example", Tier::Include, DomainEdit::Add)?;
        w.engine.update(DpiSettings { start_on_boot: true, ..DpiSettings::default() })?;
        *lock(&w.pc.answer) = || Ok(18);
        assert_eq!(code(w.engine.uninstall()).as_deref(), Some("dpi.uninstallFailed"));
        assert!(w.settings()?.start_on_boot);
        *lock(&w.pc.answer) = || Ok(40);
        assert_eq!(w.engine.uninstall()?, UninstallReport { driver_left: true });
        let state = w.engine.state(None)?;
        assert_eq!((state.status, state.settings.start_on_boot, state.include.own.len()), (ServiceStatus::NotInstalled, false, 1));
        assert_eq!(fs::read_dir(w.root.join("staging"))?.count(), 0, "the script goes too");
        Ok(())
    }

    #[test]
    fn a_rule_stops_the_service_and_the_game_s_end_starts_it_again() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.automation(NetworkDpiCommand::Stop)?;
        assert_eq!(w.engine.status(), ServiceStatus::Stopped);
        assert!(w.engine.state(None)?.held_by_rule);
        w.engine.automation(NetworkDpiCommand::Restore)?;
        assert_eq!((w.engine.status(), w.engine.state(None)?.held_by_rule), (ServiceStatus::Running, false));
        w.engine.automation(NetworkDpiCommand::Restore)?;
        assert_eq!(*lock(&w.pc.starts), 1, "undone once");
        Ok(())
    }

    /// The way a rule takes: the automation module publishes, this one listens.
    #[tokio::test]
    async fn a_rules_request_arrives_over_the_event_bus() -> AppResult<()> {
        use crate::core::event_bus::{DomainEvent, EventBus};
        let w = World::new(Found::Running)?;
        let bus = EventBus::new(16);
        let mut rx = bus.subscribe();
        let mut seen = Vec::new();
        for event in [
            DomainEvent::CloudBackupRequested { game_id: "oyun".into() },
            DomainEvent::NetworkDpiAutomation { command: NetworkDpiCommand::UseProfile(Profile::TurkeyMinimal) },
            DomainEvent::NetworkDpiAutomation { command: NetworkDpiCommand::Restore },
            DomainEvent::NetworkDpiAutomation { command: NetworkDpiCommand::Stop },
            DomainEvent::NetworkDpiAutomation { command: NetworkDpiCommand::Restore },
        ] {
            bus.publish(event);
            if let Ok(DomainEvent::NetworkDpiAutomation { command }) = rx.recv().await {
                w.engine.automation(command)?;
                seen.push((w.engine.status(), w.profile()));
            }
        }
        let (on, off) = (ServiceStatus::Running, ServiceStatus::Stopped);
        let (light, own) = (Some(Profile::TurkeyMinimal), Some(Profile::TurkeyBalanced));
        assert_eq!(seen, [(on.clone(), light), (on.clone(), own), (off, own), (on, own)]);
        Ok(())
    }

    #[test]
    fn a_rule_switches_the_profile_without_touching_the_settings() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.automation(NetworkDpiCommand::UseProfile(Profile::TurkeyMinimal))?;
        assert_eq!((w.profile(), w.settings()?.profile), (Some(Profile::TurkeyMinimal), Profile::TurkeyBalanced));
        // Another setting changed meanwhile leaves the rule's profile alone…
        w.engine.update(DpiSettings { auto_learn: false, ..DpiSettings::default() })?;
        assert_eq!(w.profile(), Some(Profile::TurkeyMinimal));
        w.engine.automation(NetworkDpiCommand::Restore)?;
        assert_eq!(w.profile(), Some(Profile::TurkeyBalanced));
        // …a profile the user picks is theirs, and stays.
        w.engine.automation(NetworkDpiCommand::UseProfile(Profile::TurkeyMinimal))?;
        w.engine.update(DpiSettings { profile: Profile::TurkeyDisorder, ..DpiSettings::default() })?;
        assert_eq!(w.profile(), Some(Profile::TurkeyDisorder));
        w.engine.automation(NetworkDpiCommand::Restore)?;
        assert_eq!(w.profile(), Some(Profile::TurkeyDisorder));
        Ok(())
    }

    #[test]
    fn what_the_user_does_by_hand_is_not_undone() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.automation(NetworkDpiCommand::Stop)?;
        w.engine.start(false)?;
        w.engine.stop()?;
        w.engine.automation(NetworkDpiCommand::Restore)?;
        assert_eq!(w.engine.status(), ServiceStatus::Stopped, "stopped by the user, not by the rule");
        Ok(())
    }

    #[test]
    fn a_rule_leaves_a_missing_or_stopped_service_alone() -> AppResult<()> {
        for found in [Found::NotInstalled, Found::Stopped, Found::Denied] {
            let w = World::new(found)?;
            for command in [NetworkDpiCommand::Stop, NetworkDpiCommand::UseProfile(Profile::TurkeyMinimal), NetworkDpiCommand::Restore] {
                w.engine.automation(command)?;
            }
            assert_eq!((w.pc.find(), *lock(&w.pc.starts), w.profile()), (found, 0, None));
        }
        Ok(())
    }

    #[test]
    fn a_service_a_rule_had_stopped_comes_back_after_a_crash() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        *lock(&w.pc.with_windows) = true;
        w.engine.automation(NetworkDpiCommand::Stop)?;
        let next = w.next_run();
        next.settle()?;
        assert_eq!((next.status(), w.settings()?.start_on_boot), (ServiceStatus::Running, true), "and the real boot setting is taken over");
        next.stop()?;
        next.settle()?;
        assert_eq!(next.status(), ServiceStatus::Stopped, "only once");
        Ok(())
    }

    #[test]
    fn a_start_that_fails_once_after_the_game_is_tried_again() -> AppResult<()> {
        for failed in [Err(1053), Ok(Found::Failed), Ok(Found::Starting)] {
            let w = World::new(Found::Running)?;
            w.engine.automation(NetworkDpiCommand::Stop)?;
            *lock(&w.pc.next_start) = Some(failed);
            w.engine.automation(NetworkDpiCommand::Restore)?;
            assert_eq!((w.engine.status(), w.engine.state(None)?.held_by_rule), (ServiceStatus::Running, false), "{failed:?}");
            w.engine.stop()?;
            w.next_run().settle()?;
            assert_eq!(w.engine.status(), ServiceStatus::Stopped, "given back: the rest is the user's");
        }
        Ok(())
    }

    #[test]
    fn a_service_that_did_not_come_back_after_the_game_is_started_later() -> AppResult<()> {
        for wait in [true, false] {
            let w = World::new(Found::Running)?;
            w.engine.automation(NetworkDpiCommand::Stop)?;
            *lock(&w.pc.starts_as) = Err(1053);
            assert_eq!(code(w.engine.restore(wait)).as_deref(), Some("dpi.startFailed"));
            assert!(!w.engine.state(None)?.held_by_rule, "the game is over");
            assert!(w.next_run().settle().is_err(), "and still not");
            *lock(&w.pc.starts_as) = Ok(Found::Running);
            if wait { w.next_run().settle()? } else { w.engine.automation(NetworkDpiCommand::Restore)? }
            assert_eq!(w.engine.status(), ServiceStatus::Running);
        }
        Ok(())
    }

    #[test]
    fn a_service_that_did_not_come_back_is_the_users_again_after_a_stop_by_hand() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.engine.automation(NetworkDpiCommand::Stop)?;
        *lock(&w.pc.starts_as) = Err(1053);
        assert!(w.engine.automation(NetworkDpiCommand::Restore).is_err());
        // Windows or another program started it, and another rule came by.
        *lock(&w.pc.found) = Found::Running;
        w.engine.automation(NetworkDpiCommand::UseProfile(Profile::TurkeyMinimal))?;
        w.engine.stop()?;
        *lock(&w.pc.starts_as) = Ok(Found::Running);
        w.next_run().settle()?;
        assert_eq!(w.engine.status(), ServiceStatus::Stopped);
        Ok(())
    }

    #[test]
    fn a_service_that_stops_too_slowly_for_a_rule_comes_back_too() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        *lock(&w.pc.stops_as) = Found::Stopping;
        assert_eq!(code(w.engine.automation(NetworkDpiCommand::Stop)).as_deref(), Some("dpi.timeout"));
        *lock(&w.pc.found) = Found::Stopped;
        w.engine.automation(NetworkDpiCommand::Restore)?;
        assert_eq!(w.engine.status(), ServiceStatus::Running);
        Ok(())
    }

    #[test]
    fn a_rules_profile_goes_also_when_the_config_cannot_be_written_for_a_moment() -> AppResult<()> {
        let mut w = World::new(Found::Running)?;
        w.engine.waits.again = Duration::from_millis(400);
        w.engine.automation(NetworkDpiCommand::UseProfile(Profile::TurkeyMinimal))?;
        // A folder under the temporary name is in the way for a moment.
        let in_the_way = w.root.join("data").join(format!("config.{}.tmp", std::process::id()));
        fs::create_dir(&in_the_way)?;
        let away = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            fs::remove_dir(in_the_way)
        });
        let restored = w.engine.automation(NetworkDpiCommand::Restore);
        assert!(away.join().is_ok_and(|r| r.is_ok()));
        restored?;
        assert_eq!((w.profile(), w.engine.state(None)?.held_by_rule), (Some(Profile::TurkeyBalanced), false));
        Ok(())
    }

    #[test]
    fn a_trial_waits_for_the_service_and_leaves_the_settings_in_place() -> AppResult<()> {
        let w = World::new(Found::Running)?;
        w.report(None, Profile::TurkeyMinimal)?;
        assert!(w.engine.try_profile(Profile::TurkeyMinimal)?);
        assert!(!w.engine.try_profile(Profile::TurkeyDisorder)?, "the service did not follow");
        assert_eq!(w.profile(), Some(Profile::TurkeyDisorder));
        w.engine.leave_trial()?;
        assert_eq!((w.profile(), w.engine.chosen_profile()?), (Some(Profile::TurkeyBalanced), Profile::TurkeyBalanced));
        Ok(())
    }
}
