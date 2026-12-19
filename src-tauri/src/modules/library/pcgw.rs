//! A game's technical summary from PCGamingWiki, without any key.
//!
//! # Interface
//! - [`pcgw_info`] answers from the cache for 7 days; otherwise it finds the
//!   game's page (Steam app id, then title), reads its technical fields and
//!   stores them. Only an answer is stored: a timeout, a refusal (`429`,
//!   `5xx`…) or an unreadable reply leaves the cache alone, and an older row
//!   comes back marked `stale`.
//! - [`reference_url`] builds the only web addresses this feature opens
//!   ([`ReferenceTarget`]); the webview never supplies one.
//! - [`WikiApi`] is the network seam: [`PcgwWeb`] in the app, a fake in tests.
//!
//! The wiki's `cargoquery` action is closed to anonymous clients since August
//! 2026 (it needs an account's bot password), so this reads what the same
//! official `w/api.php` offers everyone: `action=idlookup` (app id → page),
//! `list=search` (title → page) and the page's own template fields — the
//! source its Cargo tables (`Game`, `Video`, `Input`) are filled from.

use std::time::Duration;

use reqwest::Url;
use serde::{Deserialize, Serialize};

use super::repo;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::net::{self, NetError, Validators};
use crate::core::title::match_score;

const API: &str = "https://www.pcgamingwiki.com/w/api.php";
const SITE: &str = "https://www.pcgamingwiki.com/";
const HLTB: &str = "https://howlongtobeat.com/";
const TTL_SECS: i64 = 7 * 24 * 3600;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(12);
const MAX_ENGINES: usize = 3;
const MAX_ENGINE_CHARS: usize = 60;

/// Whether the game does something by itself, only with a fix, or not at all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Support {
    True,
    Hackable,
    False,
    #[default]
    Unknown,
}

impl Support {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::True => "true",
            Self::Hackable => "hackable",
            Self::False => "false",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_stored(value: Option<&str>) -> Self {
        match value {
            Some("true") => Self::True,
            Some("hackable") => Self::Hackable,
            Some("false") => Self::False,
            _ => Self::Unknown,
        }
    }

    /// The wiki's own words. `limited` works, with caveats.
    fn from_wiki(value: &str) -> Self {
        match value {
            "true" | "limited" | "always on" => Self::True,
            "hackable" => Self::Hackable,
            "false" => Self::False,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Controller {
    Full,
    Partial,
    False,
    #[default]
    Unknown,
}

impl Controller {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Partial => "partial",
            Self::False => "false",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_stored(value: Option<&str>) -> Self {
        match value {
            Some("full") => Self::Full,
            Some("partial") => Self::Partial,
            Some("false") => Self::False,
            _ => Self::Unknown,
        }
    }

    /// From "controller support" and "full controller support".
    fn from_wiki(any: &str, full: &str) -> Self {
        match (Support::from_wiki(any), full) {
            (_, "true" | "always on") => Self::Full,
            (Support::True | Support::Hackable, _) => Self::Partial,
            (Support::False, _) => Self::False,
            (Support::Unknown, _) => Self::Unknown,
        }
    }
}

/// One game's row of `game_pcgw_cache`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PcgwSummary {
    pub found: bool,
    pub page_title: Option<String>,
    pub page_url: Option<String>,
    pub engine: Option<String>,
    pub ultrawide: Support,
    pub high_fps: Support,
    pub hdr: Support,
    pub controller: Controller,
    pub checked_at: i64,
}

/// What the webview gets: no address, only that there is a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PcgwInfo {
    pub found: bool,
    pub page_title: Option<String>,
    pub engine: Option<String>,
    pub ultrawide: Support,
    pub high_fps: Support,
    pub hdr: Support,
    pub controller: Controller,
    pub checked_at: i64,
    /// Out of date, and the wiki could not be reached just now.
    pub stale: bool,
}

impl PcgwInfo {
    fn new(s: PcgwSummary, stale: bool) -> Self {
        let PcgwSummary { found, page_title, page_url: _, engine, ultrawide, high_fps, hdr, controller, checked_at } = s;
        Self { found, page_title, engine, ultrawide, high_fps, hdr, controller, checked_at, stale }
    }
}

/// The game being asked about.
pub struct PcgwSubject {
    pub game_id: String,
    pub title: String,
    pub steam_app_id: Option<u32>,
}

pub trait WikiApi {
    /// The body of one `w/api.php` request.
    async fn get(&self, params: &[(&str, &str)]) -> AppResult<Vec<u8>>;
}

#[derive(Clone)]
pub struct PcgwWeb {
    http: reqwest::Client,
}

impl PcgwWeb {
    pub fn new() -> AppResult<Self> {
        Ok(Self { http: net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))? })
    }
}

