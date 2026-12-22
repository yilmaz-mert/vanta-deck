//! Save snapshots on disk: collecting a game's save files, hashing them,
//! packing them into a `.tar.zst`, and unpacking one safely.
//!
//! # Interface
//! - [`collect`] expands portable templates (`%APPDATA%/Game/*.sav`) into
//!   the files that exist on this PC, grouped under *roots* (the template of
//!   the folder they are relative to). A location that is itself a link is
//!   read where it leads; a symlink/junction inside one is not followed. What
//!   could not be read is listed too ([`Collected::unreadable`],
//!   [`Collected::links`]), and so are drives that are not connected
//!   ([`Collected::away`]): [`require_complete`] refuses to back such a
//!   collection up, because the snapshot would look whole and push a whole
//!   one out of the rotation.
//! - [`fingerprint`] is a cheap digest (names, sizes, mtimes — no reads) used
//!   to show "changed since the last backup" without hashing.
//! - [`digest`] reads every file once and returns the deterministic
//!   **content hash**: SHA-256 over sorted `template / path / size / sha256`
//!   lines. Equal content ⇒ equal hash, whatever the mtimes or archive bytes.
//! - [`pack`] writes `vanta-manifest.json` then `files/<root>/<path>` into a
//!   zstd tar and returns the archive's own SHA-256 and size. A file that
//!   changes between [`digest`] and [`pack`] fails the pack (`Integrity`).
//!   Both end at once with `Cancelled` when their `CancelToken` is on; the
//!   caller removes the half written archive, as after any other error.
//! - [`unpack`] is the only reader. It trusts nothing in the archive: the
//!   manifest comes first, every entry must be a regular file the manifest
//!   declares, every path is checked by [`safe_components`] (no `..`, no
//!   absolute or drive paths, no `\`, `:` or device names), sizes and hashes
//!   must match. Any violation rejects the whole archive before a single
//!   byte reaches a save folder — files land in a staging dir only, each with
//!   the date it had when it was backed up ([`date_to_keep`]).
//! - [`restore_targets`] maps an unpacked manifest onto this PC and refuses
//!   roots the game does not own and every file that would land in Windows'
//!   own folders ([`Protected`]); [`existing_targets`] lists what a restore
//!   would overwrite, for the safety copy. The files change in `swap`.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::cancel::CancelToken;
use super::paths::{KnownFolders, STEAM_ROOT, UBISOFT_ROOT};
use super::swap;
use crate::core::error::{AppError, AppResult};

/// First entry of every archive.
pub const MANIFEST_ENTRY: &str = "vanta-manifest.json";
const FILES_PREFIX: &str = "files/";
pub const FORMAT_VERSION: u32 = 1;
/// Refuse to snapshot (or restore) more than this many files…
pub const MAX_FILES: usize = 50_000;
/// …or more than this many bytes of saves.
pub const MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ROOTS: usize = 64;
const MAX_REL_LEN: usize = 1_024;
const ZSTD_LEVEL: i32 = 9;

/// A save file found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveFile {
    /// Index into [`Collected::roots`].
    pub root: usize,
    /// Path below the root, `/`-separated, validated by [`safe_components`].
    pub rel: String,
    pub abs: PathBuf,
    pub size: u64,
    pub modified: i64,
}

/// The save files of one game, deterministic order (roots, then paths).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Collected {
    /// Portable templates of the folders files are relative to.
    pub roots: Vec<String>,
    pub files: Vec<SaveFile>,
    /// Files and folders that are there but could not be read.
    pub unreadable: Vec<PathBuf>,
    /// Links inside a location, and locations whose link leads nowhere:
    /// whatever is behind them is not in `files`.
    pub links: Vec<PathBuf>,
    /// Drives (`E:\`) and shares a location is on that are not connected.
    pub away: Vec<PathBuf>,
}

impl Collected {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFile {
    pub root: usize,
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub modified: i64,
}

/// `vanta-manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveManifest {
    pub format: u32,
    pub game_id: String,
    pub game_title: String,
    pub created_at: i64,
    pub content_hash: String,
    pub roots: Vec<String>,
    pub files: Vec<ManifestFile>,
}

/// Result of [`digest`]: per-file hashes plus the content hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentDigest {
    pub content_hash: String,
    pub files: Vec<ManifestFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackInfo {
    /// SHA-256 of the archive file.
    pub sha256: String,
    pub size: u64,
}

pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    out
}

// ── Paths ─────────────────────────────────────────────────────────────────

const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com0", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9",
    "lpt0", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Splits a `/`-separated relative path and rejects anything that could
/// escape the folder it is joined to or alias another file on Windows.
pub fn safe_components(rel: &str) -> AppResult<Vec<&str>> {
    let unsafe_path = || AppError::Integrity(format!("Arşivde güvensiz dosya yolu: {}", truncate(rel, 120)));
    if rel.is_empty() || rel.len() > MAX_REL_LEN {
        return Err(unsafe_path());
    }
    let parts: Vec<&str> = rel.split('/').collect();
    for part in &parts {
        let stem = part.split('.').next().unwrap_or(part).trim_end().to_ascii_lowercase();
        let bad = part.is_empty()
            || *part == "."
            || *part == ".."
            || part.ends_with('.')
            || part.ends_with(' ')
            || part.chars().any(|c| c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
            || RESERVED_NAMES.contains(&stem.as_str());
        if bad {
            return Err(unsafe_path());
        }
    }
    Ok(parts)
}

fn truncate(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// `base` joined with already-validated components.
fn join_safe(base: &Path, rel: &str) -> AppResult<PathBuf> {
    let mut out = base.to_path_buf();
    for part in safe_components(rel)? {
        out.push(part);
    }
    Ok(out)
}

fn has_glob(segment: &str) -> bool {
    segment.contains(['*', '?', '['])
}

/// `%APPDATA%/Game/*.sav` → (`%APPDATA%/Game`, `*.sav`).
fn split_glob(template: &str) -> (String, String) {
    let parts: Vec<&str> = template.split('/').collect();
    let first_glob = parts.iter().position(|p| has_glob(p)).unwrap_or(parts.len());
    (parts[..first_glob].join("/"), parts[first_glob..].join("/"))
}

fn parent_template(template: &str) -> Option<(&str, &str)> {
    template.rsplit_once('/')
}

// ── Collecting ────────────────────────────────────────────────────────────

struct Collector {
    roots: Vec<String>,
    root_index: HashMap<String, usize>,
    seen: HashSet<(usize, String)>,
    files: Vec<SaveFile>,
    unreadable: Vec<PathBuf>,
    links: Vec<PathBuf>,
    away: Vec<PathBuf>,
    total: u64,
}

/// It was deleted between being listed and being looked at: not a problem,
/// games write and drop temporary files all the time.
fn is_gone(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::NotFound
}

impl Collector {
    fn cannot_read(&mut self, path: &Path, err: &io::Error) {
        if !is_gone(err) {
            tracing::warn!(error = %err, "part of a save folder could not be read");
            self.unreadable.push(path.to_path_buf());
        }
    }

    fn root(&mut self, template: &str) -> usize {
        let key = template.to_lowercase();
        if let Some(&i) = self.root_index.get(&key) {
            return i;
        }
        self.roots.push(template.to_owned());
        self.root_index.insert(key, self.roots.len() - 1);
        self.roots.len() - 1
    }

    fn add_file(&mut self, root: usize, rel: String, abs: &Path, meta: &fs::Metadata) -> AppResult<()> {
        if safe_components(&rel).is_err() {
            tracing::warn!("a save file has a name no archive may hold");
            self.unreadable.push(abs.to_path_buf());
            return Ok(());
        }
        if !self.seen.insert((root, rel.to_lowercase())) {
            return Ok(());
        }
        self.total = self.total.saturating_add(meta.len());
        if self.files.len() >= MAX_FILES || self.total > MAX_TOTAL_BYTES {
            return Err(AppError::InvalidInput(
                "Kayıt klasörü çok büyük (en fazla 50.000 dosya / 4 GB yedeklenir)".into(),
            ));
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        self.files.push(SaveFile { root, rel, abs: abs.to_path_buf(), size: meta.len(), modified });
        Ok(())
    }

    /// Whether the drive `path` is on is not there. Not the same as a
    /// location that does not exist: there may be saves on it.
    fn is_away(&mut self, path: &Path) -> bool {
        let Some(Component::Prefix(prefix)) = path.components().next() else { return false };
        let drive = Path::new(prefix.as_os_str()).join(std::path::MAIN_SEPARATOR_STR);
        if self.away.contains(&drive) {
            return true;
        }
        let away = fs::metadata(&drive).is_err_and(|err| err.kind() != io::ErrorKind::PermissionDenied);
        if away {
            self.away.push(drive);
        }
        away
    }

    /// What a save location is. One that is a link (the folder was moved, a
    /// junction left in its place) is what it leads to.
    fn location(&mut self, path: &Path) -> Option<fs::Metadata> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(err) => {
                self.cannot_read(path, &err);
                return None;
            }
        };
        if !meta.file_type().is_symlink() {
            return Some(meta);
        }
        let target = fs::metadata(path).ok();
        if target.is_none() {
            self.links.push(path.to_path_buf());
        }
        target
    }

    /// Adds `path` (file or folder, never a link) under `root` with `prefix`.
    fn add_tree(&mut self, root: usize, prefix: &str, path: &Path) -> AppResult<()> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(err) => {
                self.cannot_read(path, &err);
                return Ok(());
            }
        };
        if meta.file_type().is_symlink() {
            self.links.push(path.to_path_buf());
            return Ok(());
        }
        self.add_entry(root, prefix, path, &meta)
    }

    fn add_entry(&mut self, root: usize, prefix: &str, path: &Path, meta: &fs::Metadata) -> AppResult<()> {
        if meta.is_file() {
            return self.add_file(root, prefix.to_owned(), path, meta);
        }
        if !meta.is_dir() {
            return Ok(());
        }
        let listed = fs::read_dir(path).and_then(Iterator::collect::<io::Result<Vec<_>>>);
        let mut entries = match listed {
            Ok(entries) => entries,
            Err(err) => {
                self.cannot_read(path, &err);
                return Ok(());
            }
        };
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if swap::is_leftover(&name) {
                continue;
            }
            let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            self.add_tree(root, &rel, &entry.path())?;
        }
        Ok(())
    }
}

