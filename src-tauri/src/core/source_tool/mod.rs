//! A program of its own that reads a catalog's source: Vanta Deck downloads
//! it from the signed releases of its project, runs it when it is needed and
//! hands its answers to the module. Nothing here knows what it reads: that,
//! and the addresses, are the program's own business. When its source changes,
//! a new version of it is enough.
//!
//! # Interface
//! - [`SourceTool`]: when it runs ([`SourceTool::page_opened`],
//!   [`SourceTool::follow_the_day`]), one run ([`SourceTool::run`]) and its end.
//! - [`Shelf`]: what the module brings: its rows, and where the answers go.
//! - [`Machine`]: the network, the clock and the process; a fake in tests.
//! - [`ToolFault`]: why it can fail; every module has its own words for it.
//! - [`answer`]: what all answers have in common.
//!
//! # What the program must do (`docs/watch-source.md` for the watch catalog)
//! `<program> <command> --db <file>`: `sync` reads the source into that file
//! and says on stderr how far it is; every command of [`Shelf::ANSWERS`]
//! prints one JSON answer; `status` only has to answer. It may be killed
//! anywhere and goes on from there the next time.
//!
//! # When it runs
//! - The first time: when the module's page is opened. Cut short, it goes on
//!   where it was the next time.
//! - Then about once a day, and when the user refreshes. Never while it is
//!   switched off, and never as long as its developer's key is not compiled in
//!   ([`SourceTool::connected`]).
//! - A newer version is looked for before the daily run, if the user lets
//!   Vanta Deck look for updates by itself, and when the user refreshes after
//!   a failure.
//!
//! Whatever fails, the module keeps what it has.

pub mod answer;
pub mod run;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rusqlite::Connection;

use super::busy::{Busy, BusyKind};
use super::clock::unix_now;
use super::db::Db;
use super::error::{AppError, AppResult};
use super::released_program::{self, Fault, Installed, Package, Spec};
use super::sidecar::LockedBinary;
use super::signed_release::{self, Download, Trust};
use run::{Failure, Progress, Running};

const HOUR: i64 = 3_600;
pub const DAY: i64 = 24 * HOUR;
/// Added to a day, at random: not everybody asks the source at the same time.
pub const SPREAD: i64 = 3 * HOUR;
pub const AFTER_FAILURE: i64 = 6 * HOUR;
/// While a reading that an earlier Vanta Deck left behind is still going on:
/// four minutes, more than a whole reading takes.
pub const BUSY_TRIES: u32 = 48;
const BUSY_PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 5_000 });
/// How soon after the start, and how often, it is seen whether the daily run is due.
const FIRST_CHECK: Duration = Duration::from_secs(2 * 60);
const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);

/// The network, the clock and the process; a fake in tests, which ask nobody.
pub trait Machine: Send + Sync + 'static {
    /// Whether anybody's releases are trusted.
    fn has_releases(&self) -> bool;
    /// A build on this PC that runs instead of a release. Blocking.
    fn local(&self) -> Option<LockedBinary>;
    /// The note of the newest release and its signature.
    fn newest(&self) -> impl Future<Output = AppResult<(Vec<u8>, Vec<u8>)>> + Send;
    fn fetch(&self, download: &Download) -> impl Future<Output = AppResult<Vec<u8>>> + Send;
    /// Blocking.
    fn run(&self, program: &Path, command: &str, database: &Path, running: &Running, progress: &mut dyn FnMut(Progress)) -> Result<Vec<u8>, Failure>;
    fn now(&self) -> i64;
}

/// The real one.
pub struct Windows {
    spec: &'static Spec,
    /// Where a build of it may be that runs instead; only asked in debug builds.
    #[cfg(debug_assertions)]
    beside: fn() -> Option<PathBuf>,
}

impl Windows {
    pub fn new(spec: &'static Spec) -> Self {
        Self {
            spec,
            #[cfg(debug_assertions)]
            beside: || None,
        }
    }

    /// With a build of the program to try it before it has a release.
    #[cfg(debug_assertions)]
    pub fn or_beside(mut self, beside: fn() -> Option<PathBuf>) -> Self {
        self.beside = beside;
        self
    }
}

