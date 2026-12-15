//! A game's screenshots, found where Steam, NVIDIA, AMD and the Windows Game
//! Bar put them. Strictly read-only: nothing in those folders is written,
//! moved or opened to the webview.
//!
//! # Interface
//! - [`scan`] looks in the few known places below ([`Roots`]) — no search
//!   over the disk — and gives the newest [`MAX_SHOTS`]. Links and junctions
//!   are never followed; a folder that cannot be read is skipped.
//! - A [`Shot`] is named by its `id` (a hash of path and time). Every later
//!   request names that id and is answered only from the last scan, so the
//!   webview never supplies a path.
//! - [`PreviewStore`] owns `$APPDATA/screenshot-thumbs/`, the only folder the
//!   webview may load these pictures from: small JPEG copies, made when a
//!   card or the viewer asks, pruned to a fixed number.
//!
//! Everything here blocks: call it off the runtime.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::core::error::{AppError, AppResult};
use crate::core::links::is_link;
use crate::core::title::normalize_title;

/// Newest screenshots returned per game.
pub const MAX_SHOTS: usize = 60;
const EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
const MAX_SOURCE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SOURCE_SIDE: u32 = 16_384;
const MAX_DECODE_BYTES: u64 = 768 * 1024 * 1024;
const THUMB: Size = Size { side: 480, quality: 82, suffix: "" };
const LARGE: Size = Size { side: 1_600, quality: 88, suffix: "-large" };
/// Copies kept (~40 KB and ~400 KB each).
const MAX_THUMBS: usize = 1_500;
const MAX_LARGE: usize = 24;
const AMD_DIR: &str = "Radeon ReLive";
const GAME_BAR_DIR: &str = "Captures";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ShotSource {
    Steam,
    Nvidia,
    Amd,
    GameBar,
}

/// A screenshot found by [`scan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shot {
    pub id: String,
    pub source: ShotSource,
    pub path: PathBuf,
    /// The file's last change, unix seconds.
    pub taken_at: i64,
}

/// What the webview gets about a [`Shot`]: no path to the original.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Screenshot {
    pub id: String,
    pub source: ShotSource,
    pub file_name: String,
    pub taken_at: i64,
    /// The small copy, when it was made before.
    pub thumb_path: Option<String>,
}

/// The known places, as this computer has them.
#[derive(Debug, Clone, Default)]
pub struct Roots {
    /// Where Steam is installed (holds `userdata`).
    pub steam: Option<PathBuf>,
    /// The user's Videos folder.
    pub videos: Option<PathBuf>,
}

impl Roots {
    pub fn of_this_pc() -> Self {
        Self { steam: steam_dir(), videos: dirs::video_dir() }
    }
}

/// `HKCU\Software\Valve\Steam\SteamPath`.
fn steam_dir() -> Option<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(r"Software\Valve\Steam", KEY_READ).ok()?;
    let path: String = key.get_value("SteamPath").ok()?;
    Some(PathBuf::from(path.replace('/', "\\"))).filter(|p| p.is_absolute())
}

pub fn scan(roots: &Roots, title: &str, steam_app_id: Option<u32>) -> Vec<Shot> {
    let mut shots = Vec::new();
    if let (Some(steam), Some(app_id)) = (&roots.steam, steam_app_id) {
        let app = app_id.to_string();
        for user in folders(&steam.join("userdata")) {
            // `thumbnails` lies inside; subfolders are never entered.
            if let Some(dir) = descend(&user, &["760", "remote", &app, "screenshots"]) {
                collect(&dir, ShotSource::Steam, |_| true, &mut shots);
            }
        }
    }
    let key = normalize_title(title);
    if let Some(videos) = roots.videos.as_deref().filter(|_| !key.is_empty()) {
        if let Some(dir) = game_folder(videos, &key) {
            collect(&dir, ShotSource::Nvidia, |_| true, &mut shots);
        }
        if let Some(dir) = descend(videos, &[AMD_DIR]).and_then(|amd| game_folder(&amd, &key)) {
            collect(&dir, ShotSource::Amd, |_| true, &mut shots);
        }
        if let Some(dir) = descend(videos, &[GAME_BAR_DIR]) {
            collect(&dir, ShotSource::GameBar, |stem| is_capture_of(&key, stem), &mut shots);
        }
    }
    shots.sort_by(|a, b| b.taken_at.cmp(&a.taken_at).then_with(|| a.path.cmp(&b.path)));
    shots.truncate(MAX_SHOTS);
    shots
}

