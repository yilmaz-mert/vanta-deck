//! Asking the library about a game that was put on the disk outside the "Kur
//! ve unut" chain: an install the user started, or a ready game in its place.
//!
//! # Interface
//! - [`after_run`]: whether an ended run is asked about. Pure.
//! - [`LibraryWaits::ask`]: asks (`DomainEvent::GameInstalled` is the caller's
//!   to publish) and waits for the answer; none in time = the user picks.
//! - [`LibraryWaits::answered`]: hands an answer to whoever waits for it;
//!   `false` = nobody does, it is a chain's.
//!
//! One question per record at a time; a later one takes the place of the
//! earlier, which then gets no answer.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::oneshot;

use super::autopilot::{InstallEnd, install_end};
use super::model::{InstallEngine, InstallPhase, InstallProgress};
use crate::core::event_bus::InstallLibraryOutcome;

/// What the library said, and the game's id when it has one.
pub type Answer = (InstallLibraryOutcome, Option<String>);

/// What an ended run that no chain took over still owes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterRun {
    /// It did not end well, or it has its answer.
    Nothing,
    /// Files failed the engine's check: not added by itself.
    Pick,
    Ask,
}

/// `chain`: a chain took the run over, or a step of the record's chain runs.
pub fn after_run(progress: &InstallProgress, chain: bool) -> AfterRun {
    if chain || progress.phase != InstallPhase::Completed || progress.library.is_some() {
        return AfterRun::Nothing;
    }
    let damaged = progress.engine == InstallEngine::Arc && matches!(install_end(progress.phase, progress.report.as_ref()), InstallEnd::Problems(_));
    if damaged { AfterRun::Pick } else { AfterRun::Ask }
}

struct Waiting {
    question: u64,
    answer: oneshot::Sender<Answer>,
}

#[derive(Default)]
struct Waits {
    /// By the download's record.
    open: HashMap<i64, Waiting>,
    asked: u64,
}

#[derive(Default)]
pub struct LibraryWaits(Mutex<Waits>);

impl LibraryWaits {
    fn waits(&self) -> MutexGuard<'_, Waits> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks with `publish` and waits at most `patience`; the answer cannot
    /// come before somebody waits for it. `None` = it gave none.
    pub async fn ask(&self, completed_id: i64, patience: Duration, publish: impl FnOnce()) -> Option<Answer> {
        let (answer, waiting) = oneshot::channel();
        let question = {
            let mut waits = self.waits();
            waits.asked += 1;
            let question = waits.asked;
            waits.open.insert(completed_id, Waiting { question, answer });
            question
        };
        publish();
        let answer = tokio::time::timeout(patience, waiting).await.ok().and_then(Result::ok);
        let mut waits = self.waits();
        if waits.open.get(&completed_id).is_some_and(|open| open.question == question) {
            waits.open.remove(&completed_id);
        }
        answer
    }

    pub fn answered(&self, completed_id: i64, outcome: InstallLibraryOutcome, game_id: Option<String>) -> bool {
        let waiting = self.waits().open.remove(&completed_id);
        waiting.is_some_and(|waiting| waiting.answer.send((outcome, game_id)).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use InstallLibraryOutcome::{Added, Already, Pick};

    use super::super::install_run::new_progress;
    use super::super::model::EngineReport;
    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    #[tokio::test]
    async fn the_answer_reaches_who_waits_for_it_and_nobody_else() {
        let waits = LibraryWaits::default();
        assert!(!waits.answered(1, Added, None), "nobody asked: it is a chain's");
        // Answered while it is being asked: whoever waits is there already.
        let asked = waits
            .ask(1, LONG, || {
                assert!(!waits.answered(2, Added, Some("other".into())), "another record's");
                assert!(waits.answered(1, Already, Some("g".into())));
                assert!(!waits.answered(1, Added, None), "the answer came once");
            })
            .await;
        assert_eq!(asked, Some((Already, Some("g".into()))));
        assert!(waits.waits().open.is_empty());
    }

    #[tokio::test]
    async fn no_answer_in_time_leaves_nothing_behind() {
        let waits = LibraryWaits::default();
        assert_eq!(waits.ask(1, Duration::from_millis(5), || {}).await, None);
        assert!(!waits.answered(1, Pick, None), "a late answer finds nobody");
        assert!(waits.waits().open.is_empty());
    }

    #[test]
    fn only_a_run_that_ended_well_outside_a_chain_is_asked_about() {
        let run = |engine: InstallEngine, phase: InstallPhase, problems: Option<u64>| {
            let mut progress = new_progress(1, "Game".into(), r"D:\Games\Game".into(), engine, None, true, 5);
            progress.phase = phase;
            progress.report = problems.map(|problem_count| EngineReport {
                files_ok: 3,
                files_md5: 3,
                files_unverified: 0,
                bytes: 1,
                retries: 0,
                problems: Vec::new(),
                problem_count,
                unpack_failure: None,
                error: None,
                secs: 1.0,
                messages: Vec::new(),
            });
            progress
        };
        use InstallEngine::{Arc, Wizard};
        assert_eq!(after_run(&run(Wizard, InstallPhase::Completed, None), false), AfterRun::Ask, "a wizard brings no report");
        assert_eq!(after_run(&run(Arc, InstallPhase::Completed, Some(0)), false), AfterRun::Ask);
        assert_eq!(after_run(&run(Arc, InstallPhase::Completed, Some(2)), false), AfterRun::Pick, "damaged files are not added by themselves");
        for phase in [InstallPhase::Running, InstallPhase::Cancelled, InstallPhase::Failed, InstallPhase::Uncertain] {
            for engine in [Arc, Wizard] {
                assert_eq!(after_run(&run(engine, phase, Some(0)), false), AfterRun::Nothing, "{phase:?}");
            }
        }
        assert_eq!(after_run(&run(Arc, InstallPhase::Completed, Some(0)), true), AfterRun::Nothing, "its chain asks");
        let mut answered = run(Arc, InstallPhase::Completed, Some(0));
        answered.library = Some(Added);
        assert_eq!(after_run(&answered, false), AfterRun::Nothing, "once");
    }
}
