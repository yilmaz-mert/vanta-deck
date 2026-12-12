//! The single error type that crosses the IPC seam.
//!
//! Every `#[tauri::command]` returns `AppResult<T>`. On the frontend the
//! error arrives as `{ kind, message }` — mirrored by `IpcError` in
//! `src/lib/tauri.ts`. Add a variant here (never a bare `String`) when a
//! module introduces a new failure mode callers must distinguish.

use serde::{Serialize, Serializer, ser::SerializeStruct};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Tauri error: {0}")]
    Tauri(#[from] tauri::Error),
}

impl AppError {
    /// Stable, machine-readable discriminant for the frontend.
    fn kind(&self) -> &'static str {
        match self {
            Self::Io(_) => "io",
            Self::Tauri(_) => "tauri",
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
}
