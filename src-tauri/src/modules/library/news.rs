//! Steam patch notes for a library game, without any API key.
//!
//! # Interface
//! - [`patch_notes`] answers from the cache while it is fresh; otherwise it
//!   resolves the Steam app id (cache → Ludusavi manifest cache → store
//!   search), fetches the news and stores it. Offline, the cached items come
//!   back marked `stale`.
//! - [`NewsSource`] is the network seam: [`SteamWeb`] in the app, a fake in
//!   tests.
//!
//! Item bodies leave this module as structural blocks of plain text
//! ([`patch_blocks`](super::patch_blocks)): the frontend never receives markup.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::Url;
use serde::{Deserialize, Serialize};

use super::patch_blocks::{self, PatchBlock};
use super::repo::{self, NewsCache};
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::markup::decode_entities;
use crate::core::title::{match_score, match_words, normalize_title};

/// A cached answer (including "no feed") is reused for this long.
const TTL_SECS: i64 = 6 * 3600;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchNote {
    pub id: String,
    pub title: String,
    pub published_at: i64,
    pub blocks: Vec<PatchBlock>,
    /// Always `https://`.
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchNotes {
    /// `None`: no Steam feed for this game.
    pub app_id: Option<u32>,
    pub items: Vec<PatchNote>,
    pub fetched_at: Option<i64>,
    /// Served from the cache because Steam could not be reached.
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StoreApp {
    pub id: u32,
    pub name: String,
}

/// One entry as Steam sends it (markup and all).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawNews {
    pub gid: String,
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub contents: String,
    #[serde(default)]
    pub date: i64,
}

pub trait NewsSource {
    async fn search_store(&self, title: &str) -> AppResult<Vec<StoreApp>>;
    /// `announcements_only` restricts to the developer's community posts.
    async fn news(&self, app_id: u32, announcements_only: bool) -> AppResult<Vec<RawNews>>;
}

/// The game being asked about.
pub struct NewsSubject {
    pub game_id: String,
    pub title: String,
    pub install_dir: String,
    /// Read from the local Steam manifest: certain, so it beats any lookup.
    pub steam_app_id: Option<u32>,
}

fn is_fresh(fetched_at: i64, now: i64) -> bool {
    now >= fetched_at && now - fetched_at < TTL_SECS
}

fn answer(cache: NewsCache, stale: bool) -> PatchNotes {
    PatchNotes { app_id: cache.app_id, items: cache.items, fetched_at: Some(cache.fetched_at), stale }
}

pub async fn patch_notes(
    db: &Db,
    source: &impl NewsSource,
    manifest_index: &Path,
    game: NewsSubject,
    force_refresh: bool,
    now: i64,
) -> AppResult<PatchNotes> {
    let title_key = normalize_title(&game.title);
    let id = game.game_id.clone();
    let cached = db.run(move |c| repo::news_cache(c, &id)).await?.filter(|c| c.title_key == title_key);
    if !force_refresh
        && let Some(cache) = cached.as_ref().filter(|c| is_fresh(c.fetched_at, now))
    {
        return Ok(answer(cache.clone(), false));
    }

    let fetched = async {
        let app_id = match game.steam_app_id.or_else(|| cached.as_ref().and_then(|c| c.app_id)) {
            Some(id) => Some(id),
            None => resolve_app_id(source, manifest_index, &game).await?,
        };
        let items = match app_id {
            Some(id) => {
                let mut raw = source.news(id, true).await?;
                if raw.is_empty() {
                    raw = source.news(id, false).await?;
                }
                to_notes(raw)
            }
            None => Vec::new(),
        };
        AppResult::Ok((app_id, items))
    }
    .await;

    let (app_id, items) = match fetched {
        Ok(found) => found,
        Err(err) => {
            return match cached {
                Some(cache) => {
                    tracing::warn!(error = %err, "patch notes unavailable, using the cache");
                    Ok(answer(cache, true))
                }
                None => Err(err),
            };
        }
    };
    let cache = NewsCache { title_key, app_id, items, fetched_at: now };
    let (id, row) = (game.game_id, cache.clone());
    db.run(move |c| repo::save_news_cache(c, &id, &row)).await?;
    Ok(answer(cache, false))
}

/// The `https` link of a cached item — its own page, or with `block` the video
/// or link at that index. The webview never supplies a URL.
pub async fn link_of(db: &Db, game_id: String, item_id: &str, block: Option<usize>) -> AppResult<String> {
    db.run(move |c| repo::news_cache(c, &game_id))
        .await?
        .and_then(|cache| cache.items.into_iter().find(|i| i.id == item_id))
        .and_then(|item| match block {
            None => item.url,
            Some(index) => match item.blocks.into_iter().nth(index) {
                Some(PatchBlock::YouTube { watch_url, .. }) => Some(watch_url),
                Some(PatchBlock::Link { url, .. }) => Some(url),
                _ => None,
            },
        })
        .as_deref()
        .and_then(https_url)
        .ok_or_else(|| AppError::NotFound("Yama notu bağlantısı".into()))
}

async fn resolve_app_id(
    source: &impl NewsSource,
    manifest_index: &Path,
    game: &NewsSubject,
) -> AppResult<Option<u32>> {
    let (path, title, dir) = (manifest_index.to_path_buf(), game.title.clone(), game.install_dir.clone());
    let from_manifest =
        tauri::async_runtime::spawn_blocking(move || manifest_app_id(&path, &title, Path::new(&dir))).await?;
    if from_manifest.is_some() {
        return Ok(from_manifest);
    }
    Ok(pick_store_app(&game.title, source.search_store(&game.title).await?))
}

/// The parts of `cache/ludusavi-index.json` this module reads. The file is
/// written by `cloud_save`; only its format is shared, no code.
#[derive(Deserialize)]
struct Index {
    #[serde(default)]
    games: Vec<IndexGame>,
    #[serde(default)]
    aliases: Vec<(String, String)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexGame {
    name: String,
    steam_id: Option<u32>,
}

/// Steam id of the manifest entry named like the game, or like its folder.
pub(super) fn manifest_app_id(index: &Path, title: &str, install_dir: &Path) -> Option<u32> {
    let index: Index = serde_json::from_slice(&std::fs::read(index).ok()?).ok()?;
    let folder = install_dir.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    [normalize_title(title), normalize_title(&folder)].into_iter().filter(|k| !k.is_empty()).find_map(|key| {
        let target = index.aliases.iter().find(|(alias, _)| normalize_title(alias) == key).map(|(_, t)| t.as_str());
        index
            .games
            .iter()
            .find(|g| normalize_title(&g.name) == key || Some(g.name.as_str()) == target)
            .and_then(|g| g.steam_id)
    })
}

/// The Steam id of each of `titles` in the manifest, by the game's own name:
/// an alias ("BG3") may be a program's name as well.
pub(super) fn manifest_app_ids(index: &Path, titles: &[String]) -> Vec<Option<u32>> {
    let read = std::fs::read(index).ok().and_then(|bytes| serde_json::from_slice::<Index>(&bytes).ok());
    let games: HashMap<String, u32> =
        read.into_iter().flat_map(|index| index.games).filter_map(|g| Some((normalize_title(&g.name), g.steam_id?))).collect();
    titles.iter().map(|title| games.get(&normalize_title(title)).copied()).collect()
}

/// Words a store may append to a game's name without it becoming another product.
pub(super) const EDITION_SUFFIXES: &[&str] = &[
    "edition", "definitive", "enhanced", "remastered", "complete", "goty", "game", "of", "the", "year", "deluxe",
    "ultimate", "special", "anniversary", "directors", "cut",
];

/// The store result that is this game: the same name, or the name plus edition
/// words — never a sequel, a spin-off, a soundtrack or a demo.
fn pick_store_app(title: &str, apps: Vec<StoreApp>) -> Option<u32> {
    // "Siege X" is still Siege; "Mortal Kombat X" is another game.
    pick_named(title, apps.iter().map(|a| (a.id, a.name.as_str())), |previous, word| previous == "siege" && word == "x")
}

/// [`pick_store_app`]'s rule for any list of `(what, name)`. `also(previous,
/// word)`: whether that store appends `word`, as written, after `previous`.
pub(super) fn pick_named<'a, T>(
    title: &str,
    found: impl Iterator<Item = (T, &'a str)> + Clone,
    also: impl Fn(&str, &str) -> bool,
) -> Option<T> {
    pick_exact(title, found.clone()).or_else(|| pick_edition(title, found, also))
}

/// The one with the same name. "2" and "II" are the same number, but the name
/// written like the title goes first: "Modern Warfare 2" is not the later
/// "Modern Warfare II" when the store also has "Modern Warfare 2 (2009)".
pub(super) fn pick_exact<'a, T>(title: &str, found: impl Iterator<Item = (T, &'a str)> + Clone) -> Option<T> {
    let written = |name: &str| match_words(name).into_iter().map(|(_, word)| word).collect::<String>();
    let wanted = written(title);
    let mut same = found.clone().filter(|(_, name)| match_score(title, name) == Some(1000));
    if let Some((what, _)) = same.clone().find(|(_, name)| written(name) == wanted) {
        return Some(what);
    }
    let (first, _) = same.next()?;
    let is_dated = |name: &str| {
        let name = written(name);
        name.strip_prefix(&wanted).is_some_and(|year| year.len() == 4 && year.chars().all(|c| c.is_ascii_digit()))
    };
    Some(found.clone().find(|(_, name)| is_dated(name)).map_or(first, |(what, _)| what))
}

