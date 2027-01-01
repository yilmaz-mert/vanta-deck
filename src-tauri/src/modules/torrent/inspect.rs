//! Previews waiting for the user's answer. Pure (time is a parameter).
//!
//! A download can only be added from a preview that finished here: that is
//! what makes "nothing starts without confirmation" hold. Ids are never
//! reused; a preview is forgotten once added, cancelled, failed or stale.

use std::collections::HashMap;

use super::model::{Content, Preview};
use crate::core::error::{AppError, AppResult};
use crate::core::film_files::content_of;

/// Previews open at the same time.
pub const MAX_OPEN: usize = 8;
/// A preview older than this must be made again.
pub const TTL_SECS: i64 = 10 * 60;

/// A finished preview and the exact torrent it describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    pub preview: Preview,
    /// The `.torrent` (metadata) the preview was built from; adding uses these
    /// bytes, so what is downloaded is what was shown.
    pub torrent: Vec<u8>,
    /// Hex info hash, used to name the folder when the torrent has no name.
    pub info_hash: String,
    /// Torrent file index of each previewed file (padding files are skipped
    /// in the preview, so positions and indices differ).
    pub file_indices: Vec<usize>,
    /// Indices of padding files: always downloaded with any selection.
    pub padding_indices: Vec<usize>,
    /// Where it came from, for the log: `catalog`, `magnet` (pasted) or `file`.
    pub kind: &'static str,
}

impl Ready {
    /// What the chosen files are (`None` = all of them), told as for the whole.
    pub fn chosen_content(&self, selected: Option<&[usize]>) -> Option<Content> {
        let Some(selected) = selected else { return self.preview.content };
        let chosen = selected.iter().filter_map(|position| self.preview.files.get(*position));
        content_of(chosen.map(|file| (file.path.as_str(), file.bytes)))
    }

    /// The torrent file indices to pass to the engine for the user's choice
    /// of preview positions. `None` (everything) stays `None`; an empty choice
    /// or a position outside the list is refused.
    pub fn only_files(&self, selected: Option<Vec<usize>>) -> AppResult<Option<Vec<usize>>> {
        let Some(selected) = selected else { return Ok(None) };
        if selected.is_empty() {
            return Err(AppError::InvalidInput("En az bir dosya seçin".into()));
        }
        let positions: std::collections::BTreeSet<usize> = selected.into_iter().collect();
        if positions.iter().any(|p| *p >= self.file_indices.len()) {
            return Err(AppError::InvalidInput("Seçilen dosya torrentte yok".into()));
        }
        if positions.len() == self.file_indices.len() {
            return Ok(None);
        }
        let mut indices: Vec<usize> = positions.iter().map(|p| self.file_indices[*p]).chain(self.padding_indices.iter().copied()).collect();
        indices.sort_unstable();
        Ok(Some(indices))
    }
}

#[derive(Debug)]
enum Entry {
    Resolving,
    Ready(Box<Ready>),
    Failed,
}

#[derive(Debug, Default)]
pub struct Inspections {
    next: u64,
    entries: HashMap<u64, (i64, Entry)>,
}

impl Inspections {
    fn forget_stale(&mut self, now: i64) {
        self.entries.retain(|_, (started, _)| now - *started < TTL_SECS);
    }

    /// Opens a preview; its id goes with every update.
    pub fn begin(&mut self, now: i64) -> AppResult<u64> {
        self.forget_stale(now);
        self.entries.retain(|_, (_, entry)| !matches!(entry, Entry::Failed));
        if self.entries.len() >= MAX_OPEN {
            return Err(AppError::Conflict("Çok fazla açık önizleme var; birini tamamlayın ya da iptal edin".into()));
        }
        self.next += 1;
        self.entries.insert(self.next, (now, Entry::Resolving));
        Ok(self.next)
    }

    /// Records a finished preview. `false` when it was cancelled meanwhile.
    pub fn ready(&mut self, id: u64, ready: Ready) -> bool {
        match self.entries.get_mut(&id) {
            Some((_, entry @ Entry::Resolving)) => {
                *entry = Entry::Ready(Box::new(ready));
                true
            }
            _ => false,
        }
    }

    /// Records a failed preview. `false` when it was cancelled meanwhile.
    pub fn fail(&mut self, id: u64) -> bool {
        match self.entries.get_mut(&id) {
            Some((_, entry @ Entry::Resolving)) => {
                *entry = Entry::Failed;
                true
            }
            _ => false,
        }
    }

    pub fn cancel(&mut self, id: u64) {
        self.entries.remove(&id);
    }

