//! What the player remembers (`player_*` tables): the place in every film,
//! the languages picked for a download, the settings, and the films somebody
//! waits for. No title is in it, and no path but a waiting film's name in its download.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use super::contract::Kept;
use super::model::{Hdr, PlayerSettings};
use crate::core::error::AppResult;

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub position: f64,
    pub duration: Option<f64>,
    /// The last time it was played, it was played to its credits.
    pub finished: bool,
    /// It once was.
    pub watched: bool,
    pub at: i64,
}

const PUT: &str = "INSERT INTO player_positions (film, position, duration, finished, watched, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
    ON CONFLICT (film) DO UPDATE SET position = excluded.position, duration = COALESCE(excluded.duration, duration),
        finished = excluded.finished, watched = MAX(watched, excluded.watched), at = excluded.at";

/// Where a film is now, and how far that is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reached {
    pub position: f64,
    pub duration: Option<f64>,
    /// It is not gone on with from there.
    pub finished: bool,
    /// Its end was really seen, not only looked at.
    pub watched: bool,
}

pub fn put(c: &Connection, film: &str, reached: Reached, at: i64) -> AppResult<()> {
    let Reached { position, duration, finished, watched } = reached;
    c.execute(PUT, params![film, position, duration, finished, watched, at])?;
    Ok(())
}

/// What Emaki kept while we were not there, unless we know better.
pub fn take_over(c: &mut Connection, kept: &[Kept]) -> AppResult<()> {
    let tx = c.transaction()?;
    for one in kept {
        tx.execute(&format!("{PUT} WHERE excluded.at > at"), params![one.id, one.position, one.duration, one.watched, one.watched, one.at])?;
    }
    Ok(tx.commit()?)
}

pub fn places<'a>(c: &Connection, films: impl Iterator<Item = &'a str>) -> AppResult<HashMap<String, Place>> {
    let mut stmt = c.prepare_cached("SELECT position, duration, finished, watched, at FROM player_positions WHERE film = ?1")?;
    let mut found = HashMap::new();
    for film in films {
        let place = stmt.query_row([film], |r| Ok(Place { position: r.get(0)?, duration: r.get(1)?, finished: r.get(2)?, watched: r.get(3)?, at: r.get(4)? })).optional()?;
        found.extend(place.map(|place| (film.to_owned(), place)));
    }
    Ok(found)
}

/// The languages somebody picked while watching something of a series ([`super::episodes::Video::series`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub audio: Option<String>,
    pub subtitle: Option<String>,
}

pub fn choice(c: &Connection, series: &str) -> AppResult<Choice> {
    let found = c.query_row("SELECT audio, subtitle FROM player_choices WHERE series = ?1", [series], |r| Ok(Choice { audio: r.get(0)?, subtitle: r.get(1)? }));
    Ok(found.optional()?.unwrap_or_default())
}

/// A language nobody could name leaves the one from before.
pub fn choose(c: &Connection, series: &str, choice: &Choice) -> AppResult<()> {
    c.execute(
        "INSERT INTO player_choices (series, audio, subtitle) VALUES (?1, ?2, ?3)
         ON CONFLICT (series) DO UPDATE SET audio = COALESCE(excluded.audio, audio), subtitle = COALESCE(excluded.subtitle, subtitle)",
        params![series, choice.audio, choice.subtitle],
    )?;
    Ok(())
}

/// A film somebody wants to be told of once it can be watched without a break.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub film: String,
    pub info_hash: String,
    pub listed: String,
}

