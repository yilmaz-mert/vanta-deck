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

use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::core::clock::unix_now;
use crate::core::error::AppResult;

/// librqbit writes this once it has something to remember.
const LIST: &str = "session.json";
/// The last list that could be read.
const COPY: &str = "session.good.json";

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

/// What became of a list that could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mended {
    /// This many downloads came back from the copy, paused: the copy may be
    /// older than what the user last did.
    Restored(usize),
    /// There was no copy to go back to; the downloaded files are untouched.
    Lost,
}

/// How many downloads the list holds, ready for librqbit to read, and what
/// had to be done for that. Blocking.
pub fn open(dir: &Path) -> AppResult<(usize, Option<Mended>)> {
    let list = match fs::read(dir.join(LIST)) {
        Ok(bytes) => parse(&bytes),
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok((0, None)),
        Err(err) => return Err(err.into()),
    };
    if let Some(list) = list {
        return Ok((list.torrents.len(), None));
    }
    let list = restored(dir);
    let count = list.torrents.len();
    // The damaged file is copied away first: nothing is lost if the rest fails.
    fs::copy(dir.join(LIST), dir.join(format!("session.damaged-{}.json", unix_now())))?;
    write(dir, LIST, &serde_json::to_vec(&list).map_err(std::io::Error::from)?)?;
    let mended = if count > 0 { Some(Mended::Restored(count)) } else { any_torrent_file(dir).then_some(Mended::Lost) };
    Ok((count, mended))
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

fn torrent_file(dir: &Path, info_hash: &str) -> PathBuf {
    dir.join(format!("{info_hash}.torrent"))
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
        assert_eq!(open(&dir)?, (0, None), "never downloaded anything");
        for (text, count) in [(list_of(&[]), 0), (list_of(&[entry(0, HASH), entry(3, OTHER)]), 2)] {
            fs::write(dir.join(LIST), &text)?;
            assert_eq!(open(&dir)?, (count, None));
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
            assert_eq!(open(&dir)?, (1, Some(Mended::Restored(1))));
            let list = parse(&fs::read(dir.join(LIST))?).ok_or_else(|| AppError::NotFound("list".into()))?;
            let back = list.torrents.get(&0).ok_or_else(|| AppError::NotFound("0".into()))?;
            assert_eq!((back.info_hash.as_str(), back.is_paused, back.only_files.as_deref()), (HASH, true, Some(&[0, 2][..])));
            assert_eq!(set_aside(&dir)?, [damage], "the damaged file is kept");
            assert_eq!(open(&dir)?, (1, None), "mended once");
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    #[test]
    fn without_a_copy_the_list_starts_empty_and_says_so_only_if_something_was_lost() -> AppResult<()> {
        let dir = scratch("saved-lost")?;
        fs::write(dir.join(LIST), b"")?;
        assert_eq!(open(&dir)?, (0, None), "no download was in it");
        fs::write(dir.join(LIST), b"")?;
        fs::write(torrent_file(&dir, HASH), b"d4:infoe")?;
        assert_eq!(open(&dir)?, (0, Some(Mended::Lost)));
        assert_eq!(open(&dir)?, (0, None));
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
