//! The one answer every Phase 3 component (DPI engine, fan service…) gives to
//! "what are you doing?". The page, the menu, the tray and automation all
//! read this type, so none of them invents its own idea of "running".
//! Mirrored as `ServiceStatus` in `src/lib/tauri.ts`.

use serde::{Deserialize, Serialize};

/// Serialized as `{ "state": "running" }`; a failure also carries
/// `code` and `message`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ServiceStatus {
    /// Not on this computer: no file, no process, no driver.
    #[default]
    NotInstalled,
    /// Installed and idle.
    Stopped,
    /// Installed, but only an administrator can start it: the user has to
    /// answer a Windows UAC prompt.
    NeedsElevation,
    Running,
    /// Installed and broken. `code` is a stable identity the frontend words;
    /// `message` is the Turkish fallback (as with `core::error::ErrorCode`).
    Error { code: String, message: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_is_a_tagged_object_the_frontend_can_switch_on() -> Result<(), serde_json::Error> {
        let failed = ServiceStatus::Error { code: "service.crashed".into(), message: "Servis durdu".into() };
        for (status, json) in [
            (ServiceStatus::NotInstalled, serde_json::json!({ "state": "notInstalled" })),
            (ServiceStatus::Stopped, serde_json::json!({ "state": "stopped" })),
            (ServiceStatus::NeedsElevation, serde_json::json!({ "state": "needsElevation" })),
            (ServiceStatus::Running, serde_json::json!({ "state": "running" })),
            (failed, serde_json::json!({ "state": "error", "code": "service.crashed", "message": "Servis durdu" })),
        ] {
            assert_eq!(serde_json::to_value(&status)?, json);
            assert_eq!(serde_json::from_value::<ServiceStatus>(json)?, status);
        }
        assert_eq!(ServiceStatus::default(), ServiceStatus::NotInstalled);
        Ok(())
    }
}