impl WikiApi for PcgwWeb {
    async fn get(&self, params: &[(&str, &str)]) -> AppResult<Vec<u8>> {
        let url = address(API, params)?;
        let fetched = net::fetch_within(&self.http, url.as_str(), MAX_BODY_BYTES, &Validators::default(), TIMEOUT).await?;
        Ok(fetched.body.unwrap_or_default())
    }
}

fn address(base: &str, params: &[(&str, &str)]) -> AppResult<Url> {
    Url::parse_with_params(base, params).map_err(|e| AppError::InvalidInput(e.to_string()))
}

fn is_fresh(checked_at: i64, now: i64) -> bool {
    now >= checked_at && now - checked_at < TTL_SECS
}

/// The cached answer while it is fresh; `None` when a lookup is due. Asks
/// nothing online, so it needs no turn.
pub async fn fresh(db: &Db, game_id: &str, now: i64) -> AppResult<Option<PcgwInfo>> {
    let id = game_id.to_owned();
    let cached = db.run(move |c| repo::pcgw_cache(c, &id)).await?;
    Ok(cached.filter(|c| is_fresh(c.checked_at, now)).map(|c| PcgwInfo::new(c, false)))
}

pub async fn pcgw_info(
    db: &Db,
    api: &impl WikiApi,
    game: PcgwSubject,
    force_refresh: bool,
    now: i64,
) -> AppResult<PcgwInfo> {
    let id = game.game_id.clone();
    let cached = db.run(move |c| repo::pcgw_cache(c, &id)).await?;
    if !force_refresh
        && let Some(fresh) = cached.as_ref().filter(|c| is_fresh(c.checked_at, now))
    {
        return Ok(PcgwInfo::new(fresh.clone(), false));
    }
    let summary = match look_up(api, &game, now).await {
        Ok(summary) => summary,
        Err(err) => {
            tracing::warn!(error = %err, "PCGamingWiki unavailable; nothing remembered");
            return cached.map(|c| PcgwInfo::new(c, true)).ok_or(err);
        }
    };
    let (id, row) = (game.game_id, summary.clone());
    db.run(move |c| repo::save_pcgw_cache(c, &id, &row)).await?;
    Ok(PcgwInfo::new(summary, false))
}

/// `found: false` only when the wiki answered and has no page for the game.
async fn look_up(api: &impl WikiApi, game: &PcgwSubject, now: i64) -> AppResult<PcgwSummary> {
    let missing = PcgwSummary { checked_at: now, ..PcgwSummary::default() };
    let mut title = match game.steam_app_id {
        Some(app_id) => find_by_app_id(api, app_id).await?,
        None => None,
    };
    if title.is_none() {
        title = find_by_title(api, &game.title).await?;
    }
    let Some(title) = title else { return Ok(missing) };
    let page = [
        ("action", "query"),
        ("prop", "revisions"),
        ("rvprop", "content"),
        ("rvslots", "main"),
        ("redirects", "1"),
        ("titles", title.as_str()),
        ("format", "json"),
        ("formatversion", "2"),
    ];
    Ok(match parse_page(&api.get(&page).await?)? {
        Some((title, text)) => PcgwSummary { page_url: Some(page_url(&title)?), page_title: Some(title), checked_at: now, ..parse_fields(&text) },
        None => missing,
    })
}

