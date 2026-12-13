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
//! Item bodies leave this module as plain text lines ([`clean_body`]): the
//! frontend never receives markup.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use reqwest::Url;
use serde::{Deserialize, Serialize};

use super::repo::{self, NewsCache};
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::title::{match_score, normalize_title};

/// A cached answer (including "no feed") is reused for this long.
const TTL_SECS: i64 = 6 * 3600;
const MAX_LINES: usize = 60;
const MAX_LINE_CHARS: usize = 1_000;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchNote {
    pub id: String,
    pub title: String,
    pub published_at: i64,
    /// Plain text, one entry per line.
    pub lines: Vec<String>,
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
        let app_id = match cached.as_ref().and_then(|c| c.app_id) {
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

/// The `https` link of a cached item; the webview never supplies a URL.
pub async fn link_of(db: &Db, game_id: String, item_id: &str) -> AppResult<String> {
    db.run(move |c| repo::news_cache(c, &game_id))
        .await?
        .and_then(|cache| cache.items.into_iter().find(|i| i.id == item_id))
        .and_then(|item| item.url.as_deref().and_then(https_url))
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
fn manifest_app_id(index: &Path, title: &str, install_dir: &Path) -> Option<u32> {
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

/// Words a store may append to a game's name without it becoming another
/// product ("10" is a normalized "X", as in Siege X).
const EDITION_SUFFIXES: &[&str] = &[
    "10", "edition", "definitive", "enhanced", "remastered", "complete", "goty", "game", "of", "the", "year", "deluxe",
    "ultimate", "special", "anniversary", "directors", "cut",
];

/// The store result that is this game: the same name, or the name plus edition
/// words — never a sequel, a spin-off, a soundtrack or a demo.
fn pick_store_app(title: &str, apps: Vec<StoreApp>) -> Option<u32> {
    let wanted = normalize_title(title);
    let exact = apps.iter().find(|a| match_score(title, &a.name) == Some(1000));
    let edition = || {
        apps.iter().find(|a| {
            normalize_title(&a.name)
                .strip_prefix(&format!("{wanted} "))
                .is_some_and(|rest| rest.split(' ').all(|w| EDITION_SUFFIXES.contains(&w)))
        })
    };
    exact.or_else(edition).map(|a| a.id)
}

fn https_url(raw: &str) -> Option<String> {
    Url::parse(raw.trim()).ok().filter(|u| u.scheme() == "https" && u.host_str().is_some()).map(String::from)
}

fn to_notes(raw: Vec<RawNews>) -> Vec<PatchNote> {
    let mut notes: Vec<PatchNote> = raw
        .into_iter()
        .map(|n| PatchNote {
            url: https_url(&n.url),
            title: decode_entities(n.title.trim()),
            lines: clean_body(&n.contents),
            id: n.gid,
            published_at: n.date,
        })
        .collect();
    notes.sort_by_key(|n| std::cmp::Reverse(n.published_at));
    notes
}

// ── BBCode / HTML → plain text ───────────────────────────────────────────

type Pattern = LazyLock<Option<Regex>>;

/// Elements dropped together with their content.
static EMBEDS: Pattern = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?is)<script\b.*?(?:</script>|$)|<style\b.*?(?:</style>|$)",
        r"|\[img\b[^\]]*\][^\[]*(?:\[/img\])?|\[previewyoutube\b[^\]]*\][^\[]*(?:\[/previewyoutube\])?",
        r"|\[video\b[^\]]*\][^\[]*(?:\[/video\])?|\{STEAM_CLAN[A-Z_]*IMAGE\}\S*",
    ))
    .ok()
});
static BULLETS: Pattern = LazyLock::new(|| Regex::new(r"(?i)\[\*\]|<li\b[^>]*>").ok());
static BREAKS: Pattern = LazyLock::new(|| {
    Regex::new(r"(?i)\[/?(?:p|h[1-6]|list|olist|tr|quote|code)\b[^\]]*\]|<(?:br|/p|/div|/li|/h[1-6]|/tr|/ul|/ol)\b[^>]*>")
        .ok()
});
/// Remaining known tags; other bracketed text (`[PS5]`) stays.
static TAGS: Pattern = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\[/?(?:\*|b|i|u|s|strike|url|table|th|td|spoiler|noparse|hr|dynamiclink|carousel|expand|color|size|center)",
        r"(?:[= ][^\]\n]*)?\]|<[!/]?[a-z][^<>]*>",
    ))
    .ok()
});
/// A tag cut in half by Steam's length limit.
static CUT_TAG: Pattern = LazyLock::new(|| Regex::new(r"(?i)(?:\[/?[a-z*][^\]\n]*|<[!/]?[a-z][^<>\n]*)$").ok());

fn replace(pattern: &Pattern, text: String, with: &str) -> String {
    match pattern.as_ref() {
        Some(re) => re.replace_all(&text, with).into_owned(),
        None => text,
    }
}