/// The oldest first.
pub fn calls(c: &Connection) -> AppResult<Vec<Call>> {
    let mut stmt = c.prepare("SELECT film, info_hash, listed FROM player_calls ORDER BY at, film")?;
    let rows = stmt.query_map([], |r| Ok(Call { film: r.get(0)?, info_hash: r.get(1)?, listed: r.get(2)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn call(c: &Connection, call: &Call, at: i64) -> AppResult<()> {
    c.execute("INSERT INTO player_calls (film, info_hash, listed, at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (film) DO NOTHING", params![call.film, call.info_hash, call.listed, at])?;
    Ok(())
}

pub fn end_call(c: &Connection, film: &str) -> AppResult<()> {
    c.execute("DELETE FROM player_calls WHERE film = ?1", [film])?;
    Ok(())
}

/// The settings, and whether both programs were here the last time.
pub fn settings(c: &Connection) -> AppResult<(PlayerSettings, bool)> {
    let list = |text: String| text.split(',').filter(|part| !part.is_empty()).map(str::to_owned).collect();
    Ok(c.query_row("SELECT audio, subtitles, hdr_off, media_controls, subtitle_scale, subtitle_position, ready FROM player_settings WHERE id = 1", [], |r| {
        let settings = PlayerSettings {
            audio: list(r.get(0)?),
            subtitles: list(r.get(1)?),
            hdr: if r.get(2)? { Hdr::Off } else { Hdr::Auto },
            media_controls: r.get(3)?,
            subtitle_scale: r.get(4)?,
            subtitle_position: r.get(5)?,
        };
        Ok((settings, r.get(6)?))
    })?)
}

pub fn set_settings(c: &Connection, settings: &PlayerSettings) -> AppResult<()> {
    c.execute(
        "UPDATE player_settings SET audio = ?1, subtitles = ?2, hdr_off = ?3, media_controls = ?4, subtitle_scale = ?5, subtitle_position = ?6 WHERE id = 1",
        params![settings.audio.join(","), settings.subtitles.join(","), settings.hdr == Hdr::Off, settings.media_controls, settings.subtitle_scale, settings.subtitle_position],
    )?;
    Ok(())
}

pub fn set_ready(c: &Connection, ready: bool) -> AppResult<()> {
    c.execute("UPDATE player_settings SET ready = ?1 WHERE id = 1", [ready])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;

    fn kept(id: &str, position: f64, watched: bool, at: i64) -> Kept {
        Kept { id: id.into(), position, duration: Some(100.0), watched, at }
    }

    #[test]
    fn once_watched_stays_watched_and_the_newer_place_wins() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            let reached = |position, duration, finished, watched| Reached { position, duration, finished, watched };
            put(c, "a", reached(95.0, Some(100.0), true, true), 10)?;
            put(c, "a", reached(20.0, None, false, false), 20)?;
            let place = |c: &Connection| Ok::<_, crate::core::error::AppError>(places(c, ["a", "b"].into_iter())?.remove("a"));
            assert_eq!(place(c)?, Some(Place { position: 20.0, duration: Some(100.0), finished: false, watched: true, at: 20 }));
            take_over(c, &[kept("a", 5.0, false, 19), kept("b", 7.0, true, 1)])?;
            assert_eq!(place(c)?.map(|place| place.position), Some(20.0), "older than what we know");
            take_over(c, &[kept("a", 50.0, false, 21)])?;
            assert_eq!(place(c)?.map(|place| (place.position, place.watched)), Some((50.0, true)));
            assert_eq!(places(c, ["b"].into_iter())?.get("b").map(|place| place.finished), Some(true));
            put(c, "c", reached(100.0, Some(100.0), true, false), 1)?;
            assert_eq!(places(c, ["c"].into_iter())?.get("c").map(|place| (place.finished, place.watched)), Some((true, false)));
            Ok(())
        })
    }

    #[test]
    fn a_film_is_called_for_once() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            let of = |film: &str| Call { film: film.into(), info_hash: "ab".into(), listed: format!("{film}.mkv") };
            call(c, &of("b"), 1)?;
            call(c, &of("a"), 2)?;
            call(c, &of("b"), 3)?;
            assert_eq!(calls(c)?, [of("b"), of("a")], "in the order they were asked for");
            end_call(c, "b")?;
            assert_eq!(calls(c)?, [of("a")]);
            Ok(())
        })
    }

    #[test]
    fn settings_and_choices_come_back() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            assert_eq!(settings(c)?, (PlayerSettings::default(), false), "a new database says the same as the code");
            let changed = PlayerSettings { audio: vec!["ja".into(), "en".into()], subtitles: Vec::new(), hdr: Hdr::Off, media_controls: false, subtitle_scale: 1.25, subtitle_position: 90.0 };
            set_settings(c, &changed)?;
            set_ready(c, true)?;
            assert_eq!(settings(c)?, (changed, true));

            let picked = |audio: Option<&str>, subtitle: Option<&str>| Choice { audio: audio.map(str::to_owned), subtitle: subtitle.map(str::to_owned) };
            assert_eq!(choice(c, "ab")?, Choice::default());
            choose(c, "ab", &picked(Some("ja"), Some("none")))?;
            choose(c, "ab", &picked(None, Some("tr")))?;
            assert_eq!(choice(c, "ab")?, picked(Some("ja"), Some("tr")));
            Ok(())
        })
    }
}
