//! Which files of a download can be watched now (`core::playable`): of a film
//! or series, what the user chose, and each file only once it is whole.
//!
//! A size on the disk proves nothing while the engine has the file: it gets its
//! full length at the start and is empty inside. Whether it is whole say the
//! checked pieces ([`Listed::whole`]), for the subtitles too.

use std::fs;
use std::path::{Path, PathBuf};

use super::model::{CompletedFile, Content};
use super::{paths, payload};
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::links::is_link;
use crate::core::playable::{PlayFile, PlayFileState, PlayRole};

/// The list of `file-roles.ts` (`SUBTITLE`).
const SUBTITLE: &[&str] = &["srt", "ass", "ssa", "sub", "idx", "sup", "vtt", "smi"];

pub struct Listed {
    pub file: CompletedFile,
    /// All its pieces were checked; `None` = nobody can tell now.
    pub whole: Option<bool>,
}

/// The videos (without samples) and subtitles of `files` in `folder`. What is a
/// film and what is not say the lengths of the download. A file that was whole
/// is there with the length it has now: somebody may have taken a sound track
/// out of it since, or mended a subtitle. Blocking.
pub fn files(folder: &Path, files: Vec<Listed>) -> AppResult<Vec<PlayFile>> {
    let content = payload::content_of(files.iter().map(|listed| (listed.file.path.as_str(), listed.file.bytes)));
    if content != Some(Content::Video) {
        return Err(AppError::InvalidCoded { message: "Bu indirmede film ya da dizi yok".into(), code: ErrorCode::new("torrent.nothingToPlay") });
    }
    let videos = payload::videos(files.iter().map(|listed| (listed.file.path.as_str(), listed.file.bytes)));
    let role_of = |index: usize, path: &str| {
        let extension = path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
        if videos.contains(&index) { Some(PlayRole::Video) } else { SUBTITLE.contains(&extension.as_str()).then_some(PlayRole::Subtitle) }
    };
    let offered = files.into_iter().enumerate().filter_map(|(index, Listed { file, whole })| {
        let role = role_of(index, &file.path)?;
        let path = place(folder, &file.path)?;
        let (state, bytes) = match whole {
            None => (PlayFileState::Checking, file.bytes),
            Some(false) => (PlayFileState::Arriving, file.bytes),
            Some(true) => length(&path).map_or((PlayFileState::Missing, file.bytes), |now| (PlayFileState::Ready, now)),
        };
        Some(PlayFile { listed: file.path, path, bytes, role, state })
    });
    Ok(offered.collect())
}

/// `None`: a name Windows would read as something else, or a link on the way.
pub fn place(folder: &Path, listed: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = listed.split('/').collect();
    let (name, inside) = parts.split_last().filter(|_| parts.iter().all(|part| paths::is_safe_part(part)))?;
    let mut path = folder.to_path_buf();
    for part in inside {
        path.push(part);
        // One that is not there is no link: the file is missing then.
        if fs::symlink_metadata(&path).is_ok_and(|meta| is_link(&meta)) {
            return None;
        }
    }
    path.push(name);
    Some(path)
}

/// `None`: it is not there, or there is nothing in it.
fn length(path: &Path) -> Option<u64> {
    fs::symlink_metadata(path).ok().filter(|meta| meta.is_file() && !is_link(meta) && meta.len() > 0).map(|meta| meta.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::{junction, scratch};

    fn listed(path: &str, bytes: u64, whole: Option<bool>) -> Listed {
        Listed { file: CompletedFile { path: path.into(), bytes }, whole }
    }

    fn shown(files: &[PlayFile]) -> Vec<(&str, PlayRole, PlayFileState)> {
        files.iter().map(|file| (file.listed.as_str(), file.role, file.state)).collect()
    }

    #[test]
    fn an_episode_counts_once_its_pieces_and_its_file_are_there() -> AppResult<()> {
        use PlayFileState::{Arriving, Checking, Missing, Ready};
        use PlayRole::{Subtitle, Video};
        let root = scratch("playable")?;
        fs::create_dir_all(root.join("S01"))?;
        for (name, bytes) in [("E01.mkv", 500), ("E02.mkv", 500), ("E03.mkv", 5), ("E06.mkv", 0), ("E01.srt", 20)] {
            fs::write(root.join("S01").join(name), vec![0; bytes])?;
        }
        let found = files(
            &root,
            vec![
                listed("S01/E01.mkv", 500, Some(true)),
                // Its full length from the start, and nothing in it.
                listed("S01/E02.mkv", 500, Some(false)),
                listed("S01/E03.mkv", 500, Some(true)),
                listed("S01/E04.mkv", 500, Some(true)),
                listed("S01/E05.mkv", 500, None),
                listed("S01/E06.mkv", 500, Some(true)),
                listed("Sample/sample.mkv", 30, Some(true)),
                listed("S01/E01.srt", 20, Some(true)),
                listed("setup.exe", 900, Some(true)),
            ],
        )?;
        let expected = [
            ("S01/E01.mkv", Video, Ready),
            ("S01/E02.mkv", Video, Arriving),
            ("S01/E03.mkv", Video, Ready),
            ("S01/E04.mkv", Video, Missing),
            ("S01/E05.mkv", Video, Checking),
            ("S01/E06.mkv", Video, Missing),
            ("S01/E01.srt", Subtitle, Ready),
        ];
        assert_eq!(shown(&found), expected);
        assert_eq!(found.iter().map(|file| file.bytes).collect::<Vec<_>>(), [500, 500, 5, 500, 500, 500, 20], "made smaller since, and still the film");
        assert_eq!(found.first().map(|file| file.path.clone()), Some(root.join("S01").join("E01.mkv")));
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn what_is_no_film_and_what_lies_elsewhere_is_not_offered() -> AppResult<()> {
        let root = scratch("playable")?;
        let code = |listed: Vec<Listed>| files(&root, listed).err().and_then(|err| err.code()).map(|code| code.code);
        assert_eq!(code(vec![listed("setup.exe", 900, Some(true)), listed("intro.mkv", 20, Some(true))]).as_deref(), Some("torrent.nothingToPlay"));
        assert_eq!(code(vec![listed("BDMV/STREAM/00001.m2ts", 900, Some(true))]).as_deref(), Some("torrent.nothingToPlay"), "a disc plays only whole");
        assert_eq!(code(Vec::new()).as_deref(), Some("torrent.nothingToPlay"), "a record that cannot be read");

        let elsewhere = root.join("elsewhere");
        fs::create_dir_all(&elsewhere)?;
        fs::write(elsewhere.join("a.mkv"), [0; 9])?;
        junction(&root.join("linked"), &elsewhere)?;
        let odd = files(&root, vec![listed("linked/a.mkv", 9, Some(true)), listed("../a.mkv", 9, Some(true)), listed("C:/a.mkv", 9, Some(true)), listed("a.mkv:b", 9, Some(true))])?;
        assert!(odd.is_empty());
        fs::remove_dir(root.join("linked"))?;
        Ok(fs::remove_dir_all(root)?)
    }
}
