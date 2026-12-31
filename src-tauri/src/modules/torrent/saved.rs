//! The list of downloads librqbit keeps between runs (`session.json` in the
//! session's folder, one `<info hash>.torrent` beside it for each), and what
//! is done when it cannot be read. Files only, no session.
//!
//! librqbit refuses to start at all with a list it cannot read, and it puts a
//! new list in place without waiting for it to reach the disk: a power cut or
//! a full drive can leave an empty one. So the app keeps a copy of the last
//! list that could be read and goes back to it.
//!
//! # Interface
//! - [`open`]: before every start of the session: the saved downloads. A list
//!   that cannot be read is set aside (kept) and the copy takes its place.
//! - [`keep_copy`]: after the list may have changed.
//! - [`not_loaded`]: the saved downloads librqbit skipped at its start (it
//!   only logs them, one on a drive that is not connected for example): they
//!   stay on the page and say why.
//! - [`forget`]: takes one of those off the list for good.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::model::{DownloadFailure, TorrentRow, TorrentStatus};
use crate::core::clock::unix_now;
use crate::core::error::AppResult;
use crate::core::held_folders::{Held, Hold, Holder};

/// librqbit writes this once it has something to remember.
const LIST: &str = "session.json";
/// The last list that could be read.
const COPY: &str = "session.good.json";
/// Skipped downloads the user removed. The running session still has them in
/// its own list and writes them back, so they go before the next one starts.
const FORGOTTEN: &str = "session-removed.json";

/// librqbit's own shape of the list (`SerializedTorrent`): a list this does
/// not read, librqbit does not read either.
#[derive(Debug, Default, Serialize, Deserialize)]
struct List {
    torrents: BTreeMap<usize, Entry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    info_hash: String,
    trackers: Vec<String>,
    output_folder: PathBuf,
    only_files: Option<Vec<usize>>,
    is_paused: bool,
}

/// A download of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub id: usize,
    pub info_hash: String,
    pub folder: PathBuf,
    pub only_files: Option<Vec<usize>>,
}

/// One librqbit skipped, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotLoaded {
    pub saved: Saved,
    pub why: DownloadFailure,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Forgotten {
    id: usize,
    info_hash: String,
}

impl Saved {
    /// Why it is not in the engine, as far as the disk tells. Blocking.
    pub fn failure(&self) -> DownloadFailure {
        let root = self.folder.ancestors().last().filter(|_| self.folder.is_absolute());
        if root.is_some_and(|root| !root.exists()) { DownloadFailure::DriveMissing } else { DownloadFailure::NotLoaded }
    }
}

impl NotLoaded {
    /// Its folder goes nowhere while the list names it: loaded again after a
    /// move, everything would be downloaded a second time into the old place.
    pub fn held(&self) -> Held {
        Held { folder: self.saved.folder.clone(), hold: Hold::InUse(Holder::Download) }
    }

    /// Its row on the page. The list knows no name, only the folder made for it.
    pub fn row(&self) -> TorrentRow {
        let name = self.saved.folder.file_name().map_or_else(|| self.saved.info_hash.clone(), |name| name.to_string_lossy().into_owned());
        TorrentRow {
            id: self.saved.id,
            name,
            folder: self.saved.folder.to_string_lossy().into_owned(),
            status: TorrentStatus::Error,
            progress_bytes: 0,
            total_bytes: 0,
            progress_known: false,
            download_speed: 0,
            upload_speed: 0,
            uploaded_bytes: 0,
            eta_secs: None,
            waiting: None,
            error: Some(self.why),
            pieces: Vec::new(),
            piece_count: 0,
            content: None,
            install_plan: None,
        }
    }
}

/// What became of a list that could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mended {
    /// This many downloads came back from the copy, paused: the copy may be
    /// older than what the user last did.
    Restored(usize),
    /// There was no copy to go back to; the downloaded files are untouched.
    Lost,
    /// The list could not be put in place (a full drive): the engine cannot
    /// start with the one on the disk, and the next [`open`] tries again.
    Stuck,
}

