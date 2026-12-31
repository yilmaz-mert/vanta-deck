//! The catalog's own source: fitgirl-sync, a program of its own
//! (github.com/yilmaz-mert/fitgirl-sync) that reads the site into a database
//! of its own and answers in JSON. Vanta Deck downloads it, runs it when it
//! is needed and puts its answer into the catalog like any other source.
//! When the site changes, a new version of it is enough: Vanta Deck stays.
//!
//! # When it runs
//! - The first time: when the catalog's page is opened ([`Tool::page_opened`]).
//!   Cut short, it goes on where it was the next time.
//! - Then about once a day ([`Tool::due`]), and when the user refreshes.
//!   Never while its source is switched off.
//! - A newer version is looked for before the daily run, if the user lets
//!   Vanta Deck look for updates by itself, and when the user refreshes after
//!   a failure.
//!
//! Whatever fails, the catalog keeps what it has.
//!
//! Inside: `release` (the signed note, pure) · `package` (its files) · `run`
//! (the process) · `read` (its answers, pure) · `model`.

pub mod model;
mod package;
mod read;
#[cfg(test)]
mod real_tests;
mod release;
mod run;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::repo;
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::net::NetError;
use crate::core::signed_release::{self, Download, Trust, newer};
use model::{CatalogToolState, ToolError, ToolPhase, ToolStep};
use package::{Installed, Package};
use read::Unreadable;
use release::Found;
use run::{Failure, Progress, Running};

/// Stands where the other sources have their address.
const SOURCE: &str = "fitgirl-sync:";
const SOURCE_NAME: &str = "FitGirl Repacks";
const HOUR: i64 = 3_600;
const DAY: i64 = 24 * HOUR;
/// Added to a day, at random: not everybody asks the site at the same time.
const SPREAD: i64 = 3 * HOUR;
const AFTER_FAILURE: i64 = 6 * HOUR;
/// While a reading that an earlier Vanta Deck left behind is still going on:
/// four minutes, more than a whole reading takes.
const BUSY_TRIES: u32 = 48;
const BUSY_PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 5_000 });

/// The network, the clock and the process; a fake in tests, which neither ask
/// the site nor GitHub.
pub trait Machine: Send + Sync + 'static {
    /// The note of the newest release and its signature.
    fn newest(&self) -> impl Future<Output = AppResult<(Vec<u8>, Vec<u8>)>> + Send;
    fn fetch(&self, download: &Download) -> impl Future<Output = AppResult<Vec<u8>>> + Send;
    /// Blocking.
    fn run(&self, program: &Path, command: &str, database: &Path, running: &Running, progress: &mut dyn FnMut(Progress)) -> Result<Vec<u8>, Failure>;
    fn now(&self) -> i64;
}

/// The real one.
pub struct Windows;

impl Machine for Windows {
    async fn newest(&self) -> AppResult<(Vec<u8>, Vec<u8>)> {
        signed_release::note_of(release::NEWEST, release::NOTE).await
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
    /// The page was opened and the catalog has never been read.
    Page,
    Daily { may_ask: bool },
    User,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// How many games are new.
    Updated(u32),
    Unchanged,
    /// Why says its row among the sources.
    Failed,
    /// Switched off, or the app ends.
    Stopped,
}

type Tell = Box<dyn Fn(Option<ToolStep>) + Send + Sync>;

pub struct Tool<M: Machine> {
    db: Db,
    machine: M,
    package: Package,
    source_id: i64,
    running: Running,
    /// One run at a time. Whoever comes meanwhile gets the outcome of that one.
    one: tokio::sync::Mutex<()>,
    /// How many runs have ended, and how the last one did.
    last: Mutex<(u64, Outcome)>,
    step: Mutex<Option<ToolStep>>,
    /// A version that did not work here; it is not downloaded again before the next start.
    refused: Mutex<Option<String>>,
    tell: Tell,
}

impl Tool<Windows> {
    /// `root`: the folder of the tool's files. Blocking (one row in the database).
    pub fn open(db: Db, root: PathBuf, tell: Tell) -> AppResult<Self> {
        Self::new(db, Windows, root, release::signed, tell)
    }
}

impl<M: Machine> Tool<M> {
    fn new(db: Db, machine: M, root: PathBuf, trust: Trust, tell: Tell) -> AppResult<Self> {
        let now = machine.now();
        let source_id = db.run_blocking(|c| repo::ensure_tool_source(c, SOURCE, SOURCE_NAME, now))?;
        Ok(Self {
            db,
            machine,
            package: Package::new(root, trust),
            source_id,
            running: Running::default(),
            one: tokio::sync::Mutex::default(),
            last: Mutex::new((0, Outcome::Unchanged)),
            step: Mutex::default(),
            refused: Mutex::default(),
            tell,
        })
    }

    pub fn source_id(&self) -> i64 {
        self.source_id
    }

