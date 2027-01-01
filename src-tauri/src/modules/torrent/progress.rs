//! What the windows are told about the downloads beyond the engine's own
//! numbers. Pure: the service feeds it every list of rows before it leaves
//! Rust, and tells it when a second passed.
//!
//! - librqbit drops a torrent's progress when it stops with an error: it then
//!   reports 0 bytes of the *whole* torrent, as if everything were lost,
//!   though the files are still there. [`Meter::fill`] puts the last figures
//!   it had back on such a row; one that failed before this app session ever
//!   saw its progress is marked as unknown instead.
//! - The chart of the last minute and this session's total are counted here,
//!   not by the window: the list is only sent while a window shows it, and one
//!   opened from the tray still has to show the minute before.

use std::collections::{HashMap, HashSet, VecDeque};

use super::model::{SpeedSample, TorrentProgress, TorrentRow, TorrentStatus};

/// What the chart shows, one sample a second (`HISTORY_SECONDS` in the frontend).
const HISTORY_SECONDS: usize = 60;
/// How much one second changes the evened out speed: about the last quarter of a minute counts.
const PACE: f64 = 0.12;

#[derive(Debug, Clone, Copy)]
struct Known {
    progress_bytes: u64,
    total_bytes: u64,
}

#[derive(Debug, Default)]
pub struct Meter {
    known: HashMap<usize, Known>,
    /// Bytes downloaded since the app started.
    downloaded: u64,
    /// Oldest first.
    history: VecDeque<SpeedSample>,
    /// Bytes a second of each running download, evened out.
    paces: HashMap<usize, f64>,
}

impl Meter {
    /// Learns from the rows that know their progress and completes those that do not.
    pub fn fill(&mut self, rows: &mut [TorrentRow]) {
        let present: HashSet<usize> = rows.iter().map(|row| row.id).collect();
        self.known.retain(|id, _| present.contains(id));
        for row in rows {
            match row.status {
                TorrentStatus::Downloading | TorrentStatus::Paused | TorrentStatus::Seeding | TorrentStatus::Completed => {
                    self.learn(row.id, Known { progress_bytes: row.progress_bytes, total_bytes: row.total_bytes });
                }
                // Counts what was checked so far, not what was downloaded.
                TorrentStatus::Checking => {}
                TorrentStatus::Error => match self.known.get(&row.id) {
                    Some(known) => {
                        row.progress_bytes = known.progress_bytes;
                        row.total_bytes = known.total_bytes;
                    }
                    None => row.progress_known = false,
                },
            }
        }
    }

    fn learn(&mut self, id: usize, now: Known) {
        // Seen for the first time, it brings what it had before this session.
        if let Some(before) = self.known.insert(id, now) {
            self.downloaded = self.downloaded.saturating_add(now.progress_bytes.saturating_sub(before.progress_bytes));
        }
    }

    /// Download `id` has every byte and leaves the list: what it got since
    /// the last list still counts.
    pub fn complete(&mut self, id: usize) {
        if let Some(known) = self.known.get(&id).copied() {
            self.learn(id, Known { progress_bytes: known.total_bytes, ..known });
        }
    }

    /// Bytes download `id` still has to write; `None` while that is unknown.
    pub fn left(&self, id: usize) -> Option<u64> {
        self.known.get(&id).map(|known| known.total_bytes.saturating_sub(known.progress_bytes))
    }

    /// How fast download `id` comes, without the jumps of the moment: a film is
    /// planned by it. 0 while it does not run.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a speed")]
    pub fn pace(&self, id: usize) -> u64 {
        self.paces.get(&id).map_or(0, |pace| *pace as u64)
    }

    #[expect(clippy::cast_precision_loss, reason = "a speed")]
    fn keep_pace(&mut self, rows: &[TorrentRow]) {
        let running = rows.iter().filter(|row| row.status == TorrentStatus::Downloading).map(|row| (row.id, row.download_speed as f64));
        self.paces = running
            .map(|(id, now)| {
                // It gets there from its first bytes, not from nothing.
                let before = self.paces.get(&id).copied().filter(|before| *before > 0.0).unwrap_or(now);
                (id, before + (now - before) * PACE)
            })
            .collect();
    }

