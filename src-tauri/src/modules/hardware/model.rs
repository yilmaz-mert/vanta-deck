//! What crosses the seam to the page, and everything that can go wrong. What
//! was measured keeps the service's own types (`vanta_hw_service::model`).

use std::collections::BTreeMap;

use serde::Serialize;

use vanta_hw_service::config::{CurvePoint, FanSettings};
use vanta_hw_service::engine::EngineStatus;
use vanta_hw_service::engine::calibration::Calibration;
use vanta_hw_service::error::{HwError, ReportedError};
use vanta_hw_service::model::{DriverStatus, FanId, Readings};

use crate::core::error::{AppError, ErrorCode};
use crate::core::service_status::ServiceStatus;
use crate::core::win_service::ServiceError;

/// `hardware_get_state`: what changes when somebody changes it. What is
/// measured comes as [`Telemetry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareState {
    pub status: ServiceStatus,
    /// The one the user chose.
    pub active_profile: String,
    /// The one an automation rule uses instead right now.
    pub held_profile: Option<String>,
    pub profiles: Vec<FanProfile>,
    /// What the user said about fans, in their order; the others keep the
    /// chip's name and come last.
    pub fans: Vec<FanLabel>,
    /// Windows starts the service itself. Windows keeps this, not the database.
    pub start_on_boot: bool,
    /// A program file is gone: an antivirus, or a hand.
    pub files_missing: bool,
    /// Of the service this app brings.
    pub service_version: &'static str,
    /// Another build of it is installed.
    pub update_available: bool,
    /// The installed PawnIO driver's version. Shared with other programs.
    pub pawnio_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FanProfile {
    pub id: String,
    pub name: String,
    /// Fans set differently from the rest.
    pub fans: BTreeMap<FanId, FanSettings>,
    /// Every other fan.
    pub others: FanSettings,
    /// The last curve of a fan that has a fixed speed now, so that going back
    /// to a curve brings it along. Never reaches the service.
    pub curves: BTreeMap<FanId, Vec<CurvePoint>>,
}

/// What one save changes in a profile; `None`: that fan follows the profile's
/// other fans again. All of it is saved, or none.
pub type FanChanges = BTreeMap<FanId, Option<FanSettings>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FanLabel {
    pub fan_id: FanId,
    pub name: Option<String>,
    pub hidden: bool,
    /// Its place in the list; `None`: after the placed ones.
    pub position: Option<u32>,
    /// Must never stand still, e.g. a pump (`repo::config_of`).
    pub protected: bool,
}

/// One second of measurements. Flows through a `watch` channel, never the
/// event bus, and is never written to the disk.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Telemetry {
    /// Only ever grows; the page asks for "another one than this".
    pub seq: u64,
    pub readings: Readings,
    pub volumes: Vec<Volume>,
    /// `None`: measured by the app itself, without the service.
    pub service: Option<LiveService>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveService {
    pub profile: String,
    pub engine: EngineStatus,
    pub driver: DriverStatus,
    pub calibrations: BTreeMap<FanId, Calibration>,
    /// Why fans are the BIOS's although the profile says otherwise.
    pub control_error: Option<ReportedError>,
}

/// A drive letter and what is left on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    pub mount: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallReport {
    /// PawnIO stayed: other programs use it too.
    pub pawnio_left: bool,
    /// A killed service left fans at its own speed: the BIOS takes them back
    /// when the computer restarts.
    pub restart_needed: bool,
}

/// Coded (`hardware.*`), so the frontend words it; the Turkish text is the
/// fallback. The service's own errors pass through with their own codes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HardwareError {
    #[error("Donanım servisi üzerinde başka bir işlem sürüyor; bitmesini bekleyin")]
    SetupBusy,
    #[error("Donanım servisi kurulu değil")]
    NotInstalled,
    #[error("Donanım servisi çalışmıyor; önce başlatın")]
    NotRunning,
    #[error("vanta-hw-service.exe bu Vanta Deck kopyasında yok; uygulamayı yeniden kurun")]
    ServiceFileMissing,
    #[error("İndirilen PawnIO dosyası resmi sürümle uyuşmuyor; kurulmadı")]
    DownloadMismatch,
    /// Refused, quarantined or deleted by an antivirus.
    #[error("Servis dosyaları güvenlik yazılımı tarafından engellendi. %ProgramFiles%\\Vanta Deck\\hardware\\ klasörünü dışlamalara ekleyip yeniden deneyin")]
    Antivirus,
    #[error("Windows kullanıcı kimliği okunamadı")]
    UserUnknown,
    #[error("PawnIO sürücüsü kurulamadı")]
    PawnIoFailed,
    /// The elevated script ended with this exit code.
    #[error("Donanım servisi kurulamadı (adım {0})")]
    InstallFailed(i32),
    #[error("Donanım servisi tam kaldırılamadı (adım {0})")]
    UninstallFailed(i32),
    #[error("Windows açılışında başlatma ayarı değiştirilemedi (adım {0})")]
    BootNotChanged(i32),
    /// The user's right to start and stop is missing: installing again puts
    /// it back.
    #[error("Bu Windows kullanıcısının donanım servisini denetleme yetkisi yok; Onar ile yeniden kurun")]
    Denied,
    /// A Windows error code.
    #[error("Donanım servisi başlatılamadı (Windows hata kodu {0})")]
    StartFailed(i32),
    #[error("Donanım servisi durdurulamadı (Windows hata kodu {0})")]
    StopFailed(i32),
    #[error("Donanım servisi zamanında yanıt vermedi")]
    Timeout,
    #[error("Donanım servisine bağlanılamadı")]
    Unreachable,
    /// The service itself said why (its own `hardware.*` code).
    #[error("{message}")]
    Service { code: String, message: String },
    #[error("Fan ayarları servisin klasörüne yazılamadı; Onar ile yeniden kurun")]
    ConfigNotWritten,
    #[error("Anakart profili değiştirilemez; başka bir profil seçin")]
    ProfileFixed,
    #[error("Fan adı en fazla {0} karakter olabilir")]
    NameTooLong(u64),
}

