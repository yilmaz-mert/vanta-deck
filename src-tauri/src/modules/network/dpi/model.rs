//! Types of the DPI engine's page and their checks. Mirrored in
//! `src/lib/tauri.ts`.

use serde::{Deserialize, Serialize};

use vanta_dpi_service::auto_list::LearnedDomain;
use vanta_dpi_service::domains::{DefaultGroup, ScopeMode};
use vanta_dpi_service::profiles::Profile;

use crate::core::error::{AppError, ErrorCode};
use crate::core::service_status::ServiceStatus;
use crate::core::win_service::ServiceError;

/// The user's choices (one database row).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DpiSettings {
    /// One of the ready-made ones; `custom` is refused.
    pub profile: Profile,
    pub scope_mode: ScopeMode,
    pub auto_learn: bool,
    /// Drop every QUIC handshake, so browsers fall back to TCP.
    pub quic_drop: bool,
    /// The extra help for Discord's voice packets.
    pub discord_udp_voice: bool,
    /// Windows starts the service itself.
    pub start_on_boot: bool,
}

impl Default for DpiSettings {
    fn default() -> Self {
        Self {
            profile: Profile::default(),
            scope_mode: ScopeMode::default(),
            auto_learn: true,
            quic_drop: false,
            discord_udp_voice: false,
            start_on_boot: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tier {
    /// Never touched; beats the other one.
    Exclude,
    /// Always handled.
    Include,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exclude => "exclude",
            Self::Include => "include",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        [Self::Exclude, Self::Include].into_iter().find(|t| t.as_str() == raw)
    }
}

/// `network_set_dpi_domain`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DomainEdit {
    /// An own name onto the list (off the other one).
    Add,
    Remove,
    /// A built-in name on or off.
    Enable,
    Disable,
}

/// `network_manage_auto_learned`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LearnedAction {
    /// Onto the user's `include` list.
    Promote,
    /// Onto the user's `exclude` list: never touched, never learned again.
    Exclude,
    /// Forgotten; it may be learned again.
    Remove,
}

/// A row of `network_dpi_domains`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainRow {
    pub domain: String,
    pub tier: Tier,
    pub builtin: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinDomain {
    pub domain: String,
    pub enabled: bool,
}

/// Built-in names that belong together; the frontend words `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinGroup {
    pub id: String,
    pub domains: Vec<BuiltinDomain>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainList {
    pub builtin: Vec<BuiltinGroup>,
    /// The user's own names, sorted.
    pub own: Vec<String>,
}

impl DomainList {
    pub fn of(tier: Tier, groups: &[DefaultGroup], rows: &[DomainRow]) -> Self {
        let off = |domain: &str| rows.iter().any(|r| r.builtin && !r.enabled && r.domain == domain);
        let builtin = groups
            .iter()
            .map(|group| BuiltinGroup {
                id: group.id.to_owned(),
                domains: group.domains.iter().map(|d| BuiltinDomain { domain: (*d).to_owned(), enabled: !off(d) }).collect(),
            })
            .collect();
        let mut own: Vec<String> = rows.iter().filter(|r| !r.builtin && r.tier == tier).map(|r| r.domain.clone()).collect();
        own.sort_unstable();
        Self { builtin, own }
    }
}

/// What the running service counted since it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DpiCounters {
    /// Unix seconds.
    pub started_at: u64,
    /// Connections whose first packet was changed. Not "sites opened".
    pub handled: u64,
    pub excluded: u64,
    pub learned: u64,
}

/// `network_get_dpi_state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DpiState {
    pub status: ServiceStatus,
    /// The profile in force; `None` when the service does not run. Differs
    /// from the settings while an automation rule asks for another one.
    pub active_profile: Option<Profile>,
    pub counters: Option<DpiCounters>,
    /// What bothers a *running* service (a config it refused…).
    pub warning: Option<ErrorCode>,
    pub settings: DpiSettings,
    /// An automation rule stopped the service or switched its profile.
    pub held_by_rule: bool,
    /// Newest first.
    pub auto_learned: Vec<LearnedDomain>,
    pub include: DomainList,
    pub exclude: DomainList,
    /// Other programs that change the same packets, running now.
    pub conflicting_processes: Vec<String>,
    /// Windows encrypts DNS on every connected adapter. `None`: not known.
    pub doh_active: Option<bool>,
    /// Of the service this Vanta Deck brings.
    pub service_version: &'static str,
    /// The installed service is not that one.
    pub update_available: bool,
    /// One of the three files is gone (often an antivirus).
    pub files_missing: bool,
}

/// `network_uninstall_dpi`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallReport {
    /// Another program still uses the WinDivert driver, so its file stayed.
    pub driver_left: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccessTarget {
    Discord,
    Steam,
}

