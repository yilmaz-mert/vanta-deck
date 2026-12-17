//! Which games are being backed up or restored, what waits, and how far
//! "back up all" is.
//!
//! # Interface
//! - [`Jobs::begin_backup`] / [`Jobs::begin_restore`] take a game's lock: one
//!   job per game, released when the [`JobGuard`] drops, however the job ends.
//! - [`Jobs::wait`] lists a closed game whose automatic backup waits a moment.
//! - [`Jobs::begin_bulk`] takes the single "back up all" slot.
//! - [`Jobs::cancel_backup`] / [`Jobs::cancel_all_backups`] stop backups.
//!
//! A job's `CancelToken` is registered together with the job, under one lock,
//! and a waiting backup keeps its token when it starts. A cancel therefore
//! always meets the backup it was meant for: one still waiting, one at work,
//! or one starting in this very moment. Restores have no token: half restored
//! saves would be worse than a restore that finishes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::cancel::CancelToken;
use super::model::{BulkProgress, GameRef};
use crate::core::busy::{BusyItem, BusyKind};
use crate::core::error::{AppError, AppResult};

enum Kind {
    Backup(CancelToken),
    Restore,
}

impl Kind {
    fn cancel(&self) -> Option<&CancelToken> {
        match self {
            Self::Backup(cancel) => Some(cancel),
            Self::Restore => None,
        }
    }
}

struct Job {
    title: String,
    kind: Kind,
}

struct Queued {
    ticket: u64,
    game: GameRef,
    cancel: CancelToken,
}

struct Bulk {
    cancel: CancelToken,
    progress: BulkProgress,
}

#[derive(Default)]
struct State {
    running: HashMap<String, Job>,
    waiting: Vec<Queued>,
    bulk: Option<Bulk>,
    next_ticket: u64,
}

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone, Default)]
pub struct Jobs(Arc<Mutex<State>>);

/// Releases the game's lock.
pub struct JobGuard {
    jobs: Jobs,
    id: String,
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        self.jobs.state().running.remove(&self.id);
    }
}

/// A backup that waits; on the list until dropped.
pub struct Waiting {
    jobs: Jobs,
    ticket: u64,
    pub cancel: CancelToken,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.jobs.state().waiting.retain(|q| q.ticket != self.ticket);
    }
}

/// "Back up all" at work; the slot is free again when dropped.
pub struct BulkRun {
    jobs: Jobs,
    pub cancel: CancelToken,
}

impl BulkRun {
    /// How many games are done.
    pub fn at(&self, done: usize) {
        if let Some(bulk) = &mut self.jobs.state().bulk {
            bulk.progress.done = count(done);
        }
    }
}

impl Drop for BulkRun {
    fn drop(&mut self) {
        self.jobs.state().bulk = None;
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// `true` when there was anything to stop.
fn stop<'a>(tokens: impl Iterator<Item = &'a CancelToken>) -> bool {
    tokens.map(CancelToken::cancel).count() > 0
}

impl Jobs {
    fn state(&self) -> MutexGuard<'_, State> {
        // Every change is one statement: a poisoned lock is consistent.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, game: &GameRef, kind: Kind) -> AppResult<JobGuard> {
        let mut state = self.state();
        if state.running.contains_key(&game.id) {
            return Err(AppError::Conflict("Bu oyun için bir yedekleme ya da geri yükleme zaten sürüyor".into()));
        }
        state.running.insert(game.id.clone(), Job { title: game.title.clone(), kind });
        Ok(JobGuard { jobs: self.clone(), id: game.id.clone() })
    }

    pub fn begin_backup(&self, game: &GameRef, cancel: &CancelToken) -> AppResult<JobGuard> {
        self.begin(game, Kind::Backup(cancel.clone()))
    }

    pub fn begin_restore(&self, game: &GameRef) -> AppResult<JobGuard> {
        self.begin(game, Kind::Restore)
    }

    pub fn wait(&self, game: &GameRef) -> Waiting {
        let cancel = CancelToken::default();
        let mut state = self.state();
        state.next_ticket += 1;
        let ticket = state.next_ticket;
        state.waiting.push(Queued { ticket, game: game.clone(), cancel: cancel.clone() });
        Waiting { jobs: self.clone(), ticket, cancel }
    }

