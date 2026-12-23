//! Whether a folder is named like a known game, for the ones the scan is not
//! sure of (`scan_evidence::weigh`): asked at Steam, then at the Xbox store.
//!
//! # Interface
//! - [`known_games`] says it for a list of names. It never fails: a store that
//!   does not answer in time leaves the names as they were, not known.
//!
//! The name alone says little: Steam sells programs too, and has a game of
//! nearly every short word. So Steam must call the app a game, and enough
//! people must have reviewed it; the Xbox store tells neither, so there only a
//! name of two words or more counts. An unknown game stays "not sure".
//!
//! Only names leave this PC, never paths. For a name Cloud Save's list of games
//! has, its Steam id is asked first, and the name only when that is no known
//! game: the list gives a bare name to the older of two ("Prey").

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use serde::Deserialize;
use tokio::time::{Instant, timeout_at};

use super::news::{manifest_app_ids, pick_edition, pick_named};
use super::store_art::{Shops, XBOX_SEARCH, parse_xbox_search, without_edition, xbox_appends};
use crate::core::error::{AppError, AppResult};
use crate::core::steam_pictures::{STORE_ITEMS, STORE_SEARCH, parse_search};
use crate::core::title::{match_score, match_words};

/// More names than this are not asked: a whole drive of programs.
const MAX_NAMES: usize = 30;

/// How long the user waits at most, by question.
struct Patience {
    search: Duration,
    items: Duration,
    xbox: Duration,
}

const PATIENCE: Patience = Patience { search: Duration::from_secs(6), items: Duration::from_secs(3), xbox: Duration::from_secs(4) };

/// Programs share their names with games hardly anyone has played (0 to 80
/// reviews); a game on somebody's disk has thousands.
const MIN_REVIEWS: u32 = 500;
/// `StoreItem.type` of a game; a program is 6, a demo 1.
const GAME: u32 = 0;
/// Shorter names (letters and digits) are nobody's in particular.
const MIN_LETTERS: usize = 3;

/// For each of `names`, whether it is a known game's.
pub async fn known_games<W: Shops>(web: &W, index: &Path, names: &[String]) -> Vec<bool> {
    known_within(PATIENCE, web, index, names).await
}

async fn known_within<W: Shops>(patience: Patience, web: &W, index: &Path, names: &[String]) -> Vec<bool> {
    let mut known = vec![false; names.len()];
    let asked: Vec<(usize, &str)> = names.iter().map(String::as_str).enumerate().filter(|(_, name)| is_askable(name)).take(MAX_NAMES).collect();
    if asked.is_empty() {
        return known;
    }
    let (path, wanted) = (index.to_owned(), asked.iter().map(|(_, name)| (*name).to_owned()).collect::<Vec<_>>());
    let listed = tauri::async_runtime::spawn_blocking(move || manifest_app_ids(&path, &wanted)).await.unwrap_or_default();

    let games = Store::new(web, patience.items).played_games(listed.iter().flatten().copied().collect()).await;
    for ((i, _), id) in asked.iter().zip(&listed) {
        known[*i] = id.is_some_and(|id| games.contains(&id));
    }

    let left: Vec<(usize, &str)> = asked.into_iter().filter(|&(i, _)| !known[i]).collect();
    let (steam, next) = (Store::new(web, patience.search), AtomicUsize::new(0));
    // Three questions at a time.
    let lane = || steam.name_apps(&left, &next);
    let (first, second, third) = tokio::join!(lane(), lane(), lane());
    let apps: Vec<(usize, Vec<u32>)> = [first, second, third].into_iter().flatten().collect();
    let games = Store::new(web, patience.items).played_games(apps.iter().flat_map(|(_, ids)| ids).copied().collect()).await;
    for (i, ids) in &apps {
        known[*i] = ids.iter().any(|id| games.contains(id));
    }

    let left: Vec<(usize, &str)> = left.into_iter().filter(|&(i, name)| !known[i] && match_words(name).len() > 1).collect();
    let (xbox, next) = (Store::new(web, patience.xbox), AtomicUsize::new(0));
    let lane = || xbox.name_xbox_games(&left, &next);
    let (first, second, third) = tokio::join!(lane(), lane(), lane());
    for i in [first, second, third].into_iter().flatten() {
        known[i] = true;
    }
    known
}