async fn find_by_app_id(api: &impl WikiApi, app_id: u32) -> AppResult<Option<String>> {
    let id = app_id.to_string();
    let body = api
        .get(&[("action", "idlookup"), ("field", "steamappid"), ("value", &id), ("format", "json"), ("formatversion", "2")])
        .await?;
    parse_id_lookup(&body)
}

async fn find_by_title(api: &impl WikiApi, title: &str) -> AppResult<Option<String>> {
    let terms = search_terms(title);
    if terms.is_empty() {
        return Ok(None);
    }
    let body = api
        .get(&[
            ("action", "query"),
            ("list", "search"),
            ("srsearch", &terms),
            ("srnamespace", "0"),
            ("srlimit", "20"),
            ("srprop", ""),
            ("format", "json"),
            ("formatversion", "2"),
        ])
        .await?;
    // Only the game itself: never a sequel or a spin-off.
    Ok(parse_search(&body)?.into_iter().find(|name| match_score(title, name) == Some(1000)))
}

/// The title's words, without anything the search reads as syntax. A folder
/// name drops apostrophes ("Baldurs Gate 3"), so a final `s` may stand for
/// `'s`: the word is searched as a prefix without it.
fn search_terms(title: &str) -> String {
    let plain: String = title
        .chars()
        .filter(|c| !matches!(c, '™' | '®' | '©'))
        .map(|c| if c.is_alphanumeric() || matches!(c, '\'' | '’') { c } else { ' ' })
        .collect();
    let words = plain.split_whitespace().map(|word| word.trim_matches(['\'', '’'])).filter(|word| !word.is_empty());
    words
        .map(|word| match word.strip_suffix('s') {
            Some(stem) if stem.chars().count() >= 3 && stem.chars().all(char::is_alphanumeric) => format!("{stem}*"),
            _ => word.replace('’', "'"),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ── Reading the answers ──────────────────────────────────────────────────

/// A `200` that is no answer (an API error, a busy page) is a failure, never
/// "no such page".
fn read<T: serde::de::DeserializeOwned>(body: &[u8]) -> AppResult<T> {
    serde_json::from_slice(body).map_err(|err| {
        tracing::debug!(error = %err, "unreadable PCGamingWiki answer");
        NetError::Other.into()
    })
}

fn parse_id_lookup(body: &[u8]) -> AppResult<Option<String>> {
    #[derive(Deserialize)]
    struct Answer {
        idlookup: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        title: Title,
    }
    #[derive(Deserialize)]
    struct Title {
        #[serde(rename = "Page")]
        page: String,
    }
    let answer: Answer = read(body)?;
    Ok(answer.idlookup.into_iter().map(|row| row.title.page).find(|page| !page.trim().is_empty()))
}

fn parse_search(body: &[u8]) -> AppResult<Vec<String>> {
    #[derive(Deserialize)]
    struct Answer {
        query: Query,
    }
    #[derive(Deserialize)]
    struct Query {
        search: Vec<Hit>,
    }
    #[derive(Deserialize)]
    struct Hit {
        title: String,
    }
    let answer: Answer = read(body)?;
    Ok(answer.query.search.into_iter().map(|hit| hit.title).collect())
}

/// `(title, wikitext)`; `None` when the page does not exist.
fn parse_page(body: &[u8]) -> AppResult<Option<(String, String)>> {
    #[derive(Deserialize)]
    struct Answer {
        query: Query,
    }
    #[derive(Deserialize)]
    struct Query {
        pages: Vec<Page>,
    }
    #[derive(Deserialize)]
    struct Page {
        title: String,
        #[serde(default)]
        revisions: Vec<Revision>,
    }
    #[derive(Deserialize)]
    struct Revision {
        slots: Slots,
    }
    #[derive(Deserialize)]
    struct Slots {
        main: Slot,
    }
    #[derive(Deserialize)]
    struct Slot {
        content: String,
    }
    let answer: Answer = read(body)?;
    Ok(answer.query.pages.into_iter().find_map(|page| {
        let text = page.revisions.into_iter().next()?.slots.main.content;
        Some((page.title, text))
    }))
}

/// The technical fields of a page (everything else stays default).
fn parse_fields(text: &str) -> PcgwSummary {
    let video = template(text, "Video").unwrap_or_default();
    let input = template(text, "Input").unwrap_or_default();
    let support = |name: &str| Support::from_wiki(&word(&video, name));
    PcgwSummary {
        found: true,
        engine: engines(text),
        ultrawide: support("ultrawidescreen"),
        high_fps: match (support("120 fps"), support("60 fps")) {
            // Below 60 is below 120 as well.
            (Support::Unknown, Support::False) => Support::False,
            (above_60, _) => above_60,
        },
        hdr: support("hdr"),
        controller: Controller::from_wiki(&word(&input, "controller support"), &word(&input, "full controller")),
        ..PcgwSummary::default()
    }
}

/// `(name, value)` of a template's parameters; a positional one has no name.
type Params<'a> = Vec<(&'a str, &'a str)>;

/// The first `{{name …}}` in `text`. Nested templates and links stay inside
/// their parameter's value.
fn template<'a>(text: &'a str, name: &str) -> Option<Params<'a>> {
    let opening = format!("{{{{{name}");
    let mut from = 0;
    loop {
        let start = from + text.get(from..)?.find(&opening)? + opening.len();
        let rest = &text[start..];
        // `{{Video` but not `{{Video/row`.
        if rest.trim_start().starts_with(['|', '}']) {
            return Some(split_params(rest));
        }
        from = start;
    }
}

/// Splits what follows a template's name at its own `|`s, up to its `}}`.
fn split_params(body: &str) -> Params<'_> {
    let bytes = body.as_bytes();
    let mut parts = Vec::new();
    let (mut depth, mut start, mut at) = (0_usize, None, 0);
    let mut end = bytes.len();
    while at < bytes.len() {
        match &bytes[at..bytes.len().min(at + 2)] {
            b"{{" | b"[[" => {
                depth += 1;
                at += 2;
                continue;
            }
            b"}}" if depth == 0 => {
                end = at;
                break;
            }
            b"}}" | b"]]" => {
                depth = depth.saturating_sub(1);
                at += 2;
                continue;
            }
            [b'|', ..] if depth == 0 => {
                if let Some(from) = start.replace(at + 1) {
                    parts.push(&body[from..at]);
                }
            }
            _ => {}
        }
        at += 1;
    }
    if let Some(from) = start {
        parts.push(&body[from..end]);
    }
    parts
        .into_iter()
        .map(|part| match part.split_once('=') {
            Some((name, value)) if !name.contains(['{', '[', '<']) => (name.trim(), value.trim()),
            _ => ("", part.trim()),
        })
        .collect()
}