/// Every save file the templates point at on this PC. Templates whose
/// variable has no value here (e.g. `<install_dir>` for a game without one)
/// and paths that do not exist are skipped, not errors; what exists but
/// cannot be read ends up in [`Collected::unreadable`] or
/// [`Collected::links`], a drive that is not connected in
/// [`Collected::away`].
pub fn collect(folders: &KnownFolders, templates: &[String]) -> AppResult<Collected> {
    let mut c = Collector {
        roots: Vec::new(),
        root_index: HashMap::new(),
        seen: HashSet::new(),
        files: Vec::new(),
        unreadable: Vec::new(),
        links: Vec::new(),
        away: Vec::new(),
        total: 0,
    };
    for template in templates {
        let (base, pattern) = split_glob(template);
        let Ok(base_abs) = folders.resolve(&base) else { continue };
        if c.is_away(&base_abs) {
            continue;
        }
        if pattern.is_empty() {
            let Some(meta) = c.location(&base_abs) else { continue };
            if meta.is_dir() {
                let root = c.root(&base);
                c.add_entry(root, "", &base_abs, &meta)?;
            } else if meta.is_file() {
                // A single file: its folder is the root.
                let Some((parent, name)) = parent_template(&base) else { continue };
                let root = c.root(parent);
                c.add_file(root, name.to_owned(), &base_abs, &meta)?;
            }
            continue;
        }
        let pattern_text = format!(
            "{}/{}",
            glob::Pattern::escape(&base_abs.to_string_lossy()),
            pattern
        );
        let options = glob::MatchOptions {
            case_sensitive: false,
            require_literal_separator: true,
            require_literal_leading_dot: false,
        };
        let Ok(matches) = glob::glob_with(&pattern_text, options) else {
            tracing::warn!("invalid save-path pattern skipped");
            continue;
        };
        let mut found: Vec<PathBuf> = Vec::new();
        for path in matches {
            match path {
                Ok(path) => found.push(path),
                Err(err) => c.cannot_read(err.path(), err.error()),
            }
        }
        found.sort();
        if found.is_empty() {
            continue;
        }
        let root = c.root(&base);
        for path in found {
            let Ok(rest) = path.strip_prefix(&base_abs) else { continue };
            let rel = rest
                .components()
                .map(|p| p.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            if rel.is_empty() {
                continue;
            }
            let Some(meta) = c.location(&path) else { continue };
            c.add_entry(root, &rel, &path, &meta)?;
        }
    }
    let mut collected = Collected { roots: c.roots, files: c.files, unreadable: c.unreadable, links: c.links, away: c.away };
    sort(&mut collected);
    Ok(collected)
}

/// Refuses to back up saves of which a part is missing: it could not be read
/// ([`require_readable`]) or its drive is not connected ([`require_drives`]).
pub fn require_complete(c: &Collected) -> AppResult<()> {
    require_readable(c)?;
    require_drives(c)
}

pub fn require_drives(c: &Collected) -> AppResult<()> {
    match named(&c.away) {
        Some(what) => Err(AppError::Conflict(format!(
            "Kayıt konumunun diski takılı değil ({what}). Eksik yedek alınmadı; diski takıp yeniden dene."
        ))),
        None => Ok(()),
    }
}

pub fn require_readable(c: &Collected) -> AppResult<()> {
    if let Some(what) = named(&c.unreadable) {
        return Err(incomplete(&what));
    }
    match named(&c.links) {
        Some(what) => Err(AppError::Integrity(format!(
            "Kayıt klasöründe içi okunmayan bir bağlantı var ({what}). Eksik yedek alınmadı; Drive'daki yedeklere dokunulmadı."
        ))),
        None => Ok(()),
    }
}

/// The first of `paths` and how many more there are.
fn named(paths: &[PathBuf]) -> Option<String> {
    match paths {
        [] => None,
        [only] => Some(only.display().to_string()),
        [first, rest @ ..] => Some(format!("{} ve {} öğe daha", first.display(), rest.len())),
    }
}

fn incomplete(what: &str) -> AppError {
    AppError::Integrity(format!("Kayıtların bir kısmı okunamadı ({what}). Eksik yedek alınmadı; Drive'daki yedeklere dokunulmadı."))
}

/// Whether anything on this PC matches `template` (no walking).
pub fn template_matches(folders: &KnownFolders, template: &str) -> bool {
    let (base, pattern) = split_glob(template);
    let Ok(base_abs) = folders.resolve(&base) else { return false };
    if pattern.is_empty() {
        return base_abs.exists();
    }
    let pattern_text = format!("{}/{}", glob::Pattern::escape(&base_abs.to_string_lossy()), pattern);
    let options = glob::MatchOptions { case_sensitive: false, require_literal_separator: true, require_literal_leading_dot: false };
    glob::glob_with(&pattern_text, options).is_ok_and(|mut m| m.any(|p| p.is_ok()))
}

/// Roots alphabetically (case-insensitive), files by root then path.
fn sort(c: &mut Collected) {
    let mut order: Vec<usize> = (0..c.roots.len()).collect();
    order.sort_by_key(|&i| c.roots[i].to_lowercase());
    let mut remap = vec![0; c.roots.len()];
    for (new, &old) in order.iter().enumerate() {
        remap[old] = new;
    }
    c.roots = order.iter().map(|&i| c.roots[i].clone()).collect();
    for f in &mut c.files {
        f.root = remap[f.root];
    }
    c.files.sort_by(|a, b| a.root.cmp(&b.root).then_with(|| a.rel.cmp(&b.rel)));
}

/// Digest of names, sizes and mtimes only — no file is read.
pub fn fingerprint(c: &Collected) -> String {
    let mut h = Sha256::new();
    for f in &c.files {
        h.update(c.roots[f.root].to_lowercase().as_bytes());
        h.update(b"\n");
        h.update(f.rel.as_bytes());
        h.update(format!("\n{}\n{}\n", f.size, f.modified).as_bytes());
    }
    hex(&h.finalize())
}

fn content_hash(roots: &[String], files: &[ManifestFile]) -> String {
    let mut h = Sha256::new();
    for f in files {
        let root = roots.get(f.root).map(|r| r.to_lowercase()).unwrap_or_default();
        h.update(format!("{root}\n{}\n{}\n{}\n", f.path, f.size, f.sha256).as_bytes());
    }
    hex(&h.finalize())
}

fn hash_file(path: &Path, cancel: &CancelToken) -> AppResult<(u64, String)> {
    let mut reader = BufReader::with_capacity(256 * 1024, File::open(path)?);
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        cancel.check()?;
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        size += n as u64;
    }
    Ok((size, hex(&h.finalize())))
}

/// Reads every collected file once; one that cannot be read fails it all.
pub fn digest(c: &Collected, cancel: &CancelToken) -> AppResult<ContentDigest> {
    let mut files = Vec::with_capacity(c.files.len());
    for f in &c.files {
        let (size, sha256) = hash_file(&f.abs, cancel).map_err(|err| match err {
            AppError::Io(io) if is_gone(&io) => changed_during_backup(),
            AppError::Io(io) => {
                tracing::warn!(error = %io, "a save file could not be read");
                incomplete(&f.abs.display().to_string())
            }
            other => other,
        })?;
        files.push(ManifestFile { root: f.root, path: f.rel.clone(), size, sha256, modified: f.modified });
    }
    Ok(ContentDigest { content_hash: content_hash(&c.roots, &files), files })
}

// ── Packing ───────────────────────────────────────────────────────────────

/// Counts and hashes everything written through it.
struct HashingWriter<W: Write> {
    inner: W,
    hasher: Sha256,
    written: u64,
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        self.written += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Yields exactly `expected` bytes or fails, hashing them on the way. Also
/// fails once `cancel` is on.
struct ExactReader<'a, R: Read> {
    inner: R,
    cancel: &'a CancelToken,
    remaining: u64,
    hasher: Sha256,
}