/// `base` + `parts`, each a real folder (no link on the way).
fn descend(base: &Path, parts: &[&str]) -> Option<PathBuf> {
    parts.iter().try_fold(base.to_path_buf(), |dir, part| {
        let next = dir.join(part);
        std::fs::symlink_metadata(&next).ok().filter(|m| m.is_dir() && !is_link(m)).map(|_| next)
    })
}

/// The real folders directly in `dir`, by name.
fn folders(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        // `DirEntry::metadata` does not follow a link.
        .filter(|e| e.metadata().is_ok_and(|m| m.is_dir() && !is_link(&m)))
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

/// The one folder in `dir` named like the game.
fn game_folder(dir: &Path, key: &str) -> Option<PathBuf> {
    let squashed = key.replace(' ', "");
    folders(dir).into_iter().find(|path| {
        path.file_name().and_then(|n| n.to_str()).is_some_and(|name| {
            name != AMD_DIR && name != GAME_BAR_DIR && normalize_title(name).replace(' ', "") == squashed
        })
    })
}

/// The Game Bar names a capture `<window title> <date> <time>`. The window
/// title must be the game's name, or start with it: but not with a number
/// next ("Hades II" is not "Hades").
fn is_capture_of(key: &str, file_stem: &str) -> bool {
    let name = normalize_title(file_stem);
    let words: Vec<&str> = name.split(' ').collect();
    let number = |w: &&str| w.chars().all(|c| c.is_ascii_digit());
    // Day, month, year, hours, minutes, seconds; perhaps "AM" / "a. m." after.
    let stamp = (0..=2).find_map(|after| {
        let end = words.len().checked_sub(after)?;
        let start = end.checked_sub(6)?;
        (words[start..end].iter().all(number) && !words[end..].iter().any(number)).then_some(start)
    });
    let window = words[..stamp.unwrap_or(words.len())].join(" ");
    match window.strip_prefix(key) {
        Some("") => true,
        Some(rest) => rest.strip_prefix(' ').and_then(|r| r.split(' ').next()).is_some_and(|next| !number(&next)),
        None => false,
    }
}

/// Adds the pictures directly in `dir` whose name (without extension) passes.
fn collect(dir: &Path, source: ShotSource, wanted: impl Fn(&str) -> bool, shots: &mut Vec<Shot>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let is_picture = path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)));
        if !is_picture || !path.file_stem().is_some_and(|stem| wanted(&stem.to_string_lossy())) {
            continue;
        }
        if let Some((id, taken_at)) = entry.metadata().ok().and_then(|m| identify(&path, &m)) {
            shots.push(Shot { id, source, path, taken_at });
        }
    }
}

/// `(id, modified)` of a plain file of a sensible size.
fn identify(path: &Path, meta: &Metadata) -> Option<(String, i64)> {
    if !meta.is_file() || is_link(meta) || meta.len() == 0 || meta.len() > MAX_SOURCE_BYTES {
        return None;
    }
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let mut hash = Sha256::new();
    hash.update(path.to_string_lossy().as_bytes());
    hash.update([0]);
    hash.update(modified.as_nanos().to_le_bytes());
    let id = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Some((id, i64::try_from(modified.as_secs()).ok()?))
}

/// The scanned screenshot called `id`, if its file is still the same one.
pub fn pick<'a>(shots: &'a [Shot], id: &str) -> AppResult<&'a Shot> {
    shots
        .iter()
        .find(|shot| shot.id == id)
        .filter(|shot| std::fs::symlink_metadata(&shot.path).ok().and_then(|m| identify(&shot.path, &m)).is_some_and(|(now, _)| now == shot.id))
        .ok_or_else(|| AppError::NotFound("Ekran görüntüsü".into()))
}

struct Size {
    /// Longest side, pixels.
    side: u32,
    quality: u8,
    suffix: &'static str,
}

/// The copies under `$APPDATA/screenshot-thumbs/`.
#[derive(Debug, Clone)]
pub struct PreviewStore {
    dir: PathBuf,
}