/// Whether one site answered. Exactly one of the two values is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessResult {
    pub target: AccessTarget,
    pub latency_ms: Option<u32>,
    pub error: Option<ErrorCode>,
}

/// `network_test_dpi_access`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessReport {
    pub results: Vec<AccessResult>,
    /// The service was running during the test.
    pub engine_running: bool,
}

/// One profile's turn in `network_find_best_dpi_profile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileTrial {
    pub profile: Profile,
    /// Empty: the service did not take the profile in time.
    pub results: Vec<AccessResult>,
}

/// `network_find_best_dpi_profile`. Only a suggestion: the profile of before
/// is in force again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSearch {
    pub trials: Vec<ProfileTrial>,
    /// `None`: none of them reached Discord.
    pub best: Option<Profile>,
}

/// Why a DPI action was refused or failed. Coded (`dpi.*`), so the frontend
/// words it; the Turkish text is the fallback.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DpiSetupError {
    #[error("DPI motoru üzerinde başka bir işlem sürüyor; bitmesini bekleyin")]
    Busy,
    #[error("DPI motoru kurulu değil")]
    NotInstalled,
    #[error("DPI motoru çalışmıyor; önce başlatın")]
    NotRunning,
    #[error("vanta-dpi-service.exe bu Vanta Deck kopyasında yok; uygulamayı yeniden kurun")]
    ServiceFileMissing,
    #[error("İndirilen WinDivert arşivi resmi 2.2.2-A sürümüyle uyuşmuyor; kurulmadı")]
    ArchiveMismatch,
    /// Refused, quarantined or deleted by an antivirus.
    #[error("WinDivert dosyaları güvenlik yazılımı tarafından engellendi. %ProgramFiles%\\Vanta Deck\\dpi\\ klasörünü dışlamalara ekleyip yeniden deneyin")]
    Antivirus,
    #[error("Windows kullanıcı kimliği okunamadı")]
    UserUnknown,
    /// The elevated script ended with this exit code.
    #[error("DPI motoru kurulamadı (adım {0})")]
    InstallFailed(i32),
    #[error("DPI motoru tam kaldırılamadı (adım {0})")]
    UninstallFailed(i32),
    #[error("Windows açılışında başlatma ayarı değiştirilemedi (adım {0})")]
    BootNotChanged(i32),
    /// The user's right to start and stop is missing: installing again puts
    /// it back.
    #[error("Bu Windows kullanıcısının DPI servisini denetleme yetkisi yok; Onar ile yeniden kurun")]
    Denied,
    /// A Windows error code.
    #[error("DPI servisi başlatılamadı (Windows hata kodu {0})")]
    StartFailed(i32),
    #[error("DPI servisi durdurulamadı (Windows hata kodu {0})")]
    StopFailed(i32),
    #[error("DPI servisi zamanında yanıt vermedi")]
    Timeout,
    /// The service itself said why (its own `dpi.*` code).
    #[error("{message}")]
    Service { code: String, message: String },
    #[error("Başka bir DPI aracı çalışıyor: {}", .0.join(", "))]
    Conflict(Vec<String>),
    #[error("DPI ayarları servisin klasörüne yazılamadı; Onar ile yeniden kurun")]
    ConfigNotWritten,
    #[error("Öğrenilen adresler dosyası güncellenemedi")]
    ListNotWritten,
    #[error("Geçerli bir alan adı girin (ör. ornek.com)")]
    DomainInvalid,
    #[error("Bu ad zaten hazır listede")]
    DomainBuiltin,
    #[error("Bu ad Hariç tutulanlar listesindeki bir kayıtla korunuyor; önce oradan çıkarın")]
    DomainProtected,
    #[error("En fazla {0} alan adı eklenebilir")]
    DomainLimit(u64),
    #[error("Bilinmeyen DPI profili")]
    ProfileInvalid,
}

