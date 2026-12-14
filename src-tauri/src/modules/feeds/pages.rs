//! The pure parts of live listing pages: topping a page up to an even, full
//! count from the next one, the small in-memory page cache, and the LRU limit
//! of the cover files. No network, no database.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Every page aims for at least this many cards (and an even count).
pub const MIN_PAGE_ITEMS: usize = 8;
/// Pages kept in memory.
pub const PAGE_CACHE: usize = 5;
/// A cached page older than this is fetched again.
pub const PAGE_TTL: Duration = Duration::from_secs(15 * 60);
/// Cover files kept in the cache folder.
pub const MAX_COVER_FILES: usize = 60;

/// `base` without its first `skip` cards (the ones the previous page already
/// borrowed), topped up from `next` to [`MIN_PAGE_ITEMS`] and an even count so
/// the two-column grid ends on a full row. Also returns how many cards were
/// borrowed: the next page skips exactly those.
pub fn top_up<T: Clone>(base: &[T], next: &[T], skip: usize) -> (Vec<T>, usize) {
    let own = base.get(skip..).unwrap_or_default();
    let target = own.len().max(MIN_PAGE_ITEMS).next_multiple_of(2);
    let borrowed = (target - own.len()).min(next.len());
    let mut page = own.to_vec();
    page.extend_from_slice(&next[..borrowed]);
    (page, borrowed)
}

/// Whether `top_up` needs the next page at all.
pub fn needs_top_up(base_len: usize, skip: usize) -> bool {
    let own = base_len.saturating_sub(skip);
    own < MIN_PAGE_ITEMS || own % 2 == 1
}

/// `(source or None for all, page number)`.
pub type PageKey = (Option<i64>, u32);

/// The last few fetched pages, newest use first, plus how many cards each page
/// borrowed from the one after it.
pub struct PageCache<T> {
    max: usize,
    ttl: Duration,
    entries: VecDeque<(PageKey, Instant, Arc<Vec<T>>)>,
    skips: HashMap<PageKey, usize>,
}

impl<T> PageCache<T> {
    pub fn new(max: usize, ttl: Duration) -> Self {
        Self { max, ttl, entries: VecDeque::new(), skips: HashMap::new() }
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

    /// Cards of this page the previous one already showed.
    pub fn skip(&self, key: PageKey) -> usize {
        self.skips.get(&key).copied().unwrap_or(0)
    }

    pub fn set_skip(&mut self, key: PageKey, borrowed: usize) {
        self.skips.insert(key, borrowed);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.skips.clear();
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

    fn cards(n: usize, from: usize) -> Vec<usize> {
        (from..from + n).collect()
    }

    #[test]
    fn seven_cards_become_eight_by_borrowing_one() {
        let (page, borrowed) = top_up(&cards(7, 0), &cards(10, 100), 0);
        assert_eq!((page.len(), borrowed), (8, 1));
        assert_eq!(page[7], 100, "the borrowed card is the next page's first");
    }

    #[test]
    fn full_even_pages_borrow_nothing_and_odd_ones_round_up() {
        assert_eq!(top_up(&cards(10, 0), &cards(10, 100), 0).1, 0);
        assert_eq!(top_up(&cards(9, 0), &cards(10, 100), 0), ([cards(9, 0), vec![100]].concat(), 1));
        assert_eq!(top_up(&cards(8, 0), &cards(10, 100), 0).1, 0);
        let (page, borrowed) = top_up(&cards(5, 0), &cards(10, 100), 0);
        assert_eq!((page.len(), borrowed), (8, 3), "thin pages reach the minimum");
        assert!(!needs_top_up(10, 0) && needs_top_up(7, 0) && needs_top_up(9, 0) && !needs_top_up(10, 2) && needs_top_up(10, 1));
    }

    #[test]
    fn what_the_previous_page_borrowed_is_not_shown_twice() {
        let first_base = cards(7, 0);
        let second_base = cards(10, 100);
        let third_base = cards(10, 200);
        let (first, borrowed) = top_up(&first_base, &second_base, 0);
        let (second, borrowed_again) = top_up(&second_base, &third_base, borrowed);
        assert!(first.iter().all(|c| !second.contains(c)), "no card on two pages");
        assert_eq!((second.len(), borrowed_again), (10, 1), "nine left, one borrowed to make ten");
        assert_eq!(second.last(), Some(&200));
    }

    #[test]
    fn an_exhausted_listing_leaves_what_there_is() {
        let (page, borrowed) = top_up(&cards(3, 0), &[], 0);
        assert_eq!((page.len(), borrowed), (3, 0));
        assert_eq!(top_up(&cards(3, 0), &cards(2, 50), 5).0, [50, 51], "skipping past the end shows only what is borrowed");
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
        cache.set_skip((None, 4), 2);
        assert_eq!(cache.skip((None, 4)), 2);
        cache.clear();
        assert_eq!((cache.len(), cache.skip((None, 4))), (0, 0));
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