    pub fn begin_bulk(&self, total: usize) -> AppResult<BulkRun> {
        let mut state = self.state();
        if state.bulk.is_some() {
            return Err(AppError::Conflict("Toplu yedekleme zaten sürüyor".into()));
        }
        let cancel = CancelToken::default();
        state.bulk = Some(Bulk { cancel: cancel.clone(), progress: BulkProgress { done: 0, total: count(total) } });
        Ok(BulkRun { jobs: self.clone(), cancel })
    }

    /// Stops the game's backup, running or waiting. `false`: there is none
    /// (it just finished, or a restore has the game).
    pub fn cancel_backup(&self, game_id: &str) -> bool {
        let state = self.state();
        let running = state.running.get(game_id).and_then(|job| job.kind.cancel());
        let waiting = state.waiting.iter().filter(|q| q.game.id == game_id).map(|q| &q.cancel);
        stop(running.into_iter().chain(waiting))
    }

    /// Stops "back up all" and every other backup, running or waiting.
    pub fn cancel_all_backups(&self) -> bool {
        let state = self.state();
        let bulk = state.bulk.iter().map(|bulk| &bulk.cancel);
        let running = state.running.values().filter_map(|job| job.kind.cancel());
        let waiting = state.waiting.iter().map(|q| &q.cancel);
        stop(bulk.chain(running).chain(waiting))
    }

    pub fn has(&self, game_id: &str) -> bool {
        self.state().running.contains_key(game_id)
    }