impl DpiSetupError {
    pub fn code(&self) -> ErrorCode {
        let number = |code: &i32| u64::from(code.unsigned_abs());
        match self {
            Self::Busy => ErrorCode::new("dpi.busy"),
            Self::NotInstalled => ErrorCode::new("dpi.notInstalled"),
            Self::NotRunning => ErrorCode::new("dpi.notRunning"),
            Self::ServiceFileMissing => ErrorCode::new("dpi.serviceFileMissing"),
            Self::ArchiveMismatch => ErrorCode::new("dpi.archiveMismatch"),
            Self::Antivirus => ErrorCode::new("dpi.antivirus"),
            Self::UserUnknown => ErrorCode::new("dpi.userUnknown"),
            Self::InstallFailed(step) => ErrorCode::with("dpi.installFailed", "step", number(step)),
            Self::UninstallFailed(step) => ErrorCode::with("dpi.uninstallFailed", "step", number(step)),
            Self::BootNotChanged(step) => ErrorCode::with("dpi.bootNotChanged", "step", number(step)),
            Self::Denied => ErrorCode::new("dpi.denied"),
            Self::StartFailed(code) => ErrorCode::with("dpi.startFailed", "code", number(code)),
            Self::StopFailed(code) => ErrorCode::with("dpi.stopFailed", "code", number(code)),
            Self::Timeout => ErrorCode::new("dpi.timeout"),
            Self::Service { code, .. } => ErrorCode::new(code),
            Self::Conflict(names) => ErrorCode::with("dpi.conflict", "count", names.len() as u64),
            Self::ConfigNotWritten => ErrorCode::new("dpi.configNotWritten"),
            Self::ListNotWritten => ErrorCode::new("dpi.listNotWritten"),
            Self::DomainInvalid => ErrorCode::new("dpi.domainInvalid"),
            Self::DomainBuiltin => ErrorCode::new("dpi.domainBuiltin"),
            Self::DomainProtected => ErrorCode::new("dpi.domainProtected"),
            Self::DomainLimit(max) => ErrorCode::with("dpi.domainLimit", "max", *max),
            Self::ProfileInvalid => ErrorCode::new("dpi.profileInvalid"),
        }
    }
}

impl ServiceError for DpiSetupError {
    const NOT_INSTALLED: Self = Self::NotInstalled;
    const DENIED: Self = Self::Denied;
    const ANTIVIRUS: Self = Self::Antivirus;
    const TIMEOUT: Self = Self::Timeout;
    const START_FAILED: fn(i32) -> Self = Self::StartFailed;
    const STOP_FAILED: fn(i32) -> Self = Self::StopFailed;
}

impl From<DpiSetupError> for AppError {
    fn from(err: DpiSetupError) -> Self {
        Self::InvalidCoded { message: err.to_string(), code: err.code() }
    }
}

#[cfg(test)]
mod tests {
    use vanta_dpi_service::domains::{DEFAULT_EXCLUDE, DEFAULT_INCLUDE};

    use super::*;

    #[test]
    fn the_settings_cross_the_seam_under_their_published_names() -> Result<(), serde_json::Error> {
        let expected = serde_json::json!({
            "profile": "turkey_balanced", "scopeMode": "list_only", "autoLearn": true,
            "quicDrop": false, "discordUdpVoice": false, "startOnBoot": false
        });
        assert_eq!(serde_json::to_value(DpiSettings::default())?, expected);
        assert_eq!(serde_json::from_value::<LearnedAction>("promote".into())?, LearnedAction::Promote);
        assert_eq!(serde_json::to_value(AccessTarget::Steam)?, "steam");
        Ok(())
    }

    #[test]
    fn a_list_shows_what_is_built_in_and_what_the_user_changed() {
        let row = |domain: &str, tier, builtin, enabled| DomainRow { domain: domain.into(), tier, builtin, enabled };
        let rows = [
            row("z.example", Tier::Exclude, false, true),
            row("a.example", Tier::Exclude, false, true),
            row("open.example", Tier::Include, false, true),
            row("ea.com", Tier::Exclude, true, false),
        ];
        let exclude = DomainList::of(Tier::Exclude, DEFAULT_EXCLUDE, &rows);
        assert_eq!(exclude.own, ["a.example", "z.example"]);
        let off: Vec<&str> = exclude.builtin.iter().flat_map(|g| &g.domains).filter(|d| !d.enabled).map(|d| d.domain.as_str()).collect();
        assert_eq!(off, ["ea.com"]);
        assert!(exclude.builtin.iter().any(|g| g.id == "windows" && g.domains.len() == 5));
        assert_eq!(DomainList::of(Tier::Include, DEFAULT_INCLUDE, &rows).own, ["open.example"]);
    }

    #[test]
    fn an_error_names_the_other_tool_and_keeps_the_services_own_code() {
        let conflict = DpiSetupError::Conflict(vec!["goodbyedpi".into(), "winws".into()]);
        assert_eq!(conflict.to_string(), "Başka bir DPI aracı çalışıyor: goodbyedpi, winws");
        assert_eq!(conflict.code().params.get("count"), Some(&2));
        assert!(DpiSetupError::Antivirus.to_string().contains(r"%ProgramFiles%\Vanta Deck\dpi\"));
        let own = DpiSetupError::Service { code: "dpi.driverBlocked".into(), message: "x".into() };
        assert_eq!(AppError::from(own).code().map(|c| c.code).as_deref(), Some("dpi.driverBlocked"));
    }
}
