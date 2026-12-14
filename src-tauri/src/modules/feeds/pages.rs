//! The pure parts of listing pages: fixed 8-card pages over one deduplicated
//! stream of the source's live listing, the small in-memory cache of source
//! pages, and the LRU limit of the cover files. No network, no database.
//!
//! Page 1 is the stored list (its first [`PAGE_SIZE`] downloadable items).
//! Page N ≥ 2 is a slice of the *stream*: the live listing's cards in order
//! (source page 1, 2, 3…), without the ones page 1 already shows and without
//! repeats. A short source page therefore hands its gap to the next one and a
//! long one carries its extra cards over: every page has exactly
//! [`PAGE_SIZE`] cards until the listing ends, and no card is on two pages.

use std::collections::{HashSet, VecDeque};
use std::hash::Hash;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Cards on every page: four rows of the two-column grid.
pub const PAGE_SIZE: usize = 8;
/// Source pages kept in memory: a deep page needs every source page before it.
pub const PAGE_CACHE: usize = 64;
/// A cached source page older than this is fetched again.
pub const PAGE_TTL: Duration = Duration::from_secs(15 * 60);
/// Cover files kept in the cache folder.
pub const MAX_COVER_FILES: usize = 60;

/// Stream cards that must be collected before page `page` (≥ 2) can be cut:
/// every card up to its end.
pub fn needed_for(page: u32) -> usize {
    usize::try_from(page.saturating_sub(1)).unwrap_or(usize::MAX).saturating_mul(PAGE_SIZE)
}

/// Appends the cards of one source page that are neither on page 1 nor already
/// in the stream (`seen` starts as page 1's keys and grows).
pub fn extend_unique<T: Clone, K: Eq + Hash>(stream: &mut Vec<T>, seen: &mut HashSet<K>, cards: &[T], key: impl Fn(&T) -> K) {
    for card in cards {
        if seen.insert(key(card)) {
            stream.push(card.clone());
        }
    }
}

/// Page `page` (≥ 2) of the stream: [`PAGE_SIZE`] cards, fewer only where the listing ends.
pub fn slice_page<T: Clone>(stream: &[T], page: u32) -> Vec<T> {
    let start = needed_for(page).saturating_sub(PAGE_SIZE).min(stream.len());
    let end = start.saturating_add(PAGE_SIZE).min(stream.len());
    stream[start..end].to_vec()
}

/// The stored list cannot fill page 1: the refresh also stores the source's
/// second page.
pub fn first_page_short(stored_downloadable: u32) -> bool {
    usize::try_from(stored_downloadable).unwrap_or(usize::MAX) < PAGE_SIZE
}

/// `(source or None for all, source page number)`.
pub type PageKey = (Option<i64>, u32);

/// The last fetched source pages, newest use first.
pub struct PageCache<T> {
    max: usize,
    ttl: Duration,
    entries: VecDeque<(PageKey, Instant, Arc<Vec<T>>)>,
}

impl<T> PageCache<T> {
    pub fn new(max: usize, ttl: Duration) -> Self {
        Self { max, ttl, entries: VecDeque::new() }
    }

    pub fn get(&mut self, key: PageKey, now: Instant) -> Option<Arc<Vec<T>>> {
        let at = self.entries.iter().position(|(k, ..)| *k == key)?;
        let (_, stored, page) = self.entries.remove(at)?;
        if now.saturating_duration_since(stored) > self.ttl {
            return None;
        }
        self.entries.push_front((key, stored, page.clone()));
        Some(page)
    }

    pub fn put(&mut self, key: PageKey, now: Instant, page: Vec<T>) -> Arc<Vec<T>> {
        self.entries.retain(|(k, ..)| *k != key);
        let page = Arc::new(page);
        self.entries.push_front((key, now, page.clone()));
        self.entries.truncate(self.max);
        page
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Keeps the `keep` most recently used files of `dir` and removes the rest.
/// A file's use time is its modified time (`touch` renews it).
pub fn prune_files(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, std::path::PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH), e.path()))
        .collect();
    if files.len() <= keep {
        return;
    }
    files.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    for (_, path) in files.into_iter().skip(keep) {
        if let Err(err) = std::fs::remove_file(&path) {
            tracing::debug!(error = %err, "could not remove an old cover");
        }
    }
}

