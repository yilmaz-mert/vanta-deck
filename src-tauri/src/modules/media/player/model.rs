//! What the page is told of the player, its settings, and why it can fail.

use serde::{Deserialize, Serialize};

use super::contract::Settings;
use super::flow::Flow;
use crate::core::appearance::Locale;
use crate::core::error::{AppError, ErrorCode};
use crate::core::playable::Fetch;
use crate::core::released_program::Fault;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hdr {
    /// What the screen can show.
    #[default]
    Auto,
    Off,
}

/// The interface's language, whatever it is when a film opens.
pub const APP: &str = "app";
/// No subtitles.
pub const NONE: &str = "none";
/// The languages the player knows by name; `LANGUAGES` in `player-view.ts`.
pub const LANGUAGES: &[&str] = &[
    "tr", "en", "ar", "az", "bg", "bn", "bs", "ca", "cs", "da", "de", "el", "es", "et", "eu", "fa", "fi", "fil", "fr", "gl", "he", "hi", "hr", "hu", "hy", "id", "is", "it", "ja", "ka", "kk", "kn", "ko",
    "la", "lt", "lv", "mk", "ml", "ms", "nl", "no", "pl", "pt", "ro", "ru", "sk", "sl", "sq", "sr", "sv", "ta", "te", "th", "uk", "ur", "vi", "zh",
];

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerSettings {
    /// The first and the second choice; empty = what the file asks for.
    pub audio: Vec<String>,
    pub subtitles: Vec<String>,
    pub hdr: Hdr,
    /// Keyboard media keys and the media panel of Windows.
    pub media_controls: bool,
    /// Changed in the player's own menu.
    pub subtitle_scale: f64,
    pub subtitle_position: f64,
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self { audio: Vec::new(), subtitles: vec![APP.into()], hdr: Hdr::Auto, media_controls: true, subtitle_scale: 1.0, subtitle_position: 100.0 }
    }
}

/// What the user changes; the rest stays as it is.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayerSettingsPatch {
    pub audio: Option<Vec<String>>,
    pub subtitles: Option<Vec<String>>,
    pub hdr: Option<Hdr>,
    pub media_controls: Option<bool>,
}

impl PlayerSettings {
    pub fn patched(mut self, patch: PlayerSettingsPatch) -> Result<Self, PlayerError> {
        if let Some(audio) = patch.audio {
            self.audio = languages(audio, false)?;
        }
        if let Some(subtitles) = patch.subtitles {
            self.subtitles = languages(subtitles, true)?;
        }
        self.hdr = patch.hdr.unwrap_or(self.hdr);
        self.media_controls = patch.media_controls.unwrap_or(self.media_controls);
        Ok(self)
    }

    pub fn said_in(&self, locale: Locale) -> Settings {
        Settings {
            ui: locale.tag(),
            audio: spoken(&self.audio, locale),
            subtitles: spoken(&self.subtitles, locale),
            hdr: self.hdr,
            subtitle_scale: self.subtitle_scale,
            subtitle_position: self.subtitle_position,
            media_controls: self.media_controls,
        }
    }
}

/// `app` is a language of its own until a film opens.
pub fn spoken(languages: &[String], locale: Locale) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for language in languages {
        let language = if language == APP { locale.tag() } else { language };
        if !all.iter().any(|known| known == language) {
            all.push(language.to_owned());
        }
    }
    all
}

/// At most two, each once; `none` stands alone.
fn languages(given: Vec<String>, can_be_none: bool) -> Result<Vec<String>, PlayerError> {
    let known = |language: &String| language == APP || LANGUAGES.contains(&language.as_str());
    let none = can_be_none && given == [NONE];
    let differ = given.first() != given.get(1);
    if given.len() <= 2 && differ && (none || given.iter().all(known)) { Ok(given) } else { Err(PlayerError::Settings) }
}