impl<R: Read> Read for ExactReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            return Ok(0);
        }
        if self.cancel.is_cancelled() {
            return Err(io::Error::other("cancelled"));
        }
        let max = usize::try_from(self.remaining).unwrap_or(usize::MAX).min(buf.len());
        let n = self.inner.read(&mut buf[..max])?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "file shrank while being archived"));
        }
        self.hasher.update(&buf[..n]);
        self.remaining -= n as u64;
        Ok(n)
    }
}

fn changed_during_backup() -> AppError {
    AppError::Integrity("Kayıt dosyaları yedekleme sırasında değişti; oyun hâlâ yazıyor olabilir. Biraz sonra tekrar dene.".into())
}

fn entry_header(size: u64, mtime: i64) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_size(size);
    header.set_mode(0o644);
    header.set_mtime(u64::try_from(mtime).unwrap_or(0));
    header
}

/// Writes the snapshot to `dest`. `digest` must come from the same
/// `collected`; a file whose bytes no longer match fails the pack.
pub fn pack(
    collected: &Collected,
    digest: &ContentDigest,
    manifest: &ArchiveManifest,
    dest: &Path,
    cancel: &CancelToken,
) -> AppResult<PackInfo> {
    let file = File::create(dest)?;
    let writer = HashingWriter { inner: BufWriter::new(file), hasher: Sha256::new(), written: 0 };
    let mut encoder = zstd::Encoder::new(writer, ZSTD_LEVEL)?;
    encoder.include_checksum(true)?;
    let mut builder = tar::Builder::new(encoder);

    let json = serde_json::to_vec(manifest).map_err(|e| AppError::Integrity(format!("Manifest yazılamadı: {e}")))?;
    let mut header = entry_header(json.len() as u64, manifest.created_at);
    builder.append_data(&mut header, MANIFEST_ENTRY, json.as_slice())?;

    for (file, expected) in collected.files.iter().zip(&digest.files) {
        cancel.check()?;
        let inner = BufReader::new(File::open(&file.abs)?);
        let mut reader = ExactReader { inner, cancel, remaining: expected.size, hasher: Sha256::new() };
        let mut header = entry_header(expected.size, file.modified);
        let name = format!("{FILES_PREFIX}{}/{}", file.root, file.rel);
        match builder.append_data(&mut header, &name, &mut reader) {
            Ok(()) => {}
            Err(_) if cancel.is_cancelled() => return Err(AppError::Cancelled),
            Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Err(changed_during_backup()),
            Err(err) => return Err(err.into()),
        }
        if hex(&reader.hasher.finalize()) != expected.sha256 {
            return Err(changed_during_backup());
        }
    }

    let encoder = builder.into_inner()?;
    let mut writer = encoder.finish()?;
    writer.flush()?;
    let HashingWriter { inner, hasher, written } = writer;
    let file = inner.into_inner().map_err(|e| AppError::Io(e.into_error()))?;
    file.sync_all()?;
    Ok(PackInfo { sha256: hex(&hasher.finalize()), size: written })
}

/// SHA-256 of a file on disk (downloaded archives).
pub fn sha256_file(path: &Path) -> AppResult<String> {
    Ok(hash_file(path, &CancelToken::default())?.1)
}

// ── Unpacking ─────────────────────────────────────────────────────────────

fn integrity(message: &str) -> AppError {
    AppError::Integrity(format!("Yedek arşivi reddedildi: {message}"))
}

fn validate_manifest(m: &ArchiveManifest) -> AppResult<HashMap<(usize, String), usize>> {
    if m.format != FORMAT_VERSION {
        return Err(integrity("desteklenmeyen arşiv sürümü"));
    }
    if m.roots.is_empty() || m.roots.len() > MAX_ROOTS || m.files.is_empty() || m.files.len() > MAX_FILES {
        return Err(integrity("geçersiz dosya listesi"));
    }
    let mut total = 0u64;
    let mut index = HashMap::with_capacity(m.files.len());
    for (i, f) in m.files.iter().enumerate() {
        if f.root >= m.roots.len() {
            return Err(integrity("bilinmeyen kök klasör"));
        }
        safe_components(&f.path)?;
        total = total.saturating_add(f.size);
        if index.insert((f.root, f.path.to_lowercase()), i).is_some() {
            return Err(integrity("aynı dosya iki kez listelenmiş"));
        }
    }
    if total > MAX_TOTAL_BYTES {
        return Err(integrity("arşiv çok büyük"));
    }
    if content_hash(&m.roots, &m.files) != m.content_hash {
        return Err(integrity("içerik özeti tutmuyor"));
    }
    Ok(index)
}

/// `files/<root>/<path>` → (root, path).
fn parse_entry_name(name: &str) -> AppResult<(usize, &str)> {
    let rest = name.strip_prefix(FILES_PREFIX).ok_or_else(|| integrity("beklenmeyen giriş"))?;
    let (root, path) = rest.split_once('/').ok_or_else(|| integrity("beklenmeyen giriş"))?;
    if root.is_empty() || root.len() > 3 || !root.bytes().all(|b| b.is_ascii_digit()) {
        return Err(integrity("beklenmeyen giriş"));
    }
    let root: usize = root.parse().map_err(|_| integrity("beklenmeyen giriş"))?;
    safe_components(path)?;
    Ok((root, path))
}

/// Verifies `archive` and extracts its files into `staging/<root>/<path>`.
/// On error `staging` may hold partial files; the caller deletes it.
pub fn unpack(archive: &Path, staging: &Path) -> AppResult<ArchiveManifest> {
    let decoder = zstd::Decoder::new(File::open(archive)?)?;
    let mut tar = tar::Archive::new(decoder);
    let mut entries = tar.entries()?;

    let mut first = entries.next().ok_or_else(|| integrity("arşiv boş"))??;
    if first.header().entry_type() != tar::EntryType::Regular
        || first.path_bytes().as_ref() != MANIFEST_ENTRY.as_bytes()
        || first.size() > MAX_MANIFEST_BYTES
    {
        return Err(integrity("manifest bulunamadı"));
    }
    let mut json = Vec::new();
    (&mut first).take(MAX_MANIFEST_BYTES).read_to_end(&mut json)?;
    let manifest: ArchiveManifest = serde_json::from_slice(&json).map_err(|_| integrity("manifest okunamadı"))?;
    let index = validate_manifest(&manifest)?;
    let mut done = vec![false; manifest.files.len()];

    for entry in entries {
        let mut entry = entry?;
        if entry.header().entry_type() != tar::EntryType::Regular {
            return Err(integrity("bağlantı veya özel dosya içeriyor"));
        }
        let name_bytes = entry.path_bytes().into_owned();
        let name = std::str::from_utf8(&name_bytes).map_err(|_| integrity("geçersiz dosya adı"))?;
        let (root, path) = parse_entry_name(name)?;
        let &i = index.get(&(root, path.to_lowercase())).ok_or_else(|| integrity("manifestte olmayan dosya"))?;
        let expected = &manifest.files[i];
        if done[i] || entry.size() != expected.size {
            return Err(integrity("dosya boyutu tutmuyor"));
        }
        let target = join_safe(&staging.join(root.to_string()), path)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = HashingWriter { inner: BufWriter::new(File::create(&target)?), hasher: Sha256::new(), written: 0 };
        io::copy(&mut (&mut entry).take(expected.size), &mut out)?;
        out.flush()?;
        if out.written != expected.size || hex(&out.hasher.finalize()) != expected.sha256 {
            return Err(integrity("dosya özeti tutmuyor"));
        }
        if let Some(date) = date_to_keep(&manifest.roots[root], expected.modified)
            && let Err(err) = out.inner.get_ref().set_modified(date)
        {
            tracing::debug!(error = %err, "a restored file keeps today's date");
        }
        done[i] = true;
    }
    if done.iter().any(|d| !d) {
        return Err(integrity("eksik dosya"));
    }
    Ok(manifest)
}

/// The date a restored file gets back: games sort their saves by it, or
/// continue with the newest. `None` leaves the time of the restore: the date is
/// not known or not one a file can have, or the file goes into a store's own
/// folder, where an old date would let the store's cloud copy win over it.
fn date_to_keep(root: &str, modified: i64) -> Option<SystemTime> {
    if [STEAM_ROOT, UBISOFT_ROOT].iter().any(|store| root.starts_with(store)) {
        return None;
    }
    let secs = u64::try_from(modified).ok().filter(|secs| *secs > 0)?;
    UNIX_EPOCH.checked_add(Duration::from_secs(secs))
}

/// Where each file of an unpacked snapshot goes on this PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreTarget {
    pub staged: PathBuf,
    pub target: PathBuf,
    pub root: usize,
    pub rel: String,
}

