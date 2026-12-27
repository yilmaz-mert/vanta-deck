//! What crosses the IPC seam, and the module's coded errors. Neither ever
//! carries the API's token or its port.

use serde::{Deserialize, Serialize};

use crate::core::error::{AppError, ErrorCode};

/// Where the module stands. Mirrored by `ClawdstagePhase` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Off,
    /// The pinned files are being downloaded and put in place.
    Installing,
    Starting,
    Running,
    /// Its hooks are being taken out; it ends by itself.
    Stopping,
    Removing,
    /// Not running, for the reason in `problem`.
    Failed,
}

/// Mirrored by `ClawdstageState` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClawdstageState {
    pub installed: bool,
    /// The version that is installed, or would be, and how much is downloaded for it.
    pub version: String,
    pub download_bytes: u64,
    /// A newer one, as long as it is on.
    pub update: Option<UpdateOffer>,
    /// The version that is being downloaded or started in the place of this one.
    pub updating: Option<String>,
    pub phase: Phase,
    pub problem: Option<Problem>,
    pub enabled: bool,
    pub agreed: bool,
    pub pause_in_games: bool,
    pub paused_by_user: bool,
    pub paused_by_game: bool,
    /// Not running, and the last end was no proper one: Claude Code may still
    /// call hooks nobody answers.
    pub hooks_may_remain: bool,
    /// What the running program says; `None` while there is none.
    pub live: Option<Live>,
}

/// Mirrored by `ClawdstageUpdate` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOffer {
    pub version: String,
    /// It needs a newer Vanta Deck first.
    pub needs_app: bool,
}

/// Why it is not running, or does not answer. Worded by its code, like an
/// `AppError`. Mirrored by `ClawdstageProblem` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub message: String,
    #[serde(flatten)]
    pub code: ErrorCode,
    /// ClawdStage's (or Windows') own last words. For the user's eyes only:
    /// they can name a folder of theirs, so they are never logged.
    pub detail: Option<String>,
}

impl From<ClawdstageError> for Problem {
    fn from(error: ClawdstageError) -> Self {
        Self { message: error.to_string(), code: error.code(), detail: None }
    }
}

impl Problem {
    pub fn of(err: &AppError) -> Self {
        match err.code() {
            Some(code) => Self { message: err.to_string(), code, detail: None },
            None => Self { detail: Some(err.to_string()), ..ClawdstageError::StartFailed.into() },
        }
    }
}

/// The answer of `GET /api/state`, as far as the page shows it. The names of
/// projects are for the user's eyes: never logged, never stored.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    pub card_settings: CardSettings,
    /// Entries of the Stealth list, exactly as `unhide` wants them.
    pub hidden: Vec<String>,
    /// The consent, as ClawdStage keeps it.
    pub hooks_agreed: bool,
    pub hooks_installed: bool,
    pub paused: bool,
    pub delivery: Delivery,
    pub card: Option<Card>,
    /// `None` while no such page is wanted, and from 0.0.5 or before.
    pub project_page: Option<ProjectPage>,
    pub projects: Vec<Project>,
    pub problems: Vec<HookProblem>,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live").field("paused", &self.paused).field("delivery", &self.delivery).finish_non_exhaustive()
    }
}

/// No `Debug`, as for `CardChanges` and `CardButton`: what the user wrote on
/// their button cannot end up in the log.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardSettings {
    pub show_project: bool,
    pub show_folder: bool,
    pub show_file: bool,
    pub show_agents: bool,
    pub show_verb: bool,
    pub show_timer: bool,
    pub activity_type: ActivityType,
    pub report_seconds: u32,
    /// How long an idle card stays; 0 is until Claude Code closes, and then
    /// ClawdStage leaves it out.
    #[serde(default)]
    pub hide_idle_minutes: u32,
    #[serde(default)]
    pub discord_client_id: Option<String>,
    /// The buttons under the card. ClawdStage leaves each of the five out
    /// while nothing is set.
    #[serde(default)]
    pub clawdstage_button: bool,
    #[serde(default)]
    pub project_button: bool,
    #[serde(default)]
    pub custom_button: bool,
    #[serde(default)]
    pub custom_button_label: Option<String>,
    #[serde(default)]
    pub custom_button_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActivityType {
    Playing,
    Watching,
}

