//! Save locations from the Ludusavi manifest (PCGamingWiki data).
//!
//! # Interface
//! - [`ManifestStore`] owns `$APPDATA/cache/ludusavi-index.json`: a compact
//!   index (Windows save paths only) built from the ~18 MB upstream YAML
//!   (the project's `data` branch), which is never kept: it comes compressed
//!   (~2.4 MB) and is unpacked and read game by game.
//!   [`ManifestStore::refresh`] downloads through `core::net` with
//!   `If-None-Match`; on a 304 the index is neither written nor parsed again,
//!   only the time of the check is stored.
//!   [`ManifestStore::ensure`] hands out the index: from memory, from the
//!   cache file, or downloaded once.
//! - ~20 000 games are held in memory only while they are asked for: the index
//!   goes [`KEEP`] after its last use and is read again when needed. What the
//!   status shows ([`Summary`]) stays; a start reads only that.
//! - The `ETag` and the time of the last check live in `cloud_settings`
//!   (`manifest_etag`, `manifest_checked_at`). The tag is only sent while the
//!   file of the index it belongs to is there, so a deleted or outdated index
//!   is always downloaded whole.
//! - [`ManifestIndex::find`] matches a library game by normalized title, then
//!   by install-folder name, then with edition words stripped.
//! - [`ManifestIndex::search`] backs the "pick the right entry" UI.
//! - Pure helpers ([`convert_path`], [`normalize_title`], [`build_index`]) are
//!   tested without the network.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use super::repo;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::net::{self, Fetched, PackedBody, Validators};
pub use crate::core::title::normalize_title;

const MANIFEST_URL: &str = "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/refs/heads/data/data/manifest.yaml";
const INDEX_FILE: &str = "ludusavi-index.json";
/// Unpacked; the file is ~18 MB.
const MAX_MANIFEST_BYTES: usize = 96 * 1024 * 1024;
/// The whole download, which is plain (~18 MB) should the server not compress.
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(180);
/// Older than this, the next `ensure_fresh` refreshes in the background.
pub const STALE_AFTER_SECS: i64 = 7 * 24 * 3600;
/// 2 added Steam app ids; 3 the stores' own save folders (`<root:steam>`,
/// `<root:ubisoft>`, Step 16 F9). An older cache stays usable until the refresh.
const INDEX_FORMAT: u32 = 3;
/// How long the index stays in memory after its last use: the games of one
/// run and the letters of one search share it.
const KEEP: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexedGame {
    pub name: String,
    /// Portable templates (see `paths`), Windows only, saves only.
    pub paths: Vec<String>,
    /// Steam app id; the library reads it from the cache file for patch notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam_id: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestIndex {
    pub format: u32,
    pub fetched_at: i64,
    pub games: Vec<IndexedGame>,
    /// Alias title → canonical title.
    #[serde(default)]
    pub aliases: Vec<(String, String)>,
    /// Normalized install-folder name → titles.
    #[serde(default)]
    pub install_dirs: Vec<(String, String)>,
    #[serde(skip)]
    by_key: HashMap<String, usize>,
    #[serde(skip)]
    by_dir: HashMap<String, usize>,
}

/// Words that name an edition rather than a game.
const EDITION_WORDS: &[&str] = &[
    "goty", "game of the year edition", "game of the year", "definitive edition", "deluxe edition",
    "complete edition", "enhanced edition", "gold edition", "ultimate edition", "special edition",
    "directors cut", "anniversary edition", "edition",
];

fn strip_edition(key: &str) -> Option<String> {
    EDITION_WORDS.iter().find_map(|w| key.strip_suffix(w).map(|rest| rest.trim_end().to_owned())).filter(|s| !s.is_empty())
}

/// The stores whose own folder a `<root>` path may name, and its variable.
/// Ludusavi's `when.store` names them `steam` and `uplay`.
const STORE_ROOTS: &[(&str, &str)] = &[("steam", "<root:steam>"), ("uplay", "<root:ubisoft>")];
/// The variables a template may start with besides `%…%`.
const ROOT_HEADS: &[&str] = &["<install_dir>", "<root:steam>", "<root:ubisoft>"];