fn is_askable(name: &str) -> bool {
    name.chars().filter(|c| c.is_alphanumeric()).count() >= MIN_LETTERS
}

/// One store, for as long as the user waits for it.
struct Store<'a, W> {
    web: &'a W,
    until: Instant,
    /// It failed once: it is not asked again.
    down: AtomicBool,
}

impl<'a, W: Shops> Store<'a, W> {
    fn new(web: &'a W, patience: Duration) -> Self {
        Self { web, until: Instant::now() + patience, down: AtomicBool::new(false) }
    }

    /// What `read` makes of the store's answer; `None` when there is none.
    async fn ask<T>(&self, address: &str, query: &[(&str, &str)], read: impl FnOnce(&[u8]) -> AppResult<T>) -> Option<T> {
        if self.down.load(Ordering::Relaxed) || Instant::now() >= self.until {
            return None;
        }
        let answer = timeout_at(self.until, self.web.answer(address, query)).await.ok()?;
        match answer.and_then(|body| read(&body)) {
            Ok(answer) => Some(answer),
            Err(_) => {
                // The error may hold the whole address, and with it a folder's name.
                tracing::warn!(store = address, "a store did not say whether names are games'");
                self.down.store(true, Ordering::Relaxed);
                None
            }
        }
    }

    /// The Steam apps behind the names no other lane has taken yet (`next`).
    async fn name_apps(&self, names: &[(usize, &str)], next: &AtomicUsize) -> Vec<(usize, Vec<u32>)> {
        let mut apps = Vec::new();
        while let Some(&(i, name)) = names.get(next.fetch_add(1, Ordering::Relaxed)) {
            apps.push((i, self.apps_named(name).await));
        }
        apps
    }

    /// Those of the names no other lane has taken yet that the Xbox store has.
    async fn name_xbox_games(&self, names: &[(usize, &str)], next: &AtomicUsize) -> Vec<usize> {
        let mut games = Vec::new();
        while let Some(&(i, name)) = names.get(next.fetch_add(1, Ordering::Relaxed)) {
            if self.is_at_xbox(name).await {
                games.push(i);
            }
        }
        games
    }

    /// Steam's apps of that name; for a name of several words also the one it
    /// sells as an edition of it. A folder called "… Edition" is also looked
    /// for without those words.
    async fn apps_named(&self, name: &str) -> Vec<u32> {
        for name in std::iter::once(name.to_owned()).chain(without_edition(name)) {
            let query = [("term", name.as_str()), ("l", "english"), ("cc", "US")];
            let Some(apps) = self.ask(STORE_SEARCH, &query, parse_search).await else { return Vec::new() };
            let mut found: Vec<u32> = apps.iter().filter(|(_, app)| match_score(&name, app) == Some(1000)).map(|(id, _)| *id).collect();
            if found.is_empty() && match_words(&name).len() > 1 {
                found.extend(pick_edition(&name, apps.iter().map(|(id, app)| (*id, app.as_str())), |_, _| false));
            }
            if !found.is_empty() {
                return found;
            }
        }
        Vec::new()
    }

    /// Those of `ids` that are games people have played.
    async fn played_games(&self, ids: HashSet<u32>) -> HashSet<u32> {
        if ids.is_empty() {
            return HashSet::new();
        }
        let ids: Vec<_> = ids.into_iter().map(|id| serde_json::json!({ "appid": id })).collect();
        let query = serde_json::json!({
            "ids": ids,
            "context": { "language": "english", "country_code": "US" },
            "data_request": { "include_reviews": true },
        });
        self.ask(STORE_ITEMS, &[("input_json", &query.to_string())], parse_played).await.unwrap_or_default()
    }

    async fn is_at_xbox(&self, name: &str) -> bool {
        let query = [("market", "US"), ("languages", "en-US"), ("productFamilyNames", "Games"), ("query", name)];
        let games = self.ask(XBOX_SEARCH, &query, parse_xbox_search).await.unwrap_or_default();
        pick_named(name, games.iter().map(|(id, game)| (id, game.as_str())), xbox_appends).is_some()
    }
}

#[derive(Deserialize)]
struct Answer {
    response: Items,
}

#[derive(Deserialize)]
struct Items {
    #[serde(default)]
    store_items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    appid: u32,
    #[serde(default, rename = "type")]
    kind: Option<u32>,
    #[serde(default)]
    reviews: Option<Reviews>,
}

