//! "Kur ve unut" (Step 16.17): a download the user marked "Bitince kur"
//! installs by itself once it finishes. Pure state: the service owns the
//! engine, the files, the database and the clock; this decides what comes
//! next and what each card shows.
//!
//! # Interface
//! - Plans of running downloads, by torrent ([`Autopilot::set_plan`],
//!   [`Autopilot::drop_plan`], [`Autopilot::planned`]). A finished one becomes
//!   a chain ([`Autopilot::enqueue`]) and leaves the plans; one that brought
//!   nothing to install (an archive, a ready game) becomes none ([`installs_alone`]).
//! - [`Autopilot::pump`]: the oldest chain in line starts when nothing else
//!   installs, no other chain runs and no game is open; the others say what
//!   they wait for. One at a time (the install slot is single).
//! - The chain: `permission` → `installing` → `verifying` → `library` →
//!   `cleaning` (only with "delete the setup files", only after a clean
//!   check of every file) → `done`. A declined UAC prompt, a failed install or check, a
//!   folder that may not be used stops it (`stopped`); a download the engine
//!   cannot install never starts (`needsWizard`): the wizard is the user's.
//!   Both say why ([`Stop`]).
//! - [`Autopilot::retry`]: a chain stopped by a missed permission or a full
//!   drive is back in line, with the same choices.
//!   Every step answers only in the stage it belongs to: a late or repeated
//!   event changes nothing.
//! - [`Autopilot::take_sleep`]: once, when nothing is waiting or running and
//!   a chain that asked for sleep ended `done`.
//! - [`Autopilot::row`]: what its `install_plans` row becomes; [`restore`]:
//!   the rows of the last run back (a chain cut short stops, `installFailed`).

use std::collections::HashMap;
use std::path::Path;

use super::installer;
use super::model::{AfterDownload, AutoInstallStage as Stage, AutoInstallStop as Stop, AutoInstallView, PayloadKind, PlanDrop, PlannedInstall};
use crate::core::event_bus::InstallLibraryOutcome;

/// What the user chose for a download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The folder games go into (checked).
    pub install_root: String,
    pub wipe_setup: bool,
    pub sleep_after: bool,
    /// A desktop shortcut for the game.
    pub shortcut: bool,
    pub created_at: i64,
}

impl Plan {
    /// The game's own folder for a download called `name`.
    pub fn target(&self, name: &str) -> String {
        target_of(&self.install_root, name)
    }
}

/// `root` + the folder name proposed for a download called `name`.
pub fn target_of(root: &str, name: &str) -> String {
    Path::new(root).join(installer::suggested_name(name)).to_string_lossy().into_owned()
}

/// The `install_plans.state` of a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanState {
    /// Its download runs.
    Pending,
    Queued,
    /// Its chain was past the queue (it cannot go on after a restart).
    Running,
    NeedsWizard,
    Stopped,
}

impl PlanState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Queued => "queued",
            Self::Running => "running",
            Self::NeedsWizard => "needsWizard",
            Self::Stopped => "stopped",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Pending, Self::Queued, Self::Running, Self::NeedsWizard, Self::Stopped].into_iter().find(|s| s.as_str() == text)
    }
}

/// An `install_plans` row's state and stop (why it is `stopped` or
/// `needsWizard`).
pub type RowState = (PlanState, Option<Stop>);

const STOPS: [Stop; 9] = [
    Stop::PermissionDenied,
    Stop::InstallFailed,
    Stop::VerifyFailed,
    Stop::NoTarget,
    Stop::NotEmpty,
    Stop::NoSpace,
    Stop::OwnSetup,
    Stop::MissingFiles,
    Stop::Unsupported,
];

pub fn stop_str(stop: Stop) -> &'static str {
    match stop {
        Stop::PermissionDenied => "permissionDenied",
        Stop::InstallFailed => "installFailed",
        Stop::VerifyFailed => "verifyFailed",
        Stop::NoTarget => "noTarget",
        Stop::NotEmpty => "notEmpty",
        Stop::NoSpace => "noSpace",
        Stop::OwnSetup => "ownSetup",
        Stop::MissingFiles => "missingFiles",
        Stop::Unsupported => "unsupported",
    }
}

pub fn parse_stop(text: &str) -> Option<Stop> {
    STOPS.into_iter().find(|s| stop_str(*s) == text)
}

/// The stage a chain with this reason stands in.
fn stage_of(stop: Stop) -> Stage {
    match stop {
        Stop::OwnSetup | Stop::MissingFiles | Stop::Unsupported => Stage::NeedsWizard,
        Stop::PermissionDenied | Stop::InstallFailed | Stop::VerifyFailed | Stop::NoTarget | Stop::NotEmpty | Stop::NoSpace => Stage::Stopped,
    }
}

/// A finished download entering the chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub completed_id: i64,
    pub info_hash: String,
    /// The download's name (busy list, what others wait for).
    pub name: String,
    /// The game's folder.
    pub target: String,
    pub setup_bytes: u64,
    pub wipe_setup: bool,
    pub sleep_after: bool,
    pub shortcut: bool,
}

impl Ticket {
    pub fn new(completed_id: i64, info_hash: &str, name: &str, setup_bytes: u64, plan: &Plan) -> Self {
        Self {
            completed_id,
            info_hash: info_hash.to_owned(),
            name: name.to_owned(),
            target: plan.target(name),
            setup_bytes,
            wipe_setup: plan.wipe_setup,
            sleep_after: plan.sleep_after,
            shortcut: plan.shortcut,
        }
    }
}

#[derive(Debug, Clone)]
struct Entry {
    ticket: Ticket,
    /// Place in line (smaller = earlier).
    seq: u64,
    stage: Stage,
    stop: Option<Stop>,
    /// `NoSpace`: the bytes its drive has to have free.
    needed: Option<u64>,
    waiting_for: Option<String>,
    problems: Option<u32>,
    library: Option<InstallLibraryOutcome>,
    game_id: Option<String>,
    wiped: bool,
    unchecked: bool,
}

/// What the service knows when the line moves.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Situation {
    /// What holds the install slot now (a run from the dialog, a move).
    pub slot_holder: Option<String>,
    /// The install slot is taken, also before its run shows (a prompt being
    /// answered, a run about to end).
    pub slot_claimed: bool,
    /// Finished downloads whose files are being checked now.
    pub verifying: Vec<i64>,
    /// The games open now.
    pub games: Vec<String>,
}

/// What [`Autopilot::pump`] decided.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pump {
    /// Start this record's chain now (it is in `permission`).
    pub start: Option<i64>,
    /// What a card shows changed.
    pub changed: bool,
}

/// Why a chain did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    /// The slot or the record is busy after all: back in line.
    Later,
    /// It stopped, or needs the user (the reason says which).
    Stop(Stop),
    /// The game does not fit: its drive has to have this many bytes free.
    NoRoom(u64),
    /// Nothing in the download installs: its chain and plan go.
    Drop(PlanDrop),
}

/// Whether a download of this kind can install by itself.
pub fn installs_alone(kind: PayloadKind) -> Result<(), Halt> {
    match kind {
        PayloadKind::Repack => Ok(()),
        PayloadKind::Installer => Err(Halt::Stop(Stop::OwnSetup)),
        PayloadKind::Archive => Err(Halt::Drop(PlanDrop::Archive)),
        PayloadKind::Ready => Err(Halt::Drop(PlanDrop::Ready)),
        PayloadKind::Video | PayloadKind::Disc => Err(Halt::Drop(PlanDrop::Video)),
        PayloadKind::Unknown => Err(Halt::Drop(PlanDrop::Unknown)),
    }
}