/// Ludusavi path → portable template, or `None` when it cannot apply on
/// Windows (Linux/macOS folders, `%WINDIR%`, registry) or is malformed.
/// `store` is the path's `when.store`: a `<root>` of Steam or Ubisoft Connect
/// is that store's own folder (`<root>/userdata/<storeUserId>/620` →
/// `<root:steam>/userdata/*/620`); any other `<root>` cannot be known.
pub fn convert_path(raw: &str, store: Option<&str>) -> Option<String> {
    let mut path = raw.trim().replace('\\', "/");
    if path.contains("<root>/<game>") {
        path = path.replace("<root>/<game>", "<base>");
    }
    if path.starts_with("<root>/") {
        let (_, root) = STORE_ROOTS.iter().find(|(name, _)| Some(*name) == store)?;
        path = path.replacen("<root>", root, 1);
    }
    const MAP: &[(&str, &str)] = &[
        ("<base>", "<install_dir>"),
        ("<home>", "%USERPROFILE%"),
        ("<winAppData>", "%APPDATA%"),
        ("<winLocalAppDataLow>", "%LOCALAPPDATALOW%"),
        ("<winLocalAppData>", "%LOCALAPPDATA%"),
        ("<winDocuments>", "%DOCUMENTS%"),
        ("<winPublic>", "%PUBLIC%"),
        ("<winProgramData>", "%PROGRAMDATA%"),
        ("<storeUserId>", "*"),
        ("<storeGameId>", "*"),
        ("<osUserName>", "*"),
    ];
    for (from, to) in MAP {
        path = path.replace(from, to);
    }
    // Anything still in angle brackets (<root>, <game>, <winDir>, <xdg…>) is unsupported.
    let known_head = ROOT_HEADS.iter().any(|head| path.split('/').next() == Some(head));
    if path.contains('<') && !known_head || path.matches('<').count() > 1 {
        return None;
    }
    let path = path.trim_end_matches('/').to_owned();
    let head = path.split('/').next().unwrap_or_default();
    let is_variable = head.starts_with('%') && head.ends_with('%') && head.len() > 2 || ROOT_HEADS.contains(&head);
    let is_drive = head.len() == 2 && head.ends_with(':') && head.starts_with(|c: char| c.is_ascii_alphabetic());
    if !(is_variable || is_drive) || head.contains('*') {
        return None;
    }
    if path.split('/').any(|seg| seg == ".." || seg == "." || seg.is_empty()) {
        return None;
    }
    Some(path)
}

// ── Building the index ────────────────────────────────────────────────────

#[derive(Deserialize)]
struct RawGame {
    #[serde(default)]
    files: Option<HashMap<String, Option<RawFile>>>,
    #[serde(default, rename = "installDir")]
    install_dir: Option<HashMap<String, serde::de::IgnoredAny>>,
    #[serde(default)]
    alias: Option<String>,
    #[serde(default)]
    steam: Option<RawSteam>,
}

#[derive(Deserialize)]
struct RawSteam {
    #[serde(default)]
    id: Option<u32>,
}

#[derive(Deserialize)]
struct RawFile {
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    when: Option<Vec<RawWhen>>,
}

#[derive(Deserialize)]
struct RawWhen {
    #[serde(default)]
    os: Option<String>,
    #[serde(default)]
    store: Option<String>,
}

fn applies_to_windows_saves(file: Option<&RawFile>) -> bool {
    let Some(file) = file else { return true };
    let is_save = file.tags.as_ref().is_none_or(|t| t.is_empty() || t.iter().any(|t| t == "save"));
    let on_windows = file.when.as_ref().is_none_or(|w| w.is_empty() || w.iter().any(|w| w.os.as_deref().is_none_or(|os| os == "windows")));
    is_save && on_windows
}

/// The stores a path is for on Windows (`None`: any store).
fn stores_of(file: Option<&RawFile>) -> Vec<Option<String>> {
    let when: Vec<&RawWhen> = file.and_then(|f| f.when.as_ref()).map(|w| w.iter().filter(|w| w.os.as_deref().is_none_or(|os| os == "windows")).collect()).unwrap_or_default();
    if when.is_empty() {
        return vec![None];
    }
    let mut stores: Vec<Option<String>> = when.into_iter().map(|w| w.store.clone()).collect();
    stores.sort();
    stores.dedup();
    stores
}

fn yaml_options() -> serde_saphyr::Options {
    let mut budget = serde_saphyr::Budget::default();
    // The manifest is one big trusted-source document: lift the size caps,
    // keep the alias/anchor protections.
    budget.max_events = 400_000_000;
    budget.max_nodes = 100_000_000;
    budget.max_total_scalar_bytes = 512 * 1024 * 1024;
    let mut options = serde_saphyr::Options::default();
    options.budget = Some(budget);
    options
}

/// What the index keeps of the manifest. Deserialized game by game: a raw
/// entry is gone before the next one is read.
#[derive(Default)]
struct Entries {
    games: Vec<IndexedGame>,
    aliases: Vec<(String, String)>,
    install_dirs: Vec<(String, String)>,
}