#[derive(Deserialize)]
struct Reviews {
    #[serde(default)]
    summary_filtered: Option<Summary>,
}

#[derive(Deserialize)]
struct Summary {
    #[serde(default)]
    review_count: u32,
}

fn parse_played(body: &[u8]) -> AppResult<HashSet<u32>> {
    let answer: Answer = serde_json::from_slice(body).map_err(|_| AppError::Remote("Steam yanıtı okunamadı".into()))?;
    let reviews = |item: &Item| item.reviews.as_ref().and_then(|r| r.summary_filtered.as_ref()).map_or(0, |s| s.review_count);
    Ok(answer.response.store_items.iter().filter(|item| item.kind == Some(GAME) && reviews(item) >= MIN_REVIEWS).map(|item| item.appid).collect())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::core::net::NetError;

    /// Steam's apps `(id, name, type, reviews)` and the Xbox store's games.
    #[derive(Default)]
    struct FakeShops {
        steam: Vec<(u32, &'static str, u32, u32)>,
        xbox: Vec<&'static str>,
        down: &'static str,
        /// Never answers.
        silent: bool,
        asked: Mutex<Vec<String>>,
    }

    impl FakeShops {
        fn asked(&self, part: &str) -> usize {
            self.asked.lock().map(|asked| asked.iter().filter(|a| a.contains(part)).count()).unwrap_or_default()
        }
    }

    impl Shops for FakeShops {
        async fn answer(&self, address: &str, query: &[(&str, &str)]) -> AppResult<Vec<u8>> {
            if let Ok(mut asked) = self.asked.lock() {
                asked.push(format!("{address}?{query:?}"));
            }
            if self.silent {
                std::future::pending::<()>().await;
            }
            if !self.down.is_empty() && address.contains(self.down) {
                return Err(NetError::Timeout.into());
            }
            let of = |key: &str| query.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_lowercase()).unwrap_or_default();
            let answer = if address == STORE_SEARCH {
                let found = self.steam.iter().filter(|(_, name, ..)| name.to_lowercase().contains(&of("term")));
                serde_json::json!({ "items": found.map(|(id, name, ..)| serde_json::json!({ "type": "app", "id": id, "name": name })).collect::<Vec<_>>() })
            } else if address == STORE_ITEMS {
                let wanted = of("input_json");
                let found = self.steam.iter().filter(|(id, ..)| wanted.contains(&format!("\"appid\":{id}}}")));
                let item = |(id, _, kind, reviews): &(u32, &str, u32, u32)| serde_json::json!({ "appid": id, "type": kind, "reviews": { "summary_filtered": { "review_count": reviews } } });
                serde_json::json!({ "response": { "store_items": found.map(item).collect::<Vec<_>>() } })
            } else {
                let products: Vec<_> = self.xbox.iter().map(|name| serde_json::json!({ "ProductId": "9A", "Title": name, "Type": "Game" })).collect();
                serde_json::json!({ "Results": [{ "Products": products }] })
            };
            Ok(answer.to_string().into_bytes())
        }

        async fn picture(&self, _: &str) -> AppResult<Option<Vec<u8>>> {
            Ok(None)
        }
    }

    async fn known(shops: &FakeShops, names: &[&str]) -> Vec<bool> {
        let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        known_games(shops, Path::new("no-index.json"), &names).await
    }

    #[tokio::test]
    async fn a_played_game_is_known_a_program_and_a_namesake_are_not() {
        let shops = FakeShops {
            steam: vec![(1, "Factorio", 0, 195_000), (2, "Blender", 6, 95_000), (3, "Transmission", 0, 3), (4, "Factorio Demo", 1, 900), (5, "Insomnia", 0, 0), (6, "Insomnia", 0, 9_000)],
            ..FakeShops::default()
        };
        let names = ["Factorio", "Blender", "Transmission", "Rainmeter", "Insomnia"];
        assert_eq!(known(&shops, &names).await, [true, false, false, false, true]);
        assert_eq!(shops.asked("GetItems"), 1, "one question for all of them");
        assert_eq!(shops.asked("displaycatalog"), 0, "a single word is not asked there");
    }

    #[tokio::test]
    async fn an_edition_counts_only_for_a_name_of_several_words() {
        let shops = FakeShops { steam: vec![(1, "Bridge Ultimate Edition", 0, 9_000), (2, "Dead Island Definitive Edition", 0, 9_000), (3, "Mafia", 0, 9_000)], ..FakeShops::default() };
        assert_eq!(known(&shops, &["Bridge", "Dead Island", "Mafia Definitive Edition", "Dead Island 2"]).await, [false, true, true, false]);
    }

    #[tokio::test]
    async fn the_xbox_store_is_asked_for_what_steam_has_not() {
        let shops = FakeShops { xbox: vec!["Alan Wake 2", "Reaper", "Forza Horizon 5 Standard Edition"], ..FakeShops::default() };
        assert_eq!(known(&shops, &["Alan Wake 2", "Reaper", "Forza Horizon 5", "Forza Horizon"]).await, [true, false, true, false]);
    }

    #[tokio::test]
    async fn a_store_that_fails_is_asked_no_more_and_the_other_one_is() {
        let shops = FakeShops { xbox: vec!["Alan Wake 2"], down: "steampowered", ..FakeShops::default() };
        let mut names = vec!["Alan Wake 2"];
        names.extend(["Some Program"; 12]);
        let answers = known(&shops, &names).await;
        assert_eq!(answers.iter().filter(|known| **known).count(), 1);
        assert!(answers[0]);
        assert!(shops.asked("storesearch") <= 3, "one for each lane at most");
    }

    #[tokio::test]
    async fn nobody_waits_long_for_a_silent_store() -> AppResult<()> {
        let shops = FakeShops { silent: true, ..FakeShops::default() };
        let short = Duration::from_millis(20);
        let names = ["Alan Wake 2".to_owned(), "Factorio".to_owned()];
        let answer = known_within(Patience { search: short, items: short, xbox: short }, &shops, Path::new("no-index.json"), &names);
        let answer = tokio::time::timeout(Duration::from_secs(5), answer).await.map_err(|_| AppError::from(NetError::Timeout))?;
        assert_eq!(answer, [false, false]);
        Ok(())
    }

    #[tokio::test]
    async fn too_many_or_too_short_names_are_not_asked() {
        let shops = FakeShops { steam: vec![(1, "X4", 0, 9_000)], ..FakeShops::default() };
        assert_eq!(known(&shops, &["X4", "+-"]).await, [false, false]);
        assert_eq!(shops.asked(""), 0);
        let many = vec!["Program"; MAX_NAMES + 20];
        assert_eq!(known(&shops, &many).await.len(), many.len());
        assert_eq!(shops.asked("storesearch"), MAX_NAMES);
    }

    /// Asks the real stores: `cargo test -- --ignored real_stores`.
    #[tokio::test]
    #[ignore = "network"]
    async fn the_real_stores_tell_games_from_programs() -> AppResult<()> {
        let names = ["Factorio", "Dwarf Fortress", "Alan Wake 2", "Blender", "Transmission", "Obsidian", "Rainmeter"].map(str::to_owned);
        let start = Instant::now();
        let known = known_games(&crate::modules::library::store_art::ShopWeb::new()?, Path::new("no-index.json"), &names).await;
        assert_eq!(known, [true, true, true, false, false, false, false], "{:?}", start.elapsed());
        Ok(())
    }

    #[tokio::test]
    async fn a_listed_game_is_asked_by_its_id_not_its_name() -> AppResult<()> {
        let index = std::env::temp_dir().join(format!("vanta-names-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(&index, r#"{"format":2,"games":[{"name":"Football Manager 2024","paths":[],"steamId":7}],"aliases":[["FM24","Football Manager 2024"]]}"#)?;
        // Not for sale any more: the search does not know it.
        let shops = FakeShops { steam: vec![(7, "", 0, 28_000)], ..FakeShops::default() };
        let names = ["Football Manager 2024".to_owned()];
        assert_eq!(known_games(&shops, &index, &names).await, [true]);
        assert_eq!((shops.asked("storesearch"), shops.asked("Football")), (0, 0));

        // The list means an older game than the one everybody plays.
        std::fs::write(&index, r#"{"format":2,"games":[{"name":"Prey","paths":[],"steamId":3970}],"aliases":[]}"#)?;
        let shops = FakeShops { steam: vec![(3970, "", 14, 22), (480_490, "Prey", 0, 38_000)], ..FakeShops::default() };
        assert_eq!(known_games(&shops, &index, &["Prey".to_owned()]).await, [true]);
        std::fs::remove_file(&index)?;
        Ok(())
    }
}
