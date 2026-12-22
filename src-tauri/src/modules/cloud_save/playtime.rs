//! Playtime that travels with a game's backups: one small `playtime.json`
//! per game folder on Drive, next to its snapshots (pure, tested). Each PC
//! writes the one in its own folder and reads the others' too
//! (`orphans::played_elsewhere`).
//!
//! # Interface
//! - [`union`] merges session lists by their start: a session is the same
//!   one when it started in the same second. Totals are never added: two PCs
//!   (or one PC before and after a clean install) add up exactly once.
//! - [`missing`] is what this PC lacks of a merged list (handed to the
//!   library as `DomainEvent::PlaySessionsFound`).
//! - [`encode`] / [`decode`] are the file. Decoding drops sessions that
//!   cannot be (negative, ending before they start, longer than their span)
//!   and refuses a file that is too big or of an unknown format.
//!
//! Not part of the archive or its content hash: playing without changing a
//! save must not upload the saves again, and a folder taken over after a
//! clean install gives the playtime back without downloading an archive.

use std::collections::BTreeMap;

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
}

/// `a` and `b` as one list, oldest first. One start in both: the longer one
/// stays (a session the other side saw cut short).
pub fn union(a: &[PlaySpan], b: &[PlaySpan]) -> Vec<PlaySpan> {
    let mut by_start: BTreeMap<i64, PlaySpan> = BTreeMap::new();
    for span in a.iter().chain(b) {
        by_start
            .entry(span.started_at)
            .and_modify(|kept| {
                if span.duration_secs > kept.duration_secs {
                    *kept = *span;
                }
            })
            .or_insert(*span);
    }
    by_start.into_values().collect()
}

/// The sessions of `merged` that `local` does not have (by start).
pub fn missing(local: &[PlaySpan], merged: &[PlaySpan]) -> Vec<PlaySpan> {
    let have: std::collections::HashSet<i64> = local.iter().map(|s| s.started_at).collect();
    merged.iter().filter(|s| !have.contains(&s.started_at)).copied().collect()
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
        sessions: sessions[skip..].iter().map(|s| Entry { s: s.started_at, e: s.ended_at, d: s.duration_secs }).collect(),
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
        .map(|e| PlaySpan { started_at: e.s, ended_at: e.e, duration_secs: e.d })
        .take(MAX_SESSIONS)
        .collect();
    Ok(union(&spans, &[]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: i64, secs: i64) -> PlaySpan {
        PlaySpan { started_at: start, ended_at: start + secs, duration_secs: secs }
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
    fn an_unknown_or_broken_file_is_refused() {
        assert!(decode(br#"{"format":2,"sessions":[]}"#).is_err());
        assert!(decode(b"not json").is_err());
    }
}