/// The downloads of the list, ready for librqbit to read, and what had to be
/// done for that. Blocking.
pub fn open(dir: &Path) -> AppResult<(Vec<Saved>, Option<Mended>)> {
    let read = match fs::read(dir.join(LIST)) {
        Ok(bytes) => parse(&bytes),
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok((Vec::new(), None)),
        Err(err) => return Err(err.into()),
    };
    let damaged = read.is_none();
    let mut list = read.unwrap_or_else(|| restored(dir));
    let forgotten = forgotten(dir);
    let before = list.torrents.len();
    list.torrents.retain(|id, entry| !forgotten.iter().any(|gone| gone.id == *id && gone.info_hash == entry.info_hash));
    let count = list.torrents.len();
    let written = if damaged || count != before { replace(dir, &list, damaged) } else { Ok(()) };
    if written.is_ok() && !forgotten.is_empty() {
        drop_files(dir, &forgotten, &list);
    }
    let mended = match (written, damaged, count) {
        (Err(err), ..) => {
            tracing::warn!(error = %err, "could not write the list of downloads");
            Some(Mended::Stuck)
        }
        (Ok(()), false, _) => None,
        (Ok(()), true, 0) => any_torrent_file(dir).then_some(Mended::Lost),
        (Ok(()), true, count) => Some(Mended::Restored(count)),
    };
    let saved = |(id, entry): (usize, Entry)| Saved { id, info_hash: entry.info_hash, folder: entry.output_folder, only_files: entry.only_files };
    Ok((list.torrents.into_iter().map(saved).collect(), mended))
}

/// Puts `list` in place of the one on the disk; a `damaged` one stays beside it.
fn replace(dir: &Path, list: &List, damaged: bool) -> AppResult<()> {
    let aside = dir.join(format!("session.damaged-{}.json", unix_now()));
    // A second name for the file, not a copy: a full drive has no room for one.
    let kept = damaged && fs::hard_link(dir.join(LIST), &aside).inspect_err(|err| tracing::warn!(error = %err, "could not keep the damaged list of downloads")).is_ok();
    let written = to_json(list).and_then(|json| write(dir, LIST, &json));
    if written.is_err() && kept {
        // Still in its place, and set aside again by the next try.
        drop(fs::remove_file(aside));
    }
    written
}

/// The saved downloads that are not among the `loaded` ones. Blocking.
pub fn not_loaded(saved: Vec<Saved>, loaded: &HashSet<usize>) -> Vec<NotLoaded> {
    saved.into_iter().filter(|s| !loaded.contains(&s.id)).map(|saved| NotLoaded { why: saved.failure(), saved }).collect()
}

/// Takes a skipped download off the list; its downloaded files stay. It is
/// gone from the next [`open`] on. Blocking.
pub fn forget(dir: &Path, saved: &Saved) -> AppResult<()> {
    let mut all = forgotten(dir);
    all.push(Forgotten { id: saved.id, info_hash: saved.info_hash.clone() });
    write(dir, FORGOTTEN, &to_json(&all)?)
}