/// What the page may change on the card: these names and no others.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct CardChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_project: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_folder: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_file: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_agents: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_verb: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_timer: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity_type: Option<ActivityType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report_seconds: Option<u32>,
    /// 0 is sent too: it is the way back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide_idle_minutes: Option<u32>,
    /// `""` is ClawdStage's own application again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discord_client_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clawdstage_button: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_button: Option<bool>,
    /// On only together with a text and an address, given now or before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_button: Option<bool>,
    /// `""` deletes it, and so for the address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_button_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_button_url: Option<String>,
}

/// What became of the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Delivery {
    Offline,
    UnknownApplication,
    OnItsWay,
    Done,
    Refused,
    /// A word this version does not know.
    #[serde(other)]
    Unknown,
}

/// What ClawdStage knows about the public page of the project on the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProjectPage {
    Asking,
    Public,
    /// None that everybody can open was found, or it is a hidden project's.
    None,
    /// GitHub could not be asked just now.
    Unknown,
    /// A word this version does not know: not the same as `Unknown`.
    #[serde(other)]
    Other,
}

/// What in Claude Code's settings keeps the hooks from working.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HookProblem {
    AllHooksOff,
    AddressNotAllowed,
    Unreadable,
    #[serde(other)]
    Unknown,
}

/// The card as Discord gets it.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub activity_type: ActivityType,
    pub details: Option<String>,
    pub state: Option<String>,
    /// Unix milliseconds.
    pub started_at: Option<u64>,
    /// Always one of the pinned folder's pictures.
    pub image: Option<String>,
    pub image_text: Option<String>,
    /// Two at most, as Discord shows them.
    pub buttons: Vec<CardButton>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardButton {
    pub label: String,
    pub url: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub path: String,
    pub name: String,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClawdstageError {
    #[error("ClawdStage'de başka bir işlem sürüyor; bitmesini bekle")]
    Busy,
    #[error("ClawdStage kurulu değil")]
    NotInstalled,
    #[error("Önce ClawdStage'in Claude Code'a bağlanmasını onaylaman gerekiyor")]
    NotAgreed,
    #[error("ClawdStage çalışmıyor")]
    NotRunning,
    #[error("İndirilen dosya beklenen ClawdStage değil; kurulmadı. Biraz sonra yeniden dene")]
    DownloadMismatch,
    #[error("Virüsten koruma programı ClawdStage'i engelledi ya da sildi. Klasörüne izin verip yeniden dene")]
    Antivirus,
    #[error("ClawdStage zaten çalışıyor olabilir. Ayrı açtığın ClawdStage'i kapatıp yeniden dene")]
    PortTaken,
    #[error("ClawdStage başlayamadı")]
    StartFailed,
    #[error("ClawdStage {0} saniye içinde hazır olmadı")]
    NotReady(u64),
    #[error("ClawdStage beklenmedik biçimde kapandı")]
    Crashed,
    #[error("ClawdStage yanıt vermiyor")]
    Unreachable,
    #[error("ClawdStage hâlâ kapanıyor; birkaç saniye sonra yeniden dene")]
    StillClosing,
    #[error("ClawdStage'in hook'ları Claude Code ayarlarından çıkarılamadı")]
    HooksLeft,
    #[error("Claude Code bağlantısı değiştirilemedi. Claude Code eski olabilir ya da ayar dosyası okunamıyor")]
    HooksNotChanged,
    #[error("Bağlantı kesildi, ama ClawdStage bunu ayar dosyasına yazamadı")]
    ConsentNotSaved,
    #[error("Bu bir klasör adı ya da tam yol değil")]
    NothingToHide,
    #[error("Discord uygulama kimliği 17-20 rakamdan oluşur")]
    BadApplicationId,
    #[error("Düğme için 2-32 karakterlik bir metin ve https:// ile başlayan, en çok 512 karakterlik, parola içermeyen tam bir adres gerekir")]
    BadButton,
    #[error("ClawdStage bu değişikliği kabul etmedi")]
    Refused,
    #[error("ClawdStage'in bazı dosyaları silinemedi; başka bir program kullanıyor olabilir")]
    FilesLeft,
    #[error("ClawdStage'in yeni sürümü açılamadı; önceki sürüm geri kondu")]
    UpdateFailed,
}

impl ClawdstageError {
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::Busy => ErrorCode::new("clawdstage.busy"),
            Self::NotInstalled => ErrorCode::new("clawdstage.notInstalled"),
            Self::NotAgreed => ErrorCode::new("clawdstage.notAgreed"),
            Self::NotRunning => ErrorCode::new("clawdstage.notRunning"),
            Self::DownloadMismatch => ErrorCode::new("clawdstage.downloadMismatch"),
            Self::Antivirus => ErrorCode::new("clawdstage.antivirus"),
            Self::PortTaken => ErrorCode::new("clawdstage.portTaken"),
            Self::StartFailed => ErrorCode::new("clawdstage.startFailed"),
            Self::NotReady(secs) => ErrorCode::with("clawdstage.notReady", "secs", *secs),
            Self::Crashed => ErrorCode::new("clawdstage.crashed"),
            Self::Unreachable => ErrorCode::new("clawdstage.unreachable"),
            Self::StillClosing => ErrorCode::new("clawdstage.stillClosing"),
            Self::HooksLeft => ErrorCode::new("clawdstage.hooksLeft"),
            Self::HooksNotChanged => ErrorCode::new("clawdstage.hooksNotChanged"),
            Self::ConsentNotSaved => ErrorCode::new("clawdstage.consentNotSaved"),
            Self::NothingToHide => ErrorCode::new("clawdstage.nothingToHide"),
            Self::BadApplicationId => ErrorCode::new("clawdstage.badApplicationId"),
            Self::BadButton => ErrorCode::new("clawdstage.badButton"),
            Self::Refused => ErrorCode::new("clawdstage.refused"),
            Self::FilesLeft => ErrorCode::new("clawdstage.filesLeft"),
            Self::UpdateFailed => ErrorCode::new("clawdstage.updateFailed"),
        }
    }
}

