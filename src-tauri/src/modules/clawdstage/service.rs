//! What each action means, and the one owner of the ClawdStage process.
//!
//! [`Engine::turn`] lets one change through at a time (switching, installing,
//! removing); [`Held`] is what is true right now. Every process has a number:
//! what an older one still says is dropped. [`Engine::watch`] sees each one
//! end and is the only place that settles how it went.
//!
//! Nothing here runs by itself while the module is off: no process, no timer,
//! no request. The process is told to end by closing its input ([`Input`])
//! and is never killed: killed, it would leave its hooks behind, and Claude
//! Code would show an error for every event.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{Notify, watch};

use super::api::Api;
use super::lock::Download;
use super::model::{CardChanges, ClawdstageError, ClawdstageState, Phase, Problem};
use super::package::Package;
use super::process::{self, Ending, Greeting, Input, words};
use super::repo::{self, Switches};
use crate::core::busy::{Busy, BusyKind};
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::folder_remove;
use crate::core::sidecar::LockedBinary;

/// The outside world: the download, and the program itself.
pub trait Machine: Send + Sync + 'static {
    fn fetch(&self, download: &Download) -> impl Future<Output = AppResult<Vec<u8>>> + Send;
    fn command(&self, program: &Path, args: &[&str]) -> Command;
}

/// How long things may take; tests are shorter.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Until the greeting. With `--install-hooks` Claude Code is asked for its version first.
    pub greeting: Duration,
    /// Until the process has ended by itself (the contract: about two seconds, up to five).
    pub end: Duration,
    /// Before the one more try when the port is taken at our own start: the
    /// ClawdStage of the Vanta Deck before an update may still be closing.
    pub port: Duration,
    /// Until `hooks uninstall` is done, and between its tries.
    pub uninstall: Duration,
    pub uninstall_pause: Duration,
}

pub const LIMITS: Limits = Limits {
    greeting: Duration::from_secs(30),
    end: Duration::from_secs(5),
    port: Duration::from_secs(2),
    uninstall: Duration::from_secs(15),
    uninstall_pause: Duration::from_millis(500),
};
const UNINSTALL_TRIES: u32 = 3;
/// A second click waits this long for the first.
const TURN_WAIT: Duration = Duration::from_secs(3);
/// The greeting may still be on its way when the process has ended. Not waited
/// for longer: a program it started can hold its output open.
const LAST_GREETING: Duration = Duration::from_millis(500);
const PAUSE_TRIES: u32 = 3;
const PAUSE_AGAIN: Duration = Duration::from_millis(300);

pub struct Engine<M> {
    db: Db,
    busy: Busy,
    package: Arc<Package>,
    /// `%APPDATA%\ClawdStage`: ClawdStage's own settings.
    settings_dir: PathBuf,
    machine: M,
    limits: Limits,
    turn: tokio::sync::Mutex<()>,
    /// One pause at a time, each with what is true then.
    pausing: tokio::sync::Mutex<()>,
    held: Mutex<Held>,
    /// The app is ending: nothing is started any more.
    closing: AtomicBool,
    /// One that had said hello has ended.
    ended: Notify,
}

struct Held {
    phase: Phase,
    problem: Option<Problem>,
    run: Option<Run>,
    starts: u64,
    paused_by_user: bool,
    /// Started again after a crash; once, until the user switches it on again.
    revived: bool,
}

/// A process, from its start until it has ended.
#[derive(Clone)]
struct Run {
    number: u64,
    input: Input,
    /// Once it has said hello.
    api: Option<Api>,
    /// We told it to end.
    asked: bool,
    /// It has ended; how it went is being noted.
    over: bool,
    /// It took too long to say hello.
    given_up: bool,
    /// Hooks of an earlier one may have been there when it started.
    unclean_before: bool,
    /// It takes the hooks out when it ends, also those of an earlier one.
    /// Without the user's yes it leaves Claude Code's settings alone.
    settles_hooks: bool,
    settled: watch::Receiver<bool>,
}

impl Run {
    /// Whether it has ended (and that is noted) within `limit`.
    async fn ends_within(mut self, limit: Duration) -> bool {
        tokio::time::timeout(limit, self.settled.wait_for(|settled| *settled)).await.is_ok()
    }
}

impl<M: Machine> Engine<M> {
    pub fn new(db: Db, busy: Busy, package: Package, settings_dir: PathBuf, machine: M, limits: Limits) -> Self {
        let held = Held { phase: Phase::Off, problem: None, run: None, starts: 0, paused_by_user: false, revived: false };
        Self {
            db,
            busy,
            package: Arc::new(package),
            settings_dir,
            machine,
            limits,
            turn: tokio::sync::Mutex::default(),
            pausing: tokio::sync::Mutex::default(),
            held: Mutex::new(held),
            closing: AtomicBool::new(false),
            ended: Notify::new(),
        }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn show(&self, phase: Phase, problem: Option<Problem>) {
        let mut held = self.held();
        (held.phase, held.problem) = (phase, problem);
    }

    async fn my_turn(&self) -> Result<tokio::sync::MutexGuard<'_, ()>, ClawdstageError> {
        tokio::time::timeout(TURN_WAIT, self.turn.lock()).await.map_err(|_| ClawdstageError::Busy)
    }