    pub async fn state(self: &Arc<Self>) -> AppResult<CatalogToolState> {
        let row = self.db.run(|c| repo::tool_row(c)).await?;
        let version = self.blocking(|tool| tool.package.version()).await?;
        Ok(CatalogToolState { source_id: self.source_id, step: self.step(), ready: row.first_read_at.is_some(), version, switched_off: row.switched_off })
    }

    fn step(&self) -> Option<ToolStep> {
        *self.step.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn show(&self, step: Option<ToolStep>) {
        *self.step.lock().unwrap_or_else(PoisonError::into_inner) = step;
        (self.tell)(step);
    }

    fn phase(&self, phase: ToolPhase) {
        self.show(Some(ToolStep { phase, posts: 0, total: None, games: None }));
    }

    async fn blocking<T: Send + 'static>(self: &Arc<Self>, work: impl FnOnce(&Self) -> T + Send + 'static) -> AppResult<T> {
        let tool = Arc::clone(self);
        Ok(tauri::async_runtime::spawn_blocking(move || work(&tool)).await?)
    }

    /// Whether opening the page starts the first reading. After a failure the
    /// page says so instead and offers to try again, until some hours have passed.
    pub async fn page_opened(&self) -> AppResult<bool> {
        let row = self.db.run(|c| repo::tool_row(c)).await?;
        Ok(row.enabled && row.first_read_at.is_none() && self.step().is_none() && self.has_come(row.next_run_at))
    }

    /// Whether the daily run is due.
    pub async fn due(&self) -> AppResult<bool> {
        let row = self.db.run(|c| repo::tool_row(c)).await?;
        Ok(row.enabled && row.first_read_at.is_some() && self.step().is_none() && self.has_come(row.next_run_at))
    }

    /// Farther away than we ever plan, the clock was wrong when it was planned.
    fn has_come(&self, at: i64) -> bool {
        let left = at - self.machine.now();
        left <= 0 || left > DAY + SPREAD
    }