/// How the engine run ended, read from its last snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallEnd {
    /// Completed, and its own check found every file whole.
    Clean,
    /// Completed without a problem, but it could not check every file and the
    /// repack has no MD5 list.
    Unchecked,
    /// Completed, but files failed its check.
    Problems(u32),
    /// It could not unpack an archive: only the wizard can.
    Unsupported,
    /// Failed, cancelled or uncertain.
    Failed,
}

/// The install engine's run as "Kur ve unut" judges it.
pub fn install_end(phase: super::model::InstallPhase, report: Option<&super::model::EngineReport>) -> InstallEnd {
    use super::model::InstallPhase;
    match (phase, report) {
        (InstallPhase::Completed, Some(report)) => {
            let unchecked = report.files_md5.saturating_sub(report.files_ok);
            let problems = report.problem_count.max(unchecked);
            match problems {
                0 if report.files_unverified > 0 && report.files_md5 == 0 => InstallEnd::Unchecked,
                0 => InstallEnd::Clean,
                _ => InstallEnd::Problems(u32::try_from(problems).unwrap_or(u32::MAX)),
            }
        }
        (InstallPhase::Failed, Some(report)) if report.unpack_failure.is_some() => InstallEnd::Unsupported,
        _ => InstallEnd::Failed,
    }
}

#[derive(Debug, Default)]
pub struct Autopilot {
    /// Plans of downloads still in the engine, by torrent.
    plans: HashMap<String, Plan>,
    entries: Vec<Entry>,
    next_seq: u64,
    /// A chain that asked for sleep ended `done`.
    sleep_owed: bool,
}

impl Entry {
    fn halt(&mut self, stop: Stop) {
        self.stage = stage_of(stop);
        self.stop = Some(stop);
    }
}

fn waits(stage: Stage) -> bool {
    matches!(stage, Stage::Queued | Stage::WaitingGame)
}

/// A step of the chain runs (the record must not be touched).
fn runs(stage: Stage) -> bool {
    matches!(stage, Stage::Permission | Stage::Installing | Stage::Verifying | Stage::Library | Stage::Cleaning)
}

impl Autopilot {
    // ── Plans ────────────────────────────────────────────────────────────

    pub fn set_plan(&mut self, info_hash: &str, plan: Plan) {
        self.plans.insert(info_hash.to_owned(), plan);
    }

    /// `true` = there was one.
    pub fn drop_plan(&mut self, info_hash: &str) -> bool {
        self.plans.remove(info_hash).is_some()
    }

    pub fn has_plan(&self, info_hash: &str) -> bool {
        self.plans.contains_key(info_hash)
    }

    pub fn plan_hashes(&self) -> Vec<String> {
        self.plans.keys().cloned().collect()
    }

    /// A running download's plan as its row shows it.
    pub fn planned(&self, info_hash: &str, name: &str) -> Option<PlannedInstall> {
        self.plans.get(info_hash).map(|plan| PlannedInstall {
            target: plan.target(name),
            wipe_setup: plan.wipe_setup,
            sleep_after: plan.sleep_after,
            shortcut: plan.shortcut,
        })
    }

    /// The download of a plan finished as record `completed_id`; `kind` is what
    /// its files are (`None`: its folder cannot be read now). The plan leaves
    /// the running ones: its chain gets in line, waits for the user, or there
    /// is none. `User` = it had no plan, or that record's chain runs.
    pub fn enqueue(&mut self, completed_id: i64, info_hash: &str, name: &str, setup_bytes: u64, kind: Option<PayloadKind>) -> AfterDownload {
        if self.is_running(completed_id) {
            return AfterDownload::User;
        }
        let Some(plan) = self.plans.remove(info_hash) else { return AfterDownload::User };
        let ticket = Ticket::new(completed_id, info_hash, name, setup_bytes, &plan);
        match kind.and_then(|kind| installs_alone(kind).err()) {
            Some(Halt::Drop(why)) => {
                self.entries.retain(|e| e.ticket.completed_id != completed_id);
                AfterDownload::Dropped(why)
            }
            Some(Halt::Stop(stop)) => {
                self.push(ticket, stage_of(stop), Some(stop));
                AfterDownload::OwnSetup
            }
            Some(Halt::Later | Halt::NoRoom(_)) | None => {
                self.push(ticket, Stage::Queued, None);
                AfterDownload::Install
            }
        }
    }

    /// Record `completed_id` was downloaded once more: a chain that installs
    /// from the old files must not delete the new ones.
    pub fn downloaded_again(&mut self, completed_id: i64) {
        if self.is_running(completed_id) {
            self.entries.iter_mut().filter(|e| e.ticket.completed_id == completed_id).for_each(|e| e.ticket.wipe_setup = false);
        }
    }

    fn push(&mut self, ticket: Ticket, stage: Stage, stop: Option<Stop>) {
        self.entries.retain(|e| e.ticket.completed_id != ticket.completed_id);
        self.next_seq += 1;
        self.entries.push(Entry {
            ticket,
            seq: self.next_seq,
            stage,
            stop,
            needed: None,
            waiting_for: None,
            problems: None,
            library: None,
            game_id: None,
            wiped: false,
            unchecked: false,
        });
    }

