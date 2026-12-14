//! Knowing when *all* downloads are done. Pure: the service feeds it the
//! phase of every torrent once a second and publishes
//! `DomainEvent::AllDownloadsCompleted` when this says so.
//!
//! The moment is: at least one download finished (having actually been
//! downloading in this run) and nothing unfinished is left. A download that
//! is merely paused or still checking its files counts as left, so a rule
//! that sleeps the PC never fires while something is still to come; a failed
//! or removed one is let go. A torrent that was already complete when the
//! app started (it only re-checks its files) never counts as a completion.

use std::collections::HashSet;

/// What a torrent is doing, as far as completion cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Live and unfinished.
    Downloading,
    /// Checking its files on disk.
    Checking,
    /// Paused (by the user or automation) and unfinished.
    Paused,
    /// Finished, seeding or stopped.
    Done,
    Failed,
}

#[derive(Debug, Default)]
pub struct Watch {
    /// Unfinished torrents (ids).
    pending: HashSet<usize>,
    /// Of those, the ones seen downloading in this run.
    downloaded: HashSet<usize>,
    completed: u32,
}

impl Watch {
    /// One look at all torrents. `Some(n)` = all downloads just completed,
    /// `n` of them since the last time; it fires once per such moment.
    pub fn observe(&mut self, torrents: &[(usize, Phase)]) -> Option<u32> {
        let present: HashSet<usize> = torrents.iter().map(|(id, _)| *id).collect();
        self.pending.retain(|id| present.contains(id));
        self.downloaded.retain(|id| present.contains(id));
        for (id, phase) in torrents {
            match phase {
                Phase::Downloading => {
                    self.pending.insert(*id);
                    self.downloaded.insert(*id);
                }
                Phase::Checking | Phase::Paused => {
                    self.pending.insert(*id);
                }
                Phase::Done => {
                    if self.pending.remove(id) && self.downloaded.remove(id) {
                        self.completed += 1;
                    }
                }
                Phase::Failed => {
                    self.pending.remove(id);
                    self.downloaded.remove(id);
                }
            }
        }
        if self.pending.is_empty() && self.completed > 0 {
            return Some(std::mem::take(&mut self.completed));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::Phase::{Checking, Done, Downloading, Failed, Paused};
    use super::*;

    #[test]
    fn it_fires_once_when_the_last_download_finishes() {
        let mut watch = Watch::default();
        assert_eq!(watch.observe(&[(1, Downloading), (2, Downloading)]), None);
        assert_eq!(watch.observe(&[(1, Done), (2, Downloading)]), None, "one is still going");
        assert_eq!(watch.observe(&[(1, Done), (2, Done)]), Some(2));
        assert_eq!(watch.observe(&[(1, Done), (2, Done)]), None, "only once per moment");
    }

    #[test]
    fn an_unfinished_paused_download_blocks_it_until_it_finishes() {
        let mut watch = Watch::default();
        watch.observe(&[(1, Downloading), (2, Paused)]);
        assert_eq!(watch.observe(&[(1, Done), (2, Paused)]), None, "2 is left, so not all are done");
        assert_eq!(watch.observe(&[(1, Done), (2, Downloading)]), None);
        assert_eq!(watch.observe(&[(1, Done), (2, Done)]), Some(2), "both finished since the last moment");
    }

    #[test]
    fn a_torrent_complete_at_startup_never_counts() {
        let mut watch = Watch::default();
        // Resumed from the last run: it only checks its files, then is complete.
        assert_eq!(watch.observe(&[(1, Checking)]), None);
        assert_eq!(watch.observe(&[(1, Done)]), None, "it never downloaded in this run");
        assert_eq!(watch.observe(&[(1, Done)]), None);
    }

    #[test]
    fn a_failed_or_removed_download_is_let_go() {
        let mut watch = Watch::default();
        watch.observe(&[(1, Downloading), (2, Downloading), (3, Paused)]);
        assert_eq!(watch.observe(&[(1, Done), (2, Failed), (3, Paused)]), None);
        assert_eq!(watch.observe(&[(1, Done), (2, Failed)]), Some(1), "removing the paused one leaves nothing pending");
    }

    #[test]
    fn nothing_fires_while_nothing_finished() {
        let mut watch = Watch::default();
        assert_eq!(watch.observe(&[]), None);
        assert_eq!(watch.observe(&[(1, Paused)]), None);
        assert_eq!(watch.observe(&[(1, Failed)]), None);
    }
}
