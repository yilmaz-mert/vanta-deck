//! What the taskbar button shows of this module's work (`core::taskbar`), and
//! what the tray hears of it (`core::tray`): the icon's tooltip says it, and the
//! widget is kept ready for it.
//!
//! [`Feed`] keeps the two sources apart — the Vanta engine install and the
//! downloads — and shows the install while one runs. The repack's own wizard
//! is not shown: it has a window (and a taskbar button) of its own.

use std::sync::{Mutex, PoisonError};

use tauri::AppHandle;

use super::model::{DownloadFailure, InstallEngine, InstallPhase, InstallProgress, TorrentRow, TorrentStatus};
use crate::core::taskbar::{self, Work};
use crate::core::tray;
use crate::core::tray_menu::{Job, Ongoing};

#[derive(Default)]
struct Parts {
    install: Option<Work>,
    downloads: Option<Work>,
}

impl Parts {
    /// What runs now, the install before the downloads as on the button.
    fn ongoing(&self) -> Option<Ongoing> {
        let running = |work: Option<Work>, job| match work {
            Some(Work::Running(percent)) => Some(Ongoing { job, percent }),
            _ => None,
        };
        running(self.install, Job::Install).or(running(self.downloads, Job::Download))
    }
}

pub struct Feed {
    app: AppHandle,
    parts: Mutex<Parts>,
}

impl Feed {
    pub fn new(app: AppHandle) -> Self {
        Self { app, parts: Mutex::default() }
    }

    /// Every snapshot of an install.
    pub fn install(&self, progress: &InstallProgress) {
        self.update(|parts| parts.install = of_install(progress));
        if progress.phase == InstallPhase::Failed && progress.engine == InstallEngine::Arc && !progress.interrupted {
            taskbar::fail(&self.app);
        }
    }

    pub fn downloads(&self, rows: &[TorrentRow]) {
        self.update(|parts| parts.downloads = of_downloads(rows));
    }

    fn update(&self, change: impl FnOnce(&mut Parts)) {
        let mut parts = self.parts.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut parts);
        taskbar::show(&self.app, parts.install.or(parts.downloads));
        tray::work_goes_on(&self.app, parts.ongoing());
    }
}

fn of_install(progress: &InstallProgress) -> Option<Work> {
    let running = progress.phase == InstallPhase::Running && progress.engine == InstallEngine::Arc;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    running.then(|| Work::Running(progress.percent.map(|p| p.clamp(0.0, 100.0) as u8)))
}

/// What runs wins over what failed, and that over what is paused. Files being
/// checked have no share of the download yet. A download that waits for its
/// drive is left out: the button would stay red for as long as that is away.
fn of_downloads(rows: &[TorrentRow]) -> Option<Work> {
    let loaded = || rows.iter().filter(|r| !r.error.is_some_and(DownloadFailure::never_loaded));
    let with = |status: TorrentStatus| loaded().filter(move |r| r.status == status);
    if with(TorrentStatus::Downloading).next().is_some() {
        return Some(Work::Running(share(with(TorrentStatus::Downloading))));
    }
    if with(TorrentStatus::Checking).next().is_some() {
        return Some(Work::Running(None));
    }
    if with(TorrentStatus::Error).next().is_some() {
        return Some(Work::Failed(share(with(TorrentStatus::Error)).unwrap_or(100)));
    }
    share(with(TorrentStatus::Paused)).map(Work::Paused)
}

/// Bytes here of all bytes, in percent; `None` when nobody knows.
fn share<'a>(rows: impl Iterator<Item = &'a TorrentRow>) -> Option<u8> {
    let (done, total) = rows
        .filter(|r| r.progress_known)
        .fold((0_u128, 0_u128), |(done, total), r| (done + u128::from(r.progress_bytes), total + u128::from(r.total_bytes)));
    (total > 0).then(|| u8::try_from((done * 100 / total).min(100)).unwrap_or(100))
}

#[cfg(test)]
mod tests {
    use super::super::install_run::new_progress;
    use super::*;

    fn row(status: TorrentStatus, done: u64, total: u64) -> TorrentRow {
        TorrentRow {
            id: 1,
            name: "x".into(),
            folder: String::new(),
            status,
            progress_bytes: done,
            total_bytes: total,
            progress_known: true,
            download_speed: 0,
            upload_speed: 0,
            uploaded_bytes: 0,
            eta_secs: None,
            waiting: None,
            error: None,
            pieces: Vec::new(),
            piece_count: 0,
            content: None,
            install_plan: None,
        }
    }

    #[test]
    fn running_downloads_are_one_share_of_all_their_bytes() {
        use TorrentStatus::{Checking, Downloading, Error, Paused, Seeding};
        let rows = [row(Downloading, 10, 100), row(Downloading, 290, 300), row(Paused, 0, 500), row(Error, 1, 9)];
        assert_eq!(of_downloads(&rows), Some(Work::Running(Some(75))));
        assert_eq!(of_downloads(&[row(Checking, 5, 10), row(Paused, 1, 2)]), Some(Work::Running(None)));
        assert_eq!(of_downloads(&[row(Error, 30, 100), row(Paused, 1, 2)]), Some(Work::Failed(30)));
        let unknown = TorrentRow { progress_known: false, ..row(Error, 0, 100) };
        assert_eq!(of_downloads(&[unknown]), Some(Work::Failed(100)));
        assert_eq!(of_downloads(&[row(Paused, 1, 4), row(Seeding, 9, 9)]), Some(Work::Paused(25)));
        assert_eq!(of_downloads(&[row(Seeding, 9, 9)]), None, "done: the button is cleared");
        assert_eq!(of_downloads(&[]), None);
        let waiting = TorrentRow { error: Some(DownloadFailure::DriveMissing), progress_known: false, ..row(Error, 0, 0) };
        assert_eq!(of_downloads(&[waiting, row(Paused, 1, 4)]), Some(Work::Paused(25)), "its drive is away");
    }

    #[test]
    fn the_tray_hears_only_of_what_runs_and_of_the_install_first() {
        let running = |percent| Some(Work::Running(percent));
        let said = |install, downloads| Parts { install, downloads }.ongoing();
        assert_eq!(said(running(Some(7)), running(Some(90))), Some(Ongoing { job: Job::Install, percent: Some(7) }));
        assert_eq!(said(None, running(None)), Some(Ongoing { job: Job::Download, percent: None }));
        assert_eq!(said(None, Some(Work::Paused(40))), None);
        assert_eq!(said(None, Some(Work::Failed(40))), None);
        assert_eq!(said(None, None), None);
    }

    #[test]
    fn only_a_running_engine_install_is_shown() {
        let mut run = new_progress(1, "G".into(), "D:\\G".into(), InstallEngine::Arc, None, true, 0);
        assert_eq!(of_install(&run), Some(Work::Running(None)));
        run.percent = Some(42.9);
        assert_eq!(of_install(&run), Some(Work::Running(Some(42))));
        run.phase = InstallPhase::Completed;
        assert_eq!(of_install(&run), None);
        let wizard = new_progress(1, "G".into(), "D:\\G".into(), InstallEngine::Wizard, None, true, 0);
        assert_eq!(of_install(&wizard), None, "it has a window of its own");
    }
}