/// The one named like the title plus edition words.
pub(super) fn pick_edition<'a, T>(
    title: &str,
    mut found: impl Iterator<Item = (T, &'a str)>,
    also: impl Fn(&str, &str) -> bool,
) -> Option<T> {
    let wanted = match_words(title);
    let is_edition = |name: &str| {
        let words = match_words(name);
        words.len() > wanted.len()
            && !wanted.is_empty()
            && words.iter().zip(&wanted).all(|((word, _), (wanted, _))| word == wanted)
            && (wanted.len()..words.len()).all(|i| {
                let written = words[i].1.as_str();
                EDITION_SUFFIXES.contains(&written) || also(&words[i - 1].1, written)
            })
    };
    found.find(|(_, name)| is_edition(name)).map(|(what, _)| what)
}

pub(super) fn https_url(raw: &str) -> Option<String> {
    Url::parse(raw.trim()).ok().filter(|u| u.scheme() == "https" && u.host_str().is_some()).map(String::from)
}

fn to_notes(raw: Vec<RawNews>) -> Vec<PatchNote> {
    let mut notes: Vec<PatchNote> = raw
        .into_iter()
        .map(|n| PatchNote {
            url: https_url(&n.url),
            title: decode_entities(n.title.trim()),
            blocks: patch_blocks::parse(&n.contents),
            id: n.gid,
            published_at: n.date,
        })
        .collect();
    notes.sort_by_key(|n| std::cmp::Reverse(n.published_at));
    notes
}

