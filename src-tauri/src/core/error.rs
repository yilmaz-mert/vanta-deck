//! The single error type that crosses the IPC seam.
//!
//! Every `#[tauri::command]` returns `AppResult<T>`. On the frontend the
//! error arrives as `{ kind, message }` — mirrored by `IpcErrorKind` in
//! `src/lib/tauri.ts`. Add a variant here (never a bare `String`) when a
//! module introduces a new failure mode callers must distinguish.
//!
//! Some failures also carry an [`ErrorCode`] (`{ kind, message, code,
//! params }`): a stable code with numeric values that the frontend words in
//! the interface language (`src/lib/error-text.ts`). `message` stays the
//! Turkish fallback, so a reader that ignores `code` still works.
//!
//! Messages must never carry secrets: no variant formats an API key or token.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, Serializer, ser::SerializeStruct};

use super::net::NetError;

/// A failure the frontend words itself: a stable `code` (`net.status`,
/// `verify.cancelled`…) and its numeric values (`{ "status": 403 }`).
/// Mirrored by `ErrorCode` in `src/lib/tauri.ts`; codes are identities —
/// never rename one that has shipped (stored in `catalog_sources`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorCode {
    pub code: String,
    #[serde(default)]
    pub params: BTreeMap<String, u64>,
}

impl ErrorCode {
    pub fn new(code: &str) -> Self {
        Self { code: code.to_owned(), params: BTreeMap::new() }
    }

