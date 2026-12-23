//! Playtime that travels with a game's backups: one small `playtime.json`
//! per game folder on Drive, next to its snapshots (pure, tested). Each PC
//! writes the one in its own folder and reads the others' too
//! (`orphans::played_elsewhere`).
//!
//! # Interface
//! - [`union`] merges session lists by their start: a session is the same
//!   one when it started in the same second. Totals are never added: two PCs
//!   (or one PC before and after a clean install) add up exactly once.
//! - [`missing`] is what this PC lacks of a merged list: whole sessions, and
//!   what another PC knows about Steam (handed to the library as
//!   `DomainEvent::PlaySessionsFound`).
//! - [`encode`] / [`decode`] are the file. Decoding drops sessions that
//!   cannot be (negative, ending before they start, longer than their span)
//!   and refuses a file that is too big or of an unknown format.
//!
//! Not part of the archive or its content hash: playing without changing a
//! save must not upload the saves again, and a folder taken over after a
//! clean install gives the playtime back without downloading an archive.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::PlaySpan;

pub const FILE_NAME: &str = "playtime.json";
pub const FORMAT: u32 = 1;
/// Bytes read at most from Drive for one file (50 000 sessions ≈ 3 MiB).
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SESSIONS: usize = 50_000;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    format: u32,
    /// For a person who opens the file; never read back.
    #[serde(default)]
    game_title: String,
    sessions: Vec<Entry>,
}

/// Short keys: the file may hold years of sessions.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Entry {
    s: i64,
    e: i64,
    d: i64,
    /// The Steam app that counted this session too (0 = Steam did not). Left
    /// out while it is not known; earlier versions skip the key. It is about a
    /// session of ours: what Steam itself counted is never in the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    a: Option<u32>,
}

/// `a` and `b` as one list, oldest first. One start in both: the longer one
/// stays (a session the other side saw cut short), and what one of them knows
/// about Steam is not lost.
pub fn union(a: &[PlaySpan], b: &[PlaySpan]) -> Vec<PlaySpan> {
    let mut by_start: BTreeMap<i64, PlaySpan> = BTreeMap::new();
    for span in a.iter().chain(b) {
        by_start
            .entry(span.started_at)
            .and_modify(|kept| {
                let (stays, other) = if span.duration_secs > kept.duration_secs { (*span, *kept) } else { (*kept, *span) };
                *kept = PlaySpan { steam_app: stays.steam_app.or(other.steam_app), ..stays };
            })
            .or_insert(*span);
    }
    by_start.into_values().collect()
}

/// The sessions of `merged` that `local` does not have (by start), and those of
/// which it does not know whether Steam counted them while `merged` does.
pub fn missing(local: &[PlaySpan], merged: &[PlaySpan]) -> Vec<PlaySpan> {
    let have: HashMap<i64, Option<u32>> = local.iter().map(|s| (s.started_at, s.steam_app)).collect();
    let lacks = |s: &PlaySpan| have.get(&s.started_at).is_none_or(|mark| mark.is_none() && s.steam_app.is_some());
    merged.iter().filter(|s| lacks(s)).copied().collect()
}

pub fn total_secs(sessions: &[PlaySpan]) -> u64 {
    sessions.iter().map(|s| u64::try_from(s.duration_secs).unwrap_or(0)).sum()
}

/// The newest [`MAX_SESSIONS`] sessions as the file's bytes.
pub fn encode(title: &str, sessions: &[PlaySpan]) -> AppResult<Vec<u8>> {
    let skip = sessions.len().saturating_sub(MAX_SESSIONS);
    let file = File {
        format: FORMAT,
        game_title: title.to_owned(),
        sessions: sessions[skip..].iter().map(|s| Entry { s: s.started_at, e: s.ended_at, d: s.duration_secs, a: s.steam_app }).collect(),
    };
    serde_json::to_vec(&file).map_err(|e| AppError::Integrity(format!("Oynama süresi yazılamadı: {e}")))
}

pub fn decode(bytes: &[u8]) -> AppResult<Vec<PlaySpan>> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(AppError::Integrity("Oynama süresi dosyası çok büyük".into()));
    }
    let file: File = serde_json::from_slice(bytes).map_err(|e| AppError::Integrity(format!("Oynama süresi dosyası okunamadı: {e}")))?;
    if file.format != FORMAT {
        return Err(AppError::Integrity("Oynama süresi dosyasının biçimi tanınmıyor".into()));
    }
    let spans: Vec<PlaySpan> = file
        .sessions
        .into_iter()
        .filter(|e| e.s > 0 && e.e >= e.s && e.d >= 0 && e.d <= e.e - e.s + 1)
        .map(|e| PlaySpan { started_at: e.s, ended_at: e.e, duration_secs: e.d, steam_app: e.a })
        .take(MAX_SESSIONS)
        .collect();
    Ok(union(&spans, &[]))
}

#[cfg(test)]
mod tests {
    use super::super::repo;
    use super::*;
    use crate::core::db::Db;