/// A one-word value, without a trailing reference or comment.
fn word(params: &Params<'_>, name: &str) -> String {
    let value = params.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map_or("", |(_, value)| value);
    value.split('<').next().unwrap_or_default().trim().to_lowercase()
}

/// `{{Infobox game/row/engine|REDengine|name=REDengine 4}}` → "REDengine 4";
/// several are joined.
fn engines(text: &str) -> Option<String> {
    let infobox = template(text, "Infobox game")?;
    let (_, mut rows) = *infobox.iter().find(|(name, _)| *name == "engines")?;
    let mut found: Vec<String> = Vec::new();
    while let Some(row) = template(rows, "Infobox game/row/engine") {
        let named = row.iter().find(|(name, value)| *name == "name" && !value.is_empty());
        let name = named.or_else(|| row.iter().find(|(name, _)| name.is_empty())).map_or("", |(_, value)| value);
        let plain: String = name.split('<').next().unwrap_or_default().chars().filter(|c| !"[]{}'".contains(*c)).collect();
        let plain: String = plain.trim().chars().take(MAX_ENGINE_CHARS).collect();
        if !plain.is_empty() && !found.contains(&plain) {
            found.push(plain);
        }
        let Some(next) = rows.find("Infobox game/row/engine").and_then(|at| rows.get(at + 1..)) else { break };
        rows = next;
    }
    found.truncate(MAX_ENGINES);
    (!found.is_empty()).then(|| found.join(", "))
}