    fn entry(&mut self, completed_id: i64) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.ticket.completed_id == completed_id)
    }

    /// The entry of `completed_id` while it is in `stage`.
    fn at(&mut self, completed_id: i64, stage: Stage) -> Option<&mut Entry> {
        self.entry(completed_id).filter(|e| e.stage == stage)
    }

    // ── The line ─────────────────────────────────────────────────────────

    /// Moves the line: the oldest waiting chain starts when nothing is in the
    /// way; every waiting one says what it waits for.
    pub fn pump(&mut self, now: &Situation) -> Pump {
        let before: Vec<(i64, Stage, Option<String>)> =
            self.entries.iter().map(|e| (e.ticket.completed_id, e.stage, e.waiting_for.clone())).collect();
        let running = self.entries.iter().find(|e| runs(e.stage)).map(|e| e.ticket.name.clone());
        let mut line: Vec<usize> = (0..self.entries.len()).filter(|&i| self.entries.get(i).is_some_and(|e| waits(e.stage))).collect();
        line.sort_by_key(|&i| self.entries.get(i).map_or(u64::MAX, |e| e.seq));
        let mut start = None;
        let mut ahead: Option<String> = None;
        for (place, index) in line.into_iter().enumerate() {
            let Some(entry) = self.entries.get_mut(index) else { continue };
            if place > 0 {
                entry.stage = Stage::Queued;
                entry.waiting_for = ahead.clone();
            } else if let Some(name) = &running {
                entry.stage = Stage::Queued;
                entry.waiting_for = Some(name.clone());
            } else if let Some(game) = now.games.first() {
                entry.stage = Stage::WaitingGame;
                entry.waiting_for = Some(game.clone());
            } else if let Some(holder) = &now.slot_holder {
                entry.stage = Stage::Queued;
                entry.waiting_for = Some(holder.clone());
            } else if now.slot_claimed || now.verifying.contains(&entry.ticket.completed_id) {
                // Nothing to name yet: it waits as it is.
                if entry.stage != Stage::Queued {
                    entry.stage = Stage::Queued;
                    entry.waiting_for = None;
                }
            } else {
                entry.stage = Stage::Permission;
                entry.waiting_for = None;
                start = Some(entry.ticket.completed_id);
            }
            ahead = Some(entry.ticket.name.clone());
        }
        let after: Vec<(i64, Stage, Option<String>)> =
            self.entries.iter().map(|e| (e.ticket.completed_id, e.stage, e.waiting_for.clone())).collect();
        Pump { start, changed: before != after }
    }

    // ── The chain ────────────────────────────────────────────────────────

    /// The engine started (the UAC prompt was accepted).
    pub fn started(&mut self, completed_id: i64) -> bool {
        self.at(completed_id, Stage::Permission).map(|e| e.stage = Stage::Installing).is_some()
    }

    /// The start did not happen.
    pub fn not_started(&mut self, completed_id: i64, halt: Halt) -> bool {
        let Some(entry) = self.at(completed_id, Stage::Permission) else { return false };
        match halt {
            Halt::Later => entry.stage = Stage::Queued,
            Halt::Stop(stop) => entry.halt(stop),
            Halt::NoRoom(needed) => {
                entry.halt(Stop::NoSpace);
                entry.needed = Some(needed);
            }
            Halt::Drop(_) => self.entries.retain(|e| e.ticket.completed_id != completed_id),
        }
        true
    }

    /// "İzin ver ve kur", "Yeniden dene": a chain that stopped before anything
    /// ran, for want of the permission or of room, is back at its place in
    /// line with the same choices. `false` = it is in no such state (a second
    /// press).
    pub fn retry(&mut self, completed_id: i64) -> bool {
        let Some(entry) = self.at(completed_id, Stage::Stopped) else { return false };
        if !matches!(entry.stop, Some(Stop::PermissionDenied | Stop::NoSpace)) {
            return false;
        }
        entry.stage = Stage::Queued;
        entry.stop = None;
        true
    }

    pub fn install_ended(&mut self, completed_id: i64, end: InstallEnd) -> bool {
        let Some(entry) = self.at(completed_id, Stage::Installing) else { return false };
        match end {
            InstallEnd::Clean => entry.stage = Stage::Verifying,
            InstallEnd::Unchecked => {
                entry.stage = Stage::Verifying;
                entry.unchecked = true;
            }
            InstallEnd::Problems(count) => {
                entry.halt(Stop::VerifyFailed);
                entry.problems = Some(count);
            }
            InstallEnd::Unsupported => entry.halt(Stop::Unsupported),
            InstallEnd::Failed => entry.halt(Stop::InstallFailed),
        }
        true
    }

    /// The installed files against their MD5 lists: `Some(0)` = whole (or
    /// no list to check), `Some(n)` = problems, `None` = could not be read.
    /// `listed`: there was a list.
    pub fn verified(&mut self, completed_id: i64, problems: Option<u32>, listed: bool) -> bool {
        let Some(entry) = self.at(completed_id, Stage::Verifying) else { return false };
        // A list next to the game covers what the engine could not check.
        entry.unchecked &= !listed;
        if problems == Some(0) {
            entry.stage = Stage::Library;
        } else {
            entry.halt(Stop::VerifyFailed);
            entry.problems = problems;
        }
        true
    }

    /// The library's answer (`None`: it gave none in time, so the user picks).
    /// The chain goes on whatever it says.
    pub fn library_done(&mut self, completed_id: i64, outcome: Option<InstallLibraryOutcome>, game_id: Option<String>) -> bool {
        let Some(entry) = self.at(completed_id, Stage::Library) else { return false };
        let outcome = outcome.unwrap_or(InstallLibraryOutcome::Pick);
        entry.library = Some(outcome);
        entry.game_id = game_id.filter(|_| outcome != InstallLibraryOutcome::Pick);
        if entry.ticket.wipe_setup && !entry.unchecked {
            entry.stage = Stage::Cleaning;
        } else {
            entry.stage = Stage::Done;
            self.sleep_owed |= entry.ticket.sleep_after;
        }
        true
    }

    /// The downloaded files are gone (`wiped`) or could not be deleted.
    pub fn cleaned(&mut self, completed_id: i64, wiped: bool) -> bool {
        let Some(entry) = self.at(completed_id, Stage::Cleaning) else { return false };
        entry.stage = Stage::Done;
        entry.wiped = wiped;
        self.sleep_owed |= entry.ticket.sleep_after;
        true
    }

    /// "Vazgeç": the chain of a card that waits, needs its wizard, stopped
    /// or is done goes (the card looks as before). `Err` while a step runs;
    /// `Ok(info_hash)` of the plan to forget (`None`: there was none).
    pub fn cancel(&mut self, completed_id: i64) -> Result<Option<String>, ()> {
        match self.entries.iter().position(|e| e.ticket.completed_id == completed_id) {
            None => Ok(None),
            Some(index) => {
                if self.entries.get(index).is_some_and(|e| runs(e.stage)) {
                    return Err(());
                }
                Ok(Some(self.entries.remove(index).ticket.info_hash))
            }
        }
    }

    /// The chain stands stopped because its install was cut short: what a
    /// restart made of it when the run's end was not seen.
    pub fn was_cut_short(&self, completed_id: i64) -> bool {
        self.entries.iter().any(|e| e.ticket.completed_id == completed_id && e.stop == Some(Stop::InstallFailed))
    }

    /// A step of record `completed_id`'s chain runs: nothing else may touch it.
    pub fn is_running(&self, completed_id: i64) -> bool {
        self.entries.iter().any(|e| e.ticket.completed_id == completed_id && runs(e.stage))
    }

    pub fn stage(&self, completed_id: i64) -> Option<Stage> {
        self.entries.iter().find(|e| e.ticket.completed_id == completed_id).map(|e| e.stage)
    }

    pub fn ticket(&self, completed_id: i64) -> Option<&Ticket> {
        self.entries.iter().find(|e| e.ticket.completed_id == completed_id).map(|e| &e.ticket)
    }

    /// What `install_plans` should say of record `completed_id`'s plan:
    /// `Some(None)` = the row goes; `None` = no chain.
    #[allow(clippy::option_option)]
    pub fn row(&self, completed_id: i64) -> Option<Option<RowState>> {
        let entry = self.entries.iter().find(|e| e.ticket.completed_id == completed_id)?;
        Some(match entry.stage {
            Stage::Queued | Stage::WaitingGame => Some((PlanState::Queued, None)),
            Stage::Permission | Stage::Installing | Stage::Verifying | Stage::Library | Stage::Cleaning => Some((PlanState::Running, None)),
            Stage::NeedsWizard => Some((PlanState::NeedsWizard, entry.stop)),
            Stage::Stopped => Some((PlanState::Stopped, entry.stop)),
            Stage::Done => None,
        })
    }

    /// The cards' view, by record.
    pub fn views(&self) -> HashMap<i64, AutoInstallView> {
        self.entries
            .iter()
            .map(|e| {
                let view = AutoInstallView {
                    stage: e.stage,
                    stop: e.stop.filter(|_| matches!(e.stage, Stage::Stopped | Stage::NeedsWizard)),
                    needed_bytes: e.needed.filter(|_| e.stop == Some(Stop::NoSpace)),
                    target: e.ticket.target.clone(),
                    setup_bytes: e.ticket.setup_bytes,
                    wipe_setup: e.ticket.wipe_setup,
                    sleep_after: e.ticket.sleep_after,
                    waiting_for: e.waiting_for.clone().filter(|_| waits(e.stage)),
                    problems: e.problems,
                    library: e.library,
                    game_id: e.game_id.clone(),
                    wiped: e.wiped,
                    unchecked: e.unchecked,
                };
                (e.ticket.completed_id, view)
            })
            .collect()
    }

    /// The downloads waiting for, or in, a step of the chain (`core::busy`).
    /// `installing` is not among them: the run itself is reported.
    pub fn busy(&self) -> Vec<String> {
        self.entries.iter().filter(|e| waits(e.stage) || (runs(e.stage) && e.stage != Stage::Installing)).map(|e| e.ticket.name.clone()).collect()
    }

    /// The game folders a step works in.
    pub fn working_targets(&self) -> Vec<String> {
        self.entries.iter().filter(|e| runs(e.stage)).map(|e| e.ticket.target.clone()).collect()
    }

    /// Whether a plan or a chain on a card asks for sleep: only then does it
    /// matter which downloads hold it up.
    pub fn wants_sleep(&self) -> bool {
        self.sleep_owed || self.plans.values().any(|plan| plan.sleep_after) || self.entries.iter().any(|e| e.ticket.sleep_after)
    }

    /// Whether the PC may be put to sleep now: nothing waits or runs, no
    /// planned download is still coming (`downloads_planned`) and a chain
    /// that asked for it ended `done` since the last time. Once.
    pub fn take_sleep(&mut self, downloads_planned: bool) -> bool {
        let busy = self.entries.iter().any(|e| waits(e.stage) || runs(e.stage));
        if !self.sleep_owed || busy || downloads_planned {
            return false;
        }
        self.sleep_owed = false;
        true
    }
}