impl<'de> Deserialize<'de> for Entries {
    fn deserialize<D: Deserializer<'de>>(manifest: D) -> Result<Self, D::Error> {
        struct GameByGame;

        impl<'de> Visitor<'de> for GameByGame {
            type Value = Entries;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a map of games")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut manifest: A) -> Result<Entries, A::Error> {
                let mut entries = Entries::default();
                while let Some((name, game)) = manifest.next_entry::<String, RawGame>()? {
                    entries.add(name, game);
                }
                Ok(entries)
            }
        }

        manifest.deserialize_map(GameByGame)
    }
}

impl Entries {
    fn add(&mut self, name: String, game: RawGame) {
        if let Some(target) = game.alias {
            self.aliases.push((name, target));
            return;
        }
        let mut paths: Vec<String> = game
            .files
            .unwrap_or_default()
            .iter()
            .filter(|(_, f)| applies_to_windows_saves(f.as_ref()))
            .flat_map(|(p, f)| stores_of(f.as_ref()).into_iter().filter_map(move |store| convert_path(p, store.as_deref())))
            .collect();
        if paths.is_empty() {
            return;
        }
        paths.sort();
        paths.dedup();
        for dir in game.install_dir.unwrap_or_default().into_keys() {
            self.install_dirs.push((normalize_title(&dir), name.clone()));
        }
        self.games.push(IndexedGame { name, paths, steam_id: game.steam.and_then(|s| s.id) });
    }
}

/// Reads the upstream YAML into the compact index, without ever holding the
/// whole text or all its games.
pub fn build_index(yaml: impl Read, fetched_at: i64) -> AppResult<ManifestIndex> {
    let Entries { mut games, mut aliases, mut install_dirs } = serde_saphyr::from_reader_with_options(yaml, yaml_options())
        .map_err(|e| AppError::Remote(format!("Ludusavi manifesti okunamadı: {}", e.to_string().chars().take(200).collect::<String>())))?;
    games.sort_by(|a, b| a.name.cmp(&b.name));
    aliases.sort();
    install_dirs.sort();
    let mut index = ManifestIndex { format: INDEX_FORMAT, fetched_at, games, aliases, install_dirs, ..Default::default() };
    index.rebuild_lookups();
    Ok(index)
}

impl ManifestIndex {
    fn rebuild_lookups(&mut self) {
        self.by_key = self.games.iter().enumerate().map(|(i, g)| (normalize_title(&g.name), i)).collect();
        let by_name: HashMap<&str, usize> = self.games.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
        for (alias, target) in &self.aliases {
            if let Some(&i) = by_name.get(target.as_str()) {
                self.by_key.entry(normalize_title(alias)).or_insert(i);
            }
        }
        self.by_dir = HashMap::new();
        for (dir, name) in &self.install_dirs {
            if let Some(&i) = by_name.get(name.as_str()) {
                self.by_dir.entry(dir.clone()).or_insert(i);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.games.len()
    }

    pub fn get(&self, name: &str) -> Option<&IndexedGame> {
        self.games.binary_search_by(|g| g.name.as_str().cmp(name)).ok().and_then(|i| self.games.get(i))
    }

    /// Best entry for a library game: exact title, then the install
    /// folder's name, then the title without edition words.
    pub fn find(&self, title: &str, install_dir: Option<&Path>) -> Option<&IndexedGame> {
        let key = normalize_title(title);
        let by_title = self.by_key.get(&key);
        let by_folder = || {
            let folder = install_dir?.file_name()?.to_string_lossy().into_owned();
            let folder = normalize_title(&folder);
            self.by_dir.get(&folder).or_else(|| self.by_key.get(&folder))
        };
        let by_edition = || strip_edition(&key).and_then(|k| self.by_key.get(&k));
        by_title.or_else(by_folder).or_else(by_edition).and_then(|&i| self.games.get(i))
    }

    /// Up to `limit` names containing every word of `query`; prefix matches first.
    pub fn search(&self, query: &str, limit: usize) -> Vec<String> {
        let needle = normalize_title(query);
        if needle.is_empty() {
            return Vec::new();
        }
        let words: Vec<&str> = needle.split(' ').collect();
        let mut hits: Vec<(bool, usize, &str)> = self
            .games
            .iter()
            .filter_map(|g| {
                let key = normalize_title(&g.name);
                words.iter().all(|w| key.contains(w)).then(|| (!key.starts_with(&needle), key.len(), g.name.as_str()))
            })
            .collect();
        hits.sort();
        hits.into_iter().take(limit).map(|(_, _, n)| n.to_owned()).collect()
    }
}

// ── Cache + download ──────────────────────────────────────────────────────

/// What is known about the index on disk without its games in memory. Read
/// from the same file: the games are counted, not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    format: u32,
    fetched_at: i64,
    #[serde(deserialize_with = "count")]
    pub games: usize,
}

fn count<'de, D: serde::Deserializer<'de>>(list: D) -> Result<usize, D::Error> {
    // `IgnoredAny` has no size: the list takes no memory.
    Vec::<serde::de::IgnoredAny>::deserialize(list).map(|games| games.len())
}

/// Cheap `Clone` handle over the cached index.
#[derive(Clone)]
pub struct ManifestStore {
    path: PathBuf,
    db: Db,
    http: reqwest::Client,
    index: Arc<RwLock<Option<Arc<ManifestIndex>>>>,
    summary: Arc<RwLock<Option<Summary>>>,
    /// Grows with every use of the index: unchanged for [`KEEP`], it goes.
    uses: Arc<AtomicU64>,
    refreshing: Arc<tokio::sync::Mutex<()>>,
}

impl ManifestStore {
    pub fn new(cache_dir: &Path, db: Db) -> AppResult<Self> {
        Ok(Self {
            path: cache_dir.join(INDEX_FILE),
            db,
            http: net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))?,
            index: Arc::new(RwLock::new(None)),
            summary: Arc::new(RwLock::new(None)),
            uses: Arc::new(AtomicU64::new(0)),
            refreshing: Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    /// What the index on disk holds; `None` = there is none.
    pub fn summary(&self) -> Option<Summary> {
        *self.summary.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_summary(&self, summary: Option<Summary>) {
        *self.summary.write().unwrap_or_else(PoisonError::into_inner) = summary;
    }

    fn set(&self, index: ManifestIndex) -> Arc<ManifestIndex> {
        self.set_summary(Some(Summary { format: index.format, fetched_at: index.fetched_at, games: index.len() }));
        let index = Arc::new(index);
        *self.index.write().unwrap_or_else(PoisonError::into_inner) = Some(index.clone());
        self.used();
        index
    }

    /// The index was used: it stays for another [`KEEP`].
    fn used(&self) {
        let uses = self.uses.fetch_add(1, Ordering::SeqCst) + 1;
        let store = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(KEEP).await;
            store.release(uses);
        });
    }

