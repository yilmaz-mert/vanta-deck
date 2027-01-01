//! Orchestration of the automation module: listens to the event bus, runs
//! the steps `engine::plan` decides, records the history and keeps the power
//! plan restorable across a crash.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Emitter};
use tokio::sync::broadcast::error::RecvError;

use super::dry_run::{self, DryRun, Probe};
use super::engine::{self, Happened, Holds, RuleRef, Step};
use super::focus;
use super::game_mode::{self, Change, GameMode, GameModeSettings, GameModeView, Part, PartOutcome};
use super::model::{
    self, Action, Effect, EngineStatus, LogEntry, MAX_RULES, Notice, Outcome, PowerPlan, Rule, RuleInput, SleepNotice, SleepOrigin, Template,
    format_rate,
};
use super::sleep::{COUNTDOWN_SECS, Countdown, Pending, Request, Tick};
use super::repo::{self, NewLog, POWER_RESTORE};
use crate::core::busy::{Busy, BusyItem, BusyKind};
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::{DomainEvent, EventBus, FanCommand, NetworkDpiCommand, TorrentAutomationCommand};
use crate::core::power;

/// Rules or the history changed; every window reloads them.
pub const CHANGED_EVENT: &str = "vanta://automation-changed";
/// A "notify" rule fired: `Notice` to every window.
pub const NOTICE_EVENT: &str = "vanta://automation-notice";
/// A sleep countdown started or ended: `SleepNotice` to every window.
pub const SLEEP_EVENT: &str = "vanta://sleep-countdown";
/// Game mode came on, went off or its settings changed: `GameModeView` to every window.
pub const GAME_MODE_EVENT: &str = "vanta://game-mode";

/// While a sleep request waits for something to end, how often that is looked at.
const WAIT_TICK: std::time::Duration = std::time::Duration::from_secs(5);
const COUNTDOWN_TICK: std::time::Duration = std::time::Duration::from_secs(1);

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct Automation {
    inner: Arc<Inner>,
}

struct Inner {
    app: AppHandle,
    db: Db,
    bus: EventBus,
    /// What the rest of the app is in the middle of.
    busy: Busy,
    holds: Mutex<Holds>,
    countdown: Mutex<Countdown>,
    game_mode: Mutex<GameMode>,
    /// Read from the database once, then kept here.
    game_mode_settings: Mutex<Option<GameModeSettings>>,
    /// Whether Windows has the High Performance plan; read once, again each time game mode comes on.
    high_performance: Mutex<Option<bool>>,
    /// Held while a bus event's or a game mode switch's steps run, so the two never interleave.
    steps_turn: tokio::sync::Mutex<()>,
}

/// Who asked for sleep.
#[derive(Debug, Clone)]
enum Requester {
    Rule(RuleRef),
    /// "Kur ve unut": every planned install is over (`DomainEvent::SleepRequested`).
    Installs,
}

impl Requester {
    fn rule(&self) -> Option<&RuleRef> {
        match self {
            Self::Rule(rule) => Some(rule),
            Self::Installs => None,
        }
    }

    fn rule_name(&self) -> &str {
        self.rule().map_or("", |rule| rule.name.as_str())
    }

    fn origin(&self) -> SleepOrigin {
        match self {
            Self::Rule(_) => SleepOrigin::Rule,
            Self::Installs => SleepOrigin::Installs,
        }
    }

    /// The history's event for a step of its sleep.
    fn event(&self, what: &str) -> String {
        match self {
            Self::Rule(_) => what.to_owned(),
            Self::Installs => format!("Kur ve unut · {what}"),
        }
    }
}

/// One step's history line.
struct Done {
    rule: Option<RuleRef>,
    outcome: Outcome,
    message: String,
}

impl Automation {
    pub fn new(app: AppHandle, db: Db, bus: EventBus, busy: Busy) -> Self {
        let (holds, countdown) = (Mutex::new(Holds::default()), Mutex::new(Countdown::default()));
        Self {
            inner: Arc::new(Inner {
                app,
                db,
                bus,
                busy,
                holds,
                countdown,
                game_mode: Mutex::new(GameMode::default()),
                game_mode_settings: Mutex::new(None),
                high_performance: Mutex::new(None),
                steps_turn: tokio::sync::Mutex::new(()),
            }),
        }
    }

