//! Which files are a film, told from their names and sizes alone. Shared by the
//! downloads (`torrent::payload`, before and after one) and by the library of
//! films, which finds them in folders. Needs no disk.
//!
//! # Interface
//! - [`content_of`]: whether a list of files is a film or series, a copy of a
//!   film disc, or neither.
//! - [`videos`]: the videos in it, without the samples. [`is_video`] and
//!   [`is_subtitle`]: one file by its name.
//! - [`DISC_FOLDERS`]: what is in these plays only as a whole.

use std::collections::HashSet;

use serde::Serialize;

/// What a folder or a download is when it is no game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Content {
    /// A film, or episodes: played as they are.
    Video,
    /// A copy of a film disc (`BDMV`, `VIDEO_TS`): one film in many files that
    /// only make sense together.
    Disc,
}

/// The list of `file-roles.ts` (`SUBTITLE`).
const SUBTITLE: &[&str] = &["srt", "ass", "ssa", "sub", "idx", "sup", "vtt", "smi"];

pub fn is_subtitle(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| SUBTITLE.iter().any(|known| ext.eq_ignore_ascii_case(known)))
}

/// Not `bik`, `bk2`, `smk` or `usm`: those are a game's own cutscenes, and an
/// older game can have more of them than of anything else. `mediaRole` in
/// `file-roles.ts` sorts the listed files with this same list.
const VIDEO: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "webm", "mpg", "mpeg", "m2ts", "mts", "ts", "vob", "evo", "ogm", "ogv", "flv", "divx", "rmvb", "3gp",
];
/// A smaller `.ts` is a script's source, not a recording.
const TS_MIN: u64 = 10 * 1024 * 1024;
/// The folders a film disc keeps its film in.
pub const DISC_FOLDERS: &[&str] = &["bdmv", "video_ts", "hvdvd_ts"];

/// Whether the file called `name` (lower case) is a video.
pub fn is_video(name: &str, bytes: u64) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| VIDEO.contains(&ext) && (ext != "ts" || bytes >= TS_MIN))
}

/// A taste of the film that some torrents bring along: in a folder of its own
/// or called so, and small beside the largest video.
fn is_sample(dirs: &[&str], name: &str, bytes: u64, largest: u64) -> bool {
    let called = name.split(|c: char| !c.is_alphanumeric()).any(|word| word == "sample");
    (called || dirs.iter().any(|dir| matches!(*dir, "sample" | "samples"))) && bytes <= largest / 10
}

/// What most of `files` (paths with `/`, sizes) is: a film or series, a copy
/// of a film disc, or neither. Only the last part of a path is a file: many a
/// folder is called `….mkv`.
pub fn content_of<'a>(files: impl Iterator<Item = (&'a str, u64)>) -> Option<Content> {
    let files: Vec<(String, u64)> = files.map(|(path, bytes)| (path.to_lowercase(), bytes)).collect();
    let name_of = |path: &str| path.rsplit('/').next().unwrap_or_default().to_owned();
    let largest = files.iter().filter(|(path, bytes)| is_video(&name_of(path), *bytes)).map(|(_, bytes)| *bytes).max()?;
    let (mut all, mut video, mut disc) = (0_u64, 0_u64, 0_u64);
    for (path, bytes) in &files {
        let mut dirs: Vec<&str> = path.split('/').collect();
        let name = dirs.pop().unwrap_or_default();
        let shows = is_video(name, *bytes);
        if shows && is_sample(&dirs, name, *bytes, largest) {
            continue;
        }
        all = all.saturating_add(*bytes);
        if shows {
            video = video.saturating_add(*bytes);
        }
        if dirs.iter().any(|dir| DISC_FOLDERS.contains(dir)) {
            disc = disc.saturating_add(*bytes);
        }
    }
    if disc > all / 2 {
        Some(Content::Disc)
    } else {
        (video > all / 2).then_some(Content::Video)
    }
}

/// The places in `files` of the videos that are no samples.
pub fn videos<'a>(files: impl Iterator<Item = (&'a str, u64)>) -> HashSet<usize> {
    let files: Vec<(String, u64)> = files.map(|(path, bytes)| (path.to_lowercase(), bytes)).collect();
    let parts = |path: &'_ str| path.rsplit_once('/').map_or((String::new(), path.to_owned()), |(dirs, name)| (dirs.to_owned(), name.to_owned()));
    let all: Vec<(usize, String, String, u64)> = files.iter().enumerate().map(|(index, (path, bytes))| {
        let (dirs, name) = parts(path);
        (index, dirs, name, *bytes)
    }).filter(|(_, _, name, bytes)| is_video(name, *bytes)).collect();
    let largest = all.iter().map(|(_, _, _, bytes)| *bytes).max().unwrap_or(0);
    all.into_iter().filter(|(_, dirs, name, bytes)| !is_sample(&dirs.split('/').collect::<Vec<_>>(), name, *bytes, largest)).map(|(index, ..)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_film_is_told_from_a_game_by_what_most_of_it_is() {
        const MB: u64 = 1024 * 1024;
        let content = |files: &[(&str, u64)]| content_of(files.iter().map(|(path, bytes)| (*path, *bytes * MB)));
        let film: &[&[(&str, u64)]] = &[
            &[("Film.2024.mkv", 9_000)],
            &[("Show.S01E01.MKV", 900), ("Show.S01E02.mkv", 900), ("Subs/2_Turkish.srt", 1)],
            // The folder is called like a file.
            &[("Show.S01E02.2160p.mkv/Show.S01E02.2160p.mkv", 9_000), ("Show.S01E02.2160p.mkv/read.nfo", 1)],
            &[("Film.mkv", 900), ("setup.exe", 1), ("Film Player.exe", 40)],
            &[("Film.mkv", 900), ("Sample/film-sample.mkv", 50)],
            &[("recording.ts", 900)],
        ];
        for files in film {
            assert_eq!(content(files), Some(Content::Video), "{files:?}");
        }
        for files in [
            &[("BDMV/STREAM/00001.m2ts", 9_000), ("BDMV/index.bdmv", 1), ("CERTIFICATE/id.bdmv", 1)][..],
            &[("Film [Disc]/VIDEO_TS/VTS_01_1.VOB", 1_000), ("Film [Disc]/VIDEO_TS/VIDEO_TS.IFO", 1)],
        ] {
            assert_eq!(content(files), Some(Content::Disc), "{files:?}");
        }
        for files in [
            &[][..],
            &[("setup.exe", 1), ("fg-01.bin", 900)],
            &[("Game.exe", 40), ("Data/intro.mp4", 300), ("Data/a.pak", 900)],
            &[("Game.exe", 40), ("Movies/intro.bik", 900)],
            &[("src/main.ts", 1), ("src/a.ts", 1)],
            &[("film.rar", 900), ("film.r00", 900)],
            &[("film.iso", 9_000)],
            &[("Film.mkv/setup.exe", 900)],
            &[("Subs/tr.srt", 1)],
        ] {
            assert_eq!(content(files), None, "{files:?}");
        }
    }
}