/// A finished download's record, as the restore needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub completed_id: i64,
    pub info_hash: String,
    pub name: String,
    pub total_bytes: u64,
    pub completed_at: i64,
    /// When its game was installed; an earlier download of the same torrent
    /// may have left one from before the plan.
    pub installed_at: Option<i64>,
    /// What its files are, only asked for a `needsWizard` row without a reason
    /// ([`unexplained`]); `None` otherwise, and when they cannot be read.
    pub kind: Option<PayloadKind>,
}

/// A `needsWizard` row of a version that did not write why.
pub fn unexplained(row: &super::repo::StoredPlan) -> bool {
    row.state == PlanState::NeedsWizard && row.stop.is_none_or(|stop| stage_of(stop) != Stage::NeedsWizard)
}

/// The `install_plans` rows of the last run back: a plan whose download is
/// still to finish waits for it; a finished one gets in line again (oldest
/// first); a chain that was past the line cannot go on (`installFailed`),
/// unless its install had already ended well: then its row goes, and the card
/// offers what is left to do;
/// `needsWizard` and `stopped` stay as they were, with their reason. An
/// [`unexplained`] row gets its reason, or goes when nothing there installs.
/// Returns the rows to write: `(info_hash, None)` = the row goes.
pub fn restore(autopilot: &mut Autopilot, rows: Vec<super::repo::StoredPlan>, records: &[Finished]) -> Vec<(String, Option<RowState>)> {
    let mut writes = Vec::new();
    for row in rows {
        // The record of this torrent finished after the plan was made.
        let finished = records.iter().find(|r| r.info_hash == row.info_hash && r.completed_at >= row.plan.created_at);
        let Some(record) = finished else {
            if row.state == PlanState::Pending {
                autopilot.set_plan(&row.info_hash, row.plan);
            } else {
                writes.push((row.info_hash, None));
            }
            continue;
        };
        if row.state == PlanState::Running && record.installed_at.is_some_and(|at| at >= row.plan.created_at) {
            writes.push((row.info_hash, None));
            continue;
        }
        let ticket = Ticket::new(record.completed_id, &row.info_hash, &record.name, record.total_bytes, &row.plan);
        let (stage, stop) = match row.state {
            PlanState::Pending | PlanState::Queued => (Stage::Queued, None),
            PlanState::Running => (Stage::Stopped, Some(Stop::InstallFailed)),
            PlanState::NeedsWizard if !unexplained(&row) => (Stage::NeedsWizard, row.stop),
            PlanState::NeedsWizard => match record.kind.map(installs_alone) {
                Some(Err(Halt::Drop(_))) => {
                    writes.push((row.info_hash, None));
                    continue;
                }
                Some(Err(Halt::Stop(stop))) => (Stage::NeedsWizard, Some(stop)),
                Some(Ok(()) | Err(Halt::Later | Halt::NoRoom(_))) => (Stage::NeedsWizard, Some(Stop::Unsupported)),
                None => (Stage::NeedsWizard, None),
            },
            PlanState::Stopped => (Stage::Stopped, Some(row.stop.filter(|stop| stage_of(*stop) == Stage::Stopped).unwrap_or(Stop::InstallFailed))),
        };
        autopilot.push(ticket, stage, stop);
        let now = autopilot.row(record.completed_id).flatten();
        if now != Some((row.state, row.stop)) {
            writes.push((row.info_hash, now));
        }
    }
    writes
}

#[cfg(test)]
mod tests {
    use super::super::model::{EngineReport, InstallPhase, UnpackFailure};
    use super::super::repo::StoredPlan;
    use super::*;

    fn plan(wipe: bool, sleep: bool) -> Plan {
        Plan { install_root: r"D:\Games".into(), wipe_setup: wipe, sleep_after: sleep, shortcut: false, created_at: 10 }
    }

    /// A finished download `id` (torrent `h<id>`, called `Game <id>`) in line.
    fn queued(pilot: &mut Autopilot, id: i64, wipe: bool, sleep: bool) {
        let hash = format!("h{id}");
        pilot.set_plan(&hash, plan(wipe, sleep));
        assert_eq!(pilot.enqueue(id, &hash, &format!("Game {id}"), 100, Some(PayloadKind::Repack)), AfterDownload::Install, "queued {id}");
    }

    fn free() -> Situation {
        Situation::default()
    }

    fn view(pilot: &Autopilot, id: i64) -> Option<AutoInstallView> {
        pilot.views().remove(&id)
    }

    /// Runs record `id`'s chain from the start to its library answer.
    fn through_library(pilot: &mut Autopilot, id: i64) {
        assert_eq!(pilot.pump(&free()).start, Some(id));
        assert!(pilot.started(id));
        assert!(pilot.install_ended(id, InstallEnd::Clean));
        assert!(pilot.verified(id, Some(0), true));
        assert!(pilot.library_done(id, Some(InstallLibraryOutcome::Added), Some("g".into())));
    }

    #[test]
    fn a_plan_follows_its_download_and_names_the_games_folder() {
        let mut pilot = Autopilot::default();
        pilot.set_plan("aa", plan(true, false));
        let shown = pilot.planned("aa", "Hades II v0.9 [FitGirl Repack]");
        assert_eq!(shown, Some(PlannedInstall { target: r"D:\Games\Hades II".into(), wipe_setup: true, sleep_after: false, shortcut: false }));
        assert_eq!(pilot.planned("bb", "x"), None);
        assert_eq!(pilot.enqueue(1, "bb", "x", 1, None), AfterDownload::User, "no plan, no chain");
        assert_eq!(pilot.enqueue(1, "aa", "Hades II v0.9 [FitGirl Repack]", 1, None), AfterDownload::Install, "a folder nobody can read now is looked at before the start");
        assert!(!pilot.has_plan("aa"), "the plan left the running downloads");
        assert_eq!(view(&pilot, 1).map(|v| (v.stage, v.target)), Some((Stage::Queued, r"D:\Games\Hades II".into())));
        assert!(!pilot.drop_plan("aa"));
    }