static NUMERIC_ENTITY: Pattern = LazyLock::new(|| Regex::new(r"&#(x[0-9a-fA-F]{1,6}|[0-9]{1,7});").ok());

fn decode_entities(text: &str) -> String {
    let text = match NUMERIC_ENTITY.as_ref() {
        Some(re) => re.replace_all(text, |found: &regex::Captures<'_>| {
            let code = &found[1];
            let value = match code.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => code.parse().ok(),
            };
            value.and_then(char::from_u32).map_or_else(|| found[0].to_owned(), String::from)
        }),
        None => text.into(),
    };
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn capped(line: String) -> String {
    if line.chars().count() <= MAX_LINE_CHARS {
        return line;
    }
    let mut short: String = line.chars().take(MAX_LINE_CHARS).collect();
    short.push('…');
    short
}

/// Steam news markup as readable lines. The result is text, never markup to
/// be rendered.
pub fn clean_body(raw: &str) -> Vec<String> {
    // `\[` is Steam's literal bracket; park it where no tag pattern sees it.
    let mut text = raw.replace("\\[", "\u{1}");
    text = replace(&EMBEDS, text, " ");
    text = replace(&BULLETS, text, "\n• ");
    text = replace(&BREAKS, text, "\n");
    text = replace(&TAGS, text, "");
    text = replace(&CUT_TAG, text, "…");
    let text = decode_entities(&text).replace('\u{1}', "[");

    let mut lines = Vec::new();
    let mut bullet = false;
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line == "•" {
            bullet = true;
        } else if !line.is_empty() {
            let line = if std::mem::take(&mut bullet) && !line.starts_with('•') { format!("• {line}") } else { line };
            if lines.len() == MAX_LINES {
                lines.push("…".to_owned());
                break;
            }
            lines.push(capped(line));
        }
    }
    lines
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
    fn bbcode_and_html_become_plain_lines() {
        let raw = "[h1]Patch 7[/h1][img]{STEAM_CLAN_IMAGE}/1/a.png[/img]\n[p]Hello [b]world[/b] &amp; friends[/p]\
                   [list][*]Fixed [url=https://x.test/a]a crash[/url][*] Faster loads[/list]<br><p>Bye</p>";
        assert_eq!(clean_body(raw), ["Patch 7", "Hello world & friends", "• Fixed a crash", "• Faster loads", "Bye"]);
    }

    #[test]
    fn steams_current_markup_keeps_its_structure() {
        let raw = r#"[p][img src="{STEAM_CLAN_IMAGE}/1/a.jpg"][/img]
[/p][h2]🔧 [b]Fixes[/b][/h2][list][*][p]Fixed a crash.[/p][/*][/list][p][url="https://x.test/k" style="pill"]Known Issues[/url][/p]"#;
        assert_eq!(clean_body(raw), ["🔧 Fixes", "• Fixed a crash.", "Known Issues"]);
    }

    #[test]
    fn long_notes_are_cut_and_say_so() {
        let lines = clean_body(&"line\n".repeat(MAX_LINES + 5));
        assert_eq!((lines.len(), lines.last().map(String::as_str)), (MAX_LINES + 1, Some("…")));
        assert!(clean_body(&"a".repeat(MAX_LINE_CHARS + 1))[0].ends_with('…'));
    }

    #[test]
    fn scripts_are_dropped_and_cut_tags_trimmed() {
        assert_eq!(clean_body("A<script>alert(1)</script> <img src=x onerror=alert(2)>B"), ["A B"]);
        assert_eq!(clean_body("Read more [url=https://steamcommunity.com/games/1"), ["Read more …"]);
        assert_eq!(clean_body("See <a href=\"https://x"), ["See …"]);
    }

    #[test]
    fn literal_angle_brackets_and_numeric_entities_are_text() {
        assert_eq!(clean_body("when HP <half it heals\nnext line"), ["when HP <half it heals", "next line"]);
        assert_eq!(clean_body("Doc&#8217;s gadget &#x2014; new"), ["Doc’s gadget — new"]);
    }

    #[test]
    fn bracketed_words_that_are_not_tags_survive() {
        assert_eq!(clean_body(r"\[ GAMEPLAY ] [PS5] 2 < 3"), ["[ GAMEPLAY ] [PS5] 2 < 3"]);
    }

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
        let subject = NewsSubject { game_id: "g".into(), title: title.into(), install_dir: "C:\\G".into() };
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
        assert_eq!(link_of(&db, "g".into(), "1").await?, "https://store.steampowered.com/news/1");
        assert!(link_of(&db, "g".into(), "2").await.is_err());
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
    async fn offline_without_a_cache_is_an_error() -> AppResult<()> {
        assert!(ask(&library()?, &FakeSteam::new(false), "Hades", false, 100).await.is_err());
        Ok(())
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