    fn holds(&self) -> MutexGuard<'_, Holds> {
        self.inner.holds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn game_mode(&self) -> MutexGuard<'_, GameMode> {
        self.inner.game_mode.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn countdown(&self) -> MutexGuard<'_, Countdown> {
        self.inner.countdown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) {
        if let Err(err) = self.inner.app.emit(CHANGED_EVENT, ()) {
            tracing::warn!(error = %err, "could not emit automation-changed");
        }
    }

    // ── Rules ────────────────────────────────────────────────────────────

    pub async fn rules(&self) -> AppResult<Vec<Rule>> {
        self.inner.db.run(|c| repo::rules(c)).await
    }

    pub async fn add_rule(&self, input: RuleInput) -> AppResult<Rule> {
        let input = model::validated(input)?;
        let id = uuid::Uuid::new_v4().to_string();
        let stored_id = id.clone();
        let rules = self
            .inner
            .db
            .run(move |c| {
                if repo::rule_count(c)? >= MAX_RULES {
                    return Err(AppError::InvalidInput(format!("En fazla {MAX_RULES} kural eklenebilir")));
                }
                if let Some(game) = &input.game_id
                    && !repo::game_exists(c, game)?
                {
                    return Err(AppError::NotFound("Oyun".into()));
                }
                repo::insert_rule(c, &stored_id, &input, unix_now())?;
                repo::rules(c)
            })
            .await?;
        self.changed();
        rules.into_iter().find(|r| r.id == id).ok_or_else(|| AppError::NotFound("Kural".into()))
    }

    pub async fn add_template(&self, template: Template, game_id: Option<String>) -> AppResult<Rule> {
        self.add_rule(template.input(game_id)?).await
    }

    pub async fn set_enabled(&self, id: String, enabled: bool) -> AppResult<()> {
        self.inner.db.run(move |c| repo::set_enabled(c, &id, enabled)).await?;
        self.changed();
        Ok(())
    }

    /// Removes a rule. What it already holds is still undone when the game closes.
    pub async fn remove(&self, id: String) -> AppResult<()> {
        self.inner.db.run(move |c| repo::delete_rule(c, &id)).await?;
        self.changed();
        Ok(())
    }

    pub async fn logs(&self) -> AppResult<Vec<LogEntry>> {
        self.inner.db.run(|c| repo::logs(c)).await
    }

    // ── Events ───────────────────────────────────────────────────────────

    /// Reacts to game and save events for as long as the app lives.
    pub fn spawn_listener(&self) {
        let automation = self.clone();
        let mut rx = self.inner.bus.subscribe();
        tauri::async_runtime::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(event) => automation.on_event(event).await,
                    Err(RecvError::Lagged(skipped)) => tracing::warn!(skipped, "automation listener lagged"),
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }

    async fn on_event(&self, event: DomainEvent) {
        // Nobody sleeps into a game: a game that opens during the countdown
        // cancels it (a request that still waits just waits for it, too).
        if matches!(event, DomainEvent::GameLaunched { .. }) && self.countdown_runs() && self.cancel_countdown() {
            self.log_line(None, "Oyun açıldı", Outcome::Ok, "Oyun açıldığı için uyku geri sayımı iptal edildi").await;
        }
        if matches!(event, DomainEvent::SleepRequested) {
            let requester = Requester::Installs;
            let (outcome, message) = self.start_sleep(&requester);
            self.log_line(None, &requester.event("Tüm kurulumlar bitti"), outcome, &message).await;
            return;
        }
        let Some((happened, label)) = self.happened(event).await else { return };
        // One turn at a time: a game mode switch never interleaves its steps with these.
        let _turn = self.inner.steps_turn.lock().await;
        // The user's own rules first, then game mode: on the same launch a rule of the game wins.
        self.run_rules(&happened, &label).await;
        let change = match &happened {
            Happened::Launched { game_id } => {
                let auto = self.game_mode_settings().await.auto_on_launch;
                self.game_mode().on_launched(game_id, auto)
            }
            Happened::Ended { game_id, exited } => self.game_mode().on_ended(game_id, *exited),
            Happened::SaveSynced { .. } | Happened::SaveFailed { .. } | Happened::DownloadsDone => None,
        };
        if let Some(change) = change {
            let what = if matches!(change, Change::End) { "Oyun modu kapandı" } else { "Oyun modu açıldı" };
            self.carry_out(change, &format!("{what} · {label}")).await;
        }
    }

    async fn run_rules(&self, happened: &Happened, label: &str) {
        let rules = match self.rules().await {
            Ok(rules) => rules,
            Err(err) => {
                tracing::warn!(error = %err, "could not read automation rules");
                return;
            }
        };
        let steps = engine::plan(happened, &rules, &mut self.holds());
        if steps.is_empty() {
            return;
        }
        let mut done = Vec::with_capacity(steps.len());
        for step in steps {
            done.push(self.run(step, label).await);
        }
        self.write_logs(done, label).await;
    }

    async fn write_logs(&self, done: Vec<Done>, label: &str) {
        let label = label.to_owned();
        let result = self
            .inner
            .db
            .run(move |c| {
                let now = unix_now();
                for d in &done {
                    let (id, name) = d.rule.as_ref().map(|r| (r.id.as_str(), r.name.as_str())).unzip();
                    repo::add_log(c, &NewLog { rule_id: id, rule_name: name, event: &label, outcome: d.outcome, message: &d.message }, now)?;
                }
                Ok(())
            })
            .await;
        if let Err(err) = result {
            tracing::warn!(error = %err, "could not write the automation log");
        }
        self.changed();
    }

    /// The engine's view of a bus event and its history label.
    async fn happened(&self, event: DomainEvent) -> Option<(Happened, String)> {
        Some(match event {
            DomainEvent::GameLaunched { game_id, title, .. } => (Happened::Launched { game_id }, format!("Oyun açıldı: {title}")),
            DomainEvent::GameExited { game_id, title, .. } => (Happened::Ended { game_id, exited: true }, format!("Oyun kapandı: {title}")),
            DomainEvent::NeverStarted { game_id } => {
                let label = self.labelled("Oyun başlamadı", &game_id).await;
                (Happened::Ended { game_id, exited: false }, label)
            }
            DomainEvent::SaveSynced { game_id, .. } => {
                let label = self.labelled("Kayıt yedeklendi", &game_id).await;
                (Happened::SaveSynced { game_id }, label)
            }
            DomainEvent::SaveSyncFailed { game_id, reason } => {
                let label = format!("{} ({reason})", self.labelled("Kayıt yedeklenemedi", &game_id).await);
                (Happened::SaveFailed { game_id }, label)
            }
            DomainEvent::AllDownloadsCompleted { completed } => (Happened::DownloadsDone, format!("Tüm indirmeler bitti ({completed} tamamlandı)")),
            DomainEvent::DownloadRequested { .. }
            | DomainEvent::TorrentAutomation { .. }
            | DomainEvent::CloudBackupRequested { .. }
            | DomainEvent::NetworkDpiAutomation { .. }
            | DomainEvent::HardwareFanAutomation { .. }
            | DomainEvent::PlaySessionsFound { .. }
            | DomainEvent::GamesAdded { .. }
            | DomainEvent::GameInstalled { .. }
            | DomainEvent::InstalledGameAdded { .. }
            | DomainEvent::GameFolderRemoved { .. }
            | DomainEvent::GameFolderMoved { .. }
            | DomainEvent::SleepRequested
            | DomainEvent::GameShortcutOpened { .. }
            | DomainEvent::GameLaunchRequested { .. } => return None,
        })
    }

    async fn labelled(&self, what: &str, game_id: &str) -> String {
        let id = game_id.to_owned();
        match self.inner.db.run(move |c| repo::game_title(c, &id)).await {
            Ok(Some(title)) => format!("{what}: {title}"),
            _ => what.to_owned(),
        }
    }

    async fn run(&self, step: Step, label: &str) -> Done {
        match step {
            Step::Notify { rule } => {
                self.notify(&rule.name, label);
                Done { rule: Some(rule), outcome: Outcome::Ok, message: "Bildirim gösterildi".into() }
            }
            Step::Skip { rule, reason } => Done { rule: Some(rule), outcome: Outcome::Skipped, message: reason.into() },
            Step::Run { rule, action, game_id } => {
                let (outcome, message) = self.run_once(&rule, action, game_id).await;
                Done { rule: Some(rule), outcome, message }
            }
            Step::Apply { rule, action } => {
                let effect = action.effect();
                match self.apply(&action).await {
                    Ok(message) => Done { rule: Some(rule), outcome: Outcome::Ok, message },
                    Err(err) => {
                        if let Some(effect) = effect {
                            self.holds().forget(effect);
                        }
                        Done { rule: Some(rule), outcome: Outcome::Failed, message: err.to_string() }
                    }
                }
            }
            Step::Revert { effect } => match self.revert(effect).await {
                Ok(message) => Done { rule: None, outcome: Outcome::Ok, message },
                Err(err) => Done { rule: None, outcome: Outcome::Failed, message: err.to_string() },
            },
        }
    }

    async fn apply(&self, action: &Action) -> AppResult<String> {
        match action {
            Action::PauseDownloads => {
                self.torrents(TorrentAutomationCommand::PauseAll);
                Ok("Çalışan indirmeler duraklatıldı".into())
            }
            Action::LimitDownloads { kbps } => {
                self.torrents(TorrentAutomationCommand::SetTempDownloadLimit(Some(*kbps)));
                Ok(format!("İndirme hızı geçici olarak {} ile sınırlandı", format_rate(*kbps)))
            }
            Action::PowerPlan { plan } => self.switch_power(*plan).await,
            Action::NetworkDpiProfile { profile } => {
                let command = model::dpi_command(profile).ok_or_else(|| AppError::InvalidInput("Bilinmeyen DPI profili".into()))?;
                self.dpi(command);
                // Whether the engine is there is the network module's to know.
                Ok(match command {
                    NetworkDpiCommand::Stop => "Çalışıyorsa DPI motorunun durması istendi".into(),
                    command => format!("Çalışıyorsa DPI motorunun \"{}\" profiline geçmesi istendi", model::dpi_label(command)),
                })
            }
            Action::FanProfile { profile } => {
                let label = model::fan_label(profile).ok_or_else(|| AppError::InvalidInput("Bilinmeyen fan profili".into()))?;
                self.fans(FanCommand::UseProfile(profile.clone()));
                // Whether the service is there is the hardware module's to know.
                Ok(format!("Donanım servisi çalışıyorsa fanların \"{label}\" profiline geçmesi istendi"))
            }
            Action::Notify | Action::CloudBackup | Action::SystemSleep | Action::CloseProcesses { .. } => Ok(String::new()),
        }
    }

    /// An action done once when its rule fires.
    async fn run_once(&self, rule: &RuleRef, action: Action, game_id: Option<String>) -> (Outcome, String) {
        match action {
            Action::CloudBackup => match game_id {
                Some(game_id) => {
                    self.inner.bus.publish(DomainEvent::CloudBackupRequested { game_id });
                    (Outcome::Ok, "Cloud Save yedeği istendi; kayıtlar yazıldıktan sonra yüklenir".into())
                }
                None => (Outcome::Skipped, "Yedeklenecek oyun belli değil".into()),
            },
            Action::SystemSleep => self.start_sleep(&Requester::Rule(rule.clone())),
            Action::CloseProcesses { names } => {
                let closed = blocking(move || Ok(focus::close(&names))).await.unwrap_or_default();
                match (closed.names.is_empty(), closed.failed) {
                    (true, 0) => (Outcome::Skipped, "Kapatılacak program çalışmıyordu".into()),
                    (true, failed) => (Outcome::Failed, format!("{failed} program kapatılamadı (başka kullanıcıya ait ya da yönetici yetkili)")),
                    (false, 0) => (Outcome::Ok, format!("Kapatıldı: {}", closed.names.join(", "))),
                    (false, failed) => (Outcome::Ok, format!("Kapatıldı: {}; {failed} süreç kapatılamadı", closed.names.join(", "))),
                }
            }
            Action::Notify | Action::PauseDownloads | Action::LimitDownloads { .. } | Action::PowerPlan { .. } | Action::FanProfile { .. } | Action::NetworkDpiProfile { .. } => {
                (Outcome::Skipped, "Bu eylem tek seferlik değil".into())
            }
        }
    }

    // ── Sleep countdown ──────────────────────────────────────────────────

    fn sleep_notice(pending: &Pending, active: bool) -> SleepNotice {
        SleepNotice {
            active,
            deadline_at: pending.deadline,
            total_secs: COUNTDOWN_SECS,
            rule_name: pending.rule_name.clone(),
            origin: pending.origin,
        }
    }

    fn emit_sleep(&self, notice: &SleepNotice) {
        if let Err(err) = self.inner.app.emit(SLEEP_EVENT, notice) {
            tracing::warn!(error = %err, "could not emit sleep-countdown");
        }
    }

    /// A rule (or "Kur ve unut") asks for sleep. Nothing going on: the
    /// cancellable countdown opens; otherwise it opens once that is over. The
    /// PC sleeps only when the countdown runs out. Only a rule's postponement
    /// is a notice (the installs' own notices are the webview's).
    fn start_sleep(&self, requester: &Requester) -> (Outcome, String) {
        let busy = self.inner.busy.current();
        let request = self.countdown().request(unix_now(), requester.rule_name(), requester.origin(), !busy.is_empty());
        match request {
            Request::Already => (Outcome::Skipped, "Bir uyku geri sayımı zaten sürüyor".into()),
            Request::Counting(pending) => {
                self.show_countdown(&pending);
                self.spawn_sleep_timer(requester.clone(), pending.id, true);
                (Outcome::Ok, format!("{COUNTDOWN_SECS} sn geri sayım başladı; iptal edilmezse sistem uyutulacak"))
            }
            Request::Waiting(id) => {
                let message = postponed(&busy);
                if let Some(rule) = requester.rule() {
                    self.notify(&rule.name, &message);
                }
                self.spawn_sleep_timer(requester.clone(), id, false);
                (Outcome::Ok, message)
            }
        }
    }

    /// The window comes forward so the user can see the countdown and cancel it.
    fn show_countdown(&self, pending: &Pending) {
        self.emit_sleep(&Self::sleep_notice(pending, true));
        if let Err(err) = crate::core::shell::show_main(&self.inner.app) {
            tracing::warn!(error = %err, "could not show the window for the sleep countdown");
        }
    }

    fn hide_countdown(&self, requester: &Requester) {
        self.emit_sleep(&SleepNotice {
            active: false,
            deadline_at: 0,
            total_secs: COUNTDOWN_SECS,
            rule_name: requester.rule_name().to_owned(),
            origin: requester.origin(),
        });
    }

    fn notify(&self, title: &str, message: &str) {
        let notice = Notice { title: title.to_owned(), message: message.to_owned() };
        if let Err(err) = self.inner.app.emit(NOTICE_EVENT, notice) {
            tracing::warn!(error = %err, "could not emit automation-notice");
        }
    }

    /// Follows sleep request `id` until the PC sleeps or it is cancelled.
    fn spawn_sleep_timer(&self, requester: Requester, id: u64, mut counting: bool) {
        let automation = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(if counting { COUNTDOWN_TICK } else { WAIT_TICK }).await;
                let busy = automation.inner.busy.current();
                let tick = automation.countdown().tick(id, unix_now(), !busy.is_empty());
                match tick {
                    Tick::Wait => {}
                    Tick::Gone => break,
                    Tick::Started(pending) => {
                        if let Some(rule) = requester.rule()
                            && !automation.still_enabled(&rule.id).await
                        {
                            automation.cancel_countdown();
                            automation.log_line(Some(rule), "Uyku", Outcome::Skipped, "Kural bu arada kapatıldı; sistem uyutulmadı").await;
                            break;
                        }
                        counting = true;
                        automation.show_countdown(&pending);
                        let message = format!("Süren işler bitti; {COUNTDOWN_SECS} sn geri sayım başladı");
                        automation.log_line(requester.rule(), &requester.event("Uyku"), Outcome::Ok, &message).await;
                    }
                    Tick::Postponed => {
                        counting = false;
                        automation.hide_countdown(&requester);
                        let message = postponed(&busy);
                        if let Some(rule) = requester.rule() {
                            automation.notify(&rule.name, &message);
                        }
                        automation.log_line(requester.rule(), &requester.event("Uyku"), Outcome::Ok, &message).await;
                    }
                    Tick::Fire => {
                        automation.hide_countdown(&requester);
                        automation.log_line(requester.rule(), &requester.event("Uyku geri sayımı bitti"), Outcome::Ok, "Sistem uyutuluyor").await;
                        if let Err(err) = blocking(power::suspend).await {
                            automation.log_line(requester.rule(), &requester.event("Uyku"), Outcome::Failed, &err.to_string()).await;
                        }
                        break;
                    }
                }
            }
        });
    }

    /// Whether the rule is still there and on. Unreadable rules count as
    /// off: rather stay awake than sleep against the user's will.
    async fn still_enabled(&self, rule_id: &str) -> bool {
        self.rules().await.is_ok_and(|rules| rules.iter().any(|r| r.id == rule_id && r.enabled))
    }

    fn countdown_runs(&self) -> bool {
        self.countdown().current().is_some()
    }

    /// Cancels a sleep request, counting or waiting; `true` = there was one.
    fn cancel_countdown(&self) -> bool {
        let pending = {
            let mut countdown = self.countdown();
            let pending = countdown.current().cloned();
            if !countdown.cancel() {
                return false;
            }
            pending
        };
        if let Some(pending) = pending {
            self.emit_sleep(&Self::sleep_notice(&pending, false));
        }
        true
    }

    /// The user cancels the countdown.
    pub async fn cancel_sleep(&self) -> AppResult<bool> {
        let cancelled = self.cancel_countdown();
        if cancelled {
            self.log_line(None, "Uyku geri sayımı", Outcome::Ok, "Kullanıcı uykuyu iptal etti").await;
        }
        Ok(cancelled)
    }

    async fn log_line(&self, rule: Option<&RuleRef>, event: &str, outcome: Outcome, message: &str) {
        let (rule_id, rule_name) = rule.map(|r| ((!r.id.is_empty()).then(|| r.id.clone()), r.name.clone())).unzip();
        let rule_id = rule_id.flatten();
        let (event, message) = (event.to_owned(), message.to_owned());
        let result = self
            .inner
            .db
            .run(move |c| {
                let log = NewLog { rule_id: rule_id.as_deref(), rule_name: rule_name.as_deref(), event: &event, outcome, message: &message };
                repo::add_log(c, &log, unix_now())
            })
            .await;
        if let Err(err) = result {
            tracing::warn!(error = %err, "could not write the automation log");
        }
        self.changed();
    }

    // ── Status and test ──────────────────────────────────────────────────

    /// What the engine is doing: the power plan, the rules in force, a countdown.
    pub async fn status(&self) -> AppResult<EngineStatus> {
        let power_plan = blocking(|| Ok(power::active_plan().ok())).await?;
        // Game mode's rules are not rows of the rule list.
        let active_rule_ids = self.holds().active_rules().into_iter().filter(|id| !game_mode::is_virtual(id)).collect();
        let sleep = self.countdown().current().map(|p| Self::sleep_notice(p, true));
        Ok(EngineStatus { power_plan, active_rule_ids, sleep })
    }

    /// "Test": checks what the rule would do on this PC without doing any of
    /// it, shows a preview notice and writes a dry-run history line.
    pub async fn test_rule(&self, id: String) -> AppResult<DryRun> {
        let rule = self.rules().await?.into_iter().find(|r| r.id == id).ok_or_else(|| AppError::NotFound("Kural".into()))?;
        let action = rule.action.clone();
        let probe = blocking(move || Ok(probe_for(&action))).await?;
        let run = dry_run::describe(&rule, &probe);
        let first_problem = run.lines.iter().find(|l| !l.ok).map(|l| l.text.clone());
        let message = first_problem.clone().unwrap_or_else(|| "Kural bu bilgisayarda çalışır; hiçbir şey değiştirilmedi".into());
        self.notify(&format!("Test: {}", rule.name), &message);
        let rule_ref = RuleRef { id: rule.id.clone(), name: rule.name.clone() };
        let outcome = if run.ok { Outcome::Ok } else { Outcome::Failed };
        self.log_line(Some(&rule_ref), "Test (kuru çalıştırma)", outcome, &message).await;
        Ok(run)
    }

    async fn revert(&self, effect: Effect) -> AppResult<String> {
        match effect {
            Effect::PauseDownloads => {
                self.torrents(TorrentAutomationCommand::ResumeAll);
                Ok("Otomasyonun duraklattığı indirmeler sürdürüldü".into())
            }
            Effect::LimitDownloads => {
                self.torrents(TorrentAutomationCommand::SetTempDownloadLimit(None));
                Ok("Kayıtlı indirme hız sınırı geri geldi".into())
            }
            Effect::PowerPlan => self.restore_power().await.map(|restored| {
                if restored { "Önceki güç planı geri yüklendi".into() } else { "Güç planı zaten önceki halindeydi".into() }
            }),
            Effect::NetworkDpi => {
                self.dpi(NetworkDpiCommand::Restore);
                Ok("DPI motorunun önceki durumuna dönmesi istendi".into())
            }
            Effect::FanProfile => {
                self.fans(FanCommand::Restore);
                Ok("Fanların kendi profiline dönmesi istendi".into())
            }
        }
    }

    fn torrents(&self, command: TorrentAutomationCommand) {
        self.inner.bus.publish(DomainEvent::TorrentAutomation { command });
    }

    fn dpi(&self, command: NetworkDpiCommand) {
        self.inner.bus.publish(DomainEvent::NetworkDpiAutomation { command });
    }

    fn fans(&self, command: FanCommand) {
        self.inner.bus.publish(DomainEvent::HardwareFanAutomation { command });
    }

    // ── Game mode (Step 16.16) ───────────────────────────────────────────

    /// What game mode is doing now (every window asks this when it opens).
    pub async fn game_mode_view(&self) -> AppResult<GameModeView> {
        let settings = self.game_mode_settings().await;
        let cached = *self.inner.high_performance.lock().unwrap_or_else(PoisonError::into_inner);
        let high_performance_available = match cached {
            Some(known) => known,
            None => self.high_performance_available().await,
        };
        Ok(self.game_mode().view(settings, high_performance_available))
    }

    /// The user's switch (tray, title bar, palette, Settings). No notice: a
    /// failed part shows as a dot and a history line.
    pub async fn set_game_mode(&self, on: bool) -> AppResult<GameModeView> {
        {
            let _turn = self.inner.steps_turn.lock().await;
            let change = self.game_mode().turn(on);
            if let Some(change) = change {
                self.carry_out(change, if on { "Oyun modu açıldı (elle)" } else { "Oyun modu kapandı (elle)" }).await;
            }
        }
        self.game_mode_view().await
    }

    /// Stores the settings. While game mode is on they take effect the next time it comes on.
    pub async fn save_game_mode(&self, settings: GameModeSettings) -> AppResult<GameModeView> {
        let settings = game_mode::validated(settings)?;
        let json = serde_json::to_string(&settings).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        self.inner.db.run(move |c| repo::set_state(c, game_mode::SETTINGS_KEY, &json)).await?;
        *self.inner.game_mode_settings.lock().unwrap_or_else(PoisonError::into_inner) = Some(settings);
        let view = self.game_mode_view().await?;
        self.emit_game_mode(&view);
        Ok(view)
    }

    async fn game_mode_settings(&self) -> GameModeSettings {
        if let Some(settings) = self.inner.game_mode_settings.lock().unwrap_or_else(PoisonError::into_inner).clone() {
            return settings;
        }
        let settings = match self.inner.db.run(|c| repo::state(c, game_mode::SETTINGS_KEY)).await {
            Ok(None) => GameModeSettings::default(),
            Ok(Some(raw)) => game_mode::parse_stored(&raw).unwrap_or_else(|| {
                tracing::warn!("unreadable game mode settings: the defaults are used");
                GameModeSettings::default()
            }),
            Err(err) => {
                tracing::warn!(error = %err, "could not read the game mode settings");
                return GameModeSettings::default();
            }
        };
        *self.inner.game_mode_settings.lock().unwrap_or_else(PoisonError::into_inner) = Some(settings.clone());
        settings
    }

    /// Asks `powercfg` (no admin). Unknown (it failed): assumed there, so a real failure shows as one.
    async fn high_performance_available(&self) -> bool {
        match blocking(|| power::exists(PowerPlan::HighPerformance.guid())).await {
            Ok(exists) => {
                *self.inner.high_performance.lock().unwrap_or_else(PoisonError::into_inner) = Some(exists);
                exists
            }
            Err(err) => {
                tracing::warn!(error = %err, "could not look for the High Performance plan");
                true
            }
        }
    }

    /// Turns game mode on (its virtual rules go through the engine like a
    /// game's launch) or off (game mode's holds are released; what nobody else
    /// holds is undone). The caller holds `steps_turn`.
    async fn carry_out(&self, change: Change, event: &str) {
        let me = RuleRef { id: game_mode::LOG_ID.into(), name: game_mode::LOG_NAME.into() };
        let mut done = Vec::new();
        match change {
            Change::Start(source) => {
                let settings = self.game_mode_settings().await;
                let available = !settings.high_performance || self.high_performance_available().await;
                let (rules, left) = game_mode::rules(&settings, available);
                let steps = engine::plan(&Happened::Launched { game_id: game_mode::HOLDER.into() }, &rules, &mut self.holds());
                for step in steps {
                    done.push(self.run(step, event).await);
                }
                let outcomes: Vec<(String, Outcome)> = done.iter().filter_map(|d| d.rule.as_ref().map(|r| (r.id.clone(), d.outcome))).collect();
                if left.iter().any(|r| r.part == Part::Power && r.outcome == PartOutcome::Skipped) {
                    let message = "Bu bilgisayarda Yüksek Performans güç planı yok; güç planına dokunulmadı".into();
                    done.push(Done { rule: None, outcome: Outcome::Skipped, message });
                }
                let in_force = self.holds().active_rules();
                self.game_mode().started(source, unix_now(), game_mode::results(&left, &outcomes, &in_force));
            }
            Change::End => {
                let steps = engine::plan(&Happened::Ended { game_id: game_mode::HOLDER.into(), exited: false }, &[], &mut self.holds());
                for step in steps {
                    done.push(self.run(step, event).await);
                }
                self.game_mode().ended();
            }
        }
        if done.is_empty() {
            let message = if matches!(change, Change::End) { "Geri alınacak bir şey kalmadı" } else { "Değiştirilecek bir şey seçili değil" };
            done.push(Done { rule: None, outcome: Outcome::Ok, message: message.into() });
        }
        // Every line of game mode is under its own name, never one of its virtual rules.
        for d in &mut done {
            d.rule = Some(me.clone());
        }
        self.write_logs(done, event).await;
        match self.game_mode_view().await {
            Ok(view) => self.emit_game_mode(&view),
            Err(err) => tracing::warn!(error = %err, "could not read the game mode view"),
        }
    }

    fn emit_game_mode(&self, view: &GameModeView) {
        if let Err(err) = self.inner.app.emit(GAME_MODE_EVENT, view) {
            tracing::warn!(error = %err, "could not emit game-mode");
        }
    }

    // ── Power plan ───────────────────────────────────────────────────────

    /// Remembers the active plan (in the database, so a crash cannot lose
    /// it), then switches. Already active: nothing to undo later.
    async fn switch_power(&self, plan: PowerPlan) -> AppResult<String> {
        let target = plan.guid();
        let current = blocking(power::active).await?;
        if current.eq_ignore_ascii_case(target) {
            return Ok(format!("{} güç planı zaten etkin", plan.label()));
        }
        if !blocking(move || power::exists(target)).await? {
            return Err(AppError::NotFound(format!("Bu bilgisayarda {} güç planı", plan.label())));
        }
        // An older saved plan (from a crash that was not yet undone) wins: it is the user's own.
        self.inner
            .db
            .run(move |c| match repo::state(c, POWER_RESTORE)? {
                Some(_) => Ok(()),
                None => repo::set_state(c, POWER_RESTORE, &current),
            })
            .await?;
        blocking(move || power::set_active(target)).await?;
        Ok(format!("Güç planı: {}", plan.label()))
    }

    /// Puts back the plan saved before a game switched it. `false` = nothing saved.
    async fn restore_power(&self) -> AppResult<bool> {
        let Some(saved) = self.inner.db.run(|c| repo::state(c, POWER_RESTORE)).await? else { return Ok(false) };
        let guid = saved.clone();
        blocking(move || power::set_active(&guid)).await?;
        self.inner.db.run(|c| repo::clear_state(c, POWER_RESTORE)).await?;
        Ok(true)
    }

    /// At start-up: a plan left switched by a crash (or a closed app) goes back.
    pub fn restore_after_crash(&self) {
        let automation = self.clone();
        tauri::async_runtime::spawn(async move {
            match automation.restore_power().await {
                Ok(false) => {}
                Ok(true) => {
                    let log = NewLog {
                        rule_id: None,
                        rule_name: None,
                        event: "Uygulama açıldı",
                        outcome: Outcome::Ok,
                        message: "Önceki oturumdan kalan güç planı geri yüklendi",
                    };
                    if let Err(err) = automation.inner.db.run(move |c| repo::add_log(c, &log, unix_now())).await {
                        tracing::warn!(error = %err, "could not log the power plan restore");
                    }
                    automation.changed();
                }
                Err(err) => tracing::warn!(error = %err, "could not restore the power plan"),
            }
        });
    }

    /// When the app exits while a game still holds a power plan: put it back
    /// now. Blocking (runs once on `RunEvent::Exit`).
    pub fn shutdown(&self) {
        let saved = self.inner.db.run_blocking(|c| repo::state(c, POWER_RESTORE));
        let Ok(Some(guid)) = saved else { return };
        match power::set_active(&guid) {
            Ok(()) => {
                if let Err(err) = self.inner.db.run_blocking(|c| repo::clear_state(c, POWER_RESTORE)) {
                    tracing::warn!(error = %err, "could not clear the saved power plan");
                }
                tracing::info!("power plan restored at exit");
            }
            Err(err) => tracing::warn!(error = %err, "could not restore the power plan at exit"),
        }
    }
}

