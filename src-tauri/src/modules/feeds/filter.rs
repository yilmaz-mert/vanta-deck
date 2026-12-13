//! Which items mention what the user cares about, and one page of them. Pure.

use crate::core::title::{has_words, normalize_title};

use super::model::{FeedItem, ItemFilter, ItemPage, Scope};

/// A game title or keyword shorter than this (normalized) is too common to match.
pub const MIN_KEY_CHARS: usize = 3;
pub const MAX_PAGE: u32 = 100;
/// Longer searches are cut: nothing readable needs more.
const MAX_QUERY_CHARS: usize = 200;

struct Key {
    label: String,
    words: String,
}

fn keys(labels: &[String]) -> Vec<Key> {
    labels
        .iter()
        .map(|label| Key { label: label.clone(), words: normalize_title(label) })
        .filter(|k| k.words.chars().count() >= MIN_KEY_CHARS)
        .collect()
}

/// What one item mentions.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Mentions {
    pub games: Vec<String>,
    pub keywords: Vec<String>,
}

pub struct Matcher {
    games: Vec<Key>,
    keywords: Vec<Key>,
    blocked: Vec<Key>,
}

impl Matcher {
    pub fn new(library_titles: &[String], keywords: &[String], blocked: &[String]) -> Self {
        Self { games: keys(library_titles), keywords: keys(keywords), blocked: keys(blocked) }
    }

    /// The title mentions a term the user asked to hide.
    pub fn is_blocked(&self, title: &str) -> bool {
        let text = normalize_title(title);
        self.blocked.iter().any(|k| has_words(&text, &k.words))
    }

    pub fn mentions(&self, title: &str, summary: &str) -> Mentions {
        let text = normalize_title(&format!("{title} {summary}"));
        let hits = |keys: &[Key]| -> Vec<String> {
            keys.iter().filter(|k| has_words(&text, &k.words)).map(|k| k.label.clone()).collect()
        };
        Mentions { games: hits(&self.games), keywords: hits(&self.keywords) }
    }
}

/// Every word of `query` starts a word of the item's title, summary, details or
/// source name (so typing "had" already finds "Hades"). An empty query matches.
fn answers(item: &FeedItem, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let details = item.meta.iter().map(|p| p.value.as_str()).collect::<Vec<_>>().join(" ");
    let text = format!(" {}", normalize_title(&format!("{} {} {} {}", item.title, item.summary, details, item.feed_title)));
    words.iter().all(|w| text.contains(&format!(" {w}")))
}