impl From<ClawdstageError> for AppError {
    fn from(err: ClawdstageError) -> Self {
        let (message, code) = (err.to_string(), err.code());
        match err {
            ClawdstageError::Busy | ClawdstageError::StillClosing => Self::ConflictCoded { message, code },
            ClawdstageError::NotInstalled
            | ClawdstageError::NotAgreed
            | ClawdstageError::NotRunning
            | ClawdstageError::NothingToHide
            | ClawdstageError::BadApplicationId
            | ClawdstageError::BadButton => Self::InvalidCoded { message, code },
            _ => Self::RemoteCoded { message, code },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_changes_the_named_settings_only() -> Result<(), serde_json::Error> {
        let changes: CardChanges = serde_json::from_str(r#"{"showFile":true,"activityType":"watching","discordClientId":""}"#)?;
        assert_eq!(serde_json::to_value(&changes)?, serde_json::json!({ "showFile": true, "activityType": "watching", "discordClientId": "" }));
        let back: CardChanges = serde_json::from_str(r#"{"hideIdleMinutes":0}"#)?;
        assert_eq!(serde_json::to_value(&back)?, serde_json::json!({ "hideIdleMinutes": 0 }), "0 is a value, not a gap");
        let button = r#"{"customButton":false,"customButtonLabel":"","customButtonUrl":""}"#;
        assert_eq!(serde_json::to_string(&serde_json::from_str::<CardChanges>(button)?)?, button, "the three together, and \"\" deletes");
        for refused in [r#"{"port":1}"#, r#"{"manageHooks":true}"#, r#"{"stealth":[]}"#, r#"{"language":"tr"}"#] {
            assert!(serde_json::from_str::<CardChanges>(refused).is_err(), "{refused}");
        }
        Ok(())
    }

    #[test]
    fn a_problem_has_a_code_and_its_detail_apart() -> Result<(), serde_json::Error> {
        let json = serde_json::to_value(Problem { detail: Some("I/O error".into()), ..ClawdstageError::NotReady(30).into() })?;
        assert_eq!((&json["code"], &json["params"]["secs"], &json["detail"]), (&"clawdstage.notReady".into(), &30.into(), &"I/O error".into()));
        Ok(())
    }
}