impl PreviewStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The scan as the webview sees it.
    pub fn describe(&self, shots: &[Shot]) -> Vec<Screenshot> {
        shots
            .iter()
            .map(|shot| Screenshot {
                id: shot.id.clone(),
                source: shot.source,
                file_name: shot.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                taken_at: shot.taken_at,
                thumb_path: Some(self.file(shot, &THUMB)).filter(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned()),
            })
            .collect()
    }

    /// The small copy for a card (≤ 480 px), made once.
    pub fn thumb(&self, shot: &Shot) -> AppResult<String> {
        self.copy(shot, &THUMB)
    }

    /// The copy for the viewer (≤ 1600 px); only the last few are kept.
    pub fn large(&self, shot: &Shot) -> AppResult<String> {
        let path = self.copy(shot, &LARGE)?;
        self.prune(&LARGE, MAX_LARGE, Path::new(&path));
        Ok(path)
    }

    /// Drops the oldest small copies past the limit.
    pub fn prune_thumbs(&self) {
        self.prune(&THUMB, MAX_THUMBS, Path::new(""));
    }

    /// Deletes the copies of these screenshots (their game was removed).
    pub fn discard(&self, shots: &[Shot]) {
        for path in shots.iter().flat_map(|shot| [self.file(shot, &THUMB), self.file(shot, &LARGE)]) {
            remove(&path);
        }
    }

    fn file(&self, shot: &Shot, size: &Size) -> PathBuf {
        self.dir.join(format!("{}{}.jpg", shot.id, size.suffix))
    }

    fn copy(&self, shot: &Shot, size: &Size) -> AppResult<String> {
        let path = self.file(shot, size);
        if !path.is_file() {
            let jpeg = shrink(&shot.path, size)?;
            // Renamed into place: a card never loads half a file.
            let partial = self.dir.join(format!("{}.part", uuid::Uuid::new_v4()));
            let written = std::fs::write(&partial, jpeg).and_then(|()| std::fs::rename(&partial, &path));
            if let Err(err) = written {
                remove(&partial);
                return Err(err.into());
            }
        }
        Ok(path.to_string_lossy().into_owned())
    }

    fn prune(&self, size: &Size, keep: usize, just_made: &Path) {
        let mut copies: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| is_copy(&e.file_name().to_string_lossy(), size))
            .filter_map(|e| Some((e.metadata().ok().filter(Metadata::is_file)?.modified().ok()?, e.path())))
            .filter(|(_, path)| path != just_made)
            .collect();
        copies.sort_by(|a, b| b.cmp(a));
        let keep = if just_made.as_os_str().is_empty() { keep } else { keep.saturating_sub(1) };
        for (_, path) in copies.iter().skip(keep) {
            remove(path);
        }
    }
}