    #[test]
    fn the_line_is_first_in_first_out_and_one_at_a_time() {
        let mut pilot = Autopilot::default();
        queued(&mut pilot, 7, false, false);
        queued(&mut pilot, 3, false, false);
        queued(&mut pilot, 5, false, false);
        let pump = pilot.pump(&free());
        assert_eq!(pump, Pump { start: Some(7), changed: true }, "the oldest, not the lowest id");
        assert_eq!(view(&pilot, 3).and_then(|v| v.waiting_for), Some("Game 7".into()));
        assert_eq!(view(&pilot, 5).and_then(|v| v.waiting_for), Some("Game 3".into()), "each waits for the one ahead");
        assert_eq!(pilot.pump(&free()), Pump { start: None, changed: false }, "nothing starts while a chain runs");
        assert!(pilot.started(7));
        assert!(pilot.install_ended(7, InstallEnd::Clean));
        assert_eq!(pilot.pump(&free()).start, None, "still verifying");
        assert!(pilot.verified(7, Some(0), true));
        assert!(pilot.library_done(7, Some(InstallLibraryOutcome::Pick), None));
        assert_eq!(view(&pilot, 7).map(|v| (v.stage, v.library, v.game_id)), Some((Stage::Done, Some(InstallLibraryOutcome::Pick), None)));
        assert_eq!(pilot.pump(&free()).start, Some(3));
    }

    #[test]
    fn nothing_starts_while_a_game_is_open_or_another_install_holds_the_slot() {
        let mut pilot = Autopilot::default();
        queued(&mut pilot, 1, false, false);
        queued(&mut pilot, 2, false, false);
        let playing = Situation { games: vec!["Celeste".into()], ..free() };
        assert_eq!(pilot.pump(&playing).start, None);
        let first = view(&pilot, 1);
        assert_eq!(first.as_ref().map(|v| (v.stage, v.waiting_for.clone())), Some((Stage::WaitingGame, Some("Celeste".into()))));
        assert_eq!(view(&pilot, 2).map(|v| (v.stage, v.waiting_for)), Some((Stage::Queued, Some("Game 1".into()))));
        assert!(!pilot.pump(&playing).changed, "the same again changes nothing");

        let manual = Situation { slot_holder: Some("Tunic".into()), ..free() };
        assert_eq!(pilot.pump(&manual).start, None);
        assert_eq!(view(&pilot, 1).map(|v| (v.stage, v.waiting_for)), Some((Stage::Queued, Some("Tunic".into()))));
        assert_eq!(pilot.pump(&free()).start, Some(1), "the game closed and the slot is free");
        assert_eq!(view(&pilot, 1).and_then(|v| v.waiting_for), None);
    }

    #[test]
    fn a_slot_taken_before_its_run_shows_or_a_record_being_checked_starts_nothing() {
        let mut pilot = Autopilot::default();
        queued(&mut pilot, 1, false, false);
        let shown = pilot.views();
        let claimed = Situation { slot_claimed: true, ..free() };
        let checked = Situation { verifying: vec![1], ..free() };
        for now in [&claimed, &claimed, &claimed, &checked, &checked, &checked] {
            assert_eq!(pilot.pump(now), Pump { start: None, changed: false });
            assert_eq!(pilot.views(), shown, "no state changes while it waits");
        }
        assert_eq!(pilot.pump(&Situation { verifying: vec![2], ..free() }).start, Some(1), "another record's check is not in the way");
    }

    #[test]
    fn a_start_that_cannot_happen_yet_goes_back_in_line_at_its_place() {
        let mut pilot = Autopilot::default();
        queued(&mut pilot, 1, false, false);
        queued(&mut pilot, 2, false, false);
        assert_eq!(pilot.pump(&free()).start, Some(1));
        assert!(pilot.not_started(1, Halt::Later));
        assert_eq!(pilot.pump(&free()).start, Some(1), "still first");
    }

    #[test]
    fn every_stop_says_why_and_deletes_nothing() {
        let cases = [
            (Halt::Stop(Stop::PermissionDenied), Stage::Stopped, Some(Stop::PermissionDenied)),
            (Halt::Stop(Stop::NoTarget), Stage::Stopped, Some(Stop::NoTarget)),
            (Halt::Stop(Stop::NotEmpty), Stage::Stopped, Some(Stop::NotEmpty)),
            (Halt::Stop(Stop::InstallFailed), Stage::Stopped, Some(Stop::InstallFailed)),
            (Halt::Stop(Stop::OwnSetup), Stage::NeedsWizard, Some(Stop::OwnSetup)),
            (Halt::Stop(Stop::MissingFiles), Stage::NeedsWizard, Some(Stop::MissingFiles)),
            (Halt::Stop(Stop::Unsupported), Stage::NeedsWizard, Some(Stop::Unsupported)),
        ];
        for (halt, stage, stop) in cases {
            let mut pilot = Autopilot::default();
            queued(&mut pilot, 1, true, true);
            queued(&mut pilot, 2, true, true);
            assert_eq!(pilot.pump(&free()).start, Some(1));
            assert!(pilot.not_started(1, halt));
            let shown = view(&pilot, 1);
            assert_eq!(shown.as_ref().map(|v| (v.stage, v.stop, v.wiped)), Some((stage, stop, false)));
            assert!(!pilot.is_running(1), "the card may be acted on");
            assert_eq!(pilot.pump(&free()).start, Some(2), "the line goes on");
        }
    }

    #[test]
    fn a_download_that_installs_nothing_keeps_no_chain() {
        for (kind, why) in [(PayloadKind::Archive, PlanDrop::Archive), (PayloadKind::Ready, PlanDrop::Ready), (PayloadKind::Video, PlanDrop::Video), (PayloadKind::Disc, PlanDrop::Video), (PayloadKind::Unknown, PlanDrop::Unknown)] {
            // Seen as it finishes.
            let mut pilot = Autopilot::default();
            pilot.set_plan("h1", plan(true, true));
            assert_eq!(pilot.enqueue(1, "h1", "Game 1", 1, Some(kind)), AfterDownload::Dropped(why));
            assert!(!pilot.has_plan("h1") && pilot.views().is_empty(), "the card is an ordinary one");
            assert!(!pilot.wants_sleep());

            // Seen only as it is about to start.
            queued(&mut pilot, 1, true, true);
            queued(&mut pilot, 2, false, false);
            assert_eq!(installs_alone(kind), Err(Halt::Drop(why)));
            assert!(!pilot.not_started(1, Halt::Drop(why)), "not at its start yet");
            assert_eq!(pilot.pump(&free()).start, Some(1));
            assert!(pilot.not_started(1, Halt::Drop(why)));
            assert_eq!((view(&pilot, 1), pilot.row(1)), (None, None));
            assert!(!pilot.take_sleep(false), "it did nothing to sleep after");
            assert_eq!(pilot.pump(&free()).start, Some(2), "the line goes on");
        }
    }