/// Maps `manifest` onto this PC. A root must be a known-folder template
/// (`%APPDATA%/…`, `<install_dir>/…`) or one of `allowed` (the game's own
/// configured folders): an archive cannot name `C:/Windows` and get written.
/// Where each file really lands is checked too ([`Protected`]).
pub fn restore_targets(
    manifest: &ArchiveManifest,
    folders: &KnownFolders,
    allowed: &[String],
    staging: &Path,
) -> AppResult<Vec<RestoreTarget>> {
    let mut roots = Vec::with_capacity(manifest.roots.len());
    for template in &manifest.roots {
        let variable = template.starts_with('%') || template.starts_with('<');
        let configured = allowed.iter().any(|a| {
            let (base, _) = split_glob(a);
            base.eq_ignore_ascii_case(template) || parent_template(&base).is_some_and(|(p, _)| p.eq_ignore_ascii_case(template))
        });
        let trusted = configured || (variable && plausible_save_root(template));
        if !trusted {
            return Err(AppError::InvalidInput(format!(
                "Yedek, bu oyun için tanımlı olmayan bir konuma yazmak istiyor: {template}"
            )));
        }
        roots.push(folders.resolve(template)?);
    }
    let mut protected = Protected::new(folders, allowed)?;
    manifest
        .files
        .iter()
        .map(|f| {
            let root = roots.get(f.root).ok_or_else(|| integrity("bilinmeyen kök klasör"))?;
            let target = join_safe(root, &f.path)?;
            if !target.starts_with(root) {
                return Err(integrity("klasör dışına yazma girişimi"));
            }
            protected.check(&target)?;
            Ok(RestoreTarget {
                staged: join_safe(&staging.join(f.root.to_string()), &f.path)?,
                target,
                root: f.root,
                rel: f.path.clone(),
            })
        })
        .collect()
}

/// A root the game has not configured is only trusted when it looks like a
/// game's own save folder: a known-folder variable plus at least one folder
/// (`%APPDATA%/Game`, not bare `%APPDATA%`), outside Windows' own trees
/// (`%APPDATA%/Microsoft/Windows/Start Menu/…/Startup` runs at log-on;
/// [`Protected`] finds them behind every other spelling).
/// `<install_dir>` alone is fine: it is the game's own folder.
fn plausible_save_root(template: &str) -> bool {
    let (head, rest) = template.split_once('/').unwrap_or((template, ""));
    if head.eq_ignore_ascii_case("<install_dir>") {
        return true;
    }
    let first = rest.split('/').find(|p| !p.is_empty());
    first.is_some_and(|f| !f.eq_ignore_ascii_case("Microsoft") && !f.eq_ignore_ascii_case("Windows"))
}

/// Windows' own folders, where a file may run by itself: the `Microsoft` and
/// `Windows` trees of the data folders (start-up), installed programs, the
/// PowerShell profile and Windows itself. No restore writes there, whatever
/// the template, a link or a short name makes the path look like; a path that
/// cannot be told is refused. The one exception is a folder inside them that
/// is the game's own: its install folder or a location configured for it.
struct Protected {
    /// As [`plain`] and as [`real_path`], like everything compared with it.
    trees: Vec<PathBuf>,
    own: Vec<PathBuf>,
    /// Real paths of the folders asked about so far.
    seen: HashMap<PathBuf, PathBuf>,
}

impl Protected {
    fn new(folders: &KnownFolders, allowed: &[String]) -> AppResult<Self> {
        let profile = |rest: &str| folders.user_profile.as_ref().map(|p| p.join(rest));
        let (roaming, local) = (profile(r"AppData\Roaming"), profile(r"AppData\Local"));
        let mut trees: Vec<PathBuf> = std::env::var_os("SystemRoot").map(PathBuf::from).into_iter().collect();
        let data = [&folders.app_data, &folders.local_app_data, &folders.local_app_data_low, &folders.program_data];
        for data in data.into_iter().chain([&roaming, &local, &profile(r"AppData\LocalLow")]).flatten() {
            trees.extend([data.join("Microsoft"), data.join("Windows")]);
        }
        trees.extend([&folders.local_app_data, &local].into_iter().flatten().map(|p| p.join("Programs")));
        for documents in [&folders.documents, &profile("Documents")].into_iter().flatten() {
            trees.extend([documents.join("WindowsPowerShell"), documents.join("PowerShell")]);
        }
        let configured = allowed.iter().filter_map(|a| folders.resolve(&split_glob(a).0).ok());
        // One that cannot be told only makes no exception.
        let own = configured.chain(folders.install_dir.clone()).filter_map(|p| both_ways(&[p]).ok()).flatten().collect();
        // One that leads nowhere right now (moved to a drive that is away) is
        // known as it is written; what would go through it cannot be told
        // either and is refused (`check`).
        let real = trees.iter().filter_map(|p| real_path(p).ok());
        let trees = trees.iter().map(|p| plain(p)).chain(real).collect();
        Ok(Self { trees, own, seen: HashMap::new() })
    }

    fn check(&mut self, target: &Path) -> AppResult<()> {
        let (Some(folder), Some(name)) = (target.parent(), target.file_name()) else { return Err(cannot_tell(target)) };
        let real = match self.seen.get(folder) {
            Some(real) => real.clone(),
            None => {
                let real = real_path(folder)?;
                self.seen.insert(folder.to_path_buf(), real.clone());
                real
            }
        };
        for path in [plain(target), plain(&real.join(name))] {
            let forbidden = self
                .trees
                .iter()
                .any(|tree| path.starts_with(tree) && !self.own.iter().any(|own| own.starts_with(tree) && path.starts_with(own)));
            if forbidden {
                return Err(AppError::InvalidInput(format!("Yedek, Windows'un kendi klasörlerinden birine yazmak istiyor: {}", target.display())));
            }
        }
        Ok(())
    }
}

fn both_ways(paths: &[PathBuf]) -> AppResult<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = paths.iter().map(|p| plain(p)).collect();
    for path in paths {
        out.push(real_path(path)?);
    }
    Ok(out)
}

fn cannot_tell(path: &Path) -> AppError {
    AppError::InvalidInput(format!("Yedeğin yazılacağı konum denetlenemedi: {}", path.display()))
}

/// Where `path` really is, as [`plain`] text: links followed, short (8.3)
/// names spelled out. What does not exist yet is taken as it is written.
fn real_path(path: &Path) -> AppResult<PathBuf> {
    let mut missing = Vec::new();
    let mut at = path;
    loop {
        match fs::canonicalize(at) {
            Ok(mut found) => {
                found.extend(missing.iter().rev());
                return Ok(plain(&found));
            }
            // A link that leads nowhere is there all the same.
            Err(err) if is_gone(&err) && fs::symlink_metadata(at).is_err() => {}
            Err(err) => {
                tracing::warn!(error = %err, "a restore target could not be checked");
                return Err(cannot_tell(path));
            }
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name);
                at = parent;
            }
            _ => return Ok(plain(path)),
        }
    }
}

/// `path` as Windows compares it: lower case, without the `\\?\` prefix and
/// without the dots and spaces it drops from the end of a name.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy().replace('/', "\\").to_lowercase();
    let text = match text.strip_prefix(r"\\?\unc\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    };
    Path::new(&text)
        .components()
        .map(|part| match part {
            Component::Normal(name) => PathBuf::from(name.to_string_lossy().trim_end_matches(['.', ' '])),
            other => PathBuf::from(other.as_os_str()),
        })
        .collect()
}