/// Mirrored by `PlayerState` in `src/lib/tauri.ts`. Neither a path nor how the
/// player is reached is in it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
    /// It is here, or there is one to download.
    pub available: bool,
    /// Both programs are here.
    pub ready: bool,
    pub version: Option<String>,
    /// `None` while nothing is being set up.
    pub step: Option<PlayerStep>,
    /// Why the last setup failed.
    pub problem: Option<PlayerProblem>,
    pub playing: Option<NowPlaying>,
    /// The film whose window is there and waits for its first picture, while it still arrives.
    pub preparing: Option<String>,
    pub settings: ShownSettings,
}

/// What the player has to say without being asked. Mirrored by `PlayerNote`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CallNote {
    /// Somebody wanted to hear it: it can be watched without a break now.
    Ready { info_hash: String, id: String, title: String },
    /// A film that was asked for a while ago did not open after all.
    Failed { info_hash: String, id: String, title: String, problem: PlayerProblem },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub enum PlayerStep {
    /// Emaki itself.
    Program,
    Starting,
    /// mpv, which Emaki fetches; in bytes. 0 of 0 before it says how much.
    Engine { done: u64, total: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlayerProblem {
    pub message: String,
    pub code: Option<ErrorCode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NowPlaying {
    pub info_hash: String,
    pub id: String,
    pub title: String,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownSettings {
    pub audio: Vec<String>,
    pub subtitles: Vec<String>,
    pub hdr: Hdr,
    pub media_controls: bool,
}

/// The videos of one download. Mirrored by `Episodes`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Episodes {
    pub info_hash: String,
    pub episodes: Vec<Episode>,
    /// The one "watch" opens; `None` while none is there.
    pub up_next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    pub id: String,
    pub title: String,
    /// Its name in the download.
    pub file: String,
    pub bytes: u64,
    pub state: EpisodeState,
    pub extra: bool,
    /// Where one would go on; `None` when it starts from the beginning.
    pub position: Option<f64>,
    pub duration: Option<f64>,
    pub watched: bool,
    pub playing: bool,
    /// While it arrives.
    pub coming: Option<Coming>,
}

/// Mirrored by `Coming`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Coming {
    /// What is there, each from and to between 0 and 1.
    pub parts: Vec<(f64, f64)>,
    pub flow: Flow,
    pub fetch: ComingFetch,
    /// The user wants to hear once it can be watched without a break.
    pub called: bool,
}

/// `Fetch` as the page words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ComingFetch {
    Arriving,
    Nobody,
    Offline,
    Paused,
    GameMode,
    MakesWay,
    Checking,
    Failed,
}

impl From<Fetch> for ComingFetch {
    fn from(fetch: Fetch) -> Self {
        match fetch {
            Fetch::Arriving { .. } | Fetch::Done => Self::Arriving,
            Fetch::Nobody => Self::Nobody,
            Fetch::Offline => Self::Offline,
            Fetch::Paused => Self::Paused,
            Fetch::GameMode => Self::GameMode,
            Fetch::MakesWay => Self::MakesWay,
            Fetch::Checking => Self::Checking,
            Fetch::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EpisodeState {
    Ready,
    Arriving,
    Checking,
    Missing,
}

/// Each has a code the frontend words (`src/lib/error-text.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PlayerError {
    /// Not a failure: the page asks before it downloads anything.
    #[error("Oynatıcı bu bilgisayarda henüz yok; önce bir kez indirilmesi gerekiyor")]
    SetupNeeded,
    #[error("Oynatıcının yayımlanmış bir sürümü henüz yok")]
    Unavailable,
    #[error("Bu bölüm henüz inmedi")]
    NotReady,
    #[error("Video dosyası yerinde değil")]
    Missing,
    #[error("Video şu an taşınıyor ya da denetleniyor; bitince yeniden dene")]
    InUse,
    #[error("Oynatıcının indirilen dosyası doğrulanamadı")]
    Signature,
    #[error("Virüs programı oynatıcıyı engelledi")]
    Antivirus,
    #[error("Oynatıcı daha yeni bir Vanta Deck istiyor")]
    NeedsApp,
    #[error("Oynatıcı başlamadı ya da yanıt vermedi")]
    Failed,
    #[error("Windows video motorunun başlamasına izin vermedi")]
    EngineBlocked,
    #[error("Video motoru indirilemedi; internet bağlantını denetle")]
    EngineNetwork,
    #[error("Video motorunun dosyası yazılamadı ya da açılamadı; diskte yer olduğunu denetle")]
    EngineFile,
    #[error("Bu video açılamadı; dosya bozuk ya da desteklenmeyen bir biçimde olabilir")]
    CannotPlay,
    #[error("Oynatıcı ayarı geçersiz")]
    Settings,
}

impl PlayerError {
    pub fn code(self) -> ErrorCode {
        ErrorCode::new(match self {
            Self::SetupNeeded => "player.setupNeeded",
            Self::Unavailable => "player.unavailable",
            Self::NotReady => "player.notReady",
            Self::Missing => "player.missing",
            Self::InUse => "player.inUse",
            Self::Signature => "player.signature",
            Self::Antivirus => "player.antivirus",
            Self::NeedsApp => "player.needsApp",
            Self::Failed => "player.failed",
            Self::EngineBlocked => "player.engineBlocked",
            Self::EngineNetwork => "player.engineNetwork",
            Self::EngineFile => "player.engineFile",
            Self::CannotPlay => "player.cannotPlay",
            Self::Settings => "player.settings",
        })
    }

    /// The codes of `failed` (Emaki's contract).
    pub fn of(code: &str) -> Self {
        match code {
            "engineMissing" => Self::SetupNeeded,
            "engineBlocked" => Self::EngineBlocked,
            "integrity" => Self::Signature,
            "network" => Self::EngineNetwork,
            "cannotPlay" => Self::CannotPlay,
            // Its own files: a film that is gone is seen before it is asked for.
            "file" => Self::EngineFile,
            _ => Self::Failed,
        }
    }
}

impl From<&AppError> for PlayerProblem {
    fn from(err: &AppError) -> Self {
        Self { message: err.to_string(), code: err.code() }
    }
}

impl From<PlayerError> for AppError {
    fn from(err: PlayerError) -> Self {
        Self::RemoteCoded { message: err.to_string(), code: err.code() }
    }
}

pub fn told(fault: Fault) -> AppError {
    match fault {
        Fault::Signature => PlayerError::Signature.into(),
        Fault::Antivirus => PlayerError::Antivirus.into(),
        Fault::NeedsApp => PlayerError::NeedsApp.into(),
        Fault::Other(err) => err,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(languages: &[&str]) -> Vec<String> {
        languages.iter().map(|language| (*language).to_owned()).collect()
    }

    #[test]
    fn a_patch_changes_only_what_it_names() -> Result<(), PlayerError> {
        let first = PlayerSettings { subtitle_scale: 1.3, ..PlayerSettings::default() };
        let changed = first.clone().patched(PlayerSettingsPatch { audio: Some(all(&["ja", "app"])), ..PlayerSettingsPatch::default() })?;
        assert_eq!(changed, PlayerSettings { audio: all(&["ja", "app"]), ..first });
        assert_eq!(changed.clone().patched(PlayerSettingsPatch { subtitles: Some(all(&["none"])), hdr: Some(Hdr::Off), ..PlayerSettingsPatch::default() })?.subtitles, ["none"]);
        for odd in [&["none"][..], &["xx"], &["tr", "tr"], &["tr", "en", "de"], &["tr,en"], &[""]] {
            assert!(changed.clone().patched(PlayerSettingsPatch { audio: Some(all(odd)), ..PlayerSettingsPatch::default() }).is_err(), "{odd:?}");
        }
        assert!(changed.patched(PlayerSettingsPatch { subtitles: Some(all(&["none", "tr"])), ..PlayerSettingsPatch::default() }).is_err());
        Ok(())
    }

    #[test]
    fn the_apps_language_is_worked_out_when_it_is_said() {
        let settings = PlayerSettings { subtitles: all(&["app", "en"]), ..PlayerSettings::default() };
        assert_eq!(settings.said_in(Locale::Tr).subtitles, ["tr", "en"]);
        assert_eq!(settings.said_in(Locale::En).subtitles, ["en"], "once");
        assert_eq!((settings.said_in(Locale::Tr).ui, settings.said_in(Locale::Tr).audio), ("tr", Vec::new()));
    }
}