    #[test]
    fn another_makers_installer_waits_for_the_user_from_the_start() {
        let mut pilot = Autopilot::default();
        pilot.set_plan("h1", plan(true, false));
        assert_eq!(pilot.enqueue(1, "h1", "Game 1", 1, Some(PayloadKind::Installer)), AfterDownload::OwnSetup);
        assert_eq!(view(&pilot, 1).map(|v| (v.stage, v.stop)), Some((Stage::NeedsWizard, Some(Stop::OwnSetup))));
        assert_eq!(pilot.pump(&free()), Pump::default(), "it is not in line");
        assert!(!pilot.retry(1));
        assert_eq!(pilot.cancel(1), Ok(Some("h1".into())));
    }

    #[test]
    fn a_missed_permission_or_a_full_drive_goes_on_with_the_same_choices() {
        for stop in [Stop::PermissionDenied, Stop::NoSpace] {
            let mut pilot = Autopilot::default();
            queued(&mut pilot, 1, true, true);
            queued(&mut pilot, 2, false, false);
            assert!(!pilot.retry(1), "in line already");
            pilot.pump(&free());
            assert!(!pilot.retry(1), "the prompt is on screen");
            pilot.not_started(1, Halt::Stop(stop));
            let ticket = pilot.ticket(1).cloned();
            assert!(pilot.retry(1));
            assert!(!pilot.retry(1), "a second press changes nothing");
            assert_eq!(pilot.ticket(1), ticket.as_ref(), "the same folder, clean-up and sleep");
            assert_eq!(view(&pilot, 1).map(|v| (v.stage, v.stop)), Some((Stage::Queued, None)));
            assert_eq!(pilot.row(1), Some(Some((PlanState::Queued, None))), "a restart keeps it in line");

            let playing = Situation { games: vec!["Celeste".into()], ..free() };
            assert_eq!(pilot.pump(&playing).start, None, "the same gates as the first time");
            assert_eq!(pilot.pump(&Situation { slot_claimed: true, ..free() }).start, None);
            assert_eq!(pilot.pump(&free()).start, Some(1), "at its place, before the one that came later");
            assert_eq!(pilot.pump(&free()).start, None, "one at a time");
            pilot.not_started(1, Halt::Stop(stop));
            assert_eq!(view(&pilot, 1).map(|v| v.stop), Some(Some(stop)), "missed again: said again");
            assert!(pilot.retry(1));
            through_library(&mut pilot, 1);
            assert!(pilot.cleaned(1, true));
            assert_eq!(pilot.stage(1), Some(Stage::Done));
            assert!(!pilot.retry(1));
        }
        for stop in STOPS.into_iter().filter(|stop| !matches!(stop, Stop::PermissionDenied | Stop::NoSpace)) {
            let mut pilot = Autopilot::default();
            queued(&mut pilot, 1, true, true);
            pilot.pump(&free());
            pilot.not_started(1, Halt::Stop(stop));
            assert!(!pilot.retry(1), "{stop:?} is for the install window");
        }
        assert!(!Autopilot::default().retry(1), "nothing there");
    }

    #[test]
    fn a_full_drive_is_told_with_the_room_the_game_needs() {
        let mut pilot = Autopilot::default();
        queued(&mut pilot, 1, true, false);
        pilot.pump(&free());
        assert!(pilot.not_started(1, Halt::NoRoom(81)));
        assert_eq!(view(&pilot, 1).map(|v| (v.stage, v.stop, v.needed_bytes)), Some((Stage::Stopped, Some(Stop::NoSpace), Some(81))));
        assert!(pilot.retry(1));
        assert_eq!(view(&pilot, 1).map(|v| v.needed_bytes), Some(None), "it is looked at again");
        pilot.pump(&free());
        pilot.not_started(1, Halt::Stop(Stop::PermissionDenied));
        assert_eq!(view(&pilot, 1).map(|v| v.needed_bytes), Some(None));
    }

    #[test]
    fn how_the_engine_ended_decides_the_next_step() {
        let mut pilot = Autopilot::default();
        for (id, end, stage, stop, problems) in [
            (1, InstallEnd::Problems(3), Stage::Stopped, Some(Stop::VerifyFailed), Some(3)),
            (2, InstallEnd::Unsupported, Stage::NeedsWizard, Some(Stop::Unsupported), None),
            (3, InstallEnd::Failed, Stage::Stopped, Some(Stop::InstallFailed), None),
            (4, InstallEnd::Clean, Stage::Verifying, None, None),
        ] {
            queued(&mut pilot, id, true, false);
            assert_eq!(pilot.pump(&free()).start, Some(id));
            assert!(!pilot.install_ended(id, end), "not installing yet");
            assert!(pilot.started(id));
            assert!(pilot.install_ended(id, end));
            assert!(!pilot.install_ended(id, InstallEnd::Clean), "a late snapshot changes nothing");
            assert_eq!(view(&pilot, id).map(|v| (v.stage, v.stop, v.problems)), Some((stage, stop, problems)));
        }
    }

    #[test]
    fn the_setup_files_go_only_after_a_clean_check_and_only_when_asked() {
        let mut pilot = Autopilot::default();
        queued(&mut pilot, 1, true, false);
        assert_eq!(pilot.pump(&free()).start, Some(1));
        assert!(pilot.started(1) && pilot.install_ended(1, InstallEnd::Clean));
        assert!(pilot.verified(1, Some(2), true));
        assert_eq!(view(&pilot, 1).map(|v| (v.stage, v.stop, v.problems)), Some((Stage::Stopped, Some(Stop::VerifyFailed), Some(2))));
        assert!(!pilot.library_done(1, None, None), "a stopped chain never reaches cleaning");

        let mut unread = Autopilot::default();
        queued(&mut unread, 1, true, false);
        unread.pump(&free());
        assert!(unread.started(1) && unread.install_ended(1, InstallEnd::Clean) && unread.verified(1, None, true));
        assert_eq!(view(&unread, 1).map(|v| (v.stage, v.problems)), Some((Stage::Stopped, None)), "an unreadable list is no clean check");

        let mut clean = Autopilot::default();
        queued(&mut clean, 1, true, false);
        through_library(&mut clean, 1);
        assert_eq!(clean.stage(1), Some(Stage::Cleaning));

        let mut again = Autopilot::default();
        queued(&mut again, 1, true, false);
        again.pump(&free());
        assert!(again.started(1) && again.install_ended(1, InstallEnd::Clean));
        again.downloaded_again(1);
        assert!(again.verified(1, Some(0), true) && again.library_done(1, None, None));
        assert_eq!(view(&again, 1).map(|v| (v.stage, v.wiped)), Some((Stage::Done, false)), "the files there now are new ones");
        assert!(clean.cleaned(1, true));
        assert_eq!(view(&clean, 1).map(|v| (v.stage, v.wiped, v.game_id)), Some((Stage::Done, true, Some("g".into()))));

        let mut kept = Autopilot::default();
        queued(&mut kept, 1, false, false);
        through_library(&mut kept, 1);
        assert_eq!(view(&kept, 1).map(|v| (v.stage, v.wiped)), Some((Stage::Done, false)), "no cleaning without the switch");
        assert!(!kept.cleaned(1, true));
    }