    /// Lets go of the index unless it was used since `uses`. Whoever still
    /// works with it keeps it alive.
    fn release(&self, uses: u64) {
        if self.uses.load(Ordering::SeqCst) == uses {
            *self.index.write().unwrap_or_else(PoisonError::into_inner) = None;
        }
    }

    /// Looks at the on-disk index without taking its games into memory (blocking; call off the runtime).
    pub fn look(&self) {
        let Ok(bytes) = std::fs::read(&self.path) else { return self.set_summary(None) };
        let summary = serde_json::from_slice::<Summary>(&bytes).ok();
        self.set_summary(summary.filter(|s| (1..=INDEX_FORMAT).contains(&s.format)));
    }

    /// Loads the on-disk index, if any (blocking; call off the runtime).
    fn load_cached(&self) -> Option<Arc<ManifestIndex>> {
        let Ok(bytes) = std::fs::read(&self.path) else {
            self.set_summary(None);
            return None;
        };
        match serde_json::from_slice::<ManifestIndex>(&bytes) {
            Ok(mut index) if (1..=INDEX_FORMAT).contains(&index.format) => {
                index.rebuild_lookups();
                Some(self.set(index))
            }
            _ => {
                tracing::warn!("discarding an unreadable manifest cache");
                self.set_summary(None);
                None
            }
        }
    }

    /// The index without the network: from memory, else from the disk.
    async fn local(&self) -> AppResult<Option<Arc<ManifestIndex>>> {
        let loaded = self.index.read().unwrap_or_else(PoisonError::into_inner).clone();
        if loaded.is_some() {
            self.used();
            return Ok(loaded);
        }
        let store = self.clone();
        Ok(tauri::async_runtime::spawn_blocking(move || store.load_cached()).await?)
    }

    /// The index, downloading it first if there is none yet.
    pub async fn ensure(&self, now: i64) -> AppResult<Arc<ManifestIndex>> {
        if let Some(index) = self.local().await? {
            return Ok(index);
        }
        let downloaded = match self.refresh(now).await? {
            Some(index) => Some(index),
            // Another caller downloaded it while this one waited for its turn.
            None => self.local().await?,
        };
        downloaded.ok_or_else(|| AppError::Remote("Ludusavi manifesti okunamadı".into()))
    }