    /// Ids of the games with a job at work, sorted.
    pub fn active(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.state().running.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// Ids of the games whose backup waits, sorted. One that starts is in both
    /// lists for a moment, never in neither.
    pub fn waiting(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.state().waiting.iter().map(|q| q.game.id.clone()).collect();
        ids.sort();
        ids.dedup();
        ids
    }

    pub fn bulk(&self) -> Option<BulkProgress> {
        self.state().bulk.as_ref().map(|bulk| bulk.progress)
    }

    /// The games at work or waiting for it.
    pub fn game_ids(&self) -> Vec<String> {
        let state = self.state();
        state.running.keys().cloned().chain(state.waiting.iter().map(|q| q.game.id.clone())).collect()
    }

    /// What cloud save is in the middle of (`core::busy`).
    pub fn busy(&self) -> Vec<BusyItem> {
        let state = self.state();
        let running = state.running.values().map(|job| BusyItem {
            kind: match job.kind {
                Kind::Backup(_) => BusyKind::SaveBackup,
                Kind::Restore => BusyKind::SaveRestore,
            },
            title: job.title.clone(),
        });
        let queued = state
            .waiting
            .iter()
            .filter(|q| !state.running.contains_key(&q.game.id))
            .map(|q| BusyItem { kind: BusyKind::SaveBackup, title: q.game.title.clone() });
        running.chain(queued).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: &str) -> GameRef {
        GameRef { id: id.into(), title: id.to_uppercase(), install_dir: String::new() }
    }

    #[test]
    fn one_job_per_game_and_the_lock_goes_with_its_guard() -> AppResult<()> {
        let jobs = Jobs::default();
        let first = jobs.begin_backup(&game("a"), &CancelToken::default())?;
        assert!(matches!(jobs.begin_restore(&game("a")), Err(AppError::Conflict(_))));
        let _other = jobs.begin_restore(&game("b"))?;
        assert_eq!(jobs.active(), ["a", "b"]);
        drop(first);
        assert_eq!(jobs.active(), ["b"]);
        assert!(jobs.begin_restore(&game("a")).is_ok());
        Ok(())
    }

    #[test]
    fn a_cancel_meets_only_the_backup_it_names() -> AppResult<()> {
        let jobs = Jobs::default();
        let (a, b) = (CancelToken::default(), CancelToken::default());
        let _a = jobs.begin_backup(&game("a"), &a)?;
        let _b = jobs.begin_backup(&game("b"), &b)?;
        assert!(jobs.cancel_backup("a"));
        assert!(a.is_cancelled() && !b.is_cancelled());
        assert!(!jobs.cancel_backup("gone"));
        Ok(())
    }

    #[test]
    fn a_restore_is_never_cancelled() -> AppResult<()> {
        let jobs = Jobs::default();
        let _r = jobs.begin_restore(&game("a"))?;
        assert!(!jobs.cancel_backup("a") && !jobs.cancel_all_backups());
        Ok(())
    }

    /// Cancelled between the end of the wait and the start of the job.
    #[test]
    fn a_waiting_backup_takes_its_cancel_along_when_it_starts() -> AppResult<()> {
        let jobs = Jobs::default();
        let waiting = jobs.wait(&game("a"));
        assert!(jobs.cancel_backup("a"));
        let _job = jobs.begin_backup(&game("a"), &waiting.cancel)?;
        assert!(matches!(waiting.cancel.check(), Err(AppError::Cancelled)));
        // The next exit of the same game is a new backup.
        drop(waiting);
        assert!(!jobs.wait(&game("a")).cancel.is_cancelled());
        Ok(())
    }

    /// "Stop all" lands between two games of the run: the next one must not start.
    #[test]
    fn stopping_all_reaches_the_game_that_starts_next() -> AppResult<()> {
        let jobs = Jobs::default();
        let run = jobs.begin_bulk(3)?;
        drop(jobs.begin_backup(&game("a"), &run.cancel.child())?);
        run.at(1);
        assert_eq!(jobs.bulk(), Some(BulkProgress { done: 1, total: 3 }));
        assert!(jobs.cancel_all_backups());
        let next = run.cancel.child();
        let _second = jobs.begin_backup(&game("b"), &next)?;
        assert!(next.is_cancelled());
        Ok(())
    }

    #[test]
    fn cancelling_one_game_lets_the_bulk_run_go_on() -> AppResult<()> {
        let jobs = Jobs::default();
        let run = jobs.begin_bulk(2)?;
        assert!(matches!(jobs.begin_bulk(1), Err(AppError::Conflict(_))), "one run at a time");
        let first = run.cancel.child();
        let _job = jobs.begin_backup(&game("a"), &first)?;
        assert!(jobs.cancel_backup("a"));
        assert!(first.is_cancelled() && !run.cancel.is_cancelled() && !run.cancel.child().is_cancelled());
        drop(run);
        assert_eq!(jobs.bulk(), None);
        assert!(jobs.begin_bulk(1).is_ok());
        Ok(())
    }

    #[test]
    fn stopping_all_reaches_waiting_and_single_backups_too() -> AppResult<()> {
        let jobs = Jobs::default();
        let waiting = jobs.wait(&game("w"));
        let single = CancelToken::default();
        let _single = jobs.begin_backup(&game("s"), &single)?;
        assert!(jobs.cancel_all_backups());
        assert!(waiting.cancel.is_cancelled() && single.is_cancelled());
        Ok(())
    }

    #[test]
    fn busy_names_running_and_waiting_games_once() -> AppResult<()> {
        let jobs = Jobs::default();
        let _waiting = jobs.wait(&game("a"));
        let _again = jobs.wait(&game("b"));
        let _job = jobs.begin_backup(&game("a"), &CancelToken::default())?;
        let mut titles: Vec<String> = jobs.busy().into_iter().map(|b| b.title).collect();
        titles.sort();
        assert_eq!(titles, ["A", "B"]);
        Ok(())
    }

    /// The window drops a job that is in neither list.
    #[test]
    fn a_waiting_backup_is_listed_until_it_is_over() -> AppResult<()> {
        let jobs = Jobs::default();
        let (waiting, again) = (jobs.wait(&game("b")), jobs.wait(&game("b")));
        let _other = jobs.wait(&game("a"));
        assert_eq!(jobs.waiting(), ["a", "b"]);
        assert!(jobs.active().is_empty());
        let job = jobs.begin_backup(&game("b"), &waiting.cancel)?;
        assert_eq!((jobs.active(), jobs.waiting()), (vec!["b".to_owned()], vec!["a".to_owned(), "b".to_owned()]));
        drop((job, waiting, again));
        assert_eq!(jobs.waiting(), ["a"]);
        Ok(())
    }
}