// ── Links to open ────────────────────────────────────────────────────────

/// The sites the detail page links to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReferenceTarget {
    Pcgw,
    Hltb,
}

fn page_url(title: &str) -> AppResult<String> {
    let mut url = address(SITE, &[])?;
    url.set_query(None);
    url.path_segments_mut()
        .map_err(|()| AppError::InvalidInput("PCGamingWiki adresi".into()))?
        .clear()
        .push("wiki")
        .extend(title.replace(' ', "_").split('/'));
    Ok(url.into())
}

/// The address to open for a game. PCGamingWiki: the cached page, else its
/// Steam app id redirect, else a search. HowLongToBeat: a search.
pub fn reference_url(target: ReferenceTarget, title: &str, steam_app_id: Option<u32>, cached: Option<&str>) -> AppResult<String> {
    let url = match target {
        ReferenceTarget::Hltb => address(HLTB, &[("q", title)])?,
        ReferenceTarget::Pcgw => match (cached.filter(|url| is_pcgw(url)), steam_app_id) {
            (Some(page), _) => return Ok(page.to_owned()),
            (None, Some(id)) => address(&format!("{SITE}api/appid.php"), &[("appid", &id.to_string())])?,
            (None, None) => address(&format!("{SITE}w/index.php"), &[("search", title)])?,
        },
    };
    Ok(url.into())
}