/// Why the PC does not go to sleep yet, for the notice and the history.
fn postponed(busy: &[BusyItem]) -> String {
    let what = match busy {
        [] => "bir iş sürüyor".to_owned(),
        [only] => reason(only),
        [first, rest @ ..] => format!("{} ve {} iş daha sürüyor", reason(first), rest.len()),
    };
    format!("Uyku ertelendi: {what}. Bitince {COUNTDOWN_SECS} saniyelik geri sayım başlar.")
}

fn reason(item: &BusyItem) -> String {
    let title = &item.title;
    match item.kind {
        BusyKind::Game => format!("{title} açık"),
        BusyKind::Install | BusyKind::SetupWizard => format!("{title} kuruluyor"),
        BusyKind::GameMove => format!("{title} taşınıyor"),
        BusyKind::GameRemoval => format!("{title} siliniyor"),
        BusyKind::Uninstaller => format!("{title} kaldırılıyor"),
        BusyKind::SaveRestore => format!("{title} kayıtları geri yükleniyor"),
        BusyKind::SaveBackup => format!("{title} kayıtları yedekleniyor"),
        BusyKind::Download => format!("{title} iniyor"),
        BusyKind::Watching | BusyKind::WatchingDownload => format!("{title} izleniyor"),
    }
}

/// Facts about this PC a rule's preview needs (cheap, read-only).
fn probe_for(action: &Action) -> Probe {
    let power_plan_available = match action {
        Action::PowerPlan { plan } => power::exists(plan.guid()).ok(),
        _ => None,
    };
    let running = if dry_run::needs_processes(action) { focus::running().0.into_iter().map(|p| p.name).collect() } else { Vec::new() };
    Probe { power_plan_available, running }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: BusyKind, title: &str) -> BusyItem {
        BusyItem { kind, title: title.into() }
    }

    #[test]
    fn a_postponed_sleep_says_what_it_waits_for() {
        let one = postponed(&[item(BusyKind::Install, "Hades II")]);
        assert_eq!(one, "Uyku ertelendi: Hades II kuruluyor. Bitince 60 saniyelik geri sayım başlar.");
        let more = postponed(&[item(BusyKind::Game, "Celeste"), item(BusyKind::SaveBackup, "Hades"), item(BusyKind::GameMove, "Tunic")]);
        assert!(more.contains("Celeste açık ve 2 iş daha sürüyor"), "{more}");
    }
}