// ── Steam's public endpoints ─────────────────────────────────────────────

#[derive(Clone)]
pub struct SteamWeb {
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct StoreSearch {
    #[serde(default)]
    items: Vec<StoreApp>,
}

#[derive(Deserialize)]
struct NewsReply {
    appnews: AppNews,
}

#[derive(Deserialize)]
struct AppNews {
    #[serde(default)]
    newsitems: Vec<RawNews>,
}

impl SteamWeb {
    pub fn new() -> AppResult<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))
            .https_only(true)
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .build()?;
        Ok(Self { http })
    }

    async fn json<T: serde::de::DeserializeOwned>(&self, base: &str, query: &[(&str, &str)]) -> AppResult<T> {
        let url = Url::parse_with_params(base, query).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        let mut response = self.http.get(url).send().await?;
        if !response.status().is_success() {
            return Err(AppError::Remote(format!("Steam yanıt vermedi (HTTP {})", response.status().as_u16())));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if body.len() + chunk.len() > MAX_BODY_BYTES {
                return Err(AppError::Remote("Steam yanıtı beklenenden büyük".into()));
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|_| AppError::Remote("Steam yanıtı okunamadı".into()))
    }
}

impl NewsSource for SteamWeb {
    async fn search_store(&self, title: &str) -> AppResult<Vec<StoreApp>> {
        let reply: StoreSearch = self
            .json("https://store.steampowered.com/api/storesearch/", &[("term", title), ("l", "english"), ("cc", "US")])
            .await?;
        Ok(reply.items)
    }

    async fn news(&self, app_id: u32, announcements_only: bool) -> AppResult<Vec<RawNews>> {
        let id = app_id.to_string();
        // No `maxlength`: with it Steam strips the markup itself and glues
        // headings, bullets and paragraphs together. `clean_body` caps instead.
        let mut query = vec![("appid", id.as_str())];
        if announcements_only {
            query.extend([("count", "10"), ("feeds", "steam_community_announcements")]);
        } else {
            query.push(("count", "8"));
        }
        let reply: NewsReply = self.json("https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/", &query).await?;
        Ok(reply.appnews.newsitems)
    }
}

