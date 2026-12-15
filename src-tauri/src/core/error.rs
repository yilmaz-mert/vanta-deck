//! The single error type that crosses the IPC seam.
//!
//! Every `#[tauri::command]` returns `AppResult<T>`. On the frontend the
//! error arrives as `{ kind, message }` — mirrored by `IpcErrorKind` in
//! `src/lib/tauri.ts`. Add a variant here (never a bare `String`) when a
//! module introduces a new failure mode callers must distinguish.
//!
//! Messages must never carry secrets: no variant formats an API key or token.

use serde::{Serialize, Serializer, ser::SerializeStruct};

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

    #[error("Image error: {0}")]
    Image(#[from] image::ImageError),

    /// A record or file the caller referenced does not exist.
    #[error("{0} bulunamadı")]
    NotFound(String),

    /// The caller sent something we refuse to act on (bad path, empty title…).
    #[error("{0}")]
    InvalidInput(String),

    /// The action conflicts with current state (e.g. the game is already running).
    #[error("{0}")]
    Conflict(String),

    /// The game needed admin rights and the user declined the Windows UAC
    /// prompt (or it could not be shown). Nothing was started.
    #[error("Yönetici izni verilmedi; oyun başlatılmadı")]
    ElevationCancelled,

    /// A remote service, or an outside program or OS facility the app drives
    /// (the torrent engine, `powercfg`, the disk list), rejected or failed
    /// the request. The message is fixed, user-facing text.
    #[error("{0}")]
    Remote(String),

    /// The stored Google authorisation is gone or was revoked: the user must
    /// connect Google Drive again. Tokens are dropped when this is returned.
    #[error("Google Drive bağlantısı yenilenmeli; lütfen yeniden bağlan")]
    AuthRequired,

    /// Data failed a checksum or structural check (corrupt or tampered
    /// snapshot, a file that changed while it was being read…).
    #[error("{0}")]
    Integrity(String),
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
            Self::InvalidInput(_) => "invalidInput",
            Self::Conflict(_) => "conflict",
            Self::ElevationCancelled => "elevationCancelled",
            Self::Remote(_) => "remote",
            Self::AuthRequired => "authRequired",
            Self::Integrity(_) => "integrity",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("AppError", 2)?;
        s.serialize_field("kind", self.kind())?;
        s.serialize_field("message", &self.to_string())?;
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
        let json = serde_json::to_value(AppError::NotFound("Oyun".into()))?;
        assert_eq!(json["kind"], "notFound");
        assert_eq!(json["message"], "Oyun bulunamadı");
        Ok(())
    }
}
