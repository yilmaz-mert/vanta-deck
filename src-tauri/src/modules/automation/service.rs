//! Orchestration of the automation module: listens to the event bus, runs
//! the steps `engine::plan` decides, records the history and keeps the power
//! plan restorable across a crash.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Emitter};
use tokio::sync::broadcast::error::RecvError;

use super::engine::{self, Happened, Holds, RuleRef, Step};
use super::model::{self, Action, Effect, LogEntry, MAX_RULES, Notice, Outcome, PowerPlan, Rule, RuleInput, Template, format_rate};
use super::power;
use super::repo::{self, NewLog, POWER_RESTORE};
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::{DomainEvent, EventBus, TorrentAutomationCommand};

/// Rules or the history changed; every window reloads them.
pub const CHANGED_EVENT: &str = "vanta://automation-changed";
/// A "notify" rule fired: `Notice` to every window.
pub const NOTICE_EVENT: &str = "vanta://automation-notice";

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct Automation {
    inner: Arc<Inner>,
}

struct Inner {
    app: AppHandle,
    db: Db,
    bus: EventBus,
    holds: Mutex<Holds>,
}

/// One step's history line.
struct Done {
    rule: Option<RuleRef>,
    outcome: Outcome,
    message: String,
}

impl Automation {
    pub fn new(app: AppHandle, db: Db, bus: EventBus) -> Self {
        Self { inner: Arc::new(Inner { app, db, bus, holds: Mutex::new(Holds::default()) }) }
    }

    fn holds(&self) -> MutexGuard<'_, Holds> {
        self.inner.holds.lock().unwrap_or_else(PoisonError::into_inner)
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

    pub async fn add_template(&self, template: Template) -> AppResult<Rule> {
        self.add_rule(template.input()).await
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
        let Some((happened, label)) = self.happened(event).await else { return };
        let rules = match self.rules().await {
            Ok(rules) => rules,
            Err(err) => {
                tracing::warn!(error = %err, "could not read automation rules");
                return;
            }
        };
        let steps = engine::plan(&happened, &rules, &mut self.holds());
        if steps.is_empty() {
            return;
        }
        let mut done = Vec::with_capacity(steps.len());
        for step in steps {
            done.push(self.run(step, &label).await);
        }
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
            DomainEvent::DownloadRequested { .. } | DomainEvent::TorrentAutomation { .. } => return None,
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
                let notice = Notice { title: rule.name.clone(), message: label.to_owned() };
                if let Err(err) = self.inner.app.emit(NOTICE_EVENT, notice) {
                    tracing::warn!(error = %err, "could not emit automation-notice");
                }
                Done { rule: Some(rule), outcome: Outcome::Ok, message: "Bildirim gösterildi".into() }
            }
            Step::Skip { rule, reason } => Done { rule: Some(rule), outcome: Outcome::Skipped, message: reason.into() },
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
            Action::Notify | Action::FanProfile { .. } | Action::DpiProfile { .. } => Ok(String::new()),
        }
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
        }
    }

    fn torrents(&self, command: TorrentAutomationCommand) {
        self.inner.bus.publish(DomainEvent::TorrentAutomation { command });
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

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}
