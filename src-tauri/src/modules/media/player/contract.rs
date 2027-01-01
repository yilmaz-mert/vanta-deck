//! What Vanta Deck and Emaki say to each other: one JSON object per line
//! (`docs/managed-api.md` of its repository). Only what we use of it; a field
//! or an event nobody knows is ignored on both sides.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::model::Hdr;

pub const CONTRACT: u32 = 1;
/// `ready` can hand over thousands of positions.
pub const LINE_LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Request<'a> {
    Hello { contract: u32, settings: Option<Settings> },
    Settings(Settings),
    /// Fetches mpv when it is not here yet.
    PrepareEngine,
    Open(Open<'a>),
    /// What comes after the film `id` has arrived meanwhile.
    Next { id: &'a str, next: Next },
    AddSubtitle(SideSubtitle),
    /// Why the film waits. What of it is there we show ourselves: over there
    /// `ranges` has no use yet, and so no unit.
    Availability { id: &'a str, ranges: [(f64, f64); 0], reason: Wait },
    /// We have written these positions down.
    Forget { ids: Vec<&'a str> },
    Close,
}

/// Not a patch: what is left out goes back to its default over there.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub ui: &'static str,
    pub audio: Vec<String>,
    pub subtitles: Vec<String>,
    pub hdr: Hdr,
    pub subtitle_scale: f64,
    pub subtitle_position: f64,
    pub media_controls: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Open<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub source: Source<'a>,
    pub resume: Option<Resume>,
    pub subtitles: &'a [SideSubtitle],
    /// Instead of the settings, for this film.
    pub audio: Option<Vec<String>>,
    pub subtitle_languages: Option<Vec<String>>,
    pub next: Option<Next>,
    pub screen: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Source<'a> {
    /// A whole file.
    File { path: &'a Path },
    /// One that arrives, from our own server.
    Stream { url: &'a str, headers: [(&'a str, &'a str); 1] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Wait {
    Unknown,
    Arriving { peers: u32, seconds: Option<u32> },
    Nobody,
    Paused,
    GameMode,
    SpeedLimit,
    Offline,
    Checking,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resume {
    pub position: f64,
    pub stopped_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Next {
    pub id: String,
    pub title: String,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct SideSubtitle {
    pub path: std::path::PathBuf,
    pub language: Option<String>,
    pub title: Option<String>,
}

// No path of a film gets into the log.
impl std::fmt::Debug for SideSubtitle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SideSubtitle").field("language", &self.language).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Event {
    Ready {
        contract: u32,
        version: String,
        engine: EngineState,
        #[serde(default)]
        kept: Vec<Kept>,
    },
    Engine {
        state: EngineState,
        done: u64,
        total: u64,
    },
    Opened {
        id: String,
        duration: Option<f64>,
        #[serde(default)]
        tracks: Vec<Track>,
    },
    Position {
        id: String,
        position: f64,
        duration: Option<f64>,
        paused: bool,
        watched: bool,
    },
    TracksChanged {
        id: String,
        audio: Option<Track>,
        subtitle: Option<Track>,
    },
    /// `seek_age`: so many seconds ago somebody went elsewhere, and it still waits.
    Buffering {
        id: String,
        #[serde(default)]
        seek_age: Option<f64>,
    },
    SettingsChanged {
        hdr: Hdr,
        subtitle_scale: f64,
        subtitle_position: f64,
    },
    NextWanted {
        id: String,
        next: String,
    },
    Ended {
        id: String,
        reason: String,
        position: f64,
        duration: Option<f64>,
        watched: bool,
    },
    WindowClosed,
    Failed {
        id: Option<String>,
        code: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineState {
    Missing,
    Fetching,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Track {
    pub id: i64,
    pub kind: TrackKind,
    pub language: Option<String>,
    #[serde(default)]
    pub selected: bool,
    /// A subtitle file beside the film.
    #[serde(default)]
    pub external: bool,
    /// Only the foreign speech.
    #[serde(default)]
    pub forced: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackKind {
    Audio,
    Sub,
    #[serde(other)]
    Other,
}

/// A position Emaki kept while nobody listened.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Kept {
    pub id: String,
    pub position: f64,
    pub duration: Option<f64>,
    pub watched: bool,
    pub at: i64,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn requests_have_the_names_of_the_contract() -> Result<(), serde_json::Error> {
        let path = Path::new(r"C:\Films\a.mkv");
        let open = Open {
            id: "42",
            title: "Film",
            source: Source::File { path },
            resume: Some(Resume { position: 812.5, stopped_at: 7 }),
            subtitles: &[SideSubtitle { path: r"C:\Films\a.tr.srt".into(), language: Some("tr".into()), title: None }],
            audio: None,
            subtitle_languages: Some(vec!["tr".into()]),
            next: Some(Next { id: "43".into(), title: "Two".into() }),
            screen: None,
        };
        assert_eq!(
            serde_json::to_value(Request::Open(open))?,
            json!({ "type": "open", "id": "42", "title": "Film", "source": { "kind": "file", "path": r"C:\Films\a.mkv" },
                "resume": { "position": 812.5, "stoppedAt": 7 }, "subtitles": [{ "path": r"C:\Films\a.tr.srt", "language": "tr", "title": null }],
                "audio": null, "subtitleLanguages": ["tr"], "next": { "id": "43", "title": "Two" }, "screen": null })
        );
        let settings = Settings { ui: "tr", audio: Vec::new(), subtitles: vec!["none".into()], hdr: Hdr::Off, subtitle_scale: 1.0, subtitle_position: 100.0, media_controls: true };
        assert_eq!(
            serde_json::to_value(Request::Settings(settings))?,
            json!({ "type": "settings", "ui": "tr", "audio": [], "subtitles": ["none"], "hdr": "off", "subtitleScale": 1.0, "subtitlePosition": 100.0, "mediaControls": true })
        );
        assert_eq!(
            serde_json::to_value(Source::Stream { url: "http://127.0.0.1:4711/film", headers: [("X-Emaki", "s")] })?,
            json!({ "kind": "stream", "url": "http://127.0.0.1:4711/film", "headers": [["X-Emaki", "s"]] })
        );
        assert_eq!(
            serde_json::to_value(Request::Availability { id: "42", ranges: [], reason: Wait::Arriving { peers: 3, seconds: Some(9) } })?,
            json!({ "type": "availability", "id": "42", "ranges": [], "reason": { "kind": "arriving", "peers": 3, "seconds": 9 } })
        );
        assert_eq!(serde_json::to_value(Wait::GameMode)?, json!({ "kind": "gameMode" }));
        assert_eq!(
            serde_json::to_value(Request::AddSubtitle(SideSubtitle { path: r"C:\a.srt".into(), language: Some("tr".into()), title: None }))?,
            json!({ "type": "addSubtitle", "path": r"C:\a.srt", "language": "tr", "title": null })
        );
        assert_eq!(serde_json::to_value(Request::PrepareEngine)?, json!({ "type": "prepareEngine" }));
        assert_eq!(serde_json::to_value(Request::Forget { ids: vec!["1"] })?, json!({ "type": "forget", "ids": ["1"] }));
        Ok(())
    }

    #[test]
    fn events_are_read_and_new_ones_do_not_matter() -> Result<(), serde_json::Error> {
        let read = |json: serde_json::Value| serde_json::from_value::<Event>(json);
        assert_eq!(
            read(json!({ "type": "ready", "contract": 1, "version": "0.1.0", "engine": "missing", "kept": [{ "id": "a", "position": 1.5, "duration": null, "watched": true, "at": 9 }], "later": 1 }))?,
            Event::Ready { contract: 1, version: "0.1.0".into(), engine: EngineState::Missing, kept: vec![Kept { id: "a".into(), position: 1.5, duration: None, watched: true, at: 9 }] }
        );
        assert_eq!(read(json!({ "type": "settingsChanged", "hdr": "off", "subtitleScale": 1.2, "subtitlePosition": 90.0 }))?, Event::SettingsChanged { hdr: Hdr::Off, subtitle_scale: 1.2, subtitle_position: 90.0 });
        assert_eq!(read(json!({ "type": "tracksChanged", "id": "a", "audio": { "id": 1, "kind": "audio", "language": "ja" }, "subtitle": null }))?, Event::TracksChanged { id: "a".into(), audio: Some(Track { id: 1, kind: TrackKind::Audio, language: Some("ja".into()), selected: false, external: false, forced: false }), subtitle: None });
        let sub = Track { id: 2, kind: TrackKind::Sub, language: None, selected: true, external: true, forced: false };
        let tracks = json!([{ "id": 1, "kind": "video", "language": null, "selected": false }, { "id": 2, "kind": "sub", "language": null, "selected": true, "external": true }]);
        assert_eq!(read(json!({ "type": "opened", "id": "a", "duration": 2.0, "tracks": tracks }))?, Event::Opened { id: "a".into(), duration: Some(2.0), tracks: vec![Track { id: 1, kind: TrackKind::Other, language: None, selected: false, external: false, forced: false }, sub] });
        assert_eq!(read(json!({ "type": "windowClosed" }))?, Event::WindowClosed);
        assert_eq!(read(json!({ "type": "buffering", "id": "a", "waiting": true, "position": 1.0, "seekAge": 0.5 }))?, Event::Buffering { id: "a".into(), seek_age: Some(0.5) });
        assert_eq!(read(json!({ "type": "buffering", "id": "a", "waiting": false, "position": 1.0, "seekAge": null }))?, Event::Buffering { id: "a".into(), seek_age: None });
        assert_eq!(read(json!({ "type": "probed", "id": "a" }))?, Event::Unknown);
        Ok(())
    }
}
