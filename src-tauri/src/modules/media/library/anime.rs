//! Whether a title is an anime. What somebody said of the title itself counts
//! before all else; then the folder its files lie in. That is worked out anew
//! every time, as with a file's name: a folder somebody changes their mind about
//! takes everything in it along.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::Connection;

use super::repo::{self, AnimeFolder, Kept};
use super::scan::rest_of;
use crate::core::error::AppResult;

/// What the nearest folder around `path` says that somebody said something of.
pub fn holds(path: &Path, folders: &[AnimeFolder]) -> bool {
    let around = folders.iter().filter(|folder| rest_of(path, &folder.path).is_some());
    around.max_by_key(|folder| folder.path.components().count()).is_some_and(|folder| folder.anime)
}

/// The folders below `path` that somebody called anime, as they are written from there.
pub fn below(path: &Path, folders: &[AnimeFolder]) -> Vec<String> {
    let rest = folders.iter().filter(|folder| folder.anime).filter_map(|folder| rest_of(&folder.path, path));
    rest.filter(|rest| !rest.as_os_str().is_empty()).map(|rest| rest.to_string_lossy().into_owned()).collect()
}

/// Titles nobody said it of are anime if a file of theirs lies in such a folder.
/// One that is gone lies nowhere.
pub fn by_folder(kept: &mut Kept, folders: &[AnimeFolder]) {
    if !folders.iter().any(|folder| folder.anime) {
        return;
    }
    let mut asked: HashMap<&Path, bool> = HashMap::new();
    let mut anime: HashSet<&str> = HashSet::new();
    for file in kept.files.iter().filter(|file| file.gone_at.is_none()) {
        let (Some(title), Some(parent)) = (file.title.as_deref(), file.path.parent()) else { continue };
        if *asked.entry(parent).or_insert_with(|| holds(parent, folders)) {
            anime.insert(title);
        }
    }
    for title in kept.titles.iter_mut().filter(|title| !title.anime_by_user) {
        title.anime |= anime.contains(title.id.as_str());
    }
}

/// Somebody says it of a folder. Nothing is written down when that is so
/// already, nor where the folders around it say the same.
pub fn say(c: &Connection, folder: &Path, anime: bool) -> AppResult<()> {
    let folders = repo::anime_folders(c)?;
    if holds(folder, &folders) == anime {
        return Ok(());
    }
    let (own, around): (Vec<_>, Vec<_>) = folders.into_iter().partition(|known| rest_of(&known.path, folder).is_some_and(|rest| rest.as_os_str().is_empty()));
    for known in own {
        repo::put_anime_folder(c, &known.path, None)?;
    }
    if holds(folder, &around) != anime {
        repo::put_anime_folder(c, folder, Some(anime))?;
    }
    Ok(())
}