    #[test]
    fn the_library_answer_counts_only_while_it_is_awaited() {
        let mut pilot = Autopilot::default();
        queued(&mut pilot, 1, false, false);
        assert!(!pilot.library_done(1, Some(InstallLibraryOutcome::Added), Some("g".into())), "queued");
        pilot.pump(&free());
        assert!(pilot.started(1) && pilot.install_ended(1, InstallEnd::Clean) && pilot.verified(1, Some(0), true));
        assert!(pilot.library_done(1, None, Some("g".into())), "no answer in time: on it goes");
        assert_eq!(view(&pilot, 1).map(|v| (v.stage, v.library, v.game_id)), Some((Stage::Done, Some(InstallLibraryOutcome::Pick), None)), "the user picks");
    }

    #[test]
    fn sleep_comes_once_when_all_is_over_and_one_asked_for_it() {
        let mut pilot = Autopilot::default();
        assert!(!pilot.take_sleep(false), "nothing asked");
        assert!(!pilot.wants_sleep());
        queued(&mut pilot, 1, false, true);
        assert!(pilot.wants_sleep());
        queued(&mut pilot, 2, false, false);
        through_library(&mut pilot, 1);
        assert!(!pilot.take_sleep(false), "the second still waits");
        assert_eq!(pilot.pump(&free()).start, Some(2));
        assert!(!pilot.take_sleep(false), "the second runs");
        assert!(pilot.not_started(2, Halt::Stop(Stop::PermissionDenied)));
        assert!(!pilot.take_sleep(true), "a planned download is still coming");
        assert!(pilot.take_sleep(false));
        assert!(!pilot.take_sleep(false), "once");
        assert!(pilot.wants_sleep(), "the sleep asked for may still wait for a download");

        let mut stopped = Autopilot::default();
        queued(&mut stopped, 1, false, true);
        stopped.pump(&free());
        stopped.not_started(1, Halt::Stop(Stop::InstallFailed));
        assert!(!stopped.take_sleep(false), "only a finished chain asks for sleep");
    }

    #[test]
    fn a_card_can_be_let_go_unless_a_step_runs() {
        let mut pilot = Autopilot::default();
        queued(&mut pilot, 1, true, false);
        assert_eq!(pilot.cancel(9), Ok(None));
        assert_eq!(pilot.pump(&free()).start, Some(1));
        assert_eq!(pilot.cancel(1), Err(()), "permission");
        assert!(pilot.is_running(1));
        pilot.started(1);
        assert_eq!(pilot.cancel(1), Err(()), "installing");
        pilot.install_ended(1, InstallEnd::Failed);
        assert_eq!(pilot.cancel(1), Ok(Some("h1".into())), "stopped");
        assert_eq!(view(&pilot, 1), None, "the card looks as before");

        queued(&mut pilot, 2, false, false);
        assert_eq!(pilot.cancel(2), Ok(Some("h2".into())), "queued");
        assert_eq!(pilot.pump(&free()).start, None);
    }

    #[test]
    fn what_is_busy_and_what_the_rows_become() {
        let mut pilot = Autopilot::default();
        queued(&mut pilot, 1, true, false);
        queued(&mut pilot, 2, true, false);
        assert_eq!(pilot.row(1), Some(Some((PlanState::Queued, None))));
        assert_eq!(pilot.row(9), None);
        pilot.pump(&free());
        assert_eq!(pilot.busy(), ["Game 1", "Game 2"]);
        assert_eq!(pilot.row(1), Some(Some((PlanState::Running, None))));
        pilot.started(1);
        assert_eq!(pilot.busy(), ["Game 2"], "the run itself is reported by the install");
        assert_eq!(pilot.working_targets(), [r"D:\Games\Game 1"]);
        pilot.install_ended(1, InstallEnd::Unsupported);
        assert_eq!(pilot.row(1), Some(Some((PlanState::NeedsWizard, Some(Stop::Unsupported)))));
        pilot.pump(&free());
        pilot.not_started(2, Halt::Stop(Stop::NoTarget));
        assert_eq!(pilot.row(2), Some(Some((PlanState::Stopped, Some(Stop::NoTarget)))));
        assert!(pilot.busy().is_empty());
    }

    #[test]
    fn a_new_finish_of_the_same_record_starts_over_but_never_over_a_running_step() {
        let mut pilot = Autopilot::default();
        queued(&mut pilot, 1, false, false);
        pilot.pump(&free());
        pilot.set_plan("h1", plan(false, false));
        assert_eq!(pilot.enqueue(1, "h1", "Game 1", 1, None), AfterDownload::User, "its chain runs");
        pilot.not_started(1, Halt::Stop(Stop::PermissionDenied));
        assert_eq!(pilot.enqueue(1, "h1", "Game 1", 1, None), AfterDownload::Install);
        assert_eq!(view(&pilot, 1).map(|v| (v.stage, v.stop)), Some((Stage::Queued, None)));
        assert_eq!(pilot.views().len(), 1);
    }

    fn report(files_ok: u64, files_md5: u64, problem_count: u64, unpack: bool) -> EngineReport {
        EngineReport {
            files_ok,
            files_md5,
            files_unverified: 0,
            bytes: 0,
            retries: 0,
            problems: Vec::new(),
            problem_count,
            unpack_failure: unpack.then(|| UnpackFailure { archive: "fg-02.bin".into(), audio: false }),
            error: None,
            secs: 1.0,
            messages: Vec::new(),
        }
    }

    #[test]
    fn only_a_completed_run_whose_own_check_passed_is_clean() {
        assert_eq!(install_end(InstallPhase::Completed, Some(&report(10, 10, 0, false))), InstallEnd::Clean);
        assert_eq!(install_end(InstallPhase::Completed, Some(&report(0, 0, 0, false))), InstallEnd::Clean, "no MD5 list in the repack");
        assert_eq!(install_end(InstallPhase::Completed, Some(&report(8, 10, 0, false))), InstallEnd::Problems(2));
        assert_eq!(install_end(InstallPhase::Completed, Some(&report(10, 10, 4, false))), InstallEnd::Problems(4));
        assert_eq!(install_end(InstallPhase::Completed, None), InstallEnd::Failed, "nothing proves it");
        assert_eq!(install_end(InstallPhase::Failed, Some(&report(0, 10, 9, true))), InstallEnd::Unsupported);
        assert_eq!(install_end(InstallPhase::Failed, Some(&report(0, 10, 9, false))), InstallEnd::Failed);
        assert_eq!(install_end(InstallPhase::Uncertain, None), InstallEnd::Failed);
        assert_eq!(install_end(InstallPhase::Cancelled, Some(&report(1, 10, 0, false))), InstallEnd::Failed);
    }

    #[test]
    fn files_nothing_could_check_keep_the_setup_files() {
        let unchecked = |files_md5: u64| EngineReport { files_unverified: 12, ..report(files_md5, files_md5, 0, false) };
        assert_eq!(install_end(InstallPhase::Completed, Some(&unchecked(0))), InstallEnd::Unchecked);
        assert_eq!(install_end(InstallPhase::Completed, Some(&unchecked(10))), InstallEnd::Clean, "the engine had the MD5 list");
        let problems = EngineReport { files_unverified: 12, ..report(0, 0, 3, false) };
        assert_eq!(install_end(InstallPhase::Completed, Some(&problems)), InstallEnd::Problems(3));

        let run = |listed: bool| {
            let mut pilot = Autopilot::default();
            queued(&mut pilot, 1, true, true);
            pilot.pump(&free());
            assert!(pilot.started(1) && pilot.install_ended(1, InstallEnd::Unchecked));
            assert_eq!(pilot.stage(1), Some(Stage::Verifying), "a list next to the game is still looked for");
            assert!(pilot.verified(1, Some(0), listed));
            assert!(pilot.library_done(1, Some(InstallLibraryOutcome::Added), Some("g".into())));
            pilot
        };
        let mut kept = run(false);
        assert_eq!(view(&kept, 1).map(|v| (v.stage, v.stop, v.wiped, v.unchecked)), Some((Stage::Done, None, false, true)));
        assert!(kept.take_sleep(false), "the chain is over all the same");
        assert_eq!(run(true).stage(1), Some(Stage::Cleaning), "the list beside the game covered them");
    }