fn is_pcgw(url: &str) -> bool {
    Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https" && u.host_str() == Some("www.pcgamingwiki.com") && u.port().is_none() && u.username().is_empty() && u.password().is_none()
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// Shaped like the live pages: nested templates, references, sibling
    /// parameters whose names start alike.
    const PAGE: &str = "{{Infobox game
|cover        = X.png
|engines      =
{{Infobox game/row/engine|REDengine|name=REDengine 4}}
{{Infobox game/row/engine|[[Unity]]|ref=<ref>{{Refurl|url=https://x.test/?a=b|title=A | B}}</ref>}}
|release dates=
{{Infobox game/row/date|Windows|December 10, 2020}}
}}
==Video==
{{Video
|ultrawidescreen wsgf award = gold
|ultrawidescreen            = limited
|ultrawidescreen notes      = {{term|Hor+}}<ref>{{Refurl|title=hdr = true|date=2020}}</ref>
|60 fps                     = true
|120 fps                    = hackable<ref>{{Refcheck|user=A|comment=x}}</ref>
|hdr                        = False
|hdr notes                  = [[a|b]]
}}
{{Input
|controller support        = true
|full controller           = false
}}";

    #[test]
    fn the_technical_fields_are_read_from_the_page() {
        let s = parse_fields(PAGE);
        assert_eq!(s.engine.as_deref(), Some("REDengine 4, Unity"));
        assert_eq!((s.ultrawide, s.high_fps, s.hdr), (Support::True, Support::Hackable, Support::False));
        assert_eq!(s.controller, Controller::Partial);

        let empty = parse_fields("{{Infobox game|cover=x}} no tables, {{Video/row|hdr=true}}, é");
        assert_eq!(empty, PcgwSummary { found: true, ..PcgwSummary::default() });
        // Broken markup must not panic or run away.
        for broken in ["{{Video", "{{Video|", "{{Video|hdr", "{{Video|hdr = true", "{{Video|é={{ü|[[", "{{Infobox game|engines={{Infobox game/row/engine"] {
            parse_fields(broken);
        }
        assert_eq!(parse_fields("{{Video|hdr = true").hdr, Support::True);
    }

    #[test]
    fn the_wikis_words_map_to_the_stored_ones() {
        assert_eq!(Support::from_wiki("always on"), Support::True);
        assert_eq!(Support::from_wiki("n/a"), Support::Unknown);
        assert_eq!(Support::from_wiki(""), Support::Unknown);
        for s in [Support::True, Support::Hackable, Support::False, Support::Unknown] {
            assert_eq!(Support::from_stored(Some(s.as_str())), s);
        }
        for c in [Controller::Full, Controller::Partial, Controller::False, Controller::Unknown] {
            assert_eq!(Controller::from_stored(Some(c.as_str())), c);
        }
        assert_eq!(Controller::from_wiki("true", "true"), Controller::Full);
        assert_eq!(Controller::from_wiki("hackable", "unknown"), Controller::Partial);
        assert_eq!(Controller::from_wiki("false", "false"), Controller::False);
        assert_eq!(Controller::from_wiki("unknown", ""), Controller::Unknown);
        let fps = |a: &str, b: &str| parse_fields(&format!("{{{{Video|60 fps={a}|120 fps={b}}}}}")).high_fps;
        assert_eq!((fps("false", "unknown"), fps("true", "unknown"), fps("true", "false")), (Support::False, Support::Unknown, Support::False));
    }

    #[test]
    fn titles_are_searched_without_search_syntax() {
        assert_eq!(search_terms("Baldurs Gate 3"), "Baldur* Gate 3");
        assert_eq!(search_terms("Baldur’s Gate 3"), "Baldur's Gate 3");
        assert_eq!(search_terms("HELLDIVERS™ 2"), "HELLDIVERS 2");
        assert_eq!(search_terms("Dark Souls: Remastered -\"x\" *"), "Dark Soul* Remastered x");
        assert_eq!(search_terms("™ - :"), "");
    }

    #[test]
    fn only_the_allowed_addresses_are_built() -> AppResult<()> {
        let pcgw = |id, cached| reference_url(ReferenceTarget::Pcgw, "Tom & Jerry?#x", id, cached);
        let page = "https://www.pcgamingwiki.com/wiki/Hades";
        assert_eq!(pcgw(Some(620), Some(page))?, page);
        assert_eq!(pcgw(Some(620), None)?, "https://www.pcgamingwiki.com/api/appid.php?appid=620");
        assert_eq!(pcgw(None, None)?, "https://www.pcgamingwiki.com/w/index.php?search=Tom+%26+Jerry%3F%23x");
        for bad in [
            "http://www.pcgamingwiki.com/wiki/Hades",
            "https://www.pcgamingwiki.com.evil.test/",
            "https://www.pcgamingwiki.com@evil.test/",
            "https://u:p@www.pcgamingwiki.com/",
            "file:///C:/Windows/notepad.exe",
            "",
        ] {
            assert_eq!(pcgw(Some(1), Some(bad))?, "https://www.pcgamingwiki.com/api/appid.php?appid=1", "{bad}");
        }
        let hltb = reference_url(ReferenceTarget::Hltb, "Hades II & co", Some(1), Some(page))?;
        assert_eq!(hltb, "https://howlongtobeat.com/?q=Hades+II+%26+co");
        assert_eq!(page_url("Fate/Stay Night: 50%?")?, "https://www.pcgamingwiki.com/wiki/Fate/Stay_Night:_50%25%3F");
        assert!(serde_json::from_str::<ReferenceTarget>("\"https://evil.test\"").is_err());
        Ok(())
    }

    type Answer = fn(&str) -> AppResult<Vec<u8>>;

    /// Answers by `action`/`list`; records what was asked.
    struct FakeWiki {
        answer: Answer,
        calls: Mutex<Vec<String>>,
    }

    impl FakeWiki {
        fn new(answer: Answer) -> Self {
            Self { answer, calls: Mutex::default() }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().map(|c| c.clone()).unwrap_or_default()
        }
    }

    impl WikiApi for FakeWiki {
        async fn get(&self, params: &[(&str, &str)]) -> AppResult<Vec<u8>> {
            let of = |name: &str| params.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
            let what = of("list").or(of("prop")).or(of("action")).unwrap_or_default();
            if let Ok(mut calls) = self.calls.lock() {
                calls.push(what.to_owned());
            }
            (self.answer)(what)
        }
    }

    fn wiki(what: &str) -> AppResult<Vec<u8>> {
        Ok(match what {
            "idlookup" => br#"{"idlookup":[]}"#.to_vec(),
            "search" => br#"{"query":{"search":[{"title":"Hades II"},{"title":"Hades"}]}}"#.to_vec(),
            _ => serde_json::json!({"query":{"pages":[{"title":"Hades","revisions":[{"slots":{"main":{"content":PAGE}}}]}]}}).to_string().into_bytes(),
        })
    }

    fn library() -> AppResult<Db> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            c.execute(
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at) VALUES ('g', 'Hades', 'C:\\h.exe', 'C:\\', 0, 0)",
                [],
            )?;
            Ok(())
        })?;
        Ok(db)
    }

    async fn ask(db: &Db, api: &FakeWiki, title: &str, app_id: Option<u32>, force: bool, now: i64) -> AppResult<PcgwInfo> {
        pcgw_info(db, api, PcgwSubject { game_id: "g".into(), title: title.into(), steam_app_id: app_id }, force, now).await
    }

    #[tokio::test]
    async fn an_answer_is_kept_for_a_week() -> AppResult<()> {
        let db = library()?;
        let api = FakeWiki::new(wiki);
        let info = ask(&db, &api, "Hades", Some(1), false, 100).await?;
        assert_eq!((info.found, info.page_title.as_deref(), info.stale), (true, Some("Hades"), false));
        assert_eq!(api.calls(), ["idlookup", "search", "revisions"], "an unknown app id falls back to the title");
        assert_eq!(ask(&db, &api, "Hades", Some(1), false, 99 + TTL_SECS).await?, info);
        assert_eq!(api.calls().len(), 3, "fresh: nothing asked");
        assert_eq!(fresh(&db, "g", 99 + TTL_SECS).await?, Some(info.clone()));
        assert_eq!(fresh(&db, "g", 100 + TTL_SECS).await?, None, "a week old: a lookup is due");
        ask(&db, &api, "Hades", None, true, 200).await?;
        assert_eq!(api.calls()[3..], ["search", "revisions"], "refresh asks again");
        let url = db.run_blocking(|c| repo::pcgw_cache(c, "g"))?.and_then(|c| c.page_url);
        assert_eq!(url.as_deref(), Some("https://www.pcgamingwiki.com/wiki/Hades"));
        Ok(())
    }

    #[tokio::test]
    async fn no_page_is_remembered_only_when_the_wiki_said_so() -> AppResult<()> {
        let db = library()?;
        let stored = || db.run_blocking(|c| repo::pcgw_cache(c, "g"));
        let failures: [Answer; 6] = [
            |_| Err(NetError::Timeout.into()),
            |_| Err(NetError::Status(429).into()),
            |_| Err(NetError::Status(503).into()),
            |_| Ok(br#"{"error":{"code":"permissiondenied","info":"x"}}"#.to_vec()),
            |_| Ok(b"<html>busy</html>".to_vec()),
            // The page was found, reading it failed.
            |what| if what == "revisions" { Err(NetError::Connect.into()) } else { wiki(what) },
        ];
        for (i, failure) in failures.into_iter().enumerate() {
            assert!(ask(&db, &FakeWiki::new(failure), "Hades", Some(1), false, 100).await.is_err(), "{i}");
            assert_eq!(stored()?, None, "failure {i} is not remembered");
        }

        // Only a sequel exists: not this game.
        let other = ask(&db, &FakeWiki::new(wiki), "Hades III", None, false, 100).await?;
        assert!(!other.found);
        assert!(stored()?.is_some_and(|c| !c.found));

        // An old answer survives a failed refresh, marked as such.
        let old = ask(&db, &FakeWiki::new(failures[1]), "Hades III", None, false, 100 + TTL_SECS).await?;
        assert_eq!((old.stale, old.checked_at), (true, 100));
        assert!(stored()?.is_some_and(|c| c.checked_at == 100));
        Ok(())
    }
}