    /// Ends a run. What it has read so far is kept by the tool.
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
                tracing::warn!(error = %err, "the catalog's tool could not read the site");
                self.record(&err).await;
                Outcome::Failed
            }
        };
        self.show(None);
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = (before + 1, outcome);
        outcome
    }

    async fn record(&self, err: &AppError) {
        let (id, now, message, code) = (self.source_id, self.machine.now(), err.to_string(), err.code());
        let recorded = self.db.run(move |c| {
            repo::set_error(c, id, &message, code.as_ref(), now)?;
            repo::set_next_run(c, now + AFTER_FAILURE)
        });
        if let Err(err) = recorded.await {
            tracing::warn!(error = %err, "could not record a failure of the catalog's tool");
        }
    }

    async fn read(self: &Arc<Self>, why: Why) -> AppResult<Outcome> {
        let row = self.db.run(|c| repo::tool_row(c)).await?;
        if !row.enabled {
            return Ok(Outcome::Stopped);
        }
        let look = match why {
            Why::Page => false,
            Why::Daily { may_ask } => may_ask,
            Why::User => row.failed,
        };
        let (program, needs_app) = self.program(look).await?;
        self.phase(ToolPhase::Reading);
        let synced = match self.sync(&program).await? {
            // Written by a newer version, or damaged: all of it is on the site.
            Err(Failure::Said(code)) if ["newer_database", "database"].contains(&code.as_str()) => {
                tracing::warn!(code, "the tool's database starts over");
                self.blocking(|tool| tool.package.forget_database()).await??;
                self.sync(&program).await?
            }
            synced => synced,
        };
        synced.map_err(|failure| error_of(failure, needs_app))?;
        self.phase(ToolPhase::Storing);
        let list = self.ask(&program, "list").await?.map_err(|failure| error_of(failure, needs_app))?;
        let magnets = self.ask(&program, "magnets").await?.map_err(|failure| error_of(failure, needs_app))?;
        drop(program);
        let archive = self.blocking(move |_| read::read(&list, &magnets)).await?.map_err(|why| {
            tracing::warn!(?why, "the tool's answer was not taken over");
            if why == Unreadable::Newer { ToolError::NeedsApp } else { ToolError::Failed }
        })?;
        let (id, now) = (self.source_id, self.machine.now());
        let next = now + DAY + i64::try_from(uuid::Uuid::new_v4().as_u128() % SPREAD.unsigned_abs() as u128).unwrap_or(0);
        let (added, changed) = self.db.run(move |c| repo::store_tool(c, id, SOURCE_NAME, &archive.items, &archive.cursor, now, next)).await?;
        tracing::info!(added, changed, "the catalog's tool has read the site");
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

    /// Not once the source is switched off: that may have happened between two commands.
    async fn ask(self: &Arc<Self>, program: &Arc<Installed>, command: &'static str) -> AppResult<Result<Vec<u8>, Failure>> {
        if !self.db.run(|c| repo::tool_row(c)).await?.enabled {
            return Ok(Err(Failure::Stopped));
        }
        let program = Arc::clone(program);
        self.blocking(move |tool| {
            let mut progress = |at: Progress| tool.show(Some(ToolStep { phase: ToolPhase::Reading, posts: at.posts, total: at.total, games: at.games }));
            tool.machine.run(program.program.path(), command, &tool.package.database(), &tool.running, &mut progress)
        })
        .await
    }

    /// The version to run, a newer one if `look` finds it, and whether the
    /// newest one needs a newer Vanta Deck.
    async fn program(self: &Arc<Self>, look: bool) -> AppResult<(Arc<Installed>, bool)> {
        let installed = |tool: &Self| tool.package.installed();
        let here = self.blocking(installed).await?;
        let mut needs_app = false;
        if look || here.is_none() {
            // Not held meanwhile: the new version takes its place.
            let version = here.map(|here| here.version);
            match self.update(version.as_deref()).await {
                Ok(needs) => needs_app = needs,
                Err(AppError::Cancelled) => return Err(AppError::Cancelled),
                Err(err) if version.is_some() => tracing::warn!(error = %err, "no newer version of the catalog's tool; the installed one goes on"),
                Err(err) => return Err(err),
            }
        } else if let Some(here) = here {
            return Ok((Arc::new(here), false));
        }
        let here = self.blocking(installed).await?.ok_or(ToolError::Antivirus)?;
        Ok((Arc::new(here), needs_app))
    }

    /// Installs the newest version if it is newer than `current` and answers.
    /// `true`: there is one, but it needs a newer Vanta Deck.
    async fn update(self: &Arc<Self>, current: Option<&str>) -> AppResult<bool> {
        if current.is_none() {
            self.phase(ToolPhase::Downloading);
        }
        let (note, signature) = self.machine.newest().await?;
        let release = match release::read(note, signature, self.package.trust()) {
            Ok(Found::Fits(release)) => release,
            Ok(Found::NeedsApp { version }) => {
                tracing::info!(version, "the newest version of the catalog's tool needs a newer Vanta Deck");
                return if current.is_some() { Ok(true) } else { Err(ToolError::NeedsApp.into()) };
            }
            Err(why) => {
                tracing::warn!(why, "the note of the tool's newest release does not count");
                return Err(ToolError::Signature.into());
            }
        };
        if current.is_none() && self.blocking(|tool| tool.package.floor()).await?.is_some_and(|floor| newer(&floor, &release.version)) {
            tracing::warn!(version = release.version, "the catalog's tool cannot be opened, and the newest release is older than it");
            return Err(ToolError::Antivirus.into());
        }
        let refused = || self.refused.lock().unwrap_or_else(PoisonError::into_inner);
        if current.is_some_and(|current| !newer(&release.version, current) || refused().as_ref() == Some(&release.version)) {
            return Ok(false);
        }
        self.phase(ToolPhase::Downloading);
        let mut files = Vec::with_capacity(release.files.len());
        for file in &release.files {
            files.push(self.machine.fetch(file).await.map_err(|err| match err {
                // More than the pinned size: another file.
                AppError::Net(NetError::TooLarge(_)) => ToolError::Signature.into(),
                err => err,
            })?);
        }
        let version = release.version.clone();
        let placed = match self.blocking(move |tool| tool.package.place(&release, &files)).await? {
            Ok(placed) => self.prove(placed).await,
            Err(err) => Err(err),
        };
        let accepted = version.clone();
        let placed = match placed {
            Ok(()) => self.blocking(move |tool| tool.package.accept(&accepted)).await?,
            Err(err) => Err(err),
        };
        match placed {
            Ok(()) => {
                tracing::info!(version, "the catalog's tool was installed");
                self.blocking(move |tool| tool.package.keep_only(&version)).await?;
                Ok(false)
            }
            Err(err) => {
                if !matches!(err, AppError::Cancelled) {
                    *refused() = Some(version.clone());
                }
                // What stays of it does not count.
                if let Err(left) = self.blocking(move |tool| tool.package.discard(&version)).await? {
                    tracing::warn!(error = %left, "a version of the catalog's tool that does not work is still there");
                }
                Err(err)
            }
        }
    }

    /// Whether a version that was just written runs: any answer will do, also
    /// that there is no database yet.
    async fn prove(self: &Arc<Self>, placed: Installed) -> AppResult<()> {
        match self.ask(&Arc::new(placed), "status").await? {
            Err(Failure::Stopped) => Err(AppError::Cancelled),
            Err(Failure::Said(_)) => Ok(()),
            Ok(answer) if read::is_answer(&answer) => Ok(()),
            Ok(_) | Err(Failure::Broken) => Err(ToolError::Failed.into()),
        }
    }
}

fn error_of(failure: Failure, needs_app: bool) -> AppError {
    let code = match failure {
        Failure::Stopped => return AppError::Cancelled,
        Failure::Broken => return ToolError::Failed.into(),
        Failure::Said(code) => code,
    };
    match code.as_str() {
        "unreachable" => ToolError::Unreachable,
        "blocked" | "unexpected_answer" => ToolError::Refused,
        "format_changed" if needs_app => ToolError::NeedsApp,
        "format_changed" => ToolError::SiteChanged,
        _ => ToolError::Failed,
    }
    .into()
}

#[cfg(test)]
mod tests;