    #[test]
    fn plan_states_and_stops_read_back_as_written() {
        for state in [PlanState::Pending, PlanState::Queued, PlanState::Running, PlanState::NeedsWizard, PlanState::Stopped] {
            assert_eq!(PlanState::parse(state.as_str()), Some(state));
        }
        for stop in STOPS {
            assert_eq!(parse_stop(stop_str(stop)), Some(stop));
            assert_eq!(serde_json::to_value(stop).ok(), Some(serde_json::Value::String(stop_str(stop).into())), "the same words as the webview");
        }
        assert_eq!(PlanState::parse("done"), None);
    }

    #[test]
    fn after_a_restart_waiting_chains_wait_again_and_cut_ones_stop() {
        let stored = |hash: &str, state: PlanState, stop: Option<Stop>, at: i64| StoredPlan {
            info_hash: hash.into(),
            plan: Plan { created_at: at, ..plan(true, false) },
            state,
            stop,
        };
        let finished = |id: i64, hash: &str, at: i64| Finished { completed_id: id, info_hash: hash.into(), name: format!("Game {id}"), total_bytes: 5, completed_at: at, installed_at: None, kind: None };
        let rows = vec![
            stored("run", PlanState::Pending, None, 10),
            stored("old", PlanState::Pending, None, 10),
            stored("q1", PlanState::Queued, None, 10),
            stored("cut", PlanState::Running, None, 10),
            stored("wiz", PlanState::NeedsWizard, Some(Stop::MissingFiles), 10),
            stored("stop", PlanState::Stopped, Some(Stop::VerifyFailed), 10),
            stored("q2", PlanState::Pending, None, 11),
            stored("gone", PlanState::Queued, None, 10),
        ];
        let records = [
            finished(1, "old", 5),
            finished(2, "q1", 12),
            finished(3, "cut", 12),
            finished(4, "wiz", 12),
            finished(5, "stop", 12),
            finished(6, "q2", 12),
        ];
        let mut pilot = Autopilot::default();
        let writes = restore(&mut pilot, rows, &records);
        assert!(pilot.has_plan("run"), "still downloading");
        assert!(pilot.has_plan("old"), "the record is of an earlier download of the same torrent");
        assert_eq!(pilot.stage(2), Some(Stage::Queued));
        assert_eq!(view(&pilot, 3).map(|v| (v.stage, v.stop)), Some((Stage::Stopped, Some(Stop::InstallFailed))));
        assert_eq!(view(&pilot, 4).map(|v| (v.stage, v.stop)), Some((Stage::NeedsWizard, Some(Stop::MissingFiles))));
        assert_eq!(view(&pilot, 5).map(|v| v.stop), Some(Some(Stop::VerifyFailed)));
        assert_eq!(pilot.stage(6), Some(Stage::Queued), "finished while the app was closed");
        assert_eq!(
            writes,
            [
                ("cut".to_owned(), Some((PlanState::Stopped, Some(Stop::InstallFailed)))),
                ("q2".to_owned(), Some((PlanState::Queued, None))),
                ("gone".to_owned(), None),
            ]
        );
        assert_eq!(pilot.pump(&free()).start, Some(2), "in the order they were planned");
    }

    #[test]
    fn a_chain_cut_after_its_install_ended_well_is_not_called_failed() {
        let after_restart = |installed_at: Option<i64>| {
            let row = StoredPlan { info_hash: "h1".into(), plan: plan(true, false), state: PlanState::Running, stop: None };
            let record = Finished { completed_id: 1, info_hash: "h1".into(), name: "Game 1".into(), total_bytes: 1, completed_at: 12, installed_at, kind: None };
            let mut pilot = Autopilot::default();
            let writes = restore(&mut pilot, vec![row], &[record]);
            (pilot.stage(1), pilot.was_cut_short(1), writes)
        };
        assert_eq!(after_restart(Some(12)), (None, false, vec![("h1".to_owned(), None)]));
        let failed = vec![("h1".to_owned(), Some((PlanState::Stopped, Some(Stop::InstallFailed))))];
        assert_eq!(after_restart(None), (Some(Stage::Stopped), true, failed.clone()));
        assert_eq!(after_restart(Some(9)), (Some(Stage::Stopped), true, failed), "installed before the plan was made");
    }

    #[test]
    fn after_a_restart_every_reason_is_kept_and_a_missed_permission_still_goes_on() {
        let row = |state: PlanState, stop: Option<Stop>| StoredPlan { info_hash: "h1".into(), plan: plan(true, true), state, stop };
        let restored = |row: StoredPlan, kind: Option<PayloadKind>| {
            let record = Finished { completed_id: 1, info_hash: "h1".into(), name: "Game 1".into(), total_bytes: 100, completed_at: 12, installed_at: None, kind };
            let mut pilot = Autopilot::default();
            let writes = restore(&mut pilot, vec![row], &[record]);
            (pilot, writes)
        };
        for stop in STOPS {
            let mut before = Autopilot::default();
            queued(&mut before, 1, true, true);
            before.pump(&free());
            before.not_started(1, Halt::Stop(stop));
            let kept = before.row(1).flatten();
            assert!(kept.is_some(), "{stop:?}");
            let Some((state, kept)) = kept else { continue };
            let (mut pilot, writes) = restored(row(state, kept), None);
            assert_eq!((pilot.views(), writes), (before.views(), Vec::new()), "{stop:?}");
            assert_eq!(pilot.retry(1), before.retry(1), "{stop:?}");
            assert_eq!(pilot.views(), before.views(), "with the same choices");
        }

        // Rows of a version that did not say why.
        let old = |kind: Option<PayloadKind>| {
            let row = row(PlanState::NeedsWizard, None);
            assert!(unexplained(&row));
            let (pilot, writes) = restored(row, kind);
            (view(&pilot, 1).map(|v| (v.stage, v.stop)), writes)
        };
        let now = |stop: Stop| vec![("h1".to_owned(), Some((PlanState::NeedsWizard, Some(stop))))];
        assert_eq!(old(Some(PayloadKind::Archive)), (None, vec![("h1".to_owned(), None)]), "its card was stuck");
        assert_eq!(old(Some(PayloadKind::Installer)), (Some((Stage::NeedsWizard, Some(Stop::OwnSetup))), now(Stop::OwnSetup)));
        assert_eq!(old(Some(PayloadKind::Repack)), (Some((Stage::NeedsWizard, Some(Stop::Unsupported))), now(Stop::Unsupported)));
        assert_eq!(old(None), (Some((Stage::NeedsWizard, None)), Vec::new()), "its drive is away: asked again next time");
        assert!(!unexplained(&row(PlanState::NeedsWizard, Some(Stop::OwnSetup))) && !unexplained(&row(PlanState::Stopped, None)));
    }
}
