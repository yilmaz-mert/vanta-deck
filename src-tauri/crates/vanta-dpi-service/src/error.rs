//! One error type. `code` is a stable identity the Vanta Deck UI words itself;
//! the message is the Turkish fallback (same contract as the app's
//! `ServiceStatus::Error`).

use std::io;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type DpiResult<T> = Result<T, DpiError>;

#[derive(Debug, Error)]
pub enum DpiError {
    #[error("Yapılandırma geçersiz: {0}")]
    InvalidConfig(String),
    #[error("Yapılandırma okunamadı: {0}")]
    ReadConfig(#[source] io::Error),
    #[error("Otomatik liste okunamadı: {0}")]
    ReadAutoList(String),
    #[error("Otomatik liste yazılamadı: {0}")]
    WriteAutoList(#[source] io::Error),
    #[error("Veri klasörü güvenli değil: {0}")]
    UnsafeDataDir(String),
    #[error("WinDivert dosyası eksik: {0}")]
    DriverMissing(String),
    #[error("WinDivert açılamadı: {0}")]
    DriverOpen(String),
    #[error("WinDivert için yönetici yetkisi gerekiyor")]
    NotElevated,
    /// Deleted, quarantined or refused by an antivirus or Windows' own driver
    /// blocklist; carries the Windows error code.
    #[error("WinDivert güvenlik yazılımı tarafından engellendi ({0})")]
    DriverBlocked(i32),
    #[error("WinDivert sürücüsünün imzası kabul edilmedi")]
    DriverSignature,
    #[error("Başka bir programın farklı sürüm WinDivert sürücüsü yüklü")]
    DriverConflict,
    #[error("Paket yakalama durdu: {0}")]
    CaptureStopped(String),
    #[error("Windows servisi: {0}")]
    Service(String),
}

impl DpiError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidConfig(_) => "dpi.configInvalid",
            Self::ReadConfig(_) => "dpi.configUnreadable",
            Self::ReadAutoList(_) => "dpi.autoListUnreadable",
            Self::WriteAutoList(_) => "dpi.autoListNotSaved",
            Self::UnsafeDataDir(_) => "dpi.dataDirUnsafe",
            Self::DriverMissing(_) => "dpi.driverMissing",
            Self::DriverOpen(_) => "dpi.driverOpenFailed",
            Self::NotElevated => "dpi.notElevated",
            Self::DriverBlocked(_) => "dpi.driverBlocked",
            Self::DriverSignature => "dpi.driverSignature",
            Self::DriverConflict => "dpi.driverConflict",
            Self::CaptureStopped(_) => "dpi.captureStopped",
            Self::Service(_) => "dpi.serviceFailed",
        }
    }

    pub fn report(&self) -> ReportedError {
        ReportedError { code: self.code().to_owned(), message: self.to_string() }
    }
}

/// `lastError` in `status.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportedError {
    pub code: String,
    pub message: String,
}