impl Machine for Windows {
    fn has_releases(&self) -> bool {
        self.spec.is_published()
    }

    #[cfg(debug_assertions)]
    fn local(&self) -> Option<LockedBinary> {
        LockedBinary::open(&super::sidecar::PinnedBinary::unpinned((self.beside)()?, self.spec.label)).ok()
    }

    #[cfg(not(debug_assertions))]
    fn local(&self) -> Option<LockedBinary> {
        None
    }

    async fn newest(&self) -> AppResult<(Vec<u8>, Vec<u8>)> {
        signed_release::note_of(self.spec.newest, self.spec.note).await
    }

    async fn fetch(&self, download: &Download) -> AppResult<Vec<u8>> {
        signed_release::fetch(download).await
    }

    fn run(&self, program: &Path, command: &str, database: &Path, running: &Running, progress: &mut dyn FnMut(Progress)) -> Result<Vec<u8>, Failure> {
        let mut process = Command::new(program);
        process.arg(command).arg("--db").arg(database).current_dir(database.parent().unwrap_or(database));
        run::run(process, running, run::SILENCE, progress)
    }

    fn now(&self) -> i64 {
        unix_now()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The page was opened and its source has never been read.
    Page,
    Daily { may_ask: bool },
    User,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// How many entries are new.
    Updated(u32),
    Unchanged,
    /// Why was handed to [`Shelf::failed`].
    Failed,
    /// Switched off, not connected, or the app ends.
    Stopped,
}

/// Why a run can fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolFault {
    Unreachable,
    /// The source refused us, or answered with something that is no answer.
    Refused,
    /// A new version of the program is needed, and there is none yet.
    SiteChanged,
    /// The signature or a checksum does not fit.
    Signature,
    Antivirus,
    /// The program, or its newest version, talks to a newer Vanta Deck.
    NeedsApp,
    /// It did not start, broke off or gave no sign of life.
    Failed,
}

/// What a run is doing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub phase: Phase,
    pub progress: Progress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    /// The program itself, or a newer version of it.
    Downloading,
    /// It reads its source.
    Reading,
    /// What it read goes into the module's tables.
    Storing,
}

/// What is known of it before a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    /// The user has not switched it off.
    pub enabled: bool,
    /// Its last run failed.
    pub failed: bool,
    pub first_read_at: Option<i64>,
    pub next_run_at: i64,
}

/// What came of one reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    /// How many entries are new.
    pub added: u32,
    pub changed: bool,
}

/// The module's side: its rows, and its words.
pub trait Shelf: Send + Sync + 'static {
    /// The commands whose answers are stored, asked for in this order.
    const ANSWERS: &'static [&'static str];
    /// The program's own database, beside its versions.
    const DATABASE: &'static str;

    fn standing(&self, c: &Connection) -> AppResult<Standing>;
    /// Takes the answers over, in one transaction, and plans the next run.
    /// [`AppError::Cancelled`] when it was switched off meanwhile. Blocking.
    fn store(&self, db: &Db, answers: &[Vec<u8>], now: i64, next: i64) -> AppResult<Stored>;
    /// Remembers why a run failed, and when to try again.
    fn failed(&self, c: &Connection, err: &AppError, now: i64, next: i64) -> AppResult<()>;
    fn words(&self, fault: ToolFault) -> AppError;
    /// `None`: it has ended.
    fn show(&self, step: Option<Step>);
}

pub struct SourceTool<M: Machine, S: Shelf> {
    db: Db,
    machine: M,
    shelf: S,
    package: Arc<Package>,
    database: PathBuf,
    running: Running,
    /// One run at a time. Whoever comes meanwhile gets the outcome of that one.
    one: tokio::sync::Mutex<()>,
    /// How many runs have ended, and how the last one did.
    last: Mutex<(u64, Outcome)>,
    step: Mutex<Option<Step>>,
}

