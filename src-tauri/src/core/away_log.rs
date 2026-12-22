//! "While you were away" (0.2.4): the events `main`'s page turns into notices,
//! kept while there is no `main` (asleep, `main_sleep`, or not built yet after
//! a start in the tray) so that the next page can say what happened. Rust keeps
//! them as they came and never reads them.
//!
//! # Interface
//! - [`keep`] — a module names, at `init`, an event its notices come from and
//!   how much of it counts ([`Keep`]). `core` knows no module's events.
//! - [`open`] — `main_sleep` calls it as `main` goes, `appearance` when the app
//!   starts in the tray (every module has had its `init` by then): from then on
//!   those events are kept, at most [`LIMIT`], the oldest going first.
//! - [`close`] — keeping stops and what was kept goes.
//! - Command `take_missed_events` (`main` only): what was kept, oldest first;
//!   keeping stops.

use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, EventId, Listener, Manager, State};

use super::error::AppResult;

/// More than a page would ever sum up: past it the oldest go.
const LIMIT: usize = 200;

/// How much of an event counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// Each one says something of its own (a rule's notice, a finished download).
    Every,
    /// Only the latest per value of this payload field (a backup's last phase per game).
    LatestBy(&'static str),
}

/// One kept event, as the page would have heard it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Missed {
    event: &'static str,
    payload: Value,
}

#[derive(Debug, Default)]
struct Kept(Vec<Missed>);

impl Kept {
    fn add(&mut self, event: &'static str, keep: Keep, payload: Value) {
        if let Keep::LatestBy(field) = keep
            && let Some(key) = payload.get(field).cloned()
        {
            self.0.retain(|m| m.event != event || m.payload.get(field) != Some(&key));
        }
        if self.0.len() >= LIMIT {
            self.0.remove(0);
        }
        self.0.push(Missed { event, payload });
    }
}

/// Managed before `setup` runs (`lib.rs`): modules call [`keep`] in their `init`.
#[derive(Default)]
pub struct AwayLog {
    wanted: Mutex<Vec<(&'static str, Keep)>>,
    listening: Mutex<Vec<EventId>>,
    kept: Mutex<Kept>,
}

impl AwayLog {
    fn wanted(&self) -> MutexGuard<'_, Vec<(&'static str, Keep)>> {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn listening(&self) -> MutexGuard<'_, Vec<EventId>> {
        self.listening.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn keep(app: &AppHandle, event: &'static str, how: Keep) {
    if let Some(log) = app.try_state::<AwayLog>() {
        log.wanted().push((event, how));
    }
}

/// `main` goes, or was not built at the start: the events named with [`keep`] are kept until somebody takes them.
pub fn open(app: &AppHandle) {
    let Some(log) = app.try_state::<AwayLog>() else { return };
    let mut listening = log.listening();
    if !listening.is_empty() {
        // Still open from a page that never asked: what it kept stays.
        return;
    }
    let wanted = log.wanted().clone();
    for (event, how) in wanted {
        let handle = app.clone();
        listening.push(app.listen_any(event, move |heard| {
            // A payload that does not read still says that it happened.
            let payload = serde_json::from_str(heard.payload()).unwrap_or(Value::Null);
            if let Some(log) = handle.try_state::<AwayLog>() {
                log.kept().add(event, how, payload);
            }
        }));
    }
}

/// Keeping stops; what was kept is handed back, oldest first.
fn stop(app: &AppHandle, log: &AwayLog) -> Vec<Missed> {
    for id in log.listening().drain(..) {
        app.unlisten(id);
    }
    std::mem::take(&mut log.kept().0)
}

/// Keeping stops and what was kept goes (`main` did not go after all).
pub fn close(app: &AppHandle) {
    if let Some(log) = app.try_state::<AwayLog>() {
        stop(app, &log);
    }
}

/// What happened while there was no `main`, oldest first; keeping stops.
/// Nothing after an ordinary start.
#[tauri::command]
pub fn take_missed_events(app: AppHandle, log: State<'_, AwayLog>) -> AppResult<Vec<Missed>> {
    let missed = stop(&app, &log);
    tracing::info!(count = missed.len(), "events missed without a main window handed over");
    Ok(missed)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SYNC: &str = "vanta://cloud-sync";
    const RULE: &str = "vanta://automation-notice";

    #[test]
    fn the_latest_per_subject_replaces_the_one_before_and_goes_last() {
        let mut kept = Kept::default();
        let by_game = Keep::LatestBy("gameId");
        kept.add(SYNC, by_game, json!({ "gameId": "a", "phase": "uploading" }));
        kept.add(RULE, Keep::Every, json!({ "title": "r" }));
        kept.add(SYNC, by_game, json!({ "gameId": "b", "phase": "done" }));
        kept.add(SYNC, by_game, json!({ "gameId": "a", "phase": "done" }));
        let got: Vec<_> = kept.0.iter().map(|m| (m.event, m.payload.get("gameId").cloned())).collect();
        assert_eq!(got, vec![(RULE, None), (SYNC, Some(json!("b"))), (SYNC, Some(json!("a")))]);
        assert_eq!(kept.0.last().map(|m| m.payload["phase"].clone()), Some(json!("done")));
    }

    #[test]
    fn every_one_is_kept_and_a_payload_without_the_field_is_not_replaced() {
        let mut kept = Kept::default();
        kept.add(RULE, Keep::Every, json!({ "title": "r" }));
        kept.add(RULE, Keep::Every, json!({ "title": "r" }));
        kept.add(SYNC, Keep::LatestBy("gameId"), Value::Null);
        kept.add(SYNC, Keep::LatestBy("gameId"), Value::Null);
        assert_eq!(kept.0.len(), 4);
    }

    #[test]
    fn past_the_limit_the_oldest_go() {
        let mut kept = Kept::default();
        for n in 0..=LIMIT {
            kept.add(RULE, Keep::Every, json!(n));
        }
        assert_eq!(kept.0.len(), LIMIT);
        assert_eq!(kept.0.first().map(|m| m.payload.clone()), Some(json!(1)));
        assert_eq!(kept.0.last().map(|m| m.payload.clone()), Some(json!(LIMIT)));
    }
}