    /// A second passed with these downloads: one more sample. The chart begins
    /// with the first one that runs and starts over once the list is empty.
    pub fn second(&mut self, rows: &[TorrentRow]) {
        self.keep_pace(rows);
        if rows.is_empty() {
            self.history.clear();
            return;
        }
        let runs = |row: &TorrentRow| matches!(row.status, TorrentStatus::Downloading | TorrentStatus::Seeding);
        if self.history.is_empty() && !rows.iter().any(runs) {
            return;
        }
        if self.history.len() == HISTORY_SECONDS {
            self.history.pop_front();
        }
        self.history.push_back(SpeedSample {
            down: rows.iter().map(|row| row.download_speed).sum(),
            up: rows.iter().map(|row| row.upload_speed).sum(),
        });
    }

    /// Everything a window shows of the downloads right now.
    pub fn report(&self, rows: Vec<TorrentRow>) -> TorrentProgress {
        TorrentProgress { rows, history: self.history.iter().copied().collect(), session_bytes: self.downloaded }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: usize, status: TorrentStatus, progress_bytes: u64, total_bytes: u64) -> TorrentRow {
        TorrentRow {
            id,
            name: format!("t{id}"),
            folder: String::new(),
            status,
            progress_bytes,
            total_bytes,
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
    fn a_speed_is_evened_out_and_ends_with_the_download() {
        let mut meter = Meter::default();
        let running = |speed| [TorrentRow { download_speed: speed, ..row(1, TorrentStatus::Downloading, 1, 9) }];
        meter.second(&running(0));
        assert_eq!(meter.pace(1), 0);
        meter.second(&running(1000));
        assert_eq!(meter.pace(1), 1000, "from the first bytes on");
        meter.second(&running(0));
        assert_eq!(meter.pace(1), 880, "one empty second is no standstill");
        for _ in 0..60 {
            meter.second(&running(0));
        }
        assert!(meter.pace(1) < 1);
        meter.second(&running(500));
        meter.second(&[row(1, TorrentStatus::Paused, 1, 9)]);
        assert_eq!((meter.pace(1), meter.pace(2)), (0, 0));
    }

    fn shown(rows: &[TorrentRow]) -> Vec<(u64, u64, bool)> {
        rows.iter().map(|r| (r.progress_bytes, r.total_bytes, r.progress_known)).collect()
    }

    #[test]
    fn a_failed_download_keeps_the_figures_it_had() {
        let mut meter = Meter::default();
        // 42 of the 100 selected bytes; the whole torrent is 250.
        meter.fill(&mut [row(1, TorrentStatus::Downloading, 42, 100)]);
        let mut failed = [row(1, TorrentStatus::Error, 0, 250)];
        meter.fill(&mut failed);
        assert_eq!(shown(&failed), [(42, 100, true)], "not 0 of 250");
        assert_eq!(meter.left(1), Some(58));
    }

    #[test]
    fn a_recheck_after_a_retry_does_not_overwrite_them() {
        let mut meter = Meter::default();
        meter.fill(&mut [row(1, TorrentStatus::Paused, 42, 100)]);
        let mut checking = [row(1, TorrentStatus::Checking, 5, 250)];
        meter.fill(&mut checking);
        assert_eq!(shown(&checking), [(5, 250, true)], "a check shows its own progress");
        let mut failed = [row(1, TorrentStatus::Error, 0, 250)];
        meter.fill(&mut failed);
        assert_eq!(shown(&failed), [(42, 100, true)]);
    }

    #[test]
    fn a_failure_nobody_saw_the_start_of_says_so() {
        let mut meter = Meter::default();
        let mut failed = [row(7, TorrentStatus::Error, 0, 250)];
        meter.fill(&mut failed);
        assert_eq!(shown(&failed), [(0, 250, false)]);
        assert_eq!(meter.left(7), None);
    }

    #[test]
    fn a_removed_download_is_forgotten() {
        let mut meter = Meter::default();
        meter.fill(&mut [row(1, TorrentStatus::Downloading, 42, 100)]);
        meter.fill(&mut []);
        let mut reused = [row(1, TorrentStatus::Error, 0, 9)];
        meter.fill(&mut reused);
        assert!(!reused[0].progress_known, "another torrent with the same id");
    }

    #[test]
    fn the_session_counts_what_was_downloaded_since_the_app_started() {
        let mut meter = Meter::default();
        let total = |meter: &Meter| meter.report(Vec::new()).session_bytes;
        meter.fill(&mut [row(1, TorrentStatus::Downloading, 40, 100)]);
        assert_eq!(total(&meter), 0, "what it had before is not this session's");
        meter.fill(&mut [row(1, TorrentStatus::Downloading, 70, 100), row(2, TorrentStatus::Downloading, 90, 100)]);
        assert_eq!(total(&meter), 30, "another one is new");
        meter.fill(&mut [row(1, TorrentStatus::Paused, 70, 100), row(2, TorrentStatus::Seeding, 100, 100)]);
        assert_eq!(total(&meter), 40, "pausing adds nothing, the last part does");
        // Failed and tried again: checking the files on the disk is no download.
        for checked in [0, 30, 70] {
            meter.fill(&mut [row(1, TorrentStatus::Checking, checked, 100), row(2, TorrentStatus::Seeding, 100, 100)]);
        }
        meter.fill(&mut [row(1, TorrentStatus::Downloading, 75, 100), row(2, TorrentStatus::Seeding, 100, 100)]);
        assert_eq!(total(&meter), 45);
    }

    #[test]
    fn a_finished_download_that_leaves_the_engine_counts_to_the_end() {
        let mut meter = Meter::default();
        meter.fill(&mut [row(1, TorrentStatus::Downloading, 10, 100)]);
        meter.fill(&mut [row(1, TorrentStatus::Downloading, 60, 100)]);
        // Taken out of the engine before anyone saw its last row.
        meter.complete(1);
        meter.complete(1);
        meter.complete(9);
        assert_eq!(meter.report(Vec::new()).session_bytes, 90, "once, and only for a known one");
        // It could not leave after all: still complete, still counted once.
        meter.fill(&mut [row(1, TorrentStatus::Completed, 100, 100)]);
        assert_eq!(meter.report(Vec::new()).session_bytes, 90);
    }

    #[test]
    fn the_chart_keeps_the_last_minute_and_rests_with_the_downloads() {
        let moving = |down: u64, up: u64| TorrentRow { download_speed: down, upload_speed: up, ..row(1, TorrentStatus::Downloading, 1, 9) };
        let idle = [row(1, TorrentStatus::Paused, 1, 9)];
        let mut meter = Meter::default();
        let history = |meter: &Meter| meter.report(Vec::new()).history;

        meter.second(&idle);
        assert!(history(&meter).is_empty(), "nothing ran yet: nothing to draw, nothing to send");
        meter.second(&[moving(5, 1), moving(7, 2)]);
        assert_eq!(history(&meter), [SpeedSample { down: 12, up: 3 }], "every download together");

        for speed in 1..=75 {
            meter.second(&[moving(speed, 0)]);
        }
        let full = history(&meter);
        assert_eq!((full.len(), full[0].down, full[59].down), (60, 16, 75), "the newest sixty");

        for _ in 0..60 {
            meter.second(&idle);
        }
        let quiet = history(&meter);
        meter.second(&idle);
        assert_eq!(history(&meter), quiet, "a minute after the last byte nothing changes any more");

        meter.second(&[]);
        assert!(history(&meter).is_empty(), "the next download starts a new axis");
    }
}