fn forgotten(dir: &Path) -> Vec<Forgotten> {
    fs::read(dir.join(FORGOTTEN)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// Deletes what the session kept of the `gone` downloads, unless one still in
/// the `list` is the same torrent; then `gone` itself.
fn drop_files(dir: &Path, gone: &[Forgotten], list: &List) {
    let unused = gone.iter().filter(|gone| list.torrents.values().all(|entry| entry.info_hash != gone.info_hash));
    let files = unused.flat_map(|gone| [torrent_file(dir, &gone.info_hash), dir.join(format!("{}.bitv", gone.info_hash))]);
    for file in files.chain([dir.join(FORGOTTEN)]) {
        if let Err(err) = fs::remove_file(file)
            && err.kind() != ErrorKind::NotFound
        {
            tracing::warn!(error = %err, "could not delete what was left of a removed download");
        }
    }
}

/// Which version of the list was looked at last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    modified: SystemTime,
    bytes: u64,
}

/// Copies the list when it changed since `last` and can be read; the copy is
/// never replaced by a list that cannot. Returns what to pass the next time.
/// Blocking.
pub fn keep_copy(dir: &Path, last: Option<Stamp>) -> Option<Stamp> {
    let Ok(meta) = fs::metadata(dir.join(LIST)) else { return last };
    let Ok(modified) = meta.modified() else { return last };
    let stamp = Stamp { modified, bytes: meta.len() };
    if last == Some(stamp) {
        return last;
    }
    // Being replaced right now: looked at again the next time.
    let Ok(bytes) = fs::read(dir.join(LIST)) else { return last };
    if parse(&bytes).is_some()
        && let Err(err) = write(dir, COPY, &bytes)
    {
        tracing::warn!(error = %err, "could not copy the list of downloads");
        return last;
    }
    Some(stamp)
}

fn parse(bytes: &[u8]) -> Option<List> {
    let list: List = serde_json::from_slice(bytes).ok()?;
    let hash = |entry: &Entry| entry.info_hash.len() == 40 && entry.info_hash.chars().all(|c| c.is_ascii_hexdigit());
    list.torrents.values().all(hash).then_some(list)
}

/// The copy's downloads that are still there: a finished or removed one took
/// its `.torrent` along.
fn restored(dir: &Path) -> List {
    let mut list = fs::read(dir.join(COPY)).ok().and_then(|bytes| parse(&bytes)).unwrap_or_default();
    list.torrents.retain(|_, entry| fs::metadata(torrent_file(dir, &entry.info_hash)).is_ok_and(|meta| meta.len() > 0));
    for entry in list.torrents.values_mut() {
        entry.is_paused = true;
    }
    list
}

/// Whether any download left its `.torrent` in the folder: then the list was
/// not empty.
fn any_torrent_file(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| entries.flatten().any(|entry| entry.path().extension().is_some_and(|ext| ext == "torrent")))
}