impl<M: Machine, S: Shelf> SourceTool<M, S> {
    /// `root`: the folder of the program's files. `trust`: [`Spec::signed`], but in tests.
    pub fn new(db: Db, machine: M, shelf: S, spec: &'static Spec, root: PathBuf, trust: Trust) -> Self {
        Self {
            db,
            machine,
            shelf,
            database: root.join(S::DATABASE),
            package: Arc::new(Package::new(spec, root, trust)),
            running: Running::default(),
            one: tokio::sync::Mutex::default(),
            last: Mutex::new((0, Outcome::Unchanged)),
            step: Mutex::default(),
        }
    }

    pub fn shelf(&self) -> &S {
        &self.shelf
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    #[cfg(test)]
    pub fn machine(&self) -> &M {
        &self.machine
    }

    #[cfg(test)]
    pub fn package(&self) -> &Package {
        &self.package
    }

    /// Whether there is a program to run, or somebody to get it from.
    pub async fn connected(self: &Arc<Self>) -> AppResult<bool> {
        if self.machine.has_releases() {
            return Ok(true);
        }
        self.blocking(|tool| tool.machine.local().is_some()).await
    }

    /// The version that is installed.
    pub async fn version(self: &Arc<Self>) -> AppResult<Option<String>> {
        self.blocking(|tool| tool.package.version()).await
    }

    /// `None` while it does not run.
    pub fn step(&self) -> Option<Step> {
        *self.step.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn standing(self: &Arc<Self>) -> AppResult<Standing> {
        let tool = Arc::clone(self);
        self.db.run(move |c| tool.shelf.standing(c)).await
    }

    fn show(&self, step: Option<Step>) {
        *self.step.lock().unwrap_or_else(PoisonError::into_inner) = step;
        self.shelf.show(step);
    }

    fn phase(&self, phase: Phase) {
        self.show(Some(Step { phase, progress: Progress::default() }));
    }

    async fn blocking<T: Send + 'static>(self: &Arc<Self>, work: impl FnOnce(&Self) -> T + Send + 'static) -> AppResult<T> {
        let tool = Arc::clone(self);
        Ok(tauri::async_runtime::spawn_blocking(move || work(&tool)).await?)
    }

    /// Whether opening the page starts the first reading. After a failure the
    /// page says so instead and offers to try again, until some hours have passed.
    pub async fn page_opened(self: &Arc<Self>) -> AppResult<bool> {
        let row = self.standing().await?;
        Ok(row.enabled && row.first_read_at.is_none() && self.step().is_none() && self.has_come(row.next_run_at) && self.connected().await?)
    }

    /// Whether the daily run is due.
    pub async fn due(self: &Arc<Self>) -> AppResult<bool> {
        let row = self.standing().await?;
        Ok(row.enabled && row.first_read_at.is_some() && self.step().is_none() && self.has_come(row.next_run_at) && self.connected().await?)
    }

    /// Farther away than we ever plan, the clock was wrong when it was planned.
    fn has_come(&self, at: i64) -> bool {
        let left = at - self.machine.now();
        left <= 0 || left > DAY + SPREAD
    }

    /// Runs it once a day, not while a game runs, as long as the app lives,
    /// also in the tray. `done` comes after every such run.
    pub fn follow_the_day(self: &Arc<Self>, busy: Busy, may_ask: impl Fn() -> bool + Send + 'static, done: impl Fn() + Send + 'static) {
        let tool = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(FIRST_CHECK).await;
            loop {
                let playing = || busy.current().iter().any(|item| item.kind == BusyKind::Game);
                match tool.due().await {
                    Ok(true) if !playing() => {
                        tool.run(Why::Daily { may_ask: may_ask() }).await;
                        done();
                    }
                    Ok(_) => {}
                    Err(err) => tracing::warn!(error = %err, "could not see whether a catalog's daily run is due"),
                }
                tokio::time::sleep(CHECK_EVERY).await;
            }
        });
    }

    /// Ends a run. What it has read so far is kept by the program.
    pub fn stop(&self) {
        self.running.stop();
    }

    /// The same, for good: the app ends.
    pub fn close(&self) {
        self.running.close();
    }

    pub async fn run(self: &Arc<Self>, why: Why) -> Outcome {
        let last = || *self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let (before, _) = last();
        let _one = self.one.lock().await;
        if let (ended, outcome) = last()
            && ended != before
        {
            return outcome;
        }
        let outcome = match self.read(why).await {
            Ok(outcome) => outcome,
            Err(AppError::Cancelled) => Outcome::Stopped,
            Err(err) => {
                tracing::warn!(error = %err, "a catalog's tool could not read its source");
                self.record(err).await;
                Outcome::Failed
            }
        };
        self.show(None);
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = (before + 1, outcome);
        outcome
    }

    async fn record(self: &Arc<Self>, err: AppError) {
        let (tool, now) = (Arc::clone(self), self.machine.now());
        let recorded = self.db.run(move |c| tool.shelf.failed(c, &err, now, now + AFTER_FAILURE)).await;
        if let Err(err) = recorded {
            tracing::warn!(error = %err, "could not record a failure of a catalog's tool");
        }
    }

    async fn read(self: &Arc<Self>, why: Why) -> AppResult<Outcome> {
        let row = self.standing().await?;
        if !row.enabled || !self.connected().await? {
            return Ok(Outcome::Stopped);
        }
        let look = match why {
            Why::Page => false,
            Why::Daily { may_ask } => may_ask,
            Why::User => row.failed,
        };
        let (program, needs_app) = self.program(look).await?;
        self.phase(Phase::Reading);
        let synced = match self.sync(&program).await? {
            // Written by a newer version, or damaged: all of it is at the source.
            Err(Failure::Said(code)) if ["newer_database", "database"].contains(&code.as_str()) => {
                tracing::warn!(code, "the tool's database starts over");
                self.blocking(|tool| forget(&tool.database)).await??;
                self.sync(&program).await?
            }
            synced => synced,
        };
        synced.map_err(|failure| self.error_of(failure, needs_app))?;
        self.phase(Phase::Storing);
        let mut answers = Vec::with_capacity(S::ANSWERS.len());
        for command in S::ANSWERS {
            answers.push(self.ask(&program, command).await?.map_err(|failure| self.error_of(failure, needs_app))?);
        }
        drop(program);
        let now = self.machine.now();
        let next = now + DAY + i64::try_from(uuid::Uuid::new_v4().as_u128() % SPREAD.unsigned_abs() as u128).unwrap_or(0);
        let Stored { added, changed } = self.blocking(move |tool| tool.shelf.store(&tool.db, &answers, now, next)).await??;
        tracing::info!(added, changed, "a catalog's tool has read its source");
        Ok(if changed { Outcome::Updated(added) } else { Outcome::Unchanged })
    }

    /// `sync`. A reading that is already going on is waited for: it was left
    /// behind when Vanta Deck ended without closing, and does the same work.
    async fn sync(self: &Arc<Self>, program: &Arc<Installed>) -> AppResult<Result<Vec<u8>, Failure>> {
        let mut left = BUSY_TRIES;
        loop {
            match self.ask(program, "sync").await? {
                Err(Failure::Said(code)) if code == "busy" && left > 0 => {
                    left -= 1;
                    tokio::time::sleep(BUSY_PAUSE).await;
                }
                answer => return Ok(answer),
            }
        }
    }

    /// Not once it is switched off: that may have happened between two commands.
    async fn ask(self: &Arc<Self>, program: &Arc<Installed>, command: &'static str) -> AppResult<Result<Vec<u8>, Failure>> {
        if !self.standing().await?.enabled {
            return Ok(Err(Failure::Stopped));
        }
        let program = Arc::clone(program);
        self.blocking(move |tool| {
            let mut progress = |progress: Progress| tool.show(Some(Step { phase: Phase::Reading, progress }));
            tool.machine.run(program.program.path(), command, &tool.database, &tool.running, &mut progress)
        })
        .await
    }

    /// The version to run, a newer one if `look` finds it, and whether the
    /// newest one needs a newer Vanta Deck. A local build goes before all of them.
    async fn program(self: &Arc<Self>, look: bool) -> AppResult<(Arc<Installed>, bool)> {
        if let Some(program) = self.blocking(|tool| tool.machine.local()).await? {
            return Ok((Arc::new(Installed { version: "local".into(), program }), false));
        }
        let installed = |tool: &Self| tool.package.installed();
        let here = self.blocking(installed).await?;
        let mut needs_app = false;
        if look || here.is_none() {
            // Not held meanwhile: the new version takes its place.
            let version = here.map(|here| here.version);
            match self.update(version.as_deref()).await {
                Ok(needs) => needs_app = needs,
                Err(AppError::Cancelled) => return Err(AppError::Cancelled),
                Err(err) if version.is_some() => tracing::warn!(error = %err, "no newer version of a catalog's tool; the installed one goes on"),
                Err(err) => return Err(err),
            }
        } else if let Some(here) = here {
            return Ok((Arc::new(here), false));
        }
        let here = self.blocking(installed).await?.ok_or_else(|| self.shelf.words(ToolFault::Antivirus))?;
        Ok((Arc::new(here), needs_app))
    }

    /// Installs the newest version if it is newer than `current` and answers.
    /// `true`: there is one, but it needs a newer Vanta Deck.
    async fn update(self: &Arc<Self>, current: Option<&str>) -> AppResult<bool> {
        if current.is_none() {
            self.phase(Phase::Downloading);
        }
        released_program::update(&self.package, current, &Releases(Arc::clone(self))).await.map_err(|fault| match fault {
            Fault::Signature => self.shelf.words(ToolFault::Signature),
            Fault::Antivirus => self.shelf.words(ToolFault::Antivirus),
            Fault::NeedsApp => self.shelf.words(ToolFault::NeedsApp),
            Fault::Other(err) => err,
        })
    }

    /// Whether a version that was just written runs: any answer will do, also
    /// that there is no database yet.
    async fn prove(self: &Arc<Self>, placed: Installed) -> AppResult<()> {
        match self.ask(&Arc::new(placed), "status").await? {
            Err(Failure::Stopped) => Err(AppError::Cancelled),
            Err(Failure::Said(_)) => Ok(()),
            Ok(answer) if answer::is_answer(&answer) => Ok(()),
            Ok(_) | Err(Failure::Broken) => Err(self.shelf.words(ToolFault::Failed)),
        }
    }

    fn error_of(&self, failure: Failure, needs_app: bool) -> AppError {
        let code = match failure {
            Failure::Stopped => return AppError::Cancelled,
            Failure::Broken => return self.shelf.words(ToolFault::Failed),
            Failure::Said(code) => code,
        };
        self.shelf.words(match code.as_str() {
            "unreachable" => ToolFault::Unreachable,
            "blocked" | "unexpected_answer" => ToolFault::Refused,
            "format_changed" if needs_app => ToolFault::NeedsApp,
            "format_changed" => ToolFault::SiteChanged,
            _ => ToolFault::Failed,
        })
    }
}

