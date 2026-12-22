//! One error type. `code` is a stable identity the Vanta Deck UI words itself;
//! the message is the Turkish fallback (same contract as the app's
//! `ServiceStatus::Error`).

use std::io;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type HwResult<T> = Result<T, HwError>;

#[derive(Debug, Error)]
pub enum HwError {
    #[error("Yapılandırma geçersiz: {0}")]
    InvalidConfig(String),
    #[error("Yapılandırma okunamadı: {0}")]
    ReadConfig(#[source] io::Error),
    #[error("{0} yazılamadı: {1}")]
    WriteFile(&'static str, #[source] io::Error),
    #[error("İstek anlaşılamadı: {0}")]
    BadRequest(String),
    #[error("Böyle bir fan yok: {0}")]
    UnknownFan(String),
    #[error("Böyle bir profil yok: {0}")]
    UnknownProfile(String),
    #[error("Bu fan yalnızca okunabilir: {0}")]
    ReadOnlyFan(String),
    #[error("Başka bir fan işlemi sürüyor")]
    Busy,
    #[error("Sıcaklık kalibrasyon için yüksek")]
    TooHot,

    /// Fans of the motherboard need it; everything else works without.
    #[error("PawnIO sürücüsü kurulu değil: anakart fanları ve CPU sıcaklığı okunamaz")]
    DriverMissing,
    #[error("PawnIO için yönetici yetkisi gerekiyor")]
    NotElevated,
    #[error("PawnIO açılamadı: {0}")]
    DriverOpen(String),
    #[error("PawnIO modülü eksik: {0}")]
    ModuleMissing(String),
    #[error("PawnIO modülü beklenen dosya değil: {0}")]
    ModuleHash(String),
    /// The driver checks its modules' signature; an old driver may also not
    /// know a new module.
    #[error("PawnIO {0} modülünü kabul etmedi: {1}")]
    ModuleRejected(String, String),
    #[error("Donanıma erişilemedi: {0}")]
    Driver(String),
    /// Another monitoring program holds the bus.
    #[error("Donanım veri yolu meşgul: başka bir izleme programı kullanıyor")]
    BusBusy,

    #[error("Anakartta tanınan bir fan denetleyicisi bulunamadı")]
    NoController,
    #[error("Fan denetleyicisi yanıt vermiyor: {0}")]
    Controller(String),
    #[error("BIOS yedeği bu anakartın değil")]
    ForeignBackup,
    /// The backup is older than this version, which knows more sockets.
    #[error("{0}: bu soketin BIOS yedeği yok; bilgisayar yeniden başlayınca yönetilebilir")]
    NoBackup(String),
    /// A warning: what was saved as the BIOS's may be another program's.
    #[error("Fanlar devralınırken zaten sabit hızdaydı; başka bir fan programı ayarlamış olabilir")]
    AlreadyFixed,

    #[error("Windows servisi: {0}")]
    Service(String),
    #[error("Servis kanalı açılamadı: {0}")]
    Pipe(String),
}

impl HwError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidConfig(_) => "hardware.configInvalid",
            Self::ReadConfig(_) => "hardware.configUnreadable",
            Self::WriteFile(..) => "hardware.fileNotSaved",
            Self::BadRequest(_) => "hardware.badRequest",
            Self::UnknownFan(_) => "hardware.unknownFan",
            Self::UnknownProfile(_) => "hardware.unknownProfile",
            Self::ReadOnlyFan(_) => "hardware.readOnlyFan",
            Self::Busy => "hardware.busy",
            Self::TooHot => "hardware.tooHot",
            Self::DriverMissing => "hardware.driverMissing",
            Self::NotElevated => "hardware.notElevated",
            Self::DriverOpen(_) => "hardware.driverOpenFailed",
            Self::ModuleMissing(_) => "hardware.moduleMissing",
            Self::ModuleHash(_) => "hardware.moduleHash",
            Self::ModuleRejected(..) => "hardware.moduleRejected",
            Self::Driver(_) => "hardware.driverFailed",
            Self::BusBusy => "hardware.busBusy",
            Self::NoController => "hardware.noController",
            Self::Controller(_) => "hardware.controllerFailed",
            Self::ForeignBackup => "hardware.foreignBackup",
            Self::NoBackup(_) => "hardware.noBackup",
            Self::AlreadyFixed => "hardware.alreadyFixed",
            Self::Service(_) => "hardware.serviceFailed",
            Self::Pipe(_) => "hardware.pipeFailed",
        }
    }

    pub fn report(&self) -> ReportedError {
        ReportedError { code: self.code().to_owned(), message: self.to_string() }
    }
}

/// An error or warning as it travels over the pipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportedError {
    pub code: String,
    pub message: String,
}
