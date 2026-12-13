//! Save locations from the Ludusavi manifest (PCGamingWiki data).
//!
//! # Interface
//! - [`ManifestStore`] owns `$APPDATA/cache/ludusavi-index.json`: a compact
//!   index (Windows save paths only) built from the ~18 MB upstream YAML,
//!   which is never kept. [`ManifestStore::refresh`] downloads with
//!   `If-None-Match` (a 304 only bumps the timestamp); [`ManifestStore::ensure`]
//!   loads the cache or downloads it once.
//! - [`ManifestIndex::find`] matches a library game by normalized title, then
//!   by install-folder name, then with edition words stripped.
//! - [`ManifestIndex::search`] backs the "pick the right entry" UI.
//! - Pure helpers ([`convert_path`], [`normalize_title`], [`build_index`]) are
//!   tested without the network.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::core::error::{AppError, AppResult};

const MANIFEST_URL: &str = "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/refs/heads/data/data/manifest.yaml";
const INDEX_FILE: &str = "ludusavi-index.json";
const MAX_MANIFEST_BYTES: usize = 96 * 1024 * 1024;
/// Older than this, the next `ensure_fresh` refreshes in the background.
pub const STALE_AFTER_SECS: i64 = 7 * 24 * 3600;
const INDEX_FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexedGame {
    pub name: String,
    /// Portable templates (see `paths`), Windows only, saves only.
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestIndex {
    pub format: u32,
    pub fetched_at: i64,
    pub etag: Option<String>,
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

/// Lowercase alphanumeric words; `&` → `and`; roman numerals II–X → digits.
pub fn normalize_title(title: &str) -> String {
    let mut text = String::with_capacity(title.len());
    for ch in title.chars() {
        match ch {
            '&' => text.push_str(" and "),
            '\'' | '’' | '™' | '®' | '©' => {}
            c if c.is_alphanumeric() => text.extend(c.to_lowercase()),
            _ => text.push(' '),
        }
    }
    text.split_whitespace()
        .map(|w| match w {
            "ii" => "2",
            "iii" => "3",
            "iv" => "4",
            "v" => "5",
            "vi" => "6",
            "vii" => "7",
            "viii" => "8",
            "ix" => "9",
            "x" => "10",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_edition(key: &str) -> Option<String> {
    EDITION_WORDS.iter().find_map(|w| key.strip_suffix(w).map(|rest| rest.trim_end().to_owned())).filter(|s| !s.is_empty())
}

/// Ludusavi path → portable template, or `None` when it cannot apply on
/// Windows (Linux/macOS folders, `%WINDIR%`, registry) or is malformed.
pub fn convert_path(raw: &str) -> Option<String> {
    let mut path = raw.trim().replace('\\', "/");
    if path.contains("<root>/<game>") {
        path = path.replace("<root>/<game>", "<base>");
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
    if path.contains('<') && !path.starts_with("<install_dir>") || path.matches('<').count() > 1 {
        return None;
    }
    let path = path.trim_end_matches('/').to_owned();
    let head = path.split('/').next().unwrap_or_default();
    let is_variable = head.starts_with('%') && head.ends_with('%') && head.len() > 2 || head == "<install_dir>";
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
}

fn applies_to_windows_saves(file: Option<&RawFile>) -> bool {
    let Some(file) = file else { return true };
    let is_save = file.tags.as_ref().is_none_or(|t| t.is_empty() || t.iter().any(|t| t == "save"));
    let on_windows = file.when.as_ref().is_none_or(|w| w.is_empty() || w.iter().any(|w| w.os.as_deref().is_none_or(|os| os == "windows")));
    is_save && on_windows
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

/// Parses the upstream YAML into the compact index.
pub fn build_index(yaml: &[u8], fetched_at: i64, etag: Option<String>) -> AppResult<ManifestIndex> {
    let raw: HashMap<String, RawGame> = serde_saphyr::from_slice_with_options(yaml, yaml_options())
        .map_err(|e| AppError::Remote(format!("Ludusavi manifesti okunamadı: {}", e.to_string().chars().take(200).collect::<String>())))?;
    let mut games = Vec::new();
    let mut aliases = Vec::new();
    let mut install_dirs = Vec::new();
    for (name, game) in raw {
        if let Some(target) = game.alias {
            aliases.push((name, target));
            continue;
        }
        let mut paths: Vec<String> = game
            .files
            .unwrap_or_default()
            .iter()
            .filter(|(_, f)| applies_to_windows_saves(f.as_ref()))
            .filter_map(|(p, _)| convert_path(p))
            .collect();
        if paths.is_empty() {
            continue;
        }
        paths.sort();
        paths.dedup();
        for dir in game.install_dir.unwrap_or_default().into_keys() {
            install_dirs.push((normalize_title(&dir), name.clone()));
        }
        games.push(IndexedGame { name, paths });
    }
    games.sort_by(|a, b| a.name.cmp(&b.name));
    aliases.sort();
    install_dirs.sort();
    let mut index = ManifestIndex { format: INDEX_FORMAT, fetched_at, etag, games, aliases, install_dirs, ..Default::default() };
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

/// Cheap `Clone` handle over the cached index.
#[derive(Clone)]
pub struct ManifestStore {
    path: PathBuf,
    http: reqwest::Client,
    index: Arc<RwLock<Option<Arc<ManifestIndex>>>>,
    refreshing: Arc<tokio::sync::Mutex<()>>,
}

impl ManifestStore {
    pub fn new(cache_dir: &Path, http: reqwest::Client) -> Self {
        Self {
            path: cache_dir.join(INDEX_FILE),
            http,
            index: Arc::new(RwLock::new(None)),
            refreshing: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn current(&self) -> Option<Arc<ManifestIndex>> {
        self.index.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    fn set(&self, index: ManifestIndex) -> Arc<ManifestIndex> {
        let index = Arc::new(index);
        *self.index.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(index.clone());
        index
    }

    /// Loads the on-disk index, if any (blocking; call off the runtime).
    pub fn load_cached(&self) -> AppResult<Option<Arc<ManifestIndex>>> {
        let Ok(bytes) = std::fs::read(&self.path) else { return Ok(None) };
        match serde_json::from_slice::<ManifestIndex>(&bytes) {
            Ok(mut index) if index.format == INDEX_FORMAT => {
                index.rebuild_lookups();
                Ok(Some(self.set(index)))
            }
            _ => {
                tracing::warn!("discarding an unreadable manifest cache");
                Ok(None)
            }
        }
    }

    /// The index, downloading it first if there is none yet.
    pub async fn ensure(&self, now: i64) -> AppResult<Arc<ManifestIndex>> {
        if let Some(index) = self.current() {
            return Ok(index);
        }
        let store = self.clone();
        if let Some(index) = tauri::async_runtime::spawn_blocking(move || store.load_cached()).await?? {
            return Ok(index);
        }
        self.refresh(now).await
    }

    /// Downloads the manifest unless the server says it has not changed.
    pub async fn refresh(&self, now: i64) -> AppResult<Arc<ManifestIndex>> {
        let _one_at_a_time = self.refreshing.lock().await;
        let previous = self.current();
        let mut request = self.http.get(MANIFEST_URL).timeout(Duration::from_secs(180));
        if let Some(etag) = previous.as_ref().and_then(|p| p.etag.clone()) {
            request = request.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        let mut response = request.send().await?;
        if response.status() == reqwest::StatusCode::NOT_MODIFIED
            && let Some(previous) = previous
        {
            let mut index = (*previous).clone();
            index.fetched_at = now;
            index.rebuild_lookups();
            return self.persist(index).await;
        }
        if !response.status().is_success() {
            return Err(AppError::Remote(format!("Ludusavi manifesti indirilemedi ({})", response.status())));
        }
        let etag = response.headers().get(reqwest::header::ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if body.len() + chunk.len() > MAX_MANIFEST_BYTES {
                return Err(AppError::Remote("Ludusavi manifesti beklenenden büyük".into()));
            }
            body.extend_from_slice(&chunk);
        }
        let index = tauri::async_runtime::spawn_blocking(move || build_index(&body, now, etag)).await??;
        tracing::info!(games = index.len(), "save-location manifest updated");
        self.persist(index).await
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
        build_index(SAMPLE.as_bytes(), 1, Some("etag".into()))
    }

    #[test]
    fn placeholders_convert_to_portable_templates() {
        assert_eq!(convert_path("<winAppData>/Game/Saves/").as_deref(), Some("%APPDATA%/Game/Saves"));
        assert_eq!(convert_path("<base>/save/*.sav").as_deref(), Some("<install_dir>/save/*.sav"));
        assert_eq!(convert_path("<root>/<game>/saves").as_deref(), Some("<install_dir>/saves"));
        assert_eq!(convert_path("<home>/Saved Games/X").as_deref(), Some("%USERPROFILE%/Saved Games/X"));
        assert_eq!(convert_path("<winLocalAppDataLow>/A/B").as_deref(), Some("%LOCALAPPDATALOW%/A/B"));
        assert_eq!(convert_path("<winDocuments>/My Games/<storeUserId>/x").as_deref(), Some("%DOCUMENTS%/My Games/*/x"));
        assert_eq!(convert_path("C:/Program Files/Game/save").as_deref(), Some("C:/Program Files/Game/save"));
    }

    #[test]
    fn non_windows_and_unsafe_paths_are_dropped() {
        for bad in ["<xdgConfig>/x", "<winDir>/system.ini", "<root>/x", "<game>/x", "relative/x", "<winAppData>/../x", "*/x", "<base>/<game>"] {
            assert_eq!(convert_path(bad), None, "{bad}");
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

    /// Run by hand against the real upstream file:
    /// `VANTA_LUDUSAVI_YAML=<path> cargo test real_manifest -- --ignored`
    #[test]
    #[ignore = "needs the downloaded upstream manifest"]
    fn real_manifest_parses_within_budget() -> AppResult<()> {
        let path = std::env::var("VANTA_LUDUSAVI_YAML").map_err(|_| AppError::NotFound("VANTA_LUDUSAVI_YAML".into()))?;
        let index = build_index(&std::fs::read(path)?, 1, None)?;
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