impl HardwareError {
    pub fn code(&self) -> ErrorCode {
        let number = |code: &i32| u64::from(code.unsigned_abs());
        match self {
            Self::SetupBusy => ErrorCode::new("hardware.setupBusy"),
            Self::NotInstalled => ErrorCode::new("hardware.notInstalled"),
            Self::NotRunning => ErrorCode::new("hardware.notRunning"),
            Self::ServiceFileMissing => ErrorCode::new("hardware.serviceFileMissing"),
            Self::DownloadMismatch => ErrorCode::new("hardware.downloadMismatch"),
            Self::Antivirus => ErrorCode::new("hardware.antivirus"),
            Self::UserUnknown => ErrorCode::new("hardware.userUnknown"),
            Self::PawnIoFailed => ErrorCode::new("hardware.pawnioFailed"),
            Self::InstallFailed(step) => ErrorCode::with("hardware.installFailed", "step", number(step)),
            Self::UninstallFailed(step) => ErrorCode::with("hardware.uninstallFailed", "step", number(step)),
            Self::BootNotChanged(step) => ErrorCode::with("hardware.bootNotChanged", "step", number(step)),
            Self::Denied => ErrorCode::new("hardware.denied"),
            Self::StartFailed(code) => ErrorCode::with("hardware.startFailed", "code", number(code)),
            Self::StopFailed(code) => ErrorCode::with("hardware.stopFailed", "code", number(code)),
            Self::Timeout => ErrorCode::new("hardware.timeout"),
            Self::Unreachable => ErrorCode::new("hardware.unreachable"),
            Self::Service { code, .. } => ErrorCode::new(code),
            Self::ConfigNotWritten => ErrorCode::new("hardware.configNotWritten"),
            Self::ProfileFixed => ErrorCode::new("hardware.profileFixed"),
            Self::NameTooLong(max) => ErrorCode::with("hardware.nameTooLong", "max", *max),
        }
    }
}

impl From<ReportedError> for HardwareError {
    fn from(err: ReportedError) -> Self {
        Self::Service { code: err.code, message: err.message }
    }
}

/// The service's library, used on this side of the pipe.
impl From<HwError> for HardwareError {
    fn from(err: HwError) -> Self {
        err.report().into()
    }
}

impl ServiceError for HardwareError {
    const NOT_INSTALLED: Self = Self::NotInstalled;
    const DENIED: Self = Self::Denied;
    const ANTIVIRUS: Self = Self::Antivirus;
    const TIMEOUT: Self = Self::Timeout;
    const START_FAILED: fn(i32) -> Self = Self::StartFailed;
    const STOP_FAILED: fn(i32) -> Self = Self::StopFailed;
}

impl From<HardwareError> for AppError {
    fn from(err: HardwareError) -> Self {
        Self::InvalidCoded { message: err.to_string(), code: err.code() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measurements_cross_the_seam_under_their_published_names() -> Result<(), serde_json::Error> {
        let live = LiveService { profile: "gaming".into(), engine: EngineStatus::default(), driver: DriverStatus::default(), calibrations: BTreeMap::new(), control_error: None };
        let telemetry = Telemetry {
            seq: 7,
            readings: Readings::default(),
            volumes: vec![Volume { mount: "C:\\".into(), total_bytes: 10, free_bytes: 4 }],
            service: Some(live),
        };
        let json = serde_json::to_value(&telemetry)?;
        assert_eq!((&json["seq"], &json["volumes"][0]["freeBytes"]), (&7.into(), &4.into()));
        assert_eq!((&json["service"]["profile"], &json["service"]["engine"]["boostSecsLeft"]), (&"gaming".into(), &0.into()));
        assert!(json["service"]["controlError"].is_null() && json["readings"]["cpu"]["tempC"].is_null(), "unknown is null, never zero");
        Ok(())
    }

    #[test]
    fn the_services_own_code_passes_through() {
        let own = HardwareError::from(HwError::BusBusy);
        assert_eq!(AppError::from(own).code().map(|c| c.code).as_deref(), Some("hardware.busBusy"));
        assert_eq!(HardwareError::StartFailed(1053).code().params.get("code"), Some(&1053));
    }
}
