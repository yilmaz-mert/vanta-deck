//! What the automation engine changed on the downloads, so only that is
//! undone (`DomainEvent::TorrentAutomation`). Pure: the service feeds it the
//! current torrents and carries out what it answers.
//!
//! Rules:
//! - `PauseAll` pauses the downloads that are running and remembers them.
//! - `ResumeAll` resumes only those, and only while they are still paused.
//! - A download the user pauses or resumes by hand meanwhile is let go: the
//!   automation never touches it again. "Pause all" / "Resume all" from the
//!   user lets go of everything.
//! - A temporary limit is remembered so the saved one can be put back. It
//!   never loosens the user's own saved limit: the stricter one applies.
//! - The held downloads are saved next to the session (librqbit keeps the
//!   paused flag across runs): after a crash they are resumed on the next start.

use std::collections::HashSet;

/// `(torrent id, paused now)`.
pub type TorrentState = (usize, bool);

#[derive(Debug, Default)]
pub struct AutoHold {
    paused: HashSet<usize>,
    temp_limit: Option<u32>,
}

impl AutoHold {
    /// The running downloads to pause; they are remembered as paused by automation.
    pub fn pause(&mut self, torrents: &[TorrentState]) -> Vec<usize> {
        let running: Vec<usize> = torrents.iter().filter(|(_, paused)| !paused).map(|(id, _)| *id).collect();
        self.paused.extend(running.iter().copied());
        running
    }

    /// The downloads automation paused that are still paused: those to resume.
    /// Forgets them all.
    pub fn resume(&mut self, torrents: &[TorrentState]) -> Vec<usize> {
        let held = std::mem::take(&mut self.paused);
        torrents.iter().filter(|(id, paused)| *paused && held.contains(id)).map(|(id, _)| *id).collect()
    }

    /// The user paused, resumed or removed this download by hand. Returns
    /// whether automation was holding it.
    pub fn let_go(&mut self, id: usize) -> bool {
        self.paused.remove(&id)
    }

    /// The user paused or resumed everything by hand. Returns whether
    /// automation was holding anything.
    pub fn let_go_all(&mut self) -> bool {
        let had = !self.paused.is_empty();
        self.paused.clear();
        had
    }

    /// The held downloads, sorted: what is saved for crash recovery.
    pub fn held(&self) -> Vec<usize> {
        let mut ids: Vec<usize> = self.paused.iter().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// Takes back the downloads saved by a run that ended without resuming
    /// them (a crash); `resume` then lets them run again.
    pub fn adopt(&mut self, ids: &[usize]) {
        self.paused.extend(ids.iter().copied());
    }

    #[cfg(test)]
    pub fn holds_any(&self) -> bool {
        !self.paused.is_empty()
    }

    /// Records a temporary limit (`None` = back to the saved one); returns
    /// whether the saved limit must be applied again.
    pub fn set_temp_limit(&mut self, kbps: Option<u32>) -> bool {
        let had = self.temp_limit.is_some();
        self.temp_limit = kbps;
        had && kbps.is_none()
    }

    /// The user saved new limits: they replace any temporary one.
    pub fn drop_temp_limit(&mut self) {
        self.temp_limit = None;
    }

    #[cfg(test)]
    pub fn temp_limit(&self) -> Option<u32> {
        self.temp_limit
    }

    /// The download limit to apply given the user's saved one (KiB/s, `None`
    /// = unlimited): the stricter of the temporary and the saved limit.
    pub fn effective_limit(&self, saved: Option<u32>) -> Option<u32> {
        match (self.temp_limit, saved) {
            (Some(temp), Some(saved)) => Some(temp.min(saved)),
            (temp, saved) => temp.or(saved),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_automation_paused_is_resumed() {
        let mut hold = AutoHold::default();
        // 1 runs, 2 was paused by the user before the game, 3 runs.
        assert_eq!(hold.pause(&[(1, false), (2, true), (3, false)]), [1, 3]);
        // During the game everything is paused.
        let resumed = hold.resume(&[(1, true), (2, true), (3, true)]);
        assert_eq!(resumed, [1, 3], "the user's own pause stays");
        assert!(!hold.holds_any(), "forgotten after resuming");
        assert!(hold.resume(&[(1, true)]).is_empty(), "a second resume does nothing");
    }

    #[test]
    fn a_download_the_user_touched_meanwhile_is_left_alone() {
        let mut hold = AutoHold::default();
        hold.pause(&[(1, false), (2, false), (3, false)]);
        assert!(hold.let_go(2)); // the user resumed it, then paused it again by hand
        assert!(!hold.let_go(2), "already let go");
        // 1 was resumed by the user and is running: nothing to do for it.
        let resumed = hold.resume(&[(1, false), (2, true), (3, true)]);
        assert_eq!(resumed, [3]);
    }

    #[test]
    fn pause_all_by_hand_lets_go_of_everything_and_removed_ones_are_skipped() {
        let mut hold = AutoHold::default();
        hold.pause(&[(1, false), (2, false)]);
        assert!(hold.let_go_all());
        assert!(!hold.let_go_all());
        assert!(hold.resume(&[(1, true), (2, true)]).is_empty());

        hold.pause(&[(1, false), (2, false)]);
        assert_eq!(hold.resume(&[(2, true)]), [2], "a removed download is simply gone");
    }

    #[test]
    fn a_temporary_limit_is_undone_once() {
        let mut hold = AutoHold::default();
        assert!(!hold.set_temp_limit(None), "nothing to restore");
        assert!(!hold.set_temp_limit(Some(1024)));
        assert_eq!(hold.temp_limit(), Some(1024));
        assert!(hold.set_temp_limit(None), "the saved limit comes back");
        assert!(!hold.set_temp_limit(None));
        hold.set_temp_limit(Some(512));
        hold.drop_temp_limit();
        assert!(!hold.set_temp_limit(None), "the user's new settings already replaced it");
    }

    #[test]
    fn a_temporary_limit_never_loosens_the_users_own() {
        let mut hold = AutoHold::default();
        assert_eq!(hold.effective_limit(Some(256)), Some(256), "no temporary limit");
        hold.set_temp_limit(Some(1024));
        assert_eq!(hold.effective_limit(Some(256)), Some(256), "the user's stricter limit stays");
        assert_eq!(hold.effective_limit(Some(4096)), Some(1024));
        assert_eq!(hold.effective_limit(None), Some(1024), "unlimited is tightened");
        hold.set_temp_limit(None);
        assert_eq!(hold.effective_limit(None), None);
    }

    #[test]
    fn downloads_held_when_the_app_crashed_are_resumed_next_run() {
        let mut hold = AutoHold::default();
        hold.pause(&[(7, false), (3, false), (5, true)]);
        let saved = hold.held();
        assert_eq!(saved, [3, 7], "the user's own pause is not saved");

        // Next run: librqbit restored 3 and 7 paused; the user had 5 paused.
        let mut next = AutoHold::default();
        next.adopt(&saved);
        assert_eq!(next.resume(&[(3, true), (5, true), (7, true)]), [3, 7]);
        assert!(next.held().is_empty());
    }
}