/// Waits until the list and every `.torrent` it names are on the disk: the
/// engine goes on before its writes land, so a file can be empty for a moment.
#[cfg(test)]
pub async fn written(dir: &Path) {
    let whole = || {
        let list = fs::read(dir.join(LIST)).ok().and_then(|bytes| parse(&bytes)).filter(|list| !list.torrents.is_empty());
        list.is_some_and(|list| list.torrents.values().all(|entry| fs::metadata(torrent_file(dir, &entry.info_hash)).is_ok_and(|meta| meta.len() > 0)))
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !whole() {
        assert!(std::time::Instant::now() < deadline, "the list never reached the disk");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

pub fn torrent_file(dir: &Path, info_hash: &str) -> PathBuf {
    dir.join(format!("{info_hash}.torrent"))
}

fn to_json(value: &impl Serialize) -> AppResult<Vec<u8>> {
    Ok(serde_json::to_vec(value).map_err(std::io::Error::from)?)
}

/// Puts a whole file in place of `name`: on the disk first, then renamed.
fn write(dir: &Path, name: &str, bytes: &[u8]) -> AppResult<()> {
    let new = dir.join(format!("{name}.new"));
    let mut file = fs::File::create(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    Ok(fs::rename(&new, dir.join(name))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::AppError;
    use crate::core::test_support::scratch;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";
    const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";

    fn entry(id: usize, hash: &str) -> String {
        format!(r#""{id}":{{"info_hash":"{hash}","trackers":["udp://t.test:80"],"output_folder":"D:\\Down\\Game {id}","only_files":[0,2],"is_paused":false}}"#)
    }

    fn list_of(entries: &[String]) -> String {
        format!(r#"{{"torrents":{{{}}}}}"#, entries.join(","))
    }

    fn count(dir: &Path) -> AppResult<(usize, Option<Mended>)> {
        open(dir).map(|(saved, mended)| (saved.len(), mended))
    }

    fn set_aside(dir: &Path) -> AppResult<Vec<Vec<u8>>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with("session.damaged-") {
                found.push(fs::read(entry.path())?);
            }
        }
        Ok(found)
    }

    #[test]
    fn a_healthy_list_is_left_as_it_is() -> AppResult<()> {
        let dir = scratch("saved-healthy")?;
        assert_eq!(count(&dir)?, (0, None), "never downloaded anything");
        for (text, expected) in [(list_of(&[]), 0), (list_of(&[entry(0, HASH), entry(3, OTHER)]), 2)] {
            fs::write(dir.join(LIST), &text)?;
            assert_eq!(count(&dir)?, (expected, None));
            assert_eq!(fs::read_to_string(dir.join(LIST))?, text);
        }
        assert!(set_aside(&dir)?.is_empty());
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_damaged_list_is_set_aside_and_the_copy_comes_back_paused() -> AppResult<()> {
        for damage in [&b""[..], &[0_u8; 400], b"not json", br#"{"torrents":{"0":{"info_hash":"00"}}}"#] {
            let dir = scratch("saved-damaged")?;
            fs::write(dir.join(LIST), list_of(&[entry(0, HASH), entry(3, OTHER)]))?;
            fs::write(torrent_file(&dir, HASH), b"d4:infoe")?;
            assert!(keep_copy(&dir, None).is_some());
            fs::write(dir.join(LIST), damage)?;
            // The second one was finished or removed since the copy.
            assert_eq!(count(&dir)?, (1, Some(Mended::Restored(1))));
            let list = parse(&fs::read(dir.join(LIST))?).ok_or_else(|| AppError::NotFound("list".into()))?;
            let back = list.torrents.get(&0).ok_or_else(|| AppError::NotFound("0".into()))?;
            assert_eq!((back.info_hash.as_str(), back.is_paused, back.only_files.as_deref()), (HASH, true, Some(&[0, 2][..])));
            assert_eq!(set_aside(&dir)?, [damage], "the damaged file is kept");
            assert_eq!(count(&dir)?, (1, None), "mended once");
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    #[test]
    fn without_a_copy_the_list_starts_empty_and_says_so_only_if_something_was_lost() -> AppResult<()> {
        let dir = scratch("saved-lost")?;
        fs::write(dir.join(LIST), b"")?;
        assert_eq!(count(&dir)?, (0, None), "no download was in it");
        fs::write(dir.join(LIST), b"")?;
        fs::write(torrent_file(&dir, HASH), b"d4:infoe")?;
        assert_eq!(count(&dir)?, (0, Some(Mended::Lost)));
        assert_eq!(count(&dir)?, (0, None));
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_repair_that_finds_no_room_still_names_the_downloads() -> AppResult<()> {
        let dir = scratch("saved-stuck")?;
        fs::write(dir.join(LIST), list_of(&[entry(0, HASH), entry(3, OTHER)]))?;
        for hash in [HASH, OTHER] {
            fs::write(torrent_file(&dir, hash), b"d4:infoe")?;
        }
        assert!(keep_copy(&dir, None).is_some());
        fs::write(dir.join(LIST), b"")?;
        // Nothing can be written over a folder of that name.
        let in_the_way = dir.join(format!("{LIST}.new"));
        fs::create_dir(&in_the_way)?;
        for _ in 0..2 {
            assert_eq!(count(&dir)?, (2, Some(Mended::Stuck)));
        }
        assert_eq!(fs::read(dir.join(LIST))?, b"", "as it was");
        assert!(set_aside(&dir)?.is_empty(), "a try leaves nothing behind");
        fs::remove_dir(in_the_way)?;
        assert_eq!(count(&dir)?, (2, Some(Mended::Restored(2))));
        assert_eq!(set_aside(&dir)?, [b""]);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn the_folder_of_a_skipped_download_stays_where_the_list_says() {
        let saved = Saved { id: 1, info_hash: HASH.into(), folder: PathBuf::from(r"Q:\Down\Hades"), only_files: None };
        let held = NotLoaded { saved, why: DownloadFailure::NotLoaded }.held();
        for folder in [r"Q:\Down\Hades", r"Q:\Down\Hades\x64", r"Q:\Down"] {
            assert!(held.blocks(Path::new(folder)), "{folder}");
        }
        assert!(!held.blocks(Path::new(r"Q:\Down\Hades II")));
    }

    #[test]
    fn a_download_the_engine_skipped_has_a_row_that_says_why() -> AppResult<()> {
        let dir = scratch("saved-skipped")?;
        let absent = ('D'..='Z').rev().map(|letter| format!(r"{letter}:\")).find(|root| !Path::new(root).exists());
        let absent = PathBuf::from(absent.ok_or_else(|| AppError::NotFound("a free drive letter".into()))?).join("Down").join("Hades");
        let saved = |id: usize, folder: PathBuf| Saved { id, info_hash: HASH.into(), folder, only_files: None };
        let all = vec![saved(0, dir.join("Loaded")), saved(1, absent), saved(2, dir.join("Celeste"))];
        let rows: Vec<TorrentRow> = not_loaded(all, &HashSet::from([0])).iter().map(NotLoaded::row).collect();
        let shown: Vec<_> = rows.iter().map(|row| (row.id, row.name.as_str(), row.status, row.error, row.progress_known)).collect();
        assert_eq!(
            shown,
            [
                (1, "Hades", TorrentStatus::Error, Some(DownloadFailure::DriveMissing), false),
                (2, "Celeste", TorrentStatus::Error, Some(DownloadFailure::NotLoaded), false),
            ]
        );
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_removed_download_is_gone_from_the_next_start_with_its_torrent_file() -> AppResult<()> {
        let dir = scratch("saved-forget")?;
        fs::write(dir.join(LIST), list_of(&[entry(0, HASH), entry(1, OTHER), entry(2, OTHER)]))?;
        for hash in [HASH, OTHER] {
            fs::write(torrent_file(&dir, hash), b"d4:infoe")?;
            fs::write(dir.join(format!("{hash}.bitv")), b"x")?;
        }
        let (saved, _) = open(&dir)?;
        for gone in saved.iter().filter(|s| s.id < 2) {
            forget(&dir, gone)?;
        }
        let (left, mended) = open(&dir)?;
        assert_eq!((left.iter().map(|s| s.id).collect::<Vec<_>>(), mended), (vec![2], None));
        assert!(!torrent_file(&dir, HASH).exists() && !dir.join(format!("{HASH}.bitv")).exists());
        assert!(torrent_file(&dir, OTHER).exists(), "another entry of the same torrent needs it");
        assert!(!dir.join(FORGOTTEN).exists(), "done once: the engine may give the number to a new download");
        assert_eq!(count(&dir)?, (1, None));
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn the_copy_follows_the_list_but_never_a_damaged_one() -> AppResult<()> {
        let dir = scratch("saved-copy")?;
        assert_eq!(keep_copy(&dir, None), None, "no list yet");
        let one = list_of(&[entry(0, HASH)]);
        fs::write(dir.join(LIST), &one)?;
        let first = keep_copy(&dir, None);
        assert_eq!(fs::read_to_string(dir.join(COPY))?, one);
        fs::remove_file(dir.join(COPY))?;
        assert_eq!(keep_copy(&dir, first), first);
        assert!(!dir.join(COPY).exists(), "nothing changed: nothing is written");
        let two = list_of(&[entry(0, HASH), entry(1, OTHER)]);
        fs::write(dir.join(LIST), &two)?;
        let second = keep_copy(&dir, first);
        assert_eq!(fs::read_to_string(dir.join(COPY))?, two);
        fs::write(dir.join(LIST), b"")?;
        assert_ne!(keep_copy(&dir, second), second);
        assert_eq!(fs::read_to_string(dir.join(COPY))?, two);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
