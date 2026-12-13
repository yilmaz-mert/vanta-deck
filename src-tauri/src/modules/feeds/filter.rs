//! Which items mention what the user cares about, and one page of them. Pure.

use crate::core::title::{has_words, normalize_title};

use super::model::{FeedItem, ItemFilter, ItemPage, Scope};

/// A game title or keyword shorter than this (normalized) is too common to match.
const MIN_KEY_CHARS: usize = 3;
pub const MAX_PAGE: u32 = 100;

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
}

impl Matcher {
    pub fn new(library_titles: &[String], keywords: &[String]) -> Self {
        Self { games: keys(library_titles), keywords: keys(keywords) }
    }

    pub fn mentions(&self, title: &str, summary: &str) -> Mentions {
        let text = normalize_title(&format!("{title} {summary}"));
        let hits = |keys: &[Key]| -> Vec<String> {
            keys.iter().filter(|k| has_words(&text, &k.words)).map(|k| k.label.clone()).collect()
        };
        Mentions { games: hits(&self.games), keywords: hits(&self.keywords) }
    }
}

/// Matches every row, drops those outside `filter.scope`, and cuts one page.
pub fn select_page(rows: Vec<FeedItem>, matcher: &Matcher, filter: &ItemFilter) -> ItemPage {
    let mut kept: Vec<FeedItem> = rows
        .into_iter()
        .filter_map(|mut item| {
            let m = matcher.mentions(&item.title, &item.summary);
            let wanted = match filter.scope {
                Scope::All => true,
                Scope::Library => !m.games.is_empty(),
                Scope::Keywords => !m.keywords.is_empty(),
            };
            item.matches = m.games.into_iter().chain(m.keywords).collect();
            wanted.then_some(item)
        })
        .collect();
    let total = u32::try_from(kept.len()).unwrap_or(u32::MAX);
    let limit = usize::try_from(filter.limit.clamp(1, MAX_PAGE)).unwrap_or(30);
    let offset = usize::try_from(filter.offset).unwrap_or(usize::MAX).min(kept.len());
    kept.drain(..offset);
    kept.truncate(limit);
    ItemPage { items: kept, total }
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
            image_path: None,
            published_at: None,
            read: false,
            matches: vec![],
        }
    }

    fn matcher() -> Matcher {
        Matcher::new(&["Hades".into(), "Hollow Knight: Silksong".into(), "Go".into()], &["gpu driver".into()])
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
}