/// Marks a cover file as just used.
pub fn touch(path: &Path) {
    if let Ok(file) = std::fs::File::options().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::AppResult;

    /// Cards are `(source page, position)`; the key is the card itself.
    fn source_page(page: u32, n: usize) -> Vec<(u32, usize)> {
        (0..n).map(|i| (page, i)).collect()
    }

    /// The stream after page 1 over the given source pages.
    fn stream_of(first_page: &[(u32, usize)], source_pages: &[Vec<(u32, usize)>]) -> Vec<(u32, usize)> {
        let mut seen: HashSet<(u32, usize)> = first_page.iter().copied().collect();
        let mut stream = Vec::new();
        for cards in source_pages {
            extend_unique(&mut stream, &mut seen, cards, |c| *c);
        }
        stream
    }

    #[test]
    fn page_one_then_page_two_show_eight_different_cards_each() {
        // The source's first page has 7 downloadable releases; the refresh stored
        // its second page too, so page 1 = those 7 + the first of page two.
        let (one, two, three) = (source_page(1, 7), source_page(2, 10), source_page(3, 10));
        let first_page: Vec<_> = one.iter().chain(two.iter()).copied().take(PAGE_SIZE).collect();
        assert_eq!(first_page.len(), 8);

        let stream = stream_of(&first_page, &[one, two, three]);
        let second = slice_page(&stream, 2);
        let third = slice_page(&stream, 3);
        assert_eq!(second.len(), 8, "a full page");
        assert_eq!(third.len(), 8, "the page after it too");
        assert!(second.iter().all(|c| !first_page.contains(c)), "nothing of page 1 again");
        assert!(third.iter().all(|c| !second.contains(c)), "nothing of page 2 again");
        assert_eq!(second.first(), Some(&(2, 1)), "page 2 starts right after what page 1 borrowed");
        assert_eq!(third.first(), Some(&(2, 9)), "the extra card of source page 2 moves to page 3");
    }

    #[test]
    fn thin_and_repeating_source_pages_still_make_full_pages() {
        // 3 cards, then a page repeating one of them (a sticky post), then plenty.
        let pages = vec![source_page(1, 3), vec![(1, 2), (2, 0), (2, 1)], source_page(3, 12)];
        let stream = stream_of(&[], &pages);
        assert_eq!(stream.len(), 3 + 2 + 12, "the repeat is dropped");
        let page_two = slice_page(&stream, 2);
        assert_eq!(page_two.len(), 8);
        assert_eq!(page_two[5], (3, 0), "the gap is filled from the next source page");
        assert_eq!(slice_page(&stream, 3).len(), 8);
        assert_eq!(slice_page(&stream, 4).len(), 1, "the listing ends");
        assert!(slice_page(&stream, 9).is_empty(), "past the end");
    }

    #[test]
    fn how_many_cards_a_page_needs() {
        assert_eq!((needed_for(2), needed_for(3), needed_for(50)), (8, 16, 392));
        assert!(first_page_short(7) && !first_page_short(8) && !first_page_short(30));
    }

    #[test]
    fn the_page_cache_keeps_the_last_few_and_expires() {
        let start = Instant::now();
        let mut cache: PageCache<u8> = PageCache::new(3, Duration::from_secs(60));
        for page in 2..=5 {
            cache.put((None, page), start, vec![page as u8]);
        }
        assert_eq!(cache.len(), 3);
        assert!(cache.get((None, 2), start).is_none(), "the oldest was evicted");
        assert!(cache.get((None, 3), start).is_some());
        // Using page 3 made it the newest: adding one more evicts page 4.
        cache.put((None, 6), start, vec![6]);
        assert!(cache.get((None, 4), start).is_none() && cache.get((None, 3), start).is_some());
        assert!(cache.get((Some(1), 3), start).is_none(), "another source is another page");
        assert!(cache.get((None, 3), start + Duration::from_secs(61)).is_none(), "expired");
        cache.clear();
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn the_cover_folder_keeps_only_the_most_recently_used_files() -> AppResult<()> {
        let dir = std::env::temp_dir().join(format!("vd-cover-lru-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let base = SystemTime::now() - Duration::from_secs(1_000);
        for n in 0..5_u64 {
            let path = dir.join(format!("{n}.jpg"));
            std::fs::write(&path, b"x")?;
            std::fs::File::options().write(true).open(&path)?.set_modified(base + Duration::from_secs(n * 10))?;
        }
        touch(&dir.join("0.jpg")); // the oldest was just used again
        prune_files(&dir, 3);
        let mut left: Vec<String> = std::fs::read_dir(&dir)?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["0.jpg", "3.jpg", "4.jpg"]);
        prune_files(&dir, 60);
        assert_eq!(std::fs::read_dir(&dir)?.count(), 3, "under the limit nothing goes");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