/// A file this module made: `<64 hex digits><suffix>.jpg`.
fn is_copy(name: &str, size: &Size) -> bool {
    name.strip_suffix(".jpg")
        .and_then(|stem| stem.strip_suffix(size.suffix))
        .is_some_and(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn remove(path: &Path) {
    if let Err(err) = std::fs::remove_file(path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(error = %err, "could not delete a screenshot preview");
    }
}

/// Decodes `source` (bounded) and fits it into `size` as JPEG; never enlarges.
fn shrink(source: &Path, size: &Size) -> AppResult<Vec<u8>> {
    let mut reader = image::ImageReader::open(source)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_SIDE);
    limits.max_image_height = Some(MAX_SOURCE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    let picture = reader.decode()?;
    let side = size.side;
    let fitted = if picture.width() <= side && picture.height() <= side {
        picture
    } else if side <= THUMB.side {
        picture.thumbnail(side, side)
    } else {
        picture.resize(side, side, FilterType::Triangle)
    };
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, size.quality).encode_image(&fitted.to_rgb8())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::core::test_support::{junction, scratch};

    /// A picture whose last change is `age` seconds after the epoch + 1 day.
    fn shot(path: &Path, side: u32, age: u64) -> AppResult<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        image::RgbImage::from_pixel(side, side / 2, image::Rgb([20, 40, 200])).save(path)?;
        let file = std::fs::File::options().write(true).open(path)?;
        file.set_modified(UNIX_EPOCH + Duration::from_secs(86_400 + age))?;
        Ok(())
    }

    fn names(shots: &[Shot]) -> Vec<(ShotSource, String)> {
        shots.iter().map(|s| (s.source, s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())).collect()
    }

    #[test]
    fn each_source_is_found_and_everything_else_is_left_out() -> AppResult<()> {
        let pc = scratch("shots")?;
        let (steam, videos) = (pc.join("Steam"), pc.join("Videos"));
        let app = steam.join(r"userdata\42\760\remote\1145360\screenshots");
        shot(&app.join("steam.jpg"), 8, 50)?;
        shot(&app.join(r"thumbnails\steam.jpg"), 8, 51)?;
        shot(&steam.join(r"userdata\42\760\remote\620\screenshots\portal.jpg"), 8, 52)?;
        shot(&videos.join(r"Hades\nvidia.png"), 8, 40)?;
        shot(&videos.join(r"Hades\deeper\x.png"), 8, 41)?;
        std::fs::write(videos.join(r"Hades\clip.mp4"), b"video")?;
        std::fs::write(videos.join(r"Hades\empty.png"), b"")?;
        shot(&videos.join(r"Hades II\sequel.png"), 8, 42)?;
        shot(&videos.join(r"Radeon ReLive\Hades\amd.jpg"), 8, 30)?;
        shot(&videos.join(r"Captures\Hades 2026-12-15 13-02-03.png"), 8, 20)?;
        shot(&videos.join(r"Captures\Hades II 2026-12-15 13-02-03.png"), 8, 21)?;
        shot(&videos.join("loose.png"), 8, 60)?;

        let roots = Roots { steam: Some(steam), videos: Some(videos.clone()) };
        let found = scan(&roots, "HADES™", Some(1_145_360));
        let expected = [
            (ShotSource::Steam, "steam.jpg"),
            (ShotSource::Nvidia, "nvidia.png"),
            (ShotSource::Amd, "amd.jpg"),
            (ShotSource::GameBar, "Hades 2026-12-15 13-02-03.png"),
        ];
        assert_eq!(names(&found), expected.map(|(s, n)| (s, n.to_owned())), "newest first");
        assert_eq!(found[0].taken_at, 86_450);
        assert!(scan(&roots, "Hades", None).iter().all(|s| s.source != ShotSource::Steam), "no app id, no Steam");
        assert!(scan(&roots, "™", None).is_empty(), "a title of symbols matches nothing");
        assert!(scan(&roots, "Captures", None).is_empty());
        assert!(scan(&Roots::default(), "Hades", Some(1)).is_empty());
        assert!(scan(&Roots { steam: None, videos: Some(pc.join("gone")) }, "Hades", None).is_empty());

        for i in 0..MAX_SHOTS as u64 {
            std::fs::copy(videos.join(r"Hades\nvidia.png"), videos.join(format!(r"Hades\{i}.png")))?;
        }
        assert_eq!(scan(&roots, "Hades", None).len(), MAX_SHOTS);
        std::fs::remove_dir_all(&pc)?;
        Ok(())
    }

    #[test]
    fn links_are_never_followed() -> AppResult<()> {
        let pc = scratch("shots-link")?;
        let (videos, secret) = (pc.join("Videos"), pc.join("secret"));
        shot(&secret.join("private.png"), 8, 1)?;
        shot(&secret.join(r"Hades\private.png"), 8, 1)?;
        shot(&secret.join("Hades 2026-12-15 13-02-03.png"), 8, 1)?;
        shot(&secret.join(r"1\screenshots\private.png"), 8, 1)?;
        std::fs::create_dir_all(&videos)?;
        let remote = pc.join(r"Steam\userdata\42\760");
        std::fs::create_dir_all(&remote)?;
        let links = [(videos.join("Hades"), &secret), (videos.join(AMD_DIR), &secret), (videos.join(GAME_BAR_DIR), &secret), (remote.join("remote"), &secret)];
        for (link, target) in &links {
            junction(link, target)?;
        }
        let roots = Roots { steam: Some(pc.join("Steam")), videos: Some(videos) };
        assert!(scan(&roots, "Hades", Some(1)).is_empty());
        for (link, _) in &links {
            std::fs::remove_dir(link)?;
        }
        std::fs::remove_dir_all(&pc)?;
        Ok(())
    }

    #[test]
    fn a_capture_belongs_to_the_game_its_window_names() {
        let of = |title: &str, stem: &str| is_capture_of(&normalize_title(title), stem);
        assert!(of("Hades", "Hades 15.12.2026 13_02_03"));
        assert!(of("Hades", "Hades 12_15_2026 1_02_03 PM"));
        assert!(of("Hades", "Hades 12_15_2026 1_02_03 p. m."));
        assert!(of("Cyberpunk 2077", "Cyberpunk 2077 (C) 2020 by CD Projekt RED 2026-12-15 13-02-03"));
        assert!(of("Baldur's Gate 3", "Baldur’s Gate 3 - Vulkan 2026-12-15 13-02-03"));
        assert!(of("Hades", "Hades"));
        for other in ["Hades II 2026-12-15 13-02-03", "Hades 3", "Hadesque 2026-12-15 13-02-03", "My Hades 2026-12-15 13-02-03", ""] {
            assert!(!of("Hades", other), "{other}");
        }
        assert!(!of("Portal", "Portal 2 2026-12-15 13-02-03"));
        assert!(of("Portal 2", "Portal 2 2026-12-15 13-02-03"));
    }

    #[test]
    fn only_an_id_from_the_scan_names_a_file() -> AppResult<()> {
        let pc = scratch("shots-id")?;
        let path = pc.join(r"Videos\Hades\a.png");
        shot(&path, 8, 1)?;
        let shots = scan(&Roots { steam: None, videos: Some(pc.join("Videos")) }, "Hades", None);
        assert_eq!(shots.len(), 1);
        assert_eq!(pick(&shots, &shots[0].id)?.path, path);
        let raw = path.to_string_lossy().into_owned();
        for forged in [raw.as_str(), r"..\..\x", "", &"0".repeat(64)] {
            assert!(matches!(pick(&shots, forged), Err(AppError::NotFound(_))), "{forged}");
        }
        shot(&path, 8, 2)?;
        assert!(pick(&shots, &shots[0].id).is_err(), "another picture took its place");
        std::fs::remove_file(&path)?;
        assert!(pick(&shots, &shots[0].id).is_err());
        std::fs::remove_dir_all(&pc)?;
        Ok(())
    }

    #[test]
    fn copies_are_small_cached_and_pruned() -> AppResult<()> {
        let pc = scratch("shots-copy")?;
        let videos = pc.join("Videos");
        shot(&videos.join(r"Hades\big.png"), 2_000, 9)?;
        shot(&videos.join(r"Hades\small.png"), 100, 8)?;
        std::fs::write(videos.join(r"Hades\broken.png"), b"not a picture")?;
        let cache = pc.join("cache");
        std::fs::create_dir_all(&cache)?;
        let store = PreviewStore::new(cache.clone());
        let shots = scan(&Roots { steam: None, videos: Some(videos.clone()) }, "Hades", None);
        let named = |name: &str| shots.iter().find(|s| s.path.ends_with(name)).ok_or_else(|| AppError::NotFound(name.into()));
        let (big, small) = (named("big.png")?, named("small.png")?);

        assert!(store.describe(&shots).iter().all(|s| s.thumb_path.is_none()));
        let thumb = store.thumb(big)?;
        assert_eq!(image::image_dimensions(&thumb)?, (480, 240));
        assert_eq!(store.thumb(big)?, thumb);
        assert_eq!(image::image_dimensions(store.large(big)?)?, (1_600, 800));
        assert_eq!(image::image_dimensions(store.large(small)?)?, (100, 50), "never enlarged");
        assert!(store.thumb(named("broken.png")?).is_err());
        let seen = store.describe(std::slice::from_ref(big));
        assert_eq!((seen[0].thumb_path.as_deref(), seen[0].file_name.as_str()), (Some(thumb.as_str()), "big.png"));
        assert!(std::fs::read_dir(&cache)?.flatten().all(|e| e.path().extension().is_some_and(|x| x == "jpg")), "no partial file left");

        std::fs::write(cache.join("keep.jpg"), b"not ours")?;
        let newest = store.large(big)?;
        store.prune(&LARGE, 1, Path::new(&newest));
        assert!(Path::new(&newest).is_file() && Path::new(&thumb).is_file() && cache.join("keep.jpg").is_file());
        assert!(!store.file(small, &LARGE).exists(), "the older one went");
        store.discard(&shots);
        assert!(!Path::new(&thumb).exists() && big.path.is_file(), "only the copies are deleted");
        std::fs::remove_dir_all(&pc)?;
        Ok(())
    }
}