    /// When the index was last known to be current (unix seconds):
    /// its download, or a later `304`. `None` without an index; 0 for an
    /// index of an older format, which is due for a download.
    pub async fn checked_at(&self) -> AppResult<Option<i64>> {
        let Some(index) = self.summary() else { return Ok(None) };
        if index.format < INDEX_FORMAT {
            return Ok(Some(0));
        }
        let confirmed = self.db.run(|c| repo::setting(c, repo::KEY_MANIFEST_CHECKED)).await?.and_then(|v| v.parse().ok());
        Ok(Some(index.fetched_at.max(confirmed.unwrap_or(0))))
    }

    /// The stored `ETag`, but only for an index that is there: without a
    /// current one the whole file is needed.
    async fn validators(&self) -> AppResult<Validators> {
        let there = tokio::fs::try_exists(&self.path).await.unwrap_or(false);
        if !there || self.summary().is_none_or(|index| index.format < INDEX_FORMAT) {
            return Ok(Validators::default());
        }
        Ok(Validators { etag: self.db.run(|c| repo::setting(c, repo::KEY_MANIFEST_ETAG)).await?, last_modified: None })
    }

    /// Downloads the manifest. `None`: the server says it has not changed.
    pub async fn refresh(&self, now: i64) -> AppResult<Option<Arc<ManifestIndex>>> {
        let _one_at_a_time = self.refreshing.lock().await;
        let validators = self.validators().await?;
        let fetched = net::fetch_packed(&self.http, MANIFEST_URL, MAX_MANIFEST_BYTES, &validators, MANIFEST_TIMEOUT).await?;
        self.store(fetched, now).await
    }