    pub fn with(code: &str, name: &str, value: u64) -> Self {
        let mut coded = Self::new(code);
        coded.params.insert(name.to_owned(), value);
        coded
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Tauri error: {0}")]
    Tauri(#[from] tauri::Error),

    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("Credential store error: {0}")]
    Secret(#[from] keyring::Error),

    #[error("Network error: {0}")]
    Http(#[from] reqwest::Error),

    /// A request through `core::net` (or the catalog's browser window)
    /// failed. Serialized with kind `remote` and its [`ErrorCode`].
    #[error("{0}")]
    Net(#[from] NetError),

    #[error("Image error: {0}")]
    Image(#[from] image::ImageError),

    /// A record or file the caller referenced does not exist.
    #[error("{0} bulunamadı")]
    NotFound(String),

    /// The caller sent something we refuse to act on (bad path, empty title…).
    #[error("{0}")]
    InvalidInput(String),

    /// Like `InvalidInput` (same kind) with a code the frontend words itself.
    #[error("{message}")]
    InvalidCoded { message: String, code: ErrorCode },

    /// The action conflicts with current state (e.g. the game is already running).
    #[error("{0}")]
    Conflict(String),

    /// Like `Conflict` (same kind) with a code the frontend words itself.
    #[error("{message}")]
    ConflictCoded { message: String, code: ErrorCode },

    /// Something needed admin rights (a game, an installer, a Windows
    /// setting) and the user declined the Windows UAC prompt, or it could not
    /// be shown. Nothing was started or changed.
    #[error("Yönetici izni verilmedi; işlem yapılmadı")]
    ElevationCancelled,

    /// The user stopped it. An outcome, not a failure: nothing records or
    /// announces it as one.
    #[error("İşlem iptal edildi")]
    Cancelled,

    /// A remote service, or an outside program or OS facility the app drives
    /// (the torrent engine, `powercfg`, the disk list), rejected or failed
    /// the request. The message is fixed, user-facing text.
    #[error("{0}")]
    Remote(String),

    /// Like `Remote` (same kind) with a code the frontend words itself.
    #[error("{message}")]
    RemoteCoded { message: String, code: ErrorCode },

    /// The stored Google authorisation is gone or was revoked: the user must
    /// connect Google Drive again. Tokens are dropped when this is returned.
    #[error("Google Drive bağlantısı yenilenmeli; lütfen yeniden bağlan")]
    AuthRequired,

    /// This build carries no Google client (a local one) and the user stored
    /// none, so the stored authorisation cannot be renewed here. It is still
    /// good: nothing of the connection is dropped. Code `cloud.clientMissing`.
    #[error("Bu derlemede Google istemcisi yok; Google Drive'a ulaşılamıyor. Bağlantın silinmedi")]
    GoogleClientMissing,

    /// Data failed a checksum or structural check (corrupt or tampered
    /// snapshot, a file that changed while it was being read…).
    #[error("{0}")]
    Integrity(String),

    /// A restore stopped after the files it was about to overwrite had been
    /// saved. The text says why, what became of the saves and where that
    /// local backup is.
    #[error("{0}")]
    RestoreFailed(String),

    /// A magnet's metadata did not arrive from the swarm in time. Kind
    /// `remote`, code `torrent.metadataTimeout { secs }`.
    #[error("Meta veri {secs} saniyede alınamadı; şu an paylaşan kimse olmayabilir")]
    MetadataTimeout { secs: u64 },
}

impl AppError {
    /// Stable, machine-readable discriminant for the frontend.
    fn kind(&self) -> &'static str {
        match self {
            Self::Io(_) => "io",
            Self::Tauri(_) => "tauri",
            Self::Db(_) => "db",
            Self::Secret(_) => "secret",
            Self::Http(_) => "http",
            Self::Image(_) => "image",
            Self::NotFound(_) => "notFound",
            Self::InvalidInput(_) | Self::InvalidCoded { .. } => "invalidInput",
            Self::Conflict(_) | Self::ConflictCoded { .. } => "conflict",
            Self::ElevationCancelled => "elevationCancelled",
            Self::Cancelled => "cancelled",
            Self::Remote(_) | Self::RemoteCoded { .. } | Self::Net(_) | Self::MetadataTimeout { .. } => "remote",
            Self::AuthRequired => "authRequired",
            Self::GoogleClientMissing => "googleClientMissing",
            Self::Integrity(_) => "integrity",
            Self::RestoreFailed(_) => "restoreFailed",
        }
    }

    /// The code the frontend translates, for the failures that have one.
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            Self::Net(err) => Some(err.code()),
            Self::InvalidCoded { code, .. } | Self::ConflictCoded { code, .. } | Self::RemoteCoded { code, .. } => Some(code.clone()),
            Self::MetadataTimeout { secs } => Some(ErrorCode::with("torrent.metadataTimeout", "secs", *secs)),
            Self::GoogleClientMissing => Some(ErrorCode::new("cloud.clientMissing")),
            _ => None,
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let coded = self.code();
        let mut s = serializer.serialize_struct("AppError", 4)?;
        s.serialize_field("kind", self.kind())?;
        s.serialize_field("message", &self.to_string())?;
        match &coded {
            Some(coded) => {
                s.serialize_field("code", &coded.code)?;
                s.serialize_field("params", &coded.params)?;
            }
            None => {
                s.skip_field("code")?;
                s.skip_field("params")?;
            }
        }
        s.end()
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_kind_and_message() -> Result<(), serde_json::Error> {
        let err = AppError::Io(std::io::Error::other("disk gone"));
        let json = serde_json::to_value(&err)?;
        assert_eq!(json["kind"], "io");
        assert_eq!(json["message"], "I/O error: disk gone");
        Ok(())
    }

    #[test]
    fn domain_variants_use_camel_case_kinds() -> Result<(), serde_json::Error> {
        let json = serde_json::to_value(AppError::ElevationCancelled)?;
        assert_eq!(json["kind"], "elevationCancelled");
        assert_eq!(serde_json::to_value(AppError::Cancelled)?["kind"], "cancelled");
        let json = serde_json::to_value(AppError::RestoreFailed("Yedek: C:\\b.tar.zst".into()))?;
        assert_eq!((&json["kind"], &json["message"]), (&"restoreFailed".into(), &"Yedek: C:\\b.tar.zst".into()));
        let json = serde_json::to_value(AppError::NotFound("Oyun".into()))?;
        assert_eq!(json["kind"], "notFound");
        assert_eq!(json["message"], "Oyun bulunamadı");
        assert!(json.get("code").is_none(), "no code on uncoded errors");
        Ok(())
    }

    #[test]
    fn coded_errors_keep_the_remote_kind_and_add_code_and_params() -> Result<(), serde_json::Error> {
        let json = serde_json::to_value(AppError::from(NetError::Status(403)))?;
        assert_eq!(json["kind"], "remote", "the existing contract stays");
        assert_eq!(json["message"], "Sunucu 403 yanıtı verdi");
        assert_eq!(json["code"], "net.status");
        assert_eq!(json["params"]["status"], 403);
        let json = serde_json::to_value(AppError::MetadataTimeout { secs: 25 })?;
        assert_eq!(json["kind"], "remote");
        assert_eq!(json["code"], "torrent.metadataTimeout");
        assert_eq!(json["params"]["secs"], 25);
        assert_eq!(json["message"], "Meta veri 25 saniyede alınamadı; şu an paylaşan kimse olmayabilir");
        Ok(())
    }

    #[test]
    fn a_coded_refusal_keeps_the_invalid_input_kind() -> Result<(), serde_json::Error> {
        let err = AppError::InvalidCoded { message: "Not çok uzun".into(), code: ErrorCode::with("notes.tooLong", "max", 10_000) };
        let json = serde_json::to_value(err)?;
        assert_eq!((&json["kind"], &json["message"]), (&"invalidInput".into(), &"Not çok uzun".into()));
        assert_eq!((&json["code"], &json["params"]["max"]), (&"notes.tooLong".into(), &10_000.into()));
        let json = serde_json::to_value(AppError::ConflictCoded { message: "Bekleyen yok".into(), code: ErrorCode::new("cloud.consentNotWaiting") })?;
        assert_eq!((&json["kind"], &json["code"]), (&"conflict".into(), &"cloud.consentNotWaiting".into()));
        let json = serde_json::to_value(AppError::RemoteCoded { message: "İzin verilmedi".into(), code: ErrorCode::new("cloud.consentRefused") })?;
        assert_eq!((&json["kind"], &json["code"]), (&"remote".into(), &"cloud.consentRefused".into()));
        Ok(())
    }

    #[test]
    fn an_error_code_round_trips_through_json() -> Result<(), serde_json::Error> {
        let coded = ErrorCode::with("net.status", "status", 404);
        let back: ErrorCode = serde_json::from_str(&serde_json::to_string(&coded)?)?;
        assert_eq!(back, coded);
        let bare: ErrorCode = serde_json::from_str(r#"{"code":"net.connect"}"#)?;
        assert!(bare.params.is_empty());
        Ok(())
    }
}