/// Matches every row, drops hidden titles and those outside `filter.scope`,
/// `filter.query` or `filter.downloadable_only`, and cuts one page.
pub fn select_page(rows: Vec<FeedItem>, matcher: &Matcher, filter: &ItemFilter) -> ItemPage {
    let query: String = filter.query.chars().take(MAX_QUERY_CHARS).collect();
    let words: Vec<String> = normalize_title(&query).split_whitespace().map(str::to_owned).collect();
    let mut hidden = 0u32;
    let mut kept: Vec<FeedItem> = rows
        .into_iter()
        .filter_map(|mut item| {
            let m = matcher.mentions(&item.title, &item.summary);
            let wanted = match filter.scope {
                Scope::All => true,
                Scope::Library => !m.games.is_empty(),
                Scope::Keywords => !m.keywords.is_empty(),
            } && (!filter.downloadable_only || item.download.is_some())
                && answers(&item, &words);
            item.matches = m.games.into_iter().chain(m.keywords).collect();
            if !wanted {
                return None;
            }
            if matcher.is_blocked(&item.title) {
                hidden += 1;
                return filter.show_hidden.then_some(item);
            }
            Some(item)
        })
        .collect();
    let total = u32::try_from(kept.len()).unwrap_or(u32::MAX);
    let limit = usize::try_from(filter.limit.clamp(1, MAX_PAGE)).unwrap_or(30);
    let offset = usize::try_from(filter.offset).unwrap_or(usize::MAX).min(kept.len());
    kept.drain(..offset);
    kept.truncate(limit);
    ItemPage { items: kept, total, hidden }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, title: &str, summary: &str) -> FeedItem {
        FeedItem {
            id,
            feed_id: 1,
            feed_title: "F".into(),
            title: title.into(),
            summary: summary.into(),
            has_link: true,
            meta: vec![],
            download: None,
            download_bytes: None,
            image_path: None,
            published_at: None,
            read: false,
            matches: vec![],
        }
    }

    fn matcher() -> Matcher {
        Matcher::new(&["Hades".into(), "Hollow Knight: Silksong".into(), "Go".into()], &["gpu driver".into()], &[])
    }

    fn hiding() -> Matcher {
        Matcher::new(&[], &[], &["weather".into(), "\"daily deal\"".into(), "Hades".into()])
    }

    #[test]
    fn games_match_as_whole_words_only() {
        let m = matcher().mentions("Hadesville opens", "A new town. Go go go.");
        assert_eq!(m, Mentions::default());
        let m = matcher().mentions("Hades gets a patch", "");
        assert_eq!(m.games, ["Hades"]);
    }

    #[test]
    fn punctuation_and_case_do_not_matter() {
        let m = matcher().mentions("HOLLOW KNIGHT - Silksong released!", "New GPU-driver is out");
        assert_eq!(m.games, ["Hollow Knight: Silksong"]);
        assert_eq!(m.keywords, ["gpu driver"]);
    }

    #[test]
    fn scope_and_paging() {
        let rows = vec![item(1, "Hades patch", ""), item(2, "Weather", ""), item(3, "GPU driver news", ""), item(4, "Hades 2", "")];
        let all = ItemFilter { limit: 2, ..ItemFilter::default() };
        let page = select_page(rows.clone(), &matcher(), &all);
        assert_eq!((page.total, page.items.len()), (4, 2));
        assert_eq!(page.items[0].matches, ["Hades"]);

        let lib = ItemFilter { scope: Scope::Library, limit: 10, ..ItemFilter::default() };
        assert_eq!(select_page(rows.clone(), &matcher(), &lib).items.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 4]);
        let kw = ItemFilter { scope: Scope::Keywords, limit: 10, ..ItemFilter::default() };
        assert_eq!(select_page(rows.clone(), &matcher(), &kw).items.len(), 1);

        let second = ItemFilter { offset: 3, limit: 10, ..ItemFilter::default() };
        assert_eq!(select_page(rows.clone(), &matcher(), &second).items.len(), 1);
        let beyond = ItemFilter { offset: 99, limit: 10, ..ItemFilter::default() };
        assert!(select_page(rows, &matcher(), &beyond).items.is_empty());
    }

    fn detailed(id: i64, title: &str, details: &[(&str, &str)]) -> FeedItem {
        let mut it = item(id, title, "");
        it.meta = details.iter().map(|(k, v)| super::super::model::MetaPair { key: (*k).into(), value: (*v).into() }).collect();
        it
    }

    fn ids(page: &ItemPage) -> Vec<i64> {
        page.items.iter().map(|i| i.id).collect()
    }

    #[test]
    fn search_needs_every_word_and_accepts_prefixes_and_accents() {
        let rows = vec![
            detailed(1, "Hades II patch notes", &[("Tür", "Action, Roguelike")]),
            detailed(2, "Weather today", &[("Boyut", "5 GB")]),
            item(3, "Çılgın Oyun çıktı", ""),
        ];
        let q = |text: &str| ItemFilter { query: text.into(), limit: 10, ..ItemFilter::default() };
        assert_eq!(ids(&select_page(rows.clone(), &matcher(), &q("had patch"))), [1]);
        assert_eq!(ids(&select_page(rows.clone(), &matcher(), &q("HADES 2"))), [1], "II is the same as 2");
        assert_eq!(ids(&select_page(rows.clone(), &matcher(), &q("roguelike"))), [1], "details are searched");
        assert_eq!(ids(&select_page(rows.clone(), &matcher(), &q("5 gb"))), [2]);
        assert_eq!(ids(&select_page(rows.clone(), &matcher(), &q("çılgın"))), [3]);
        assert_eq!(ids(&select_page(rows.clone(), &matcher(), &q("hades weather"))), Vec::<i64>::new());
        assert_eq!(select_page(rows, &matcher(), &q("   ")).total, 3, "a blank query shows everything");
    }

    #[test]
    fn hidden_titles_are_left_out_counted_and_shown_on_request() {
        let rows = vec![item(1, "Hades patch", ""), item(2, "Hadesville opens", ""), item(3, "Weather", ""), item(4, "Today: Daily Deal!", "")];
        let page = select_page(rows.clone(), &hiding(), &ItemFilter { limit: 10, ..ItemFilter::default() });
        assert_eq!((ids(&page), page.total, page.hidden), (vec![2], 1, 3), "Hadesville is not Hades");
        let shown = select_page(rows.clone(), &hiding(), &ItemFilter { limit: 10, show_hidden: true, ..ItemFilter::default() });
        assert_eq!((shown.total, shown.hidden), (4, 3));
        // Removing a rule brings the items back: nothing was deleted.
        assert_eq!(select_page(rows, &matcher(), &ItemFilter { limit: 10, ..ItemFilter::default() }).total, 4);
    }

    #[test]
    fn hidden_counts_only_what_the_other_filters_would_show() {
        let rows = vec![item(1, "Hades patch", ""), item(2, "Weather", "")];
        let page = select_page(rows, &hiding(), &ItemFilter { query: "patch".into(), limit: 10, ..ItemFilter::default() });
        assert_eq!((page.total, page.hidden), (0, 1));
    }

    #[test]
    fn downloadable_only_keeps_items_with_a_download() {
        let mut with = item(1, "Has link", "");
        with.download = Some(super::super::model::DownloadKind::Magnet);
        let rows = vec![with, item(2, "No link", "")];
        let page = select_page(rows, &matcher(), &ItemFilter { downloadable_only: true, limit: 10, ..ItemFilter::default() });
        assert_eq!(ids(&page), [1]);
    }
}