/// Where the manifest cache lives, relative to the app data dir.
pub fn manifest_index_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join("ludusavi-index.json")
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn only_https_links_survive() {
        assert_eq!(https_url("https://store.steampowered.com/news/1").as_deref(), Some("https://store.steampowered.com/news/1"));
        for bad in ["http://x.test", "file:///C:/a.exe", "javascript:alert(1)", "steam://run/1", ""] {
            assert_eq!(https_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_cache_expires_after_six_hours() {
        assert!(is_fresh(1_000, 1_000));
        assert!(is_fresh(1_000, 1_000 + TTL_SECS - 1));
        assert!(!is_fresh(1_000, 1_000 + TTL_SECS));
        // A clock set back must not freeze the cache.
        assert!(!is_fresh(1_000, 500));
    }

    #[test]
    fn the_store_pick_is_the_game_itself() {
        let app = |id, name: &str| StoreApp { id, name: name.into() };
        let found = vec![app(1, "Hades II"), app(2, "Hades Original Soundtrack"), app(3, "Hades")];
        assert_eq!(pick_store_app("Hades", found), Some(3));
        assert_eq!(pick_store_app("Hades", vec![app(1, "Hades II"), app(2, "Hades Demo")]), None);
        let siege = vec![app(9, "Tom Clancy's Rainbow Six® Siege X")];
        assert_eq!(pick_store_app("Tom Clancy's Rainbow Six Siege", siege), Some(9));
        assert_eq!(pick_store_app("Mortal Kombat", vec![app(9, "Mortal Kombat 10")]), None, "a sequel's number");
        assert_eq!(pick_store_app("League of Legends", vec![app(4, "League of Maidens")]), None);
        // A game that is not on Steam must not borrow a spin-off's feed.
        assert_eq!(pick_store_app("Minecraft", vec![app(5, "Minecraft Dungeons"), app(6, "Minecraft Legends")]), None);
        assert_eq!(pick_store_app("Control", vec![app(7, "Control Freak")]), None);
        assert_eq!(pick_store_app("Control", vec![app(8, "Control Ultimate Edition")]), Some(8));
    }

    /// Records its calls; `online = false` fails them.
    struct FakeSteam {
        online: bool,
        apps: Vec<StoreApp>,
        calls: Mutex<Vec<String>>,
    }

    impl FakeSteam {
        fn new(online: bool) -> Self {
            Self { online, apps: vec![StoreApp { id: 42, name: "Hades".into() }], calls: Mutex::default() }
        }

        fn call(&self, what: &str) -> AppResult<()> {
            if let Ok(mut calls) = self.calls.lock() {
                calls.push(what.into());
            }
            if self.online { Ok(()) } else { Err(AppError::Remote("offline".into())) }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().map(|c| c.clone()).unwrap_or_default()
        }
    }

    impl NewsSource for FakeSteam {
        async fn search_store(&self, _: &str) -> AppResult<Vec<StoreApp>> {
            self.call("search")?;
            Ok(self.apps.clone())
        }

        async fn news(&self, _: u32, announcements_only: bool) -> AppResult<Vec<RawNews>> {
            self.call(if announcements_only { "announcements" } else { "all" })?;
            if announcements_only {
                return Ok(Vec::new());
            }
            let url = "https://store.steampowered.com/news/1".to_owned();
            Ok(vec![RawNews { gid: "1".into(), title: "Patch".into(), url, contents: "[b]x[/b]".into(), date: 5 }])
        }
    }

    fn library() -> AppResult<Db> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            c.execute(
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at)
                 VALUES ('g', 'Hades', 'C:\\G\\h.exe', 'C:\\G', 0, 0)",
                [],
            )?;
            Ok(())
        })?;
        Ok(db)
    }

    async fn ask(db: &Db, steam: &FakeSteam, title: &str, force: bool, now: i64) -> AppResult<PatchNotes> {
        let subject =
            NewsSubject { game_id: "g".into(), title: title.into(), install_dir: "C:\\G".into(), steam_app_id: None };
        patch_notes(db, steam, Path::new("no-manifest.json"), subject, force, now).await
    }

    #[tokio::test]
    async fn notes_are_cached_refreshed_and_survive_going_offline() -> AppResult<()> {
        let db = library()?;
        let steam = FakeSteam::new(true);
        let first = ask(&db, &steam, "Hades", false, 100).await?;
        assert_eq!((first.app_id, first.items.len(), first.stale), (Some(42), 1, false));
        assert_eq!(steam.calls(), ["search", "announcements", "all"]);

        // Fresh: nothing is asked again.
        ask(&db, &steam, "Hades", false, 200).await?;
        assert_eq!(steam.calls().len(), 3);
        // "Yenile": fetched again, the app id is not searched twice.
        ask(&db, &steam, "Hades", true, 300).await?;
        assert_eq!(steam.calls()[3..], ["announcements", "all"]);

        let offline = ask(&db, &FakeSteam::new(false), "Hades", false, 300 + TTL_SECS).await?;
        assert_eq!((offline.items.len(), offline.stale, offline.fetched_at), (1, true, Some(300)));
        assert_eq!(link_of(&db, "g".into(), "1", None).await?, "https://store.steampowered.com/news/1");
        assert!(link_of(&db, "g".into(), "2", None).await.is_err());
        // Block 0 of the fake item is a paragraph: nothing to open.
        assert!(link_of(&db, "g".into(), "1", Some(0)).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn a_game_without_a_feed_is_remembered_until_it_is_renamed() -> AppResult<()> {
        let db = library()?;
        let steam = FakeSteam::new(true);
        let none = ask(&db, &steam, "League of Legends", false, 100).await?;
        assert_eq!((none.app_id, none.items.len()), (None, 0));
        ask(&db, &steam, "League of Legends", false, 200).await?;
        assert_eq!(steam.calls(), ["search"]);
        assert_eq!(ask(&db, &steam, "Hades", false, 200).await?.app_id, Some(42));
        Ok(())
    }

    #[tokio::test]
    async fn a_cache_row_from_before_blocks_is_fetched_again() -> AppResult<()> {
        let db = library()?;
        db.run_blocking(|c| {
            c.execute(
                "INSERT INTO game_news_cache (game_id, title_key, steam_app_id, items_json, fetched_at)
                 VALUES ('g', 'hades', 42, '[{\"id\":\"1\",\"title\":\"t\",\"publishedAt\":1,\"lines\":[],\"url\":null}]', 100)",
                [],
            )?;
            Ok(())
        })?;
        let steam = FakeSteam::new(true);
        let notes = ask(&db, &steam, "Hades", false, 101).await?;
        assert_eq!(notes.items[0].title, "Patch");
        assert!(!steam.calls().is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn offline_without_a_cache_is_an_error() -> AppResult<()> {
        assert!(ask(&library()?, &FakeSteam::new(false), "Hades", false, 100).await.is_err());
        Ok(())
    }

    #[test]
    fn a_number_written_like_the_title_goes_first() {
        let pick = |title: &str, names: &[&'static str]| pick_exact(title, names.iter().map(|name| (*name, *name)));
        let duty = ["Call of Duty: Modern Warfare II", "Call of Duty: Modern Warfare 2 (2009)", "Call of Duty: Modern Warfare 2 Bundle"];
        assert_eq!(pick("Call of Duty Modern Warfare 2", &duty), Some(duty[1]));
        assert_eq!(pick("Call of Duty Modern Warfare II", &duty), Some(duty[0]));
        assert_eq!(pick("Star Wars Battlefront 2", &["STAR WARS: Battlefront II"]), Some("STAR WARS: Battlefront II"));
        assert_eq!(pick("Dead Space", &["Dead Space (2008)", "Dead Space"]), Some("Dead Space"));
        assert_eq!(pick("Dead Space", &["Dead Space (2008)"]), None);
    }

    #[test]
    fn an_x_is_only_siege_s() {
        let pick = |title: &str, name: &str| pick_store_app(title, vec![StoreApp { id: 1, name: name.into() }]);
        assert_eq!(pick("Rainbow Six Siege", "Rainbow Six Siege X"), Some(1));
        assert_eq!(pick("Mortal Kombat", "Mortal Kombat X"), None);
    }

    #[test]
    fn the_manifest_cache_supplies_the_app_id() -> AppResult<()> {
        let path = std::env::temp_dir().join(format!("vanta-index-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(
            &path,
            r#"{"format":2,"games":[{"name":"Baldur's Gate 3","paths":[],"steamId":1086940}],"aliases":[["BG3","Baldur's Gate 3"]]}"#,
        )?;
        let found = |title: &str, dir: &str| manifest_app_id(&path, title, Path::new(dir));
        assert_eq!(found("Baldurs Gate 3", "C:\\x"), Some(1_086_940));
        assert_eq!(found("BG3", "C:\\x"), Some(1_086_940));
        assert_eq!(found("Renamed", "D:\\common\\Baldurs Gate 3"), Some(1_086_940));
        assert_eq!(found("Stellaris", "C:\\x"), None);
        std::fs::remove_file(&path)?;
        Ok(())
    }
}