    /// Takes in the server's answer: a new manifest replaces the index and
    /// then its `ETag`; "not modified" touches neither.
    async fn store(&self, fetched: Fetched<PackedBody>, now: i64) -> AppResult<Option<Arc<ManifestIndex>>> {
        let Fetched { body, etag, .. } = fetched;
        let Some(body) = body else {
            if self.summary().is_none() {
                return Err(AppError::Remote("Ludusavi manifesti indirilemedi (304, yerel kopya yok)".into()));
            }
            self.db.run(move |c| repo::set_setting(c, repo::KEY_MANIFEST_CHECKED, &now.to_string())).await?;
            tracing::info!("save-location manifest is already current");
            return Ok(None);
        };
        let received = body.received();
        let index = tauri::async_runtime::spawn_blocking(move || body.read(|yaml| build_index(yaml, now))).await??;
        tracing::info!(games = index.len(), received_bytes = received, "save-location manifest updated");
        let index = self.persist(index).await?;
        // After the index is on disk: a tag never vouches for an older file.
        self.db
            .run(move |c| {
                let tx = c.transaction()?;
                match etag {
                    Some(etag) => repo::set_setting(&tx, repo::KEY_MANIFEST_ETAG, &etag)?,
                    None => repo::delete_setting(&tx, repo::KEY_MANIFEST_ETAG)?,
                }
                repo::set_setting(&tx, repo::KEY_MANIFEST_CHECKED, &now.to_string())?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        Ok(Some(index))
    }

    async fn persist(&self, index: ManifestIndex) -> AppResult<Arc<ManifestIndex>> {
        let path = self.path.clone();
        let json = serde_json::to_vec(&index).map_err(|e| AppError::Remote(format!("Önbellek yazılamadı: {e}")))?;
        tauri::async_runtime::spawn_blocking(move || {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, json)?;
            std::fs::rename(&tmp, &path)?;
            AppResult::Ok(())
        })
        .await??;
        Ok(self.set(index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
Hades:
  files:
    <winDocuments>/Saved Games/Hades:
      tags: [save]
      when:
        - os: windows
    <home>/Library/Application Support/Supergiant Games/Hades:
      tags: [save]
      when:
        - os: mac
    <base>/Content/Game.cfg:
      tags: [config]
  installDir:
    Hades: {}
  steam:
    id: 1145360
Hollow Knight:
  files:
    <winLocalAppDataLow>/Team Cherry/Hollow Knight/user*.dat:
      when:
        - os: windows
          store: steam
    <xdgConfig>/unity3d/Team Cherry/Hollow Knight: {}
  installDir:
    Hollow Knight: {}
Grand Theft Auto V:
  files:
    <winDocuments>/Rockstar Games/GTA V/Profiles:
      tags: [save]
GTA 5:
  alias: Grand Theft Auto V
Registry Only Game:
  registry:
    HKEY_CURRENT_USER/Software/Foo:
      tags: [save]
Witcher 3 Wild Hunt:
  files:
    <winDocuments>/The Witcher 3/gamesaves: {}
  installDir:
    The Witcher 3 Wild Hunt GOTY: {}
"#;

    fn index() -> AppResult<ManifestIndex> {
        build_index(SAMPLE.as_bytes(), 1)
    }

    #[test]
    fn the_manifest_comes_from_the_data_branch() -> AppResult<()> {
        assert_eq!(MANIFEST_URL, "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/refs/heads/data/data/manifest.yaml");
        net::parse_https_url(MANIFEST_URL).map(|_| ())
    }

    fn fetched(body: Option<&str>, etag: Option<&str>) -> Fetched<PackedBody> {
        Fetched { body: body.map(|b| PackedBody::new(b.into(), false, MAX_MANIFEST_BYTES)), etag: etag.map(str::to_owned), last_modified: None }
    }

    #[tokio::test]
    async fn the_etag_is_stored_and_a_304_leaves_the_index_alone() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("manifest-etag")?;
        let db = Db::open_in_memory()?;
        let store = ManifestStore::new(&dir, db.clone())?;
        assert_eq!(store.validators().await?.etag, None, "nothing local: the whole file is asked for");
        assert_eq!(store.checked_at().await?, None);

        let first = store.store(fetched(Some(SAMPLE), Some("W/\"one\"")), 100).await?;
        assert!(first.is_some_and(|index| index.len() > 0));
        assert_eq!(store.validators().await?.etag.as_deref(), Some("W/\"one\""), "sent as If-None-Match next time");
        assert_eq!(store.checked_at().await?, Some(100));

        let on_disk = std::fs::read(dir.join(INDEX_FILE))?;
        let written = std::fs::metadata(dir.join(INDEX_FILE))?.modified()?;
        let second = store.store(fetched(None, Some("W/\"one\"")), 900).await?;
        assert!(second.is_none(), "not parsed again");
        assert_eq!(std::fs::read(dir.join(INDEX_FILE))?, on_disk);
        assert_eq!(std::fs::metadata(dir.join(INDEX_FILE))?.modified()?, written, "not written again");
        assert_eq!(store.checked_at().await?, Some(900), "known current since the check");
        assert_eq!(store.validators().await?.etag.as_deref(), Some("W/\"one\""));

        // A restart looks at the file and keeps the tag and the time, without the games.
        let restarted = ManifestStore::new(&dir, db.clone())?;
        assert_eq!(restarted.validators().await?.etag, None, "not looked at yet");
        restarted.look();
        assert!(!held(&restarted));
        assert_eq!(restarted.summary(), store.summary());
        assert_eq!(restarted.validators().await?.etag.as_deref(), Some("W/\"one\""));
        assert_eq!(restarted.checked_at().await?, Some(900));

        // A new manifest without a tag must not keep the old one.
        store.store(fetched(Some(SAMPLE), None), 1_000).await?;
        assert_eq!(store.validators().await?.etag, None);

        // The index file is gone: a kept tag alone asks for nothing conditional, and a 304 is no answer.
        std::fs::remove_file(dir.join(INDEX_FILE))?;
        let empty = ManifestStore::new(&dir, db)?;
        empty.look();
        assert_eq!(empty.summary(), None);
        assert_eq!(store.validators().await?.etag, None, "deleted while the app runs");
        assert!(empty.load_cached().is_none());
        assert!(matches!(empty.store(fetched(None, None), 1_100).await, Err(AppError::Remote(_))));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    fn held(store: &ManifestStore) -> bool {
        store.index.read().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    #[tokio::test]
    async fn the_index_leaves_memory_when_nobody_uses_it_and_comes_back() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("manifest-release")?;
        let store = ManifestStore::new(&dir, Db::open_in_memory()?)?;
        store.store(fetched(Some(SAMPLE), Some("\"one\"")), 100).await?;
        let before = store.summary();
        assert!(held(&store) && before.is_some_and(|s| s.games > 0));

        let uses = store.uses.load(Ordering::SeqCst);
        let at_work = store.ensure(200).await?;
        store.release(uses);
        assert!(held(&store), "used since: its time starts again");
        store.release(uses + 1);
        assert!(!held(&store));
        assert!(at_work.find("hades", None).is_some(), "a running job keeps its copy");

        assert_eq!(store.summary(), before, "the status still knows it");
        assert_eq!(store.checked_at().await?, Some(100));
        assert_eq!(store.validators().await?.etag.as_deref(), Some("\"one\""), "a 304 stays possible");
        assert!(store.store(fetched(None, None), 300).await?.is_none());
        assert!(!held(&store), "a 304 does not load it");
        assert!(store.ensure(400).await?.find("hades", None).is_some(), "read from the disk again");

        std::fs::write(dir.join(INDEX_FILE), b"{ broken")?;
        store.release(store.uses.load(Ordering::SeqCst));
        assert!(store.local().await?.is_none());
        assert_eq!(store.validators().await?.etag, None, "unreadable: downloaded whole");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn an_index_of_an_older_format_is_downloaded_whole() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("manifest-format")?;
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            repo::set_setting(c, repo::KEY_MANIFEST_ETAG, "\"old\"")?;
            repo::set_setting(c, repo::KEY_MANIFEST_CHECKED, "500")
        })?;
        std::fs::write(dir.join(INDEX_FILE), r#"{"format":1,"fetchedAt":500,"etag":"x","games":[{"name":"Hades","paths":["%APPDATA%/H"]}]}"#)?;
        let store = ManifestStore::new(&dir, db)?;
        assert!(store.load_cached().is_some(), "usable until then");
        assert_eq!(store.validators().await?.etag, None);
        assert_eq!(store.checked_at().await?, Some(0), "due at once");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn placeholders_convert_to_portable_templates() {
        assert_eq!(convert_path("<winAppData>/Game/Saves/", None).as_deref(), Some("%APPDATA%/Game/Saves"));
        assert_eq!(convert_path("<base>/save/*.sav", None).as_deref(), Some("<install_dir>/save/*.sav"));
        assert_eq!(convert_path("<root>/<game>/saves", None).as_deref(), Some("<install_dir>/saves"));
        assert_eq!(convert_path("<home>/Saved Games/X", None).as_deref(), Some("%USERPROFILE%/Saved Games/X"));
        assert_eq!(convert_path("<winLocalAppDataLow>/A/B", None).as_deref(), Some("%LOCALAPPDATALOW%/A/B"));
        assert_eq!(convert_path("<winDocuments>/My Games/<storeUserId>/x", None).as_deref(), Some("%DOCUMENTS%/My Games/*/x"));
        assert_eq!(convert_path("C:/Program Files/Game/save", None).as_deref(), Some("C:/Program Files/Game/save"));
    }

    #[test]
    fn a_stores_own_root_becomes_its_variable() {
        let steam = Some("steam");
        assert_eq!(convert_path("<root>/userdata/<storeUserId>/620/remote", steam).as_deref(), Some("<root:steam>/userdata/*/620/remote"));
        assert_eq!(convert_path("<root>/savegames/<storeUserId>/13504", Some("uplay")).as_deref(), Some("<root:ubisoft>/savegames/*/13504"));
        assert_eq!(convert_path("<root>/userdata/<storeUserId>/620", None), None, "which store's root is not known");
        assert_eq!(convert_path("<root>/x", Some("epic")), None, "Epic has no save root of its own");
        assert_eq!(convert_path("<root>/<game>/saves", steam).as_deref(), Some("<install_dir>/saves"), "a game's own folder is still its own");
        assert_eq!(convert_path("<root>/userdata/<storeUserId>/<game>", steam), None);
        assert_eq!(convert_path("<root>/../x", steam), None);
        // Xbox's container saves were already reachable and stay as they are.
        assert_eq!(
            convert_path("<winLocalAppData>/Packages/Microsoft.Hibiki_8wekyb3d8bbwe/SystemAppData/wgs/<storeUserId>", Some("microsoft")).as_deref(),
            Some("%LOCALAPPDATA%/Packages/Microsoft.Hibiki_8wekyb3d8bbwe/SystemAppData/wgs/*")
        );
    }

    #[test]
    fn store_paths_are_indexed_for_their_store() -> AppResult<()> {
        let yaml = r#"
Portal 2:
  files:
    <root>/userdata/<storeUserId>/620/remote:
      tags: [save]
      when:
        - os: windows
          store: steam
        - os: linux
          store: steam
    <root>/portal2/SAVE:
      tags: [save]
      when:
        - store: epic
Assassin's Creed Valhalla:
  files:
    <root>/savegames/<storeUserId>/13504:
      tags: [save]
      when:
        - os: windows
          store: uplay
"#;
        let index = build_index(yaml.as_bytes(), 1)?;
        assert_eq!(index.format, 3);
        let portal = index.get("Portal 2").ok_or_else(|| AppError::NotFound("Portal 2".into()))?;
        assert_eq!(portal.paths, ["<root:steam>/userdata/*/620/remote"]);
        let valhalla = index.get("Assassin's Creed Valhalla").ok_or_else(|| AppError::NotFound("Valhalla".into()))?;
        assert_eq!(valhalla.paths, ["<root:ubisoft>/savegames/*/13504"]);
        Ok(())
    }

    #[test]
    fn non_windows_and_unsafe_paths_are_dropped() {
        for bad in ["<xdgConfig>/x", "<winDir>/system.ini", "<root>/x", "<game>/x", "relative/x", "<winAppData>/../x", "*/x", "<base>/<game>"] {
            assert_eq!(convert_path(bad, None), None, "{bad}");
        }
    }

    #[test]
    fn titles_normalize_across_punctuation_case_and_numerals() {
        assert_eq!(normalize_title("Hades II"), "hades 2");
        assert_eq!(normalize_title("HADES 2"), "hades 2");
        assert_eq!(normalize_title("Assassin's Creed® Unity™"), "assassins creed unity");
        assert_eq!(normalize_title("Ratchet & Clank: Rift Apart"), "ratchet and clank rift apart");
        assert_eq!(normalize_title("  Grand Theft Auto V "), "grand theft auto 5");
    }

    #[test]
    fn the_index_keeps_only_windows_save_paths() -> AppResult<()> {
        let index = index()?;
        let hades = index.get("Hades").ok_or_else(|| AppError::NotFound("Hades".into()))?;
        assert_eq!(hades.paths, vec!["%DOCUMENTS%/Saved Games/Hades".to_owned()]);
        let hk = index.get("Hollow Knight").ok_or_else(|| AppError::NotFound("HK".into()))?;
        assert_eq!(hk.paths, vec!["%LOCALAPPDATALOW%/Team Cherry/Hollow Knight/user*.dat".to_owned()]);
        assert!(index.get("Registry Only Game").is_none(), "no file paths → not indexed");
        assert!(index.get("GTA 5").is_none(), "aliases are not entries of their own");
        Ok(())
    }

    #[test]
    fn games_match_by_title_alias_folder_and_edition() -> AppResult<()> {
        let index = index()?;
        let name = |title: &str, dir: Option<&str>| index.find(title, dir.map(Path::new)).map(|g| g.name.clone());
        assert_eq!(name("hades", None).as_deref(), Some("Hades"));
        assert_eq!(name("GTA 5", None).as_deref(), Some("Grand Theft Auto V"));
        assert_eq!(name("Grand Theft Auto 5", None).as_deref(), Some("Grand Theft Auto V"));
        assert_eq!(name("HK", Some(r"D:\Games\Hollow Knight")).as_deref(), Some("Hollow Knight"));
        assert_eq!(name("The Witcher 3", Some(r"D:\Games\The Witcher 3 Wild Hunt GOTY")).as_deref(), Some("Witcher 3 Wild Hunt"));
        assert_eq!(name("Witcher 3 Wild Hunt GOTY", None).as_deref(), Some("Witcher 3 Wild Hunt"));
        assert_eq!(name("Unknown Game", Some(r"D:\Games\Unknown")), None);
        Ok(())
    }

    #[test]
    fn search_prefers_prefix_matches() -> AppResult<()> {
        let index = index()?;
        assert_eq!(index.search("hollow", 5), vec!["Hollow Knight".to_owned()]);
        assert_eq!(index.search("auto", 5), vec!["Grand Theft Auto V".to_owned()]);
        assert!(index.search("  ", 5).is_empty());
        Ok(())
    }

    #[test]
    fn a_game_named_twice_is_still_an_error() {
        let twice = "Hades:\n  alias: X\nCeleste:\n  alias: Y\nHades:\n  alias: Z\n";
        assert!(build_index(twice.as_bytes(), 1).is_err());
        assert!(build_index(&b"[1, 2]"[..], 1).is_err());
    }

    /// Run by hand against the real upstream file:
    /// `VANTA_LUDUSAVI_YAML=<path> cargo test real_manifest -- --ignored`
    #[test]
    #[ignore = "needs the downloaded upstream manifest"]
    fn real_manifest_parses_within_budget() -> AppResult<()> {
        let path = std::env::var("VANTA_LUDUSAVI_YAML").map_err(|_| AppError::NotFound("VANTA_LUDUSAVI_YAML".into()))?;
        let index = build_index(std::fs::File::open(path)?, 1)?;
        assert!(index.len() > 10_000, "only {} games indexed", index.len());
        assert!(index.find("Hollow Knight", None).is_some());
        assert!(index.find("Hades", None).is_some());
        Ok(())
    }

    #[test]
    fn the_index_survives_a_json_round_trip() -> AppResult<()> {
        let index = index()?;
        let json = serde_json::to_vec(&index).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        let mut back: ManifestIndex = serde_json::from_slice(&json).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        back.rebuild_lookups();
        assert_eq!(back.find("GTA 5", None).map(|g| g.name.as_str()), Some("Grand Theft Auto V"));
        Ok(())
    }
}