    /// Off from now on, also for a start that is still under way: it is cut
    /// short, for Claude Code may take its time to answer. Whatever still
    /// runs when the turn does not come is told to end, too.
    async fn turn_off(&self) -> AppResult<tokio::sync::MutexGuard<'_, ()>> {
        self.note(|switches| switches.enabled = false).await?;
        let starting = self.held().run.as_ref().filter(|run| run.api.is_none()).map(|run| run.number);
        if let Some(number) = starting {
            self.tell_to_end(number);
        }
        if let Ok(turn) = tokio::time::timeout(TURN_WAIT + self.limits.end, self.turn.lock()).await {
            return Ok(turn);
        }
        self.end_the_run();
        Err(ClawdstageError::Busy.into())
    }

    /// The switches while it is to run: it is on, and the user agreed to its
    /// hooks in our window. On without that yes (it was taken back) is off.
    async fn wanted(&self) -> AppResult<Option<Switches>> {
        let switches = self.switches().await?;
        if switches.enabled && !switches.agreed {
            self.note(|switches| switches.enabled = switches.agreed).await?;
        }
        Ok(Some(switches).filter(|switches| switches.enabled && switches.agreed))
    }

    async fn switches(&self) -> AppResult<Switches> {
        self.db.run(repo::read).await
    }

    async fn note(&self, change: impl FnOnce(&mut Switches) + Send + 'static) -> AppResult<Switches> {
        self.db
            .run(move |conn| {
                let mut switches = repo::read(conn)?;
                change(&mut switches);
                repo::write(conn, switches)?;
                Ok(switches)
            })
            .await
    }

    /// Everything the page shows. Asks the running ClawdStage; cheap.
    pub async fn state(&self) -> AppResult<ClawdstageState> {
        let asked = self.held().run.as_ref().and_then(|run| Some((run.number, run.api.clone()?)));
        let answer = match asked {
            Some((number, api)) => Some((number, api.live(&self.package.lock.assets).await)),
            None => None,
        };
        let switches = self.switches().await?;
        let package = Arc::clone(&self.package);
        let installed = blocking(move || Ok(package.is_there())).await?;
        let paused_by_game = switches.pause_in_games && self.game_runs();
        let held = self.held();
        let mut state = ClawdstageState {
            installed,
            version: self.package.lock.version.clone(),
            download_bytes: self.package.lock.size(),
            phase: held.phase,
            problem: held.problem.clone(),
            enabled: switches.enabled,
            agreed: switches.agreed,
            pause_in_games: switches.pause_in_games,
            paused_by_user: held.paused_by_user,
            paused_by_game,
            hooks_may_remain: switches.unclean && held.run.is_none() && !matches!(held.phase, Phase::Installing | Phase::Starting),
            live: None,
        };
        // An answer counts only for the process that is running now.
        if let Some((number, answer)) = answer
            && held.phase == Phase::Running
            && held.run.as_ref().is_some_and(|run| run.number == number)
        {
            match answer {
                Ok(live) => state.live = Some(live),
                Err(err) => state.problem = Some(err.into()),
            }
        }
        Ok(state)
    }

    /// Downloads the pinned files and puts them in place. Starts nothing,
    /// unless it is on: its files were gone, and the user wants them back.
    pub async fn install(self: &Arc<Self>) -> AppResult<()> {
        let _turn = self.my_turn().await?;
        if self.held().run.is_some() {
            return Err(ClawdstageError::Busy.into());
        }
        let done = self.download().await;
        let on = self.switches().await.is_ok_and(|switches| switches.enabled);
        match &done {
            Err(err) if on => self.show(Phase::Failed, Some(Problem::of(err))),
            _ => self.show(Phase::Off, None),
        }
        if on && done.is_ok() {
            self.held().revived = false;
            self.start().await;
        }
        done
    }

    async fn download(&self) -> AppResult<()> {
        self.show(Phase::Installing, None);
        let mut files = Vec::new();
        for download in self.package.lock.downloads() {
            files.push(self.machine.fetch(download).await?);
        }
        let package = Arc::clone(&self.package);
        blocking(move || package.place(&files)).await?;
        tracing::info!(version = %self.package.lock.version, "ClawdStage is installed");
        Ok(())
    }

    /// The pinned program, held; downloaded first when it is missing or older.
    async fn program(&self) -> AppResult<LockedBinary> {
        let open = || {
            let package = Arc::clone(&self.package);
            blocking(move || package.open())
        };
        if let Some(program) = open().await? {
            return Ok(program);
        }
        self.download().await?;
        Ok(open().await?.ok_or(ClawdstageError::Antivirus)?)
    }

    /// At our own start: goes on where the user left it.
    pub async fn resume(self: &Arc<Self>) -> AppResult<()> {
        let _turn = self.turn.lock().await;
        if !self.switches().await?.enabled {
            return Ok(());
        }
        let taken = ClawdstageError::PortTaken.code();
        self.start().await;
        if self.held().problem.as_ref().is_some_and(|problem| problem.code == taken) {
            tokio::time::sleep(self.limits.port).await;
            self.start().await;
        }
        Ok(())
    }

    /// Starts it again when it ended although it is on: after a crash (once),
    /// and when the user switched it on while the last one was still closing.
    pub async fn revive(self: &Arc<Self>) {
        loop {
            self.ended.notified().await;
            let _turn = self.turn.lock().await;
            let due = {
                let mut held = self.held();
                let failed = held.phase == Phase::Failed;
                let due = held.run.is_none() && (held.phase == Phase::Off || failed && !held.revived);
                held.revived |= due && failed;
                due && !self.closing.load(Ordering::SeqCst)
            };
            // Its hooks are still there: starting and ending it properly is also what removes them.
            if due && self.switches().await.is_ok_and(|switches| switches.enabled) {
                self.start().await;
            }
        }
    }

    /// `agree`: the user has just said yes to the hooks, in our window. The
    /// failure to start is in the state, not an error of this call.
    pub async fn switch(self: &Arc<Self>, on: bool, agree: bool) -> AppResult<()> {
        if !on {
            let _turn = match self.turn_off().await {
                // Whoever downloads sees that it is off, and starts nothing.
                Err(AppError::ConflictCoded { .. }) if self.held().phase == Phase::Installing => return Ok(()),
                turn => turn?,
            };
            return self.stop().await;
        }
        let _turn = self.my_turn().await?;
        let package = Arc::clone(&self.package);
        if !blocking(move || Ok(package.is_there())).await? {
            return Err(ClawdstageError::NotInstalled.into());
        }
        if !agree && !self.switches().await?.agreed {
            return Err(ClawdstageError::NotAgreed.into());
        }
        self.note(move |switches| {
            switches.enabled = true;
            if agree {
                (switches.agreed, switches.told) = (true, false);
            }
        })
        .await?;
        {
            let mut held = self.held();
            (held.revived, held.paused_by_user) = (false, false);
        }
        self.start().await;
        Ok(())
    }

    /// Needs the turn. How it went is in [`Held`].
    async fn start(self: &Arc<Self>) {
        if let Err(problem) = self.try_start().await {
            // The code only: the detail can name a folder of the user's.
            tracing::warn!(code = %problem.code.code, "ClawdStage did not start");
            // Switched off meanwhile: that is why, and nothing is wrong.
            let off = self.switches().await.is_ok_and(|switches| !switches.enabled);
            let mut held = self.held();
            held.phase = match (held.run.is_some(), off) {
                (true, _) => Phase::Stopping,
                (false, true) => Phase::Off,
                (false, false) => Phase::Failed,
            };
            held.problem = Some(problem).filter(|_| !off);
        }
    }

    async fn try_start(self: &Arc<Self>) -> Result<(), Problem> {
        let before = self.held().run.clone();
        if let Some(run) = before {
            if !run.asked && !run.over && run.api.is_some() {
                return Ok(());
            }
            if !run.ends_within(self.limits.end).await {
                return Err(ClawdstageError::StillClosing.into());
            }
        }
        // Asked before the download, which is not for one that is off, and after it.
        if self.wanted().await?.is_none() {
            self.show(Phase::Off, None);
            return Ok(());
        }
        let program = self.program().await?;
        if self.closing.load(Ordering::SeqCst) {
            return Err(ClawdstageError::StartFailed.into());
        }
        let Some(switches) = self.wanted().await? else {
            self.show(Phase::Off, None);
            return Ok(());
        };
        let install_hooks = !switches.told;
        self.show(Phase::Starting, None);
        // Before it can have added a hook.
        self.note(|switches| switches.unclean = true).await?;
        let command = self.machine.command(program.path(), if install_hooks { &["managed", "--install-hooks"] } else { &["managed"] });
        let started = match blocking(move || process::start(command)).await {
            Ok(started) => started,
            Err(err) => {
                self.note(move |now| now.unclean = switches.unclean).await?;
                return Err(err.into());
            }
        };
        let (mut ended, mut over) = (started.ended.clone(), started.ended.clone());
        let run = self.watch(started.input, started.ended, switches.unclean);
        // Switched off before there was a run that could be told.
        if !self.switches().await.is_ok_and(|switches| switches.enabled) {
            self.tell_to_end(run.number);
        }
        let hello = async {
            tokio::select! {
                biased;
                greeting = started.greeting => greeting.ok(),
                () = async { over.wait().await; tokio::time::sleep(LAST_GREETING).await } => None,
            }
        };
        let hello = tokio::time::timeout(self.limits.greeting, hello).await;
        // Checked and running: Windows itself keeps a running program's file as it is.
        drop(program);
        let error = match hello {
            Ok(Some(greeting)) => {
                let greeted = self.greeted(run.number, &greeting, install_hooks).await;
                if greeted.is_err() {
                    self.tell_to_end(run.number);
                }
                return greeted;
            }
            Ok(None) => ClawdstageError::StartFailed,
            Err(_) => {
                if let Some(run) = self.held().run.as_mut() {
                    run.given_up = true;
                }
                ClawdstageError::NotReady(self.limits.greeting.as_secs())
            }
        };
        self.tell_to_end(run.number);
        if !run.ends_within(self.limits.end).await {
            return Err(error.into());
        }
        let end = ended.wait().await;
        let detail = end.said.as_deref().map(words).filter(|said| !said.is_empty());
        if detail.is_some_and(|said| said.contains("port ") && said.contains(" is taken")) {
            return Err(ClawdstageError::PortTaken.into());
        }
        Err(Problem { detail: detail.map(str::to_owned), ..Problem::from(error) })
    }

    async fn greeted(&self, number: u64, greeting: &Greeting, install_hooks: bool) -> Result<(), Problem> {
        let api = Api::new(greeting)?;
        {
            let mut held = self.held();
            let Some(run) = held.run.as_mut().filter(|run| run.number == number && !run.over) else {
                return Err(ClawdstageError::Crashed.into());
            };
            run.api = Some(api.clone());
            // Told to end in the meantime (the app is closing): it will.
            if !run.asked {
                (held.phase, held.problem) = (Phase::Running, None);
            }
        }
        tracing::info!(version = %greeting.version, "ClawdStage runs");
        if let Err(err) = self.pause_as_needed().await {
            tracing::warn!(error = %err, "could not tell ClawdStage whether to pause");
        }
        // Only it knows whether it still has the user's yes: `hooks uninstall`
        // (our uninstaller, another ClawdStage) takes it back behind our back.
        let agreed = install_hooks || api.live(&self.package.lock.assets).await.map_or(true, |live| live.hooks_agreed);
        if let Some(run) = self.held().run.as_mut().filter(|run| run.number == number) {
            run.settles_hooks = agreed;
        }
        // It runs, whether or not that can be noted: the next start says it again.
        if let Err(err) = self.note(move |switches| (switches.agreed, switches.told) = (switches.agreed && agreed, agreed)).await {
            tracing::warn!(error = %err, "could not note what ClawdStage knows of the user's yes");
        }
        Ok(())
    }

    /// Takes charge of a new process and sees it end.
    fn watch(self: &Arc<Self>, input: Input, mut ended: Ending, unclean_before: bool) -> Run {
        let (settle, settled) = watch::channel(false);
        let run = {
            let mut held = self.held();
            held.starts += 1;
            let run = Run { number: held.starts, input, api: None, asked: false, over: false, given_up: false, unclean_before, settles_hooks: false, settled };
            held.run = Some(run.clone());
            run
        };
        let number = run.number;
        if self.closing.load(Ordering::SeqCst) {
            self.tell_to_end(number);
        }
        let engine = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let end = ended.wait().await;
            let clean = end.code == Some(0);
            // From here on it cannot say hello any more. One that never did is
            // settled by who started it.
            let (greeted, unclean) = {
                let mut held = engine.held();
                match held.run.as_mut().filter(|run| run.number == number) {
                    Some(run) => {
                        run.over = true;
                        let greeted = run.api.is_some();
                        // Failed before its hello it never got to the hooks;
                        // given up, it may have got there after all.
                        let earlier = run.unclean_before && !(greeted && run.settles_hooks);
                        (greeted, earlier || !clean && (greeted || run.given_up))
                    }
                    None => (false, true),
                }
            };
            tracing::info!(code = end.code, greeted, "ClawdStage ended");
            if let Err(err) = engine.note(move |switches| switches.unclean = unclean).await {
                tracing::warn!(error = %err, "could not note how ClawdStage ended");
            }
            {
                let mut held = engine.held();
                let asked = held.run.take_if(|run| run.number == number).is_some_and(|run| run.asked);
                if greeted {
                    (held.phase, held.problem) = match (asked, clean) {
                        (true, true) => (Phase::Off, None),
                        (true, false) => (Phase::Failed, Some(ClawdstageError::HooksLeft.into())),
                        (false, _) => (Phase::Failed, Some(Problem { detail: end.said.as_deref().map(|said| words(said).to_owned()), ..Problem::from(ClawdstageError::Crashed) })),
                    };
                } else if held.phase == Phase::Stopping {
                    // Its start was given up; what was wrong with it stays on the page.
                    held.phase = if held.problem.is_some() { Phase::Failed } else { Phase::Off };
                }
            }
            settle.send_replace(true);
            if greeted {
                engine.ended.notify_one();
            }
        });
        run
    }

    /// Closes its input: it takes its hooks out and ends by itself.
    fn tell_to_end(&self, number: u64) {
        let mut held = self.held();
        if let Some(run) = held.run.as_mut().filter(|run| run.number == number) {
            run.asked = true;
            run.input.close();
        }
    }

    fn end_the_run(&self) {
        let number = self.held().run.as_ref().map(|run| run.number);
        if let Some(number) = number {
            self.tell_to_end(number);
        }
    }

    /// Needs the turn. An end that takes too long goes on without us.
    async fn stop(&self) -> AppResult<()> {
        let run = {
            let mut held = self.held();
            let run = held.run.clone();
            (held.phase, held.problem) = (if run.is_some() { Phase::Stopping } else { Phase::Off }, None);
            run
        };
        let Some(run) = run else { return Ok(()) };
        self.tell_to_end(run.number);
        if run.ends_within(self.limits.end).await { Ok(()) } else { Err(ClawdstageError::StillClosing.into()) }
    }

    fn api(&self) -> Result<Api, ClawdstageError> {
        self.held().run.as_ref().filter(|run| !run.asked).and_then(|run| run.api.clone()).ok_or(ClawdstageError::NotRunning)
    }

    /// The user pauses the card, or brings it back.
    pub async fn pause(&self, on: bool) -> AppResult<()> {
        self.api()?;
        let before = std::mem::replace(&mut self.held().paused_by_user, on);
        let done = self.pause_as_needed().await;
        if done.is_err() {
            self.held().paused_by_user = before;
        }
        done
    }

    pub async fn set_pause_in_games(&self, on: bool) -> AppResult<()> {
        self.note(move |switches| switches.pause_in_games = on).await?;
        self.pause_as_needed().await
    }

    fn game_runs(&self) -> bool {
        self.busy.current().iter().any(|item| item.kind == BusyKind::Game)
    }

    /// Tells the running ClawdStage what is true now: after its start (it
    /// always starts unpaused), when a game starts or ends, when the user asks.
    /// Nobody asks again before the game ends, so one lost request is repeated.
    pub async fn pause_as_needed(&self) -> AppResult<()> {
        let _one = self.pausing.lock().await;
        let mut left = PAUSE_TRIES;
        loop {
            let Ok(api) = self.api() else { return Ok(()) };
            let in_game = self.switches().await?.pause_in_games && self.game_runs();
            let on = self.held().paused_by_user || in_game;
            left -= 1;
            match api.pause(on).await {
                Err(_) if left > 0 => tokio::time::sleep(PAUSE_AGAIN).await,
                done => return Ok(done?),
            }
        }
    }

    pub async fn change(&self, changes: &CardChanges) -> AppResult<()> {
        Ok(self.api()?.settings(changes).await?)
    }

    pub async fn hide(&self, entry: &str, hidden: bool) -> AppResult<()> {
        Ok(self.api()?.hide(entry, hidden).await?)
    }

    /// The user agrees to the hooks, or takes it back, while it runs.
    pub async fn set_hooks(&self, on: bool) -> AppResult<()> {
        let _turn = self.my_turn().await?;
        self.api()?.hooks(on).await?;
        // Put in, it takes them out at its end; taken out, none are left.
        if let Some(run) = self.held().run.as_mut() {
            run.settles_hooks = true;
        }
        self.note(move |switches| (switches.agreed, switches.told) = (on, on)).await?;
        Ok(())
    }

    /// `hooks uninstall`, for hooks a killed process has left. Takes the
    /// consent back as well, so the module is off afterwards.
    pub async fn clean_hooks(&self) -> AppResult<()> {
        let _turn = self.my_turn().await?;
        if self.held().run.is_some() {
            return Err(ClawdstageError::StillClosing.into());
        }
        if let Err(err) = self.uninstall_hooks().await {
            self.show(Phase::Failed, Some(Problem::of(&err)));
            return Err(err);
        }
        self.show(Phase::Off, None);
        self.note(|switches| (switches.enabled, switches.agreed, switches.told, switches.unclean) = (false, false, false, false)).await?;
        Ok(())
    }

    async fn uninstall_hooks(&self) -> AppResult<()> {
        let program = self.program().await?;
        for left in (0..UNINSTALL_TRIES).rev() {
            let command = self.machine.command(program.path(), &["hooks", "uninstall"]);
            let mut started = blocking(move || process::start(command)).await?;
            match started.ended.within(self.limits.uninstall).await {
                Some(end) if end.code == Some(0) => return Ok(()),
                // Claude Code's settings may be busy for a moment.
                Some(_) if left > 0 => tokio::time::sleep(self.limits.uninstall_pause).await,
                _ => break,
            }
        }
        tracing::warn!("ClawdStage could not take its hooks out");
        Err(ClawdstageError::HooksLeft.into())
    }

    /// Ends it, takes hooks and consent back, deletes the program and, if the
    /// user ticked that, ClawdStage's own settings. While hooks may be left
    /// the program stays: it is what removes them.
    pub async fn remove(&self, delete_settings: bool) -> AppResult<()> {
        let _turn = self.turn_off().await?;
        let taken_back = match self.api() {
            Ok(api) => api.hooks(false).await.is_ok(),
            Err(_) => false,
        };
        self.stop().await?;
        self.show(Phase::Removing, None);
        let removed = self.remove_rest(delete_settings, taken_back).await;
        match &removed {
            Ok(()) => self.show(Phase::Off, None),
            Err(err) => self.show(Phase::Failed, Some(Problem::of(err))),
        }
        removed
    }

    async fn remove_rest(&self, delete_settings: bool, taken_back: bool) -> AppResult<()> {
        let unclean = self.switches().await?.unclean;
        let package = Arc::clone(&self.package);
        // An older one counts: ClawdStage's own settings still say yes to the hooks.
        let is_there = blocking(move || Ok(package.is_there())).await?;
        // Not there and nothing left behind: no reason to download it again.
        if unclean || (!taken_back && is_there) {
            self.uninstall_hooks().await?;
        }
        let first = Switches { enabled: false, agreed: false, told: false, pause_in_games: true, unclean: false };
        self.note(move |switches| *switches = first).await?;
        let (package, settings) = (Arc::clone(&self.package), self.settings_dir.clone());
        blocking(move || {
            let kept = delete_settings && !folder_remove::remove_tree(&settings).is_done();
            package.remove()?;
            if kept { Err(ClawdstageError::FilesLeft.into()) } else { Ok(()) }
        })
        .await?;
        tracing::info!(delete_settings, "ClawdStage is removed");
        Ok(())
    }

    /// The app is about to end: closes its input and returns at once. First in
    /// `wind_down`, for Windows gives a closing app five seconds in all.
    pub fn close_input(&self) {
        self.closing.store(true, Ordering::SeqCst);
        self.end_the_run();
    }

    /// Waits until it has ended, as long as the contract allows it.
    pub async fn shutdown(&self) {
        self.close_input();
        let run = self.held().run.clone();
        if let Some(run) = run
            && !run.ends_within(self.limits.end).await
        {
            tracing::warn!("ClawdStage is still closing; it ends by itself");
        }
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

/// A failed start is told in the state, whatever failed.
impl From<AppError> for Problem {
    fn from(err: AppError) -> Self {
        Self::of(&err)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;

    use std::os::windows::process::CommandExt;

    use super::*;
    use crate::core::busy::BusyItem;
    use crate::core::test_support::{scratch, shell};
    use crate::modules::clawdstage::api::tests::{Asked, server};
    use crate::modules::clawdstage::package::tests::package;

    /// `cmd` in the place of the program. `behaves` is the script of each start,
    /// the last one from then on; `%HELLO%` stands for the greeting.
    struct Fake {
        port: u16,
        files: Vec<Vec<u8>>,
        behaves: Mutex<Vec<&'static str>>,
        uninstall: &'static str,
        /// Happens while the program is being started.
        meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        log: Mutex<Vec<String>>,
        fetches: AtomicU32,
    }

    const GOOD: &str = "%HELLO%& set /p x=& exit 0";
    const PORT: &str = "echo 2026-12-25T10:00:00Z ERROR ClawdStage seems to be running already: port 47650 is taken>&2& exit 1";

    impl Machine for Fake {
        async fn fetch(&self, _: &Download) -> AppResult<Vec<u8>> {
            let n = self.fetches.fetch_add(1, Ordering::SeqCst) as usize;
            Ok(self.files.get(n % self.files.len()).cloned().unwrap_or_default())
        }

        fn command(&self, _: &Path, args: &[&str]) -> Command {
            self.log.lock().unwrap_or_else(PoisonError::into_inner).push(args.join(" "));
            if let Some(meanwhile) = self.meanwhile.lock().unwrap_or_else(PoisonError::into_inner).take() {
                meanwhile();
            }
            let script = if args.first() == Some(&"managed") {
                let mut behaves = self.behaves.lock().unwrap_or_else(PoisonError::into_inner);
                if behaves.len() > 1 { behaves.remove(0) } else { behaves.first().copied().unwrap_or(GOOD) }
            } else {
                self.uninstall
            };
            let hello = format!(r#"echo {{"apiPort":{},"apiToken":"SECRET","hookPort":1,"version":"0.0.3"}}"#, self.port);
            let mut command = Command::new(shell());
            command.raw_arg("/D /C").raw_arg(format!("\"{}\"", script.replace("%HELLO%", &hello)));
            command
        }
    }

    struct World {
        root: PathBuf,
        engine: Arc<Engine<Fake>>,
        asked: Arc<Asked>,
        playing: Arc<AtomicBool>,
    }

    const QUICK: Limits = Limits {
        greeting: Duration::from_secs(10),
        end: Duration::from_secs(5),
        port: Duration::from_millis(50),
        uninstall: Duration::from_secs(10),
        uninstall_pause: Duration::from_millis(20),
    };

    impl World {
        async fn new(behaves: &[&'static str]) -> AppResult<Self> {
            Self::with(behaves, "exit 0", QUICK).await
        }

        async fn with(behaves: &[&'static str], uninstall: &'static str, limits: Limits) -> AppResult<Self> {
            let root = scratch("clawd-service")?;
            let (port, asked) = server().await?;
            let (package, files) = package(&root)?;
            let playing = Arc::new(AtomicBool::new(false));
            let (busy, plays) = (Busy::default(), Arc::clone(&playing));
            busy.watch(move || if plays.load(Ordering::SeqCst) { vec![BusyItem { kind: BusyKind::Game, title: "Hades".into() }] } else { Vec::new() });
            let settings = root.join("ClawdStage");
            std::fs::create_dir_all(&settings)?;
            std::fs::write(settings.join("settings.json"), "{}")?;
            let machine = Fake { port, files, behaves: Mutex::new(behaves.to_vec()), uninstall, meanwhile: Mutex::default(), log: Mutex::default(), fetches: AtomicU32::new(0) };
            let engine = Arc::new(Engine::new(Db::open_in_memory()?, busy, package, settings, machine, limits));
            Ok(Self { root, engine, asked, playing })
        }

        /// Installed, and switched on with the user's yes.
        async fn on(behaves: &[&'static str]) -> AppResult<Self> {
            let world = Self::new(behaves).await?;
            world.engine.install().await?;
            world.engine.switch(true, true).await?;
            Ok(world)
        }

        fn log(&self) -> Vec<String> {
            self.engine.machine.log.lock().unwrap_or_else(PoisonError::into_inner).clone()
        }

        async fn phase(&self) -> AppResult<Phase> {
            Ok(self.engine.state().await?.phase)
        }

        async fn until(&self, phase: Phase) -> AppResult<()> {
            for _ in 0..500 {
                if self.phase().await? == phase {
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert_eq!(self.phase().await?, phase);
            Ok(())
        }

        async fn code(&self) -> AppResult<String> {
            Ok(self.engine.state().await?.problem.map(|p| p.code.code).unwrap_or_default())
        }

        /// What ClawdStage answers next.
        fn say(&self, status: u16, body: &str) {
            self.asked.answers.lock().unwrap_or_else(PoisonError::into_inner).push_back((status, body.to_owned()));
        }

        async fn done(self) -> AppResult<()> {
            self.engine.shutdown().await;
            Ok(std::fs::remove_dir_all(&self.root)?)
        }
    }

    #[tokio::test]
    async fn off_means_nothing_runs_and_nothing_is_asked() -> AppResult<()> {
        let world = World::new(&[GOOD]).await?;
        world.engine.resume().await?;
        world.engine.pause_as_needed().await?;
        let state = world.engine.state().await?;
        assert_eq!((state.installed, state.enabled, state.phase), (false, false, Phase::Off));
        assert!(world.engine.switch(true, true).await.is_err(), "not installed");
        world.engine.install().await?;
        world.engine.resume().await?;
        assert!(world.engine.switch(true, false).await.is_err(), "not without the user's yes");
        let state = world.engine.state().await?;
        assert_eq!((state.installed, state.enabled, state.phase, state.live.is_none()), (true, false, Phase::Off, true));
        assert!(world.log().is_empty() && world.asked.heads.lock().unwrap_or_else(PoisonError::into_inner).is_empty());
        world.done().await
    }

    #[tokio::test]
    async fn the_consent_is_passed_on_once() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        let state = world.engine.state().await?;
        assert_eq!((state.phase, state.live.is_some(), state.problem), (Phase::Running, true, None));
        world.engine.switch(true, false).await?;
        world.engine.switch(false, false).await?;
        let state = world.engine.state().await?;
        assert_eq!((state.phase, state.enabled, state.agreed, state.hooks_may_remain), (Phase::Off, false, true, false));
        world.engine.switch(true, false).await?;
        assert_eq!(world.log(), ["managed --install-hooks", "managed"]);
        world.done().await
    }

    #[tokio::test]
    async fn left_on_it_starts_with_the_app() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        world.engine.stop().await?;
        world.engine.resume().await?;
        assert_eq!(world.phase().await?, Phase::Running);
        world.done().await
    }

    #[tokio::test]
    async fn another_pinned_version_is_downloaded_only_while_it_is_on() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        let program = world.engine.package.program();
        let fetched = || world.engine.machine.fetches.load(Ordering::SeqCst);
        world.engine.switch(false, false).await?;
        std::fs::write(&program, "older")?;
        world.engine.resume().await?;
        assert_eq!(fetched(), 3);
        world.engine.switch(true, false).await?;
        assert_eq!((fetched(), world.phase().await?), (6, Phase::Running));
        world.done().await
    }

    #[tokio::test]
    async fn a_taken_port_is_told_and_tried_twice_at_the_start_of_the_app() -> AppResult<()> {
        let world = World::on(&[PORT, PORT, GOOD]).await?;
        assert_eq!((world.phase().await?, world.code().await?.as_str()), (Phase::Failed, "clawdstage.portTaken"));
        let state = world.engine.state().await?;
        assert!(state.enabled && !state.hooks_may_remain, "it never got to its hooks");
        world.engine.resume().await?;
        assert_eq!(world.phase().await?, Phase::Running);
        assert_eq!(world.log(), ["managed --install-hooks"; 3], "the consent is passed on until it got there");
        world.done().await
    }

    #[tokio::test]
    async fn another_reason_is_shown_in_its_own_words() -> AppResult<()> {
        let world = World::on(&["echo T ERROR settings.json is not valid>&2& exit 1"]).await?;
        let problem = world.engine.state().await?.problem;
        assert_eq!(problem.map(|p| (p.code.code, p.detail)), Some(("clawdstage.startFailed".into(), Some("settings.json is not valid".into()))));
        world.done().await
    }

    #[tokio::test]
    async fn without_a_greeting_its_input_is_closed_and_it_ends() -> AppResult<()> {
        let world = World::with(&["set /p x=& exit 0"], "exit 0", Limits { greeting: Duration::from_millis(300), ..QUICK }).await?;
        world.engine.install().await?;
        world.engine.switch(true, true).await?;
        assert_eq!((world.phase().await?, world.code().await?.as_str()), (Phase::Failed, "clawdstage.notReady"));
        assert!(world.engine.held().run.is_none());
        world.done().await
    }

    #[tokio::test]
    async fn switching_it_off_cuts_a_start_short() -> AppResult<()> {
        let world = World::new(&["set /p x=& exit 0"]).await?;
        world.engine.install().await?;
        let engine = Arc::clone(&world.engine);
        let starting = tokio::spawn(async move { engine.switch(true, true).await });
        world.until(Phase::Starting).await?;
        let began = std::time::Instant::now();
        world.engine.switch(false, false).await?;
        starting.await.map_err(std::io::Error::other)??;
        assert!(began.elapsed() < Duration::from_secs(8));
        let state = world.engine.state().await?;
        assert_eq!((state.phase, state.enabled, state.problem), (Phase::Off, false, None));
        world.done().await
    }

    #[tokio::test]
    async fn two_clicks_start_one() -> AppResult<()> {
        let world = World::new(&[GOOD]).await?;
        world.engine.install().await?;
        let (one, two) = tokio::join!(world.engine.switch(true, true), world.engine.switch(true, true));
        one?;
        two?;
        assert_eq!(world.log().len(), 1);
        world.done().await
    }

    /// It ends by itself later; until then nothing new is started and nothing deleted.
    #[tokio::test]
    async fn a_slow_end_is_waited_for_and_never_forced() -> AppResult<()> {
        let slow = "%HELLO%& set /p x=& ping -n 4 127.0.0.1 >nul& exit 0";
        let world = World::with(&[slow, GOOD], "exit 0", Limits { end: Duration::from_millis(300), ..QUICK }).await?;
        world.engine.install().await?;
        world.engine.switch(true, true).await?;
        assert!(world.engine.switch(false, false).await.is_err());
        assert_eq!(world.phase().await?, Phase::Stopping);
        assert!(world.engine.remove(false).await.is_err());
        assert!(world.engine.package.is_there() && world.engine.state().await?.installed);
        world.engine.switch(true, false).await?;
        assert_eq!((world.log().len(), world.code().await?.as_str()), (1, "clawdstage.stillClosing"));
        let engine = Arc::clone(&world.engine);
        let reviving = tokio::spawn(async move { engine.revive().await });
        world.until(Phase::Running).await?;
        assert_eq!(world.log().len(), 2, "it was wanted again in the meantime");
        world.engine.switch(false, false).await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!((world.log().len(), world.phase().await?), (2, Phase::Off), "switched off it stays off");
        reviving.abort();
        world.done().await
    }

    #[tokio::test]
    async fn a_crash_is_repaired_once_by_a_new_start() -> AppResult<()> {
        let world = World::on(&["%HELLO%& ping -n 2 127.0.0.1 >nul& exit 3"]).await?;
        let engine = Arc::clone(&world.engine);
        let reviving = tokio::spawn(async move { engine.revive().await });
        for _ in 0..500 {
            if world.log().len() == 2 && world.phase().await? == Phase::Failed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let state = world.engine.state().await?;
        assert_eq!((world.log(), state.phase), (vec!["managed --install-hooks".to_owned(), "managed".to_owned()], Phase::Failed));
        assert!(state.hooks_may_remain && state.enabled);
        world.engine.clean_hooks().await?;
        let state = world.engine.state().await?;
        assert_eq!((state.phase, state.enabled, state.agreed, state.hooks_may_remain), (Phase::Off, false, false, false));
        assert_eq!(world.log().last().map(String::as_str), Some("hooks uninstall"));
        reviving.abort();
        world.done().await
    }

    #[tokio::test]
    async fn hooks_that_stayed_at_the_end_are_told() -> AppResult<()> {
        let world = World::on(&["%HELLO%& set /p x=& exit 1"]).await?;
        world.engine.switch(false, false).await?;
        assert_eq!((world.phase().await?, world.code().await?.as_str()), (Phase::Failed, "clawdstage.hooksLeft"));
        assert!(world.engine.state().await?.hooks_may_remain);
        world.done().await
    }

    #[tokio::test]
    async fn a_game_and_the_user_pause_apart() -> AppResult<()> {
        let world = World::new(&[GOOD]).await?;
        world.playing.store(true, Ordering::SeqCst);
        world.engine.install().await?;
        world.engine.switch(true, true).await?;
        assert!(world.engine.state().await?.paused_by_game);
        world.engine.pause(true).await?;
        world.playing.store(false, Ordering::SeqCst);
        world.engine.pause_as_needed().await?;
        assert!(!world.engine.state().await?.paused_by_game && world.engine.state().await?.paused_by_user);
        world.engine.pause(false).await?;
        world.playing.store(true, Ordering::SeqCst);
        world.engine.set_pause_in_games(false).await?;
        world.engine.set_pause_in_games(true).await?;
        let said: Vec<bool> = world.asked.lines().iter().map(|line| line.ends_with("{\"paused\":true}")).collect();
        assert_eq!(said, [true, true, true, false, false, true]);
        world.done().await
    }

    #[tokio::test]
    async fn the_consent_can_be_taken_back_and_given_again() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        world.engine.set_hooks(false).await?;
        assert!(!world.engine.state().await?.agreed);
        world.engine.set_hooks(true).await?;
        assert!(world.engine.state().await?.agreed);
        assert_eq!(world.asked.lines()[1..], ["POST /api/hooks {\"installed\":false}", "POST /api/hooks {\"installed\":true}"]);
        world.done().await
    }

    #[tokio::test]
    async fn removing_ends_it_first_and_keeps_its_settings() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        world.engine.remove(false).await?;
        let state = world.engine.state().await?;
        assert_eq!((state.installed, state.enabled, state.agreed, state.phase), (false, false, false, Phase::Off));
        assert_eq!(world.log(), ["managed --install-hooks"], "the running one took its hooks and the consent back itself");
        assert_eq!(world.asked.lines().last().map(String::as_str), Some("POST /api/hooks {\"installed\":false}"));
        assert!(world.root.join("ClawdStage").join("settings.json").exists());
        world.done().await
    }

    #[tokio::test]
    async fn removing_one_that_does_not_run_asks_the_program_and_can_take_the_settings() -> AppResult<()> {
        let world = World::new(&[GOOD]).await?;
        world.engine.install().await?;
        world.engine.remove(true).await?;
        assert_eq!(world.log(), ["hooks uninstall"]);
        assert!(!world.root.join("ClawdStage").exists() && !world.root.join("VantaDeck").exists());
        world.done().await
    }

    #[tokio::test]
    async fn while_hooks_may_be_left_the_program_stays() -> AppResult<()> {
        let world = World::with(&[GOOD], "exit 1", QUICK).await?;
        world.engine.install().await?;
        assert!(world.engine.remove(true).await.is_err());
        assert_eq!(world.log().len(), 3, "the file may be busy for a moment");
        let state = world.engine.state().await?;
        assert_eq!((state.installed, state.phase, world.code().await?.as_str()), (true, Phase::Failed, "clawdstage.hooksLeft"));
        assert!(world.root.join("ClawdStage").exists());
        world.done().await
    }

    #[tokio::test]
    async fn the_end_of_the_app_ends_it_and_nothing_starts_after_that() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        world.engine.close_input();
        world.engine.shutdown().await;
        assert!(world.engine.held().run.is_none());
        assert!(!world.engine.switches().await?.unclean);
        world.engine.switch(true, false).await?;
        assert_eq!(world.log().len(), 1);
        world.done().await
    }

    /// `claude --version`, which it asks, can outlive it with its output in hand.
    #[tokio::test]
    async fn the_end_is_seen_while_another_program_holds_its_output() -> AppResult<()> {
        let began = std::time::Instant::now();
        let world = World::on(&["start /b cmd /c ping -n 9 127.0.0.1 ^>nul& exit 1"]).await?;
        assert!(began.elapsed() < Duration::from_secs(6), "not the whole time for a greeting");
        assert_eq!((world.phase().await?, world.code().await?.as_str()), (Phase::Failed, "clawdstage.startFailed"));
        world.done().await
    }

    #[tokio::test]
    async fn switched_off_while_the_process_is_being_made_it_ends() -> AppResult<()> {
        let world = World::new(&["set /p x=& exit 0"]).await?;
        world.engine.install().await?;
        let db = world.engine.db.clone();
        let off = move || {
            let noted = db.run_blocking(|conn| {
                let now = repo::read(conn)?;
                repo::write(conn, Switches { enabled: false, ..now })
            });
            assert!(noted.is_ok());
        };
        *world.engine.machine.meanwhile.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(off));
        let began = std::time::Instant::now();
        world.engine.switch(true, true).await?;
        assert!(began.elapsed() < Duration::from_secs(8), "it does not wait for a greeting");
        let state = world.engine.state().await?;
        assert_eq!((state.phase, state.problem, state.hooks_may_remain), (Phase::Off, None, false));
        world.done().await
    }

    #[tokio::test]
    async fn installed_again_while_it_is_on_it_starts() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        world.engine.stop().await?;
        std::fs::remove_file(world.engine.package.program())?;
        world.say(200, "{}");
        world.engine.install().await?;
        assert_eq!((world.phase().await?, world.log().len()), (Phase::Running, 2));
        world.done().await
    }

    #[tokio::test]
    async fn a_failed_download_is_told_while_it_is_on() -> AppResult<()> {
        let mut world = World::on(&[GOOD]).await?;
        world.engine.stop().await?;
        std::fs::remove_file(world.engine.package.program())?;
        let engine = Arc::get_mut(&mut world.engine);
        assert!(engine.is_some(), "nothing else holds it");
        if let Some(engine) = engine {
            engine.machine.files = vec![b"other".to_vec()];
        }
        assert!(world.engine.install().await.is_err());
        let state = world.engine.state().await?;
        assert_eq!((state.installed, state.phase, world.code().await?.as_str()), (false, Phase::Failed, "clawdstage.downloadMismatch"));
        world.done().await
    }

    #[tokio::test]
    async fn a_clean_up_that_failed_is_not_taken_for_done() -> AppResult<()> {
        let world = World::with(&["%HELLO%& set /p x=& exit 1"], "exit 1", QUICK).await?;
        world.engine.install().await?;
        world.engine.switch(true, true).await?;
        world.engine.switch(false, false).await?;
        assert!(world.engine.clean_hooks().await.is_err());
        let state = world.engine.state().await?;
        assert_eq!((state.phase, state.hooks_may_remain, world.code().await?.as_str()), (Phase::Failed, true, "clawdstage.hooksLeft"));
        world.done().await
    }

    /// The user took the yes back while it ran: no later start brings the hooks back.
    #[tokio::test]
    async fn without_the_yes_it_does_not_start_again() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        world.engine.set_hooks(false).await?;
        world.engine.stop().await?;
        std::fs::remove_file(world.engine.package.program())?;
        world.engine.resume().await?;
        let state = world.engine.state().await?;
        assert_eq!((state.enabled, state.phase, state.installed), (false, Phase::Off, false), "nor is anything downloaded");
        assert_eq!(world.log(), ["managed --install-hooks"]);
        world.done().await
    }

    /// `hooks uninstall` run by somebody else takes the yes back in ClawdStage's own settings.
    #[tokio::test]
    async fn a_yes_that_clawdstage_no_longer_has_is_asked_for_again() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        world.engine.switch(false, false).await?;
        world.engine.note(|switches| switches.unclean = true).await?;
        world.say(200, "{}");
        world.say(200, &crate::modules::clawdstage::api::tests::STATE.replace("\"manageHooks\":true", "\"manageHooks\":false"));
        world.engine.switch(true, false).await?;
        let state = world.engine.state().await?;
        assert_eq!((state.phase, state.agreed), (Phase::Running, false));
        world.engine.switch(false, false).await?;
        assert!(world.engine.state().await?.hooks_may_remain, "without the yes it left the old ones where they are");
        assert!(world.engine.switch(true, false).await.is_err());
        world.engine.switch(true, true).await?;
        assert_eq!(world.log(), ["managed --install-hooks", "managed", "managed --install-hooks"]);
        world.engine.switch(false, false).await?;
        assert!(!world.engine.state().await?.hooks_may_remain);
        world.done().await
    }

    #[tokio::test]
    async fn a_lost_pause_is_sent_again() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        world.playing.store(true, Ordering::SeqCst);
        world.say(500, "");
        world.engine.pause_as_needed().await?;
        assert_eq!(world.asked.lines()[1..], ["POST /api/change {\"paused\":true}"; 2]);
        world.playing.store(false, Ordering::SeqCst);
        for _ in 0..PAUSE_TRIES {
            world.say(500, "");
        }
        assert!(world.engine.pause(true).await.is_err());
        assert!(!world.engine.state().await?.paused_by_user, "it did not happen");
        world.done().await
    }

    #[tokio::test]
    async fn an_older_one_is_not_deleted_with_the_yes_left_behind() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        world.engine.switch(false, false).await?;
        std::fs::write(world.engine.package.program(), "older")?;
        world.engine.remove(false).await?;
        assert_eq!(world.log(), ["managed --install-hooks", "hooks uninstall"]);
        assert!(!world.engine.package.is_there());
        world.done().await
    }

    #[tokio::test]
    async fn switching_it_on_while_it_is_removed_leaves_nothing_running() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        let (removed, _) = tokio::join!(world.engine.remove(false), world.engine.switch(true, true));
        removed?;
        let state = world.engine.state().await?;
        assert_eq!((state.installed, state.enabled, state.phase), (false, false, Phase::Off));
        assert!(world.engine.held().run.is_none());
        world.done().await
    }

    #[tokio::test]
    async fn what_an_older_process_still_answers_is_dropped() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        let gate = Arc::new(Notify::new());
        *world.asked.hold.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&gate));
        let engine = Arc::clone(&world.engine);
        let late = tokio::spawn(async move { engine.state().await });
        while world.asked.hold.lock().unwrap_or_else(PoisonError::into_inner).is_some() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        world.engine.switch(false, false).await?;
        world.engine.switch(true, false).await?;
        gate.notify_one();
        let late = late.await.map_err(std::io::Error::other)??;
        assert_eq!((late.phase, late.live.is_none()), (Phase::Running, true));
        world.done().await
    }

    /// Neither what the page gets nor what can be logged holds the token.
    #[tokio::test]
    async fn the_token_goes_nowhere() -> AppResult<()> {
        let world = World::on(&[GOOD]).await?;
        let state = world.engine.state().await?;
        let shown = format!("{state:?}{}", serde_json::to_string(&state).map_err(std::io::Error::from)?);
        assert!(!shown.contains("SECRET") && !shown.contains(&world.engine.machine.port.to_string()), "{shown}");
        assert!(!format!("{state:?}").contains("my-project"), "nor do the names of projects go into a log");
        world.done().await
    }
}