/// The files `targets` would overwrite, as a [`Collected`] over the
/// manifest's roots — packed into a safety backup before restoring. A target
/// that is no plain file, or cannot even be looked at, stops the restore: it
/// could not be saved first.
pub fn existing_targets(manifest: &ArchiveManifest, targets: &[RestoreTarget]) -> AppResult<Collected> {
    let mut files = Vec::new();
    for t in targets {
        let meta = match fs::symlink_metadata(&t.target) {
            Ok(meta) => meta,
            Err(err) if is_gone(&err) => continue,
            Err(err) => return Err(err.into()),
        };
        if meta.file_type().is_symlink() {
            return Err(AppError::Conflict(format!("Hedef bir bağlantı: {}", t.target.display())));
        }
        if !meta.is_file() {
            return Err(AppError::Conflict(format!("Hedef bir klasör: {}", t.target.display())));
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        files.push(SaveFile { root: t.root, rel: t.rel.clone(), abs: t.target.clone(), size: meta.len(), modified });
    }
    Ok(Collected { roots: manifest.roots.clone(), files, ..Collected::default() })
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> AppResult<Self> {
            let dir = std::env::temp_dir().join(format!("vanta-archive-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&dir)?;
            Ok(Self(dir))
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn folders(base: &Path) -> KnownFolders {
        KnownFolders {
            app_data: Some(base.join("Roaming")),
            local_app_data: Some(base.join("Local")),
            documents: Some(base.join("Documents")),
            install_dir: Some(base.join("Games").join("Hades")),
            ..KnownFolders::default()
        }
    }

    fn write(path: &Path, bytes: &[u8]) -> AppResult<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(fs::write(path, bytes)?)
    }

    fn manifest_for(c: &Collected, d: &ContentDigest) -> ArchiveManifest {
        ArchiveManifest {
            format: FORMAT_VERSION,
            game_id: "g1".into(),
            game_title: "Hades".into(),
            created_at: 1_700_000_000,
            content_hash: d.content_hash.clone(),
            roots: c.roots.clone(),
            files: d.files.clone(),
        }
    }

    /// A save tree: a folder, a nested file and a glob-only extension.
    fn saves(t: &TempDir) -> AppResult<Vec<String>> {
        write(&t.0.join(r"Roaming\Hades\Profile1.sav"), b"profile one")?;
        write(&t.0.join(r"Roaming\Hades\sub\Profile2.sav"), b"profile two")?;
        write(&t.0.join(r"Games\Hades\save\slot1.dat"), b"slot")?;
        write(&t.0.join(r"Games\Hades\save\readme.txt"), b"not a save")?;
        Ok(vec!["%APPDATA%/Hades".into(), "<install_dir>/save/*.dat".into(), "%LOCALAPPDATA%/Missing".into()])
    }

    #[test]
    fn collect_expands_folders_and_globs_in_a_stable_order() -> AppResult<()> {
        let t = TempDir::new()?;
        let templates = saves(&t)?;
        let c = collect(&folders(&t.0), &templates)?;
        assert_eq!(c.roots, vec!["%APPDATA%/Hades".to_owned(), "<install_dir>/save".to_owned()]);
        let rels: Vec<(usize, &str)> = c.files.iter().map(|f| (f.root, f.rel.as_str())).collect();
        assert_eq!(rels, vec![(0, "Profile1.sav"), (0, "sub/Profile2.sav"), (1, "slot1.dat")]);
        Ok(())
    }

    /// Nobody may list this folder (removed again on drop).
    struct Denied(PathBuf);
    impl Denied {
        fn new(dir: &Path) -> AppResult<Self> {
            fs::create_dir_all(dir)?;
            fs::write(dir.join("slot9.sav"), b"hidden")?;
            // `*S-1-1-0` = Everyone; (RD) = list the folder.
            icacls(dir, &["/deny", "*S-1-1-0:(RD)"])?;
            Ok(Self(dir.to_path_buf()))
        }
    }
    impl Drop for Denied {
        fn drop(&mut self) {
            drop(icacls(&self.0, &["/remove:d", "*S-1-1-0"]));
        }
    }

    fn icacls(dir: &Path, args: &[&str]) -> AppResult<()> {
        let status = std::process::Command::new("icacls").arg(dir).args(args).stdout(std::process::Stdio::null()).status()?;
        if status.success() { Ok(()) } else { Err(AppError::Remote("icacls".into())) }
    }

    /// It used to be skipped with a log line: the backup then looked complete
    /// and pushed complete ones out of the rotation.
    #[test]
    fn saves_that_cannot_be_read_are_never_backed_up_as_if_whole() -> AppResult<()> {
        let t = TempDir::new()?;
        let templates = saves(&t)?;
        let f = folders(&t.0);
        require_complete(&collect(&f, &templates)?)?;

        let locked = t.0.join(r"Roaming\Hades\locked");
        let denied = Denied::new(&locked)?;
        let partly = collect(&f, &templates)?;
        assert_eq!(partly.files.len(), 3, "the rest is still found (for the game's page)");
        assert_eq!(partly.unreadable, std::slice::from_ref(&locked));
        let refused = require_complete(&partly);
        assert!(matches!(&refused, Err(AppError::Integrity(m)) if m.contains("locked") && m.contains("Eksik yedek alınmadı")), "{refused:?}");
        drop(denied);
        assert_eq!(collect(&f, &templates)?.files.len(), 4, "readable again: all of it");

        // A file another program holds exclusively.
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(t.0.join(r"Roaming\Hades\Profile1.sav"))?;
        let refused = digest(&collect(&f, &templates)?, &CancelToken::default());
        assert!(matches!(&refused, Err(AppError::Integrity(m)) if m.contains("Profile1.sav")), "{refused:?}");
        drop(held);
        // One that was deleted between listing and reading is a changing save, not an unreadable one.
        let listed = collect(&f, &templates)?;
        fs::remove_file(t.0.join(r"Roaming\Hades\Profile1.sav"))?;
        assert!(matches!(digest(&listed, &CancelToken::default()), Err(AppError::Integrity(m)) if m.contains("yedekleme sırasında değişti")));
        Ok(())
    }

    #[test]
    fn what_an_interrupted_restore_left_behind_is_no_save() -> AppResult<()> {
        let t = TempDir::new()?;
        let templates = saves(&t)?;
        write(&t.0.join(r"Roaming\Hades\.vanta-swap-1a2b3c4d-0.old"), b"old")?;
        let found = collect(&folders(&t.0), &templates)?;
        assert!(found.files.iter().all(|f| !f.rel.contains("vanta-swap")) && found.files.len() == 3);
        Ok(())
    }

    #[test]
    fn a_restore_stops_at_what_it_could_not_save_first() -> AppResult<()> {
        let t = TempDir::new()?;
        let manifest = one_file_manifest("save.dat", b"good");
        let f = folders(&t.0);
        let targets = restore_targets(&manifest, &f, &[], &t.0)?;
        assert!(existing_targets(&manifest, &targets)?.files.is_empty(), "nothing there yet");
        fs::create_dir_all(t.0.join(r"Roaming\Hades\save.dat"))?;
        assert!(matches!(existing_targets(&manifest, &targets), Err(AppError::Conflict(m)) if m.contains("klasör")));
        Ok(())
    }

    #[test]
    fn a_single_file_template_uses_its_folder_as_root() -> AppResult<()> {
        let t = TempDir::new()?;
        write(&t.0.join(r"Documents\My Games\X\config.sav"), b"x")?;
        let c = collect(&folders(&t.0), &["%DOCUMENTS%/My Games/X/config.sav".into()])?;
        assert_eq!(c.roots, vec!["%DOCUMENTS%/My Games/X".to_owned()]);
        assert_eq!(c.files[0].rel, "config.sav");
        Ok(())
    }

    #[test]
    fn content_hash_ignores_mtimes_but_not_bytes() -> AppResult<()> {
        let t = TempDir::new()?;
        let templates = saves(&t)?;
        let f = folders(&t.0);
        let first = digest(&collect(&f, &templates)?, &CancelToken::default())?;
        let mut again = collect(&f, &templates)?;
        again.files.iter_mut().for_each(|file| file.modified += 100);
        assert_eq!(digest(&again, &CancelToken::default())?.content_hash, first.content_hash, "same bytes, same hash");

        write(&t.0.join(r"Roaming\Hades\Profile1.sav"), b"profile ONE")?;
        assert_ne!(digest(&collect(&f, &templates)?, &CancelToken::default())?.content_hash, first.content_hash);
        Ok(())
    }

    #[test]
    fn content_hash_matches_a_known_value() {
        // Independent reference: sha256("%appdata%/x\na.sav\n3\nabc\n") computed with `sha256sum`.
        let files = vec![ManifestFile { root: 0, path: "a.sav".into(), size: 3, sha256: "abc".into(), modified: 9 }];
        assert_eq!(
            content_hash(&["%APPDATA%/X".into()], &files),
            "3b3a3b77c24c26027f7ca35897f0a1eef172461b41face7e1cd2bba81a8e539f".to_owned()
        );
    }

    #[test]
    fn pack_then_unpack_round_trips_every_byte() -> AppResult<()> {
        let t = TempDir::new()?;
        let templates = saves(&t)?;
        let c = collect(&folders(&t.0), &templates)?;
        let d = digest(&c, &CancelToken::default())?;
        let archive = t.0.join("snap.tar.zst");
        let info = pack(&c, &d, &manifest_for(&c, &d), &archive, &CancelToken::default())?;
        assert_eq!(info.sha256, sha256_file(&archive)?);
        assert_eq!(info.size, fs::metadata(&archive)?.len());

        let staging = t.0.join("staging");
        let manifest = unpack(&archive, &staging)?;
        assert_eq!(manifest.content_hash, d.content_hash);
        assert_eq!(fs::read(staging.join(r"0\sub\Profile2.sav"))?, b"profile two");
        assert_eq!(fs::read(staging.join(r"1\slot1.dat"))?, b"slot");
        Ok(())
    }

    /// A game that offers the newest save by file date must find the same one.
    #[test]
    fn a_restored_file_keeps_its_date_except_in_a_stores_own_folder() -> AppResult<()> {
        let t = TempDir::new()?;
        let templates = saves(&t)?;
        let mut folders = folders(&t.0);
        folders.steam = Some(t.0.join("Steam"));
        write(&t.0.join(r"Steam\userdata\1\620\remote\cloud.sav"), b"cloud")?;
        let then = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        for save in [r"Roaming\Hades\Profile1.sav", r"Steam\userdata\1\620\remote\cloud.sav"] {
            File::options().write(true).open(t.0.join(save))?.set_modified(then)?;
        }
        let c = collect(&folders, &[templates, vec!["<root:steam>/userdata/1/620/remote".into()]].concat())?;
        let d = digest(&c, &CancelToken::default())?;
        let (archive, staging) = (t.0.join("snap.tar.zst"), t.0.join("staging"));
        let mut manifest = manifest_for(&c, &d);
        // No date a file system can hold: the file is worth more than its date.
        manifest.files.iter_mut().filter(|f| f.path == "sub/Profile2.sav").for_each(|f| f.modified = i64::MAX);
        pack(&c, &d, &manifest, &archive, &CancelToken::default())?;
        unpack(&archive, &staging)?;
        assert_eq!(fs::metadata(staging.join(r"0\Profile1.sav"))?.modified()?, then);
        assert_eq!(fs::read(staging.join(r"0\sub\Profile2.sav"))?, b"profile two");
        assert!(fs::metadata(staging.join(r"2\cloud.sav"))?.modified()? > then, "an old date would let the store's own cloud copy win");
        Ok(())
    }

    #[test]
    fn reading_and_packing_stop_when_cancelled() -> AppResult<()> {
        let t = TempDir::new()?;
        let templates = saves(&t)?;
        let c = collect(&folders(&t.0), &templates)?;
        let (go, stop) = (CancelToken::default(), CancelToken::default());
        let d = digest(&c, &go)?;
        stop.cancel();
        assert!(matches!(digest(&c, &stop), Err(AppError::Cancelled)));
        let packed = pack(&c, &d, &manifest_for(&c, &d), &t.0.join("x.tar.zst"), &stop);
        assert!(matches!(packed, Err(AppError::Cancelled)), "not an integrity or I/O failure");

        // In the middle of a file: the read itself ends it.
        let half = CancelToken::default();
        let mut reader = ExactReader { inner: io::repeat(1), cancel: &half, remaining: 1 << 20, hasher: Sha256::new() };
        let mut buf = [0u8; 16];
        assert_eq!(reader.read(&mut buf)?, 16);
        half.cancel();
        assert!(reader.read(&mut buf).is_err());
        Ok(())
    }

    #[test]
    fn a_file_changing_mid_backup_fails_the_pack() -> AppResult<()> {
        let t = TempDir::new()?;
        let templates = saves(&t)?;
        let c = collect(&folders(&t.0), &templates)?;
        let d = digest(&c, &CancelToken::default())?;
        write(&t.0.join(r"Roaming\Hades\Profile1.sav"), b"profile 1!!")?; // same size, new bytes
        let err = pack(&c, &d, &manifest_for(&c, &d), &t.0.join("x.tar.zst"), &CancelToken::default());
        assert!(matches!(err, Err(AppError::Integrity(_))));
        write(&t.0.join(r"Roaming\Hades\Profile1.sav"), b"short")?;
        let err = pack(&c, &d, &manifest_for(&c, &d), &t.0.join("y.tar.zst"), &CancelToken::default());
        assert!(matches!(err, Err(AppError::Integrity(_))));
        Ok(())
    }

    #[test]
    fn unsafe_relative_paths_are_rejected() {
        for bad in [
            "../evil.dll",
            "a/../../evil",
            "/abs",
            "a//b",
            "C:/Windows/x",
            "c:evil",
            "a\\..\\b",
            "save.dat:stream",
            "CON",
            "nul.txt",
            "Com1.sav",
            "trailing.",
            "trailing ",
            ".",
            "",
            "tab\there",
        ] {
            assert!(safe_components(bad).is_err(), "{bad:?} must be rejected");
        }
        for good in ["save.dat", "Profile 1/slot.sav", ".hidden/x", "console.sav", "über/ç.sav"] {
            assert!(safe_components(good).is_ok(), "{good:?} must be accepted");
        }
    }

    /// Builds a zstd tar with raw (unvalidated) entry names, like an attacker would.
    fn evil_archive(dest: &Path, manifest: &ArchiveManifest, entries: &[(&str, &[u8], tar::EntryType)]) -> AppResult<()> {
        let mut builder = tar::Builder::new(zstd::Encoder::new(File::create(dest)?, 3)?);
        let json = serde_json::to_vec(manifest).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        let mut header = entry_header(json.len() as u64, 0);
        builder.append_data(&mut header, MANIFEST_ENTRY, json.as_slice())?;
        for (name, data, kind) in entries {
            let mut header = entry_header(data.len() as u64, 0);
            header.set_entry_type(*kind);
            let gnu = header.as_gnu_mut().ok_or_else(|| AppError::InvalidInput("gnu".into()))?;
            gnu.name = [0; 100];
            gnu.name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            builder.append(&header, *data)?;
        }
        builder.into_inner()?.finish()?;
        Ok(())
    }

    fn one_file_manifest(path: &str, data: &[u8]) -> ArchiveManifest {
        let mut h = Sha256::new();
        h.update(data);
        let files = vec![ManifestFile { root: 0, path: path.into(), size: data.len() as u64, sha256: hex(&h.finalize()), modified: 0 }];
        let roots = vec!["%APPDATA%/Hades".to_owned()];
        ArchiveManifest {
            format: FORMAT_VERSION,
            game_id: "g".into(),
            game_title: "T".into(),
            created_at: 0,
            content_hash: content_hash(&roots, &files),
            roots,
            files,
        }
    }

    #[test]
    fn zip_slip_entries_are_rejected_and_nothing_escapes_staging() -> AppResult<()> {
        let t = TempDir::new()?;
        let staging = t.0.join("staging");
        let outside = t.0.join("evil.txt");
        for name in ["files/0/../../evil.txt", "files/0/..\\..\\evil.txt", "../evil.txt", "/evil.txt", "files/0/C:/evil.txt"] {
            let archive = t.0.join("evil.tar.zst");
            let rel = name.strip_prefix("files/0/").unwrap_or(name);
            // Honest manifest + hostile entry name, and a manifest that lists the hostile path too.
            for manifest in [one_file_manifest("pwned.txt", b"pwned"), one_file_manifest(rel, b"pwned")] {
                evil_archive(&archive, &manifest, &[(name, b"pwned", tar::EntryType::Regular)])?;
                assert!(matches!(unpack(&archive, &staging), Err(AppError::Integrity(_))), "{name} must be rejected");
                assert!(!outside.exists(), "{name} escaped the staging folder");
            }
        }
        Ok(())
    }

    #[test]
    fn links_undeclared_files_and_tampered_bytes_are_rejected() -> AppResult<()> {
        let t = TempDir::new()?;
        let staging = t.0.join("staging");
        let archive = t.0.join("a.tar.zst");
        let manifest = one_file_manifest("save.dat", b"good");

        evil_archive(&archive, &manifest, &[("files/0/save.dat", b"", tar::EntryType::Symlink)])?;
        assert!(unpack(&archive, &staging).is_err(), "symlink entry");

        evil_archive(&archive, &manifest, &[("files/0/save.dat", b"good", tar::EntryType::Regular), ("files/0/extra.dat", b"x", tar::EntryType::Regular)])?;
        assert!(unpack(&archive, &staging).is_err(), "file not in the manifest");

        evil_archive(&archive, &manifest, &[("files/0/save.dat", b"evil", tar::EntryType::Regular)])?;
        assert!(unpack(&archive, &staging).is_err(), "bytes do not match the manifest hash");

        evil_archive(&archive, &manifest, &[])?;
        assert!(unpack(&archive, &staging).is_err(), "declared file missing");

        let mut forged = manifest.clone();
        forged.content_hash = "0".repeat(64);
        evil_archive(&archive, &forged, &[("files/0/save.dat", b"good", tar::EntryType::Regular)])?;
        assert!(unpack(&archive, &staging).is_err(), "content hash forged");

        evil_archive(&archive, &manifest, &[("files/0/save.dat", b"good", tar::EntryType::Regular)])?;
        assert!(unpack(&archive, &staging).is_ok(), "control: the honest archive passes");
        Ok(())
    }

    #[test]
    fn restore_refuses_roots_the_game_does_not_own() -> AppResult<()> {
        let t = TempDir::new()?;
        let mut manifest = one_file_manifest("x.dll", b"x");
        manifest.roots = vec!["C:/Windows/System32".into()];
        let err = restore_targets(&manifest, &folders(&t.0), &[], &t.0);
        assert!(matches!(err, Err(AppError::InvalidInput(_))));
        // The same absolute root is fine when the user configured it for this game.
        let ok = restore_targets(&manifest, &folders(&t.0), &["C:/Windows/System32/*.dll".into()], &t.0);
        assert!(ok.is_ok());
        Ok(())
    }

    #[test]
    fn restore_refuses_variable_roots_that_escape_or_reach_system_folders() -> AppResult<()> {
        let t = TempDir::new()?;
        let f = folders(&t.0);
        for root in [
            r"%APPDATA%/..\..\..\Windows",
            r"%APPDATA%/C:\Windows\System32",
            "%APPDATA%/Microsoft/Windows/Start Menu/Programs/Startup",
            "%LOCALAPPDATA%/microsoft/WindowsApps",
            "%APPDATA%",
        ] {
            let mut manifest = one_file_manifest("x.bat", b"x");
            manifest.roots = vec![root.into()];
            assert!(restore_targets(&manifest, &f, &[], &t.0).is_err(), "{root} must be refused");
        }
        // A plain game folder under a known folder restores on a fresh PC.
        let mut manifest = one_file_manifest("save.dat", b"x");
        manifest.roots = vec!["%APPDATA%/Hades".into()];
        assert!(restore_targets(&manifest, &f, &[], &t.0).is_ok());
        Ok(())
    }

    #[test]
    fn restore_overwrites_into_the_resolved_folders_on_another_pc() -> AppResult<()> {
        let t = TempDir::new()?;
        let templates = saves(&t)?;
        let c = collect(&folders(&t.0), &templates)?;
        let d = digest(&c, &CancelToken::default())?;
        let archive = t.0.join("snap.tar.zst");
        pack(&c, &d, &manifest_for(&c, &d), &archive, &CancelToken::default())?;

        // "Another PC": different folders; one save exists already.
        let other = t.0.join("other");
        let other_folders = folders(&other);
        write(&other.join(r"Roaming\Hades\Profile1.sav"), b"old local")?;
        write(&other.join(r"Roaming\Hades\keep.me"), b"untouched")?;

        let staging = t.0.join("staging");
        let manifest = unpack(&archive, &staging)?;
        let targets = restore_targets(&manifest, &other_folders, &[], &staging)?;
        let existing = existing_targets(&manifest, &targets)?;
        assert_eq!(existing.files.len(), 1, "only Profile1.sav would be overwritten");
        let swap = swap::Swap::prepare(targets.iter().map(|t| (t.staged.as_path(), t.target.as_path())))?;
        assert_eq!(swap.commit().map_err(|e| e.cause)?, 3);
        assert_eq!(fs::read(other.join(r"Roaming\Hades\Profile1.sav"))?, b"profile one");
        assert_eq!(fs::read(other.join(r"Games\Hades\save\slot1.dat"))?, b"slot");
        assert_eq!(fs::read(other.join(r"Roaming\Hades\keep.me"))?, b"untouched", "restore never deletes");
        Ok(())
    }

    /// A snapshot written by `pack` with zstd 0.13 (the `saves` tree, manifest from `manifest_for`).
    /// Archives already on Drive must stay readable whatever zstd crate version unpacks them.
    const ZSTD_0_13_SNAPSHOT: &[u8] = &[
        0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x60, 0x35, 0x10, 0x00, 0x76, 0xe4, 0x67, 0x22, 0x20, 0x6f, 0xeb,
        0x84, 0xa8, 0x53, 0x52, 0x3f, 0xc6, 0x37, 0x67, 0x93, 0x56, 0x06, 0x81, 0x0c, 0x10, 0x22, 0xed,
        0xdc, 0x46, 0xb6, 0xbb, 0x22, 0xa2, 0x4c, 0xc5, 0x26, 0xaa, 0x04, 0x80, 0x14, 0x63, 0x03, 0x60,
        0x00, 0x64, 0x00, 0x59, 0x00, 0xac, 0x50, 0xf9, 0x41, 0xd5, 0x96, 0x4b, 0x3e, 0x3c, 0x7e, 0x10,
        0x21, 0x1f, 0x21, 0x0e, 0x93, 0x8a, 0xae, 0x5d, 0x32, 0x36, 0xde, 0x47, 0xff, 0x08, 0x93, 0x4a,
        0x3e, 0xff, 0xfc, 0x20, 0x97, 0x7c, 0x47, 0x6c, 0x14, 0x72, 0x1d, 0x72, 0xc9, 0x87, 0xf0, 0x0f,
        0x77, 0x48, 0x65, 0x97, 0x8c, 0xfe, 0x88, 0x38, 0x30, 0x2d, 0x12, 0x00, 0x80, 0x88, 0xc7, 0x47,
        0x22, 0xd1, 0x44, 0x6d, 0xeb, 0xaa, 0x26, 0xaa, 0x48, 0xd7, 0x42, 0x9c, 0xd0, 0x26, 0xba, 0x76,
        0x55, 0x15, 0x21, 0xa5, 0xaa, 0x9a, 0x40, 0x9c, 0x07, 0x62, 0x20, 0x3e, 0x0f, 0x1b, 0x88, 0x3f,
        0x04, 0x3c, 0x42, 0x7c, 0x22, 0x0f, 0x4f, 0x2a, 0xbb, 0x4b, 0x7e, 0x45, 0xf3, 0xa4, 0x92, 0x13,
        0xfe, 0x0c, 0xec, 0x3b, 0x1a, 0xe8, 0x44, 0x12, 0x72, 0xc9, 0x87, 0xe8, 0x11, 0xa9, 0xe8, 0x92,
        0x16, 0x0b, 0x4b, 0x3e, 0xef, 0x68, 0x60, 0x2a, 0x0c, 0xf9, 0x13, 0xfe, 0x30, 0x0a, 0x22, 0xcd,
        0x6b, 0x70, 0x38, 0x3c, 0x3e, 0x90, 0x86, 0x80, 0x11, 0xd0, 0x50, 0x68, 0x18, 0x24, 0x24, 0x34,
        0x02, 0x72, 0x61, 0xc9, 0x27, 0x3a, 0x4e, 0x24, 0x95, 0x6c, 0xed, 0x19, 0x63, 0x0e, 0xa9, 0x5e,
        0xd4, 0xac, 0xcb, 0x17, 0x42, 0xc8, 0x19, 0xc5, 0x48, 0xbd, 0x56, 0xde, 0x0d, 0x9d, 0xfb, 0xd7,
        0x30, 0xed, 0x7b, 0xc8, 0xdc, 0x2c, 0x31, 0x9c, 0x36, 0x8e, 0x5f, 0x3d, 0x57, 0xb6, 0x7e, 0x69,
        0x73, 0xce, 0x1c, 0x03, 0x51, 0x3b, 0xd6, 0x9c, 0x6a, 0x33, 0x7d, 0x08, 0x35, 0x83, 0xa9, 0xa9,
        0x57, 0x6b, 0x79, 0x31, 0xc3, 0x49, 0x3c, 0xca, 0x45, 0x6b, 0x6d, 0xc6, 0x56, 0x5b, 0xbb, 0xe4,
        0xfb, 0x06, 0x36, 0xcf, 0x79, 0xa4, 0x92, 0x0d, 0xb2, 0xf7, 0x54, 0xf7, 0x63, 0xd0, 0x2d, 0x46,
        0x25, 0xb6, 0x96, 0x79, 0x73, 0xce, 0xed, 0x72, 0x0e, 0x91, 0x62, 0xda, 0x9b, 0x2e, 0xc7, 0x4c,
        0x3d, 0x72, 0x8e, 0xe1, 0x6b, 0x73, 0xc8, 0xb0, 0x6a, 0x0a, 0x7d, 0xf7, 0x4b, 0xb9, 0xa4, 0x4a,
        0xec, 0x01, 0x49, 0x74, 0x1c, 0x0f, 0x2f, 0xb4, 0x14, 0x69, 0xc2, 0x58, 0x87, 0x22, 0x36, 0xaf,
        0xe4, 0x21, 0x0e, 0x40, 0xc4, 0xf6, 0xae, 0x66, 0xd6, 0xe6, 0xed, 0xb4, 0x49, 0xaf, 0x6a, 0xc2,
        0x50, 0x46, 0x72, 0xc1, 0xe0, 0xdf, 0xd0, 0xea, 0x73, 0x90, 0xa9, 0x67, 0xfe, 0x7f, 0x31, 0x4c,
        0x31, 0x94, 0x78, 0x31, 0x8c, 0x7b, 0xcc, 0x3b, 0xaf, 0x42, 0x8e, 0xdb, 0xa5, 0x6e, 0xe9, 0x2d,
        0x54, 0xce, 0x68, 0xb9, 0xed, 0x66, 0xcd, 0x58, 0x4a, 0x0a, 0x45, 0x7f, 0x03, 0x1b, 0x1d, 0xc7,
        0x36, 0x62, 0xce, 0xfb, 0xb0, 0xa9, 0x72, 0xde, 0x5e, 0x88, 0x3f, 0x24, 0x20, 0xc0, 0x02, 0x0b,
        0x46, 0x02, 0xd3, 0x3c, 0xf8, 0xe1, 0xd7, 0x62, 0xab, 0x1a, 0x1d, 0x0e, 0xc0, 0x18, 0x4f, 0x47,
        0x77, 0x41, 0x35, 0x8c, 0x8f, 0x3a, 0xd4, 0xa8, 0xd3, 0x9f, 0x02, 0xa7, 0x42, 0x30, 0x80, 0x08,
        0x10, 0xcf, 0x52, 0xba, 0x0f, 0x63, 0x62, 0x28, 0xc7, 0x02, 0x0c, 0x48, 0x63, 0x4c, 0xa3, 0x2c,
        0xe5, 0xb3, 0xef, 0x7c, 0x6b, 0x09, 0x41, 0x1d, 0xdf, 0x02, 0x86, 0x0c, 0x6b, 0x54, 0xe2, 0x4d,
        0x00, 0x47, 0x83, 0x15, 0x94, 0xba, 0xe4, 0x00, 0x61, 0x2e, 0xf7, 0x6e, 0x6e, 0x1a, 0xf2, 0x8c,
        0xac, 0xcb, 0x45, 0x0c, 0xd3, 0x4f, 0x45, 0x01, 0x9b, 0xe6, 0xfd, 0x6d, 0x8d, 0x5e, 0x26, 0xc6,
        0x7a, 0x9d, 0x5f,
    ];

    #[test]
    fn a_snapshot_packed_by_an_older_zstd_still_unpacks() -> AppResult<()> {
        let t = TempDir::new()?;
        let archive = t.0.join("old.tar.zst");
        fs::write(&archive, ZSTD_0_13_SNAPSHOT)?;

        let staging = t.0.join("staging");
        let manifest = unpack(&archive, &staging)?;
        assert_eq!(manifest.content_hash, "900fd20f02152c58322fed15f3debbf33a63d6426ca4447a702341364b888e99");
        assert_eq!(manifest.game_title, "Hades");
        assert_eq!(manifest.created_at, 1_700_000_000);
        assert_eq!(manifest.files.len(), 3);
        assert_eq!(fs::read(staging.join(r"0\Profile1.sav"))?, b"profile one");
        assert_eq!(fs::read(staging.join(r"0\sub\Profile2.sav"))?, b"profile two");
        assert_eq!(fs::read(staging.join(r"1\slot1.dat"))?, b"slot");
        Ok(())
    }

    /// Moved to another drive, a junction left in its place: the location was
    /// shown as found, yet there was "nothing to back up".
    #[test]
    fn a_save_folder_that_is_a_link_is_backed_up_from_where_it_leads() -> AppResult<()> {
        let t = TempDir::new()?;
        let link = t.0.join(r"Roaming\Hades");
        write(&t.0.join(r"Elsewhere\sub\Profile1.sav"), b"moved")?;
        fs::create_dir_all(t.0.join("Roaming"))?;
        crate::core::test_support::junction(&link, &t.0.join("Elsewhere"))?;
        for template in ["%APPDATA%/Hades", "%APPDATA%/Had*"] {
            let c = collect(&folders(&t.0), &[template.into()])?;
            require_complete(&c)?;
            assert_eq!(c.files.len(), 1, "{template}");
            assert!(c.files[0].rel.ends_with("sub/Profile1.sav"));
        }
        // Where it leads is gone (a drive that is not connected).
        fs::remove_dir_all(t.0.join("Elsewhere"))?;
        let refused = require_complete(&collect(&folders(&t.0), &["%APPDATA%/Hades".into()])?);
        assert!(matches!(&refused, Err(AppError::Integrity(m)) if m.contains("Hades")), "{refused:?}");
        Ok(())
    }

    #[test]
    fn a_link_inside_a_save_folder_stops_the_backup_and_is_named() -> AppResult<()> {
        let t = TempDir::new()?;
        let templates = saves(&t)?;
        write(&t.0.join(r"Elsewhere\slot.sav"), b"elsewhere")?;
        crate::core::test_support::junction(&t.0.join(r"Roaming\Hades\Linked"), &t.0.join("Elsewhere"))?;
        let c = collect(&folders(&t.0), &templates)?;
        assert_eq!(c.files.len(), 3, "the rest is still found (for the game's page)");
        let refused = require_complete(&c);
        assert!(matches!(&refused, Err(AppError::Integrity(m)) if m.contains("Linked") && m.contains("bağlantı")), "{refused:?}");
        Ok(())
    }

    /// A drive that is not there looked like a location that never existed: a
    /// version with half of the saves went up as the newest whole one.
    #[test]
    fn a_location_on_a_drive_that_is_not_connected_stops_the_backup() -> AppResult<()> {
        let t = TempDir::new()?;
        write(&t.0.join(r"Roaming\Hades\Profile1.sav"), b"x")?;
        let Some(letter) = ('D'..='Z').rev().find(|l| !Path::new(&format!(r"{l}:\")).exists()) else { return Ok(()) };
        let own = "%APPDATA%/Hades".to_owned();
        for away in [format!("{letter}:/Saves/Hades"), format!("{letter}:/Saves/*.sav")] {
            let c = collect(&folders(&t.0), &[own.clone(), away.clone(), away])?;
            assert_eq!(c.files.len(), 1, "the rest is still found (for the game's page)");
            let refused = require_complete(&c);
            assert!(matches!(&refused, Err(AppError::Conflict(m)) if m.contains(&format!(r"({letter}:\)"))), "names the drive once: {refused:?}");
        }
        // A folder that is missing on a drive that is there stays a guess that was wrong.
        require_complete(&collect(&folders(&t.0), &[own, "%LOCALAPPDATA%/Missing".into()])?)
    }

    /// The check used to look at the template's first folder only.
    #[test]
    fn restore_refuses_windows_own_folders_however_they_are_written() -> AppResult<()> {
        let t = TempDir::new()?;
        let profile = t.0.join("Mert");
        let f = KnownFolders {
            user_profile: Some(profile.clone()),
            app_data: Some(profile.join(r"AppData\Roaming")),
            local_app_data: Some(profile.join(r"AppData\Local")),
            documents: Some(profile.join("Documents")),
            install_dir: Some(profile.join(r"AppData\Local\Programs\Hades")),
            ..KnownFolders::default()
        };
        let startup = r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup";
        fs::create_dir_all(profile.join(startup))?;
        crate::core::test_support::junction(&profile.join(r"AppData\Roaming\Linked"), &profile.join(startup))?;
        let restore = |root: &str, file: &str, allowed: &[String]| {
            let mut manifest = one_file_manifest(file, b"x");
            manifest.roots = vec![root.into()];
            restore_targets(&manifest, &f, allowed, &t.0)
        };
        let own = ["%APPDATA%/Hades".to_owned()];
        for (root, file) in [
            ("%USERPROFILE%/AppData/Roaming/Microsoft/Windows/Start Menu/Programs/Startup", "x.bat"),
            ("%USERPROFILE%/AppData", "Roaming/Microsoft/Windows/Start Menu/Programs/Startup/x.bat"),
            // The parent of a location of the game is a root too (a single save file).
            ("%APPDATA%", "Microsoft/Windows/Start Menu/Programs/Startup/x.bat"),
            ("%APPDATA%/Linked", "x.bat"),
            ("%USERPROFILE%/AppData/Local", "microsoft/WindowsApps/x.exe"),
            ("%USERPROFILE%/AppData/Local/PROGRAMS/Other", "x.exe"),
            ("%USERPROFILE%/Documents/WindowsPowerShell", "profile.ps1"),
            ("%DOCUMENTS%/PowerShell.", "profile.ps1"),
        ] {
            let refused = restore(root, file, &own);
            assert!(matches!(refused, Err(AppError::InvalidInput(_))), "{root} + {file} must be refused: {refused:?}");
        }
        for (root, file, allowed) in [
            ("%USERPROFILE%/AppData/Roaming/Hades", "save.dat", None),
            ("%LOCALAPPDATA%/Packages/Studio.Game_1a2b/SystemAppData/wgs", "container", None),
            ("%APPDATA%/Hades", "save.dat", Some("%APPDATA%/Hades/save.dat")),
            // The game's own folder, and a location the game has here.
            ("<install_dir>/save", "slot1.dat", None),
            ("%APPDATA%/Microsoft/Game", "save.dat", Some("%APPDATA%/Microsoft/Game")),
        ] {
            let allowed: Vec<String> = allowed.into_iter().map(str::to_owned).collect();
            assert!(restore(root, file, &allowed).is_ok(), "{root} + {file} must be restored");
        }
        Ok(())
    }

    /// `Programs` was moved to a drive that is not connected: no game's
    /// saves could be restored any more, wherever they go.
    #[test]
    fn a_windows_folder_that_leads_nowhere_stops_only_what_goes_through_it() -> AppResult<()> {
        let t = TempDir::new()?;
        let f = folders(&t.0);
        let away = t.0.join("away");
        for dir in ["Local", "Roaming", "Documents", "away"] {
            fs::create_dir_all(t.0.join(dir))?;
        }
        for link in [r"Local\Programs", r"Documents\WindowsPowerShell", r"Roaming\Linked"] {
            crate::core::test_support::junction(&t.0.join(link), &away)?;
        }
        fs::remove_dir(&away)?;
        let restore = |root: &str| {
            let mut manifest = one_file_manifest("save.dat", b"x");
            manifest.roots = vec![root.into()];
            restore_targets(&manifest, &f, &[], &t.0)
        };
        let ordinary = restore("%APPDATA%/Hades");
        assert!(ordinary.is_ok(), "{ordinary:?}");
        for root in ["%LOCALAPPDATA%/Programs/Other", "%DOCUMENTS%/WindowsPowerShell", "%APPDATA%/Linked"] {
            assert!(restore(root).is_err(), "{root} must be refused");
        }
        Ok(())
    }
}