    fn span(start: i64, secs: i64) -> PlaySpan {
        PlaySpan { started_at: start, ended_at: start + secs, duration_secs: secs, steam_app: None }
    }

    #[test]
    fn two_pcs_add_up_once() {
        let home = vec![span(100, 60), span(1_000, 600)];
        let laptop = vec![span(500, 120), span(1_000, 600)];
        let merged = union(&home, &laptop);
        assert_eq!(merged.iter().map(|s| s.started_at).collect::<Vec<_>>(), vec![100, 500, 1_000]);
        assert_eq!(total_secs(&merged), 780, "the shared session counts once");
        assert_eq!(missing(&home, &merged), vec![span(500, 120)]);
        // Merging again changes nothing.
        assert_eq!(union(&merged, &laptop), merged);
    }

    #[test]
    fn one_start_keeps_the_longer_session() {
        let cut_short = vec![span(100, 30)];
        let whole = vec![span(100, 90)];
        assert_eq!(union(&cut_short, &whole), whole);
        assert_eq!(union(&whole, &cut_short), whole);
    }

    #[test]
    fn the_file_round_trips_and_drops_what_cannot_be() -> AppResult<()> {
        let sessions = vec![span(100, 60), span(1_000, 600)];
        let bytes = encode("Hades", &sessions)?;
        assert_eq!(decode(&bytes)?, sessions);
        let odd = br#"{"format":1,"sessions":[{"s":100,"e":160,"d":60},{"s":50,"e":40,"d":1},{"s":10,"e":20,"d":999},{"s":0,"e":5,"d":5},{"s":7,"e":9,"d":-1}]}"#;
        assert_eq!(decode(odd)?, vec![span(100, 60)]);
        Ok(())
    }

    #[test]
    fn the_mark_travels_and_older_files_still_read() -> AppResult<()> {
        let marked = vec![PlaySpan { steam_app: Some(1_145_360), ..span(100, 60) }, PlaySpan { steam_app: Some(0), ..span(500, 60) }, span(900, 60)];
        let bytes = encode("Hades", &marked)?;
        assert_eq!(decode(&bytes)?, marked);
        assert!(String::from_utf8_lossy(&bytes).contains(r#"{"s":900,"e":960,"d":60}"#), "a session nothing is known about looks as before");
        assert_eq!(decode(br#"{"format":1,"sessions":[{"s":100,"e":160,"d":60}]}"#)?, vec![span(100, 60)]);
        Ok(())
    }

    #[test]
    fn a_known_mark_wins_over_none() {
        let known = PlaySpan { steam_app: Some(0), ..span(100, 30) };
        let longer = span(100, 90);
        let both = vec![PlaySpan { steam_app: Some(0), ..longer }];
        assert_eq!(union(&[known], &[longer]), both);
        assert_eq!(union(&[longer], &[known]), both);
        // Two that disagree: the session that stays says it, and saying it again changes nothing.
        let steam = PlaySpan { steam_app: Some(7), ..longer };
        assert_eq!(union(&[known], &[steam]), vec![steam]);
        assert_eq!(union(&[steam], &[PlaySpan { steam_app: Some(0), ..longer }]), vec![steam]);
    }

    #[test]
    fn a_mark_another_pc_learned_is_handed_on() {
        let known = |start| PlaySpan { steam_app: Some(0), ..span(start, 60) };
        let local = [span(100, 60), known(500), span(900, 60)];
        let merged = union(&[known(100), PlaySpan { steam_app: Some(7), ..span(500, 60) }], &local);
        assert_eq!(missing(&local, &merged), [known(100)], "only what is not known here yet");
        assert_eq!(missing(&merged, &merged), []);
    }

    /// Steam's own number is only for this PC; the marks say what the copy is now.
    #[test]
    fn steam_minutes_are_never_in_the_file() -> AppResult<()> {
        let sessions = Db::open_in_memory()?.run_blocking(|c| {
            c.execute_batch(
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at, steam_app_id) VALUES ('g', 'Hades', 'h.exe', 'D:\\H', 0, 0, 1145360);
                 INSERT INTO play_sessions (game_id, started_at, ended_at, duration_secs, source, steam_app) VALUES
                    ('g', 100, 160, 60, 'app', NULL), ('g', 200, 260, 60, 'app', 0), ('g', 300, 360, 60, 'cloud', NULL);
                 INSERT INTO steam_playtime (app_id, secs, own_secs) VALUES (1145360, 360000, 120);",
            )?;
            repo::local_sessions(c, "g")
        })?;
        assert_eq!(sessions.iter().map(|s| s.steam_app).collect::<Vec<_>>(), [Some(1_145_360), Some(0), None], "what came from Drive says only what it said there");
        assert_eq!(total_secs(&sessions), 180);
        let text = String::from_utf8_lossy(&encode("Hades", &sessions)?).into_owned();
        assert!(!text.contains("6000"), "{text}");
        Ok(())
    }

    #[test]
    fn an_unknown_or_broken_file_is_refused() {
        assert!(decode(br#"{"format":2,"sessions":[]}"#).is_err());
        assert!(decode(b"not json").is_err());
    }
}