struct Releases<M: Machine, S: Shelf>(Arc<SourceTool<M, S>>);

impl<M: Machine, S: Shelf> released_program::Source for Releases<M, S> {
    async fn newest(&self) -> AppResult<(Vec<u8>, Vec<u8>)> {
        self.0.machine.newest().await
    }

    async fn fetch(&self, download: &Download) -> AppResult<Vec<u8>> {
        self.0.machine.fetch(download).await
    }

    fn downloading(&self) {
        self.0.phase(Phase::Downloading);
    }

    async fn prove(&self, placed: Installed) -> AppResult<()> {
        self.0.prove(placed).await
    }
}

/// The program reads its whole source again after this. Its lock stays:
/// another run may hold it.
fn forget(database: &Path) -> AppResult<()> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut file = database.as_os_str().to_owned();
        file.push(suffix);
        released_program::delete(Path::new(&file))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::scratch;

    #[test]
    fn the_database_goes_with_its_side_files() -> AppResult<()> {
        let root = scratch("source-tool-database")?;
        for name in ["tool.db", "tool.db-wal", "tool.db-shm", "tool.db.lock"] {
            std::fs::write(root.join(name), "x")?;
        }
        forget(&root.join("tool.db"))?;
        forget(&root.join("tool.db"))?;
        let left: Vec<_> = std::fs::read_dir(&root)?.filter_map(Result::ok).map(|e| e.file_name()).collect();
        assert_eq!(left, ["tool.db.lock"], "the lock may be held by another run");
        Ok(std::fs::remove_dir_all(root)?)
    }
}