    /// The confirmed preview, taken out (an id adds at most one download).
    pub fn take_ready(&mut self, id: u64, now: i64) -> AppResult<Ready> {
        self.forget_stale(now);
        match self.entries.remove(&id) {
            Some((_, Entry::Ready(ready))) => Ok(*ready),
            Some((started, Entry::Resolving)) => {
                self.entries.insert(id, (started, Entry::Resolving));
                Err(AppError::InvalidInput("Önizleme henüz hazır değil".into()))
            }
            _ => Err(AppError::InvalidInput("Önce torrent önizlenip onaylanmalı; bu önizleme yok ya da süresi doldu".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::PreviewFile;
    use super::*;

    fn ready(name: &str) -> Ready {
        Ready {
            preview: Preview { name: name.into(), total_bytes: 1, file_count: 1, files: vec![], content: None, destination: "D:\\x".into() },
            torrent: vec![1, 2, 3],
            info_hash: "00".into(),
            file_indices: vec![0],
            padding_indices: vec![],
            kind: "magnet",
        }
    }

    /// Files at torrent indices 0, 1, 3, 4 (index 2 is a padding file).
    fn four_files() -> Ready {
        Ready { file_indices: vec![0, 1, 3, 4], padding_indices: vec![2], ..ready("A") }
    }

    #[test]
    fn a_selection_is_checked_and_mapped_to_torrent_file_indices() -> AppResult<()> {
        let r = four_files();
        assert_eq!(r.only_files(None)?, None, "no selection = everything");
        assert_eq!(r.only_files(Some(vec![0, 1, 2, 3]))?, None, "all selected = everything");
        assert_eq!(r.only_files(Some(vec![3, 1, 1]))?, Some(vec![1, 2, 4]), "positions map to indices; padding always rides along");
        assert_eq!(r.only_files(Some(vec![0]))?, Some(vec![0, 2]));
        assert!(matches!(r.only_files(Some(vec![])), Err(AppError::InvalidInput(_))), "an empty selection is refused");
        assert!(matches!(r.only_files(Some(vec![0, 4])), Err(AppError::InvalidInput(_))), "outside the list");
        assert!(r.only_files(Some(vec![usize::MAX])).is_err());
        Ok(())
    }

    #[test]
    fn a_choice_that_leaves_only_the_film_is_a_film() {
        let file = |path: &str, bytes| PreviewFile { path: path.into(), bytes };
        let mut game = four_files();
        game.preview.files = vec![file("setup.exe", 5), file("fg-01.bin", 9_000), file("Making of.mkv", 700), file("read.txt", 1)];
        assert_eq!(game.chosen_content(None), None);
        assert_eq!(game.chosen_content(Some(&[0, 1, 2])), None);
        assert_eq!(game.chosen_content(Some(&[2, 3])), Some(Content::Video));
    }

    #[test]
    fn nothing_is_added_without_a_finished_preview() -> AppResult<()> {
        let mut open = Inspections::default();
        assert!(open.take_ready(42, 0).is_err(), "an id that was never previewed");
        let id = open.begin(0)?;
        assert!(matches!(open.take_ready(id, 1), Err(AppError::InvalidInput(m)) if m.contains("hazır değil")));
        assert!(open.ready(id, ready("A")));
        assert_eq!(open.take_ready(id, 2)?.preview.name, "A");
        assert!(open.take_ready(id, 3).is_err(), "one preview adds one download");
        Ok(())
    }

    #[test]
    fn failed_cancelled_and_stale_previews_cannot_be_added() -> AppResult<()> {
        let mut open = Inspections::default();
        let failed = open.begin(0)?;
        assert!(open.fail(failed));
        assert!(open.take_ready(failed, 1).is_err());

        let cancelled = open.begin(0)?;
        open.cancel(cancelled);
        assert!(!open.ready(cancelled, ready("late")), "a result after cancel is dropped");
        assert!(open.take_ready(cancelled, 1).is_err());

        let stale = open.begin(0)?;
        assert!(open.ready(stale, ready("old")));
        assert!(open.take_ready(stale, TTL_SECS).is_err());
        Ok(())
    }

    #[test]
    fn open_previews_are_bounded_and_ids_are_not_reused() -> AppResult<()> {
        let mut open = Inspections::default();
        let ids: Vec<u64> = (0..MAX_OPEN).map(|_| open.begin(0)).collect::<AppResult<_>>()?;
        assert!(open.begin(0).is_err());
        open.cancel(ids[0]);
        let next = open.begin(0)?;
        assert!(!ids.contains(&next));
        Ok(())
    }
}
