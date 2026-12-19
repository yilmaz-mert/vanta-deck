//! Types of the automation module, mirrored in `src/lib/tauri.ts`.

use serde::{Deserialize, Serialize};

use vanta_dpi_service::profiles::Profile;
use vanta_hw_service::profiles as fan_profiles;

use super::focus;
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::NetworkDpiCommand;
use crate::core::power::ActivePlan;

/// The domain events a rule can react to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trigger {
    GameLaunched,
    GameExited,
    SaveSynced,
    SaveSyncFailed,
    /// The last running download finished (no game is involved).
    AllDownloadsCompleted,
}

impl Trigger {
    pub const ALL: [Self; 5] = [Self::GameLaunched, Self::GameExited, Self::SaveSynced, Self::SaveSyncFailed, Self::AllDownloadsCompleted];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::GameLaunched => "gameLaunched",
            Self::GameExited => "gameExited",
            Self::SaveSynced => "saveSynced",
            Self::SaveSyncFailed => "saveSyncFailed",
            Self::AllDownloadsCompleted => "allDownloadsCompleted",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == raw)
    }

    /// Whether the trigger belongs to a game (a rule may then be limited to one).
    pub fn has_game(self) -> bool {
        self != Self::AllDownloadsCompleted
    }
}

/// Windows power plans the engine switches between. Only these built-in
/// GUIDs are ever passed to `powercfg`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PowerPlan {
    Balanced,
    HighPerformance,
}

impl PowerPlan {
    pub fn guid(self) -> &'static str {
        match self {
            Self::Balanced => "381b4222-f694-41f0-9685-ff5bb260df2e",
            Self::HighPerformance => "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Balanced => "Dengeli",
            Self::HighPerformance => "Yüksek Performans",
        }
    }
}

/// What a rule does. Torrent and power actions hold while the game runs
/// and are undone when it closes, and so are those of the DPI engine and the
/// fans; `Notify`, `CloudBackup`, `SystemSleep` and `CloseProcesses` happen
/// once, when the rule fires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Action {
    /// Pause every running download; resume those when the game closes.
    PauseDownloads,
    /// A temporary download limit; the saved one returns when the game closes.
    LimitDownloads { kbps: u32 },
    /// Switch the power plan; the previous one returns when the game closes.
    PowerPlan { plan: PowerPlan },
    /// An in-app notification (and a log line).
    Notify,
    /// Back up the game's saves to Google Drive (rule trigger: game exited).
    CloudBackup,
    /// Put the PC to sleep — never at once: a 60 second countdown the user
    /// can cancel comes first (rule trigger: all downloads completed).
    SystemSleep,
    /// Focus mode: close these background programs (`name.exe`) when the game
    /// starts. Critical Windows and anti-cheat programs are refused (`focus`).
    CloseProcesses { names: Vec<String> },
    /// A fan profile (Step 9.2, [`fan_label`]) while the game runs; the user's
    /// own one returns when it closes. Does nothing when the hardware service
    /// is not installed or not running.
    FanProfile { profile: String },
    /// The **network** DPI engine (Step 8.2b): `stop` it while the game runs,
    /// or use another of its ready-made profiles ([`dpi_command`]); undone when
    /// the game closes. Does nothing when the engine is not installed or not
    /// running. Nothing to do with a mouse's dots per inch. Was `dpiProfile`
    /// before Step 8.1; a stored rule of that name still reads.
    #[serde(alias = "dpiProfile")]
    NetworkDpiProfile { profile: String },
}

/// The kind of lasting change an action makes; each is held by the games
/// that asked for it and undone when the last of them closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effect {
    PauseDownloads,
    LimitDownloads,
    PowerPlan,
    NetworkDpi,
    FanProfile,
}

/// What a `networkDpiProfile` action's value asks of the DPI engine: `stop`,
/// or one of its ready-made profiles.
pub fn dpi_command(profile: &str) -> Option<NetworkDpiCommand> {
    if profile == "stop" {
        return Some(NetworkDpiCommand::Stop);
    }
    let profile = serde_json::from_value::<Profile>(serde_json::Value::String(profile.to_owned())).ok()?;
    Profile::READY_MADE.contains(&profile).then_some(NetworkDpiCommand::UseProfile(profile))
}

/// The engine's profiles as the history names them.
pub fn dpi_label(command: NetworkDpiCommand) -> &'static str {
    match command {
        NetworkDpiCommand::UseProfile(Profile::TurkeyBalanced) => "Dengeli",
        NetworkDpiCommand::UseProfile(Profile::TurkeyDisorder) => "Ters Sıra",
        NetworkDpiCommand::UseProfile(Profile::TurkeyFakeTtlLow) => "Düşük TTL",
        NetworkDpiCommand::UseProfile(Profile::TurkeyMinimal) => "Hafif",
        NetworkDpiCommand::UseProfile(Profile::Custom) => "Özel",
        NetworkDpiCommand::Stop => "Durdur",
        NetworkDpiCommand::Restore => "Geri al",
    }
}

/// A ready-made fan profile as the history names it; `None`: there is none
/// of that name.
pub fn fan_label(profile: &str) -> Option<&'static str> {
    match profile {
        fan_profiles::BIOS => Some("BIOS"),
        fan_profiles::SILENT => Some("Sessiz"),
        fan_profiles::BALANCED => Some("Dengeli"),
        fan_profiles::GAMING => Some("Oyun"),
        fan_profiles::MAX => Some("Maksimum"),
        _ => None,
    }
}

impl Action {
    /// `None`: done once when the rule fires, nothing to undo.
    pub fn effect(&self) -> Option<Effect> {
        match self {
            Self::PauseDownloads => Some(Effect::PauseDownloads),
            Self::LimitDownloads { .. } => Some(Effect::LimitDownloads),
            Self::PowerPlan { .. } => Some(Effect::PowerPlan),
            Self::NetworkDpiProfile { .. } => Some(Effect::NetworkDpi),
            Self::FanProfile { .. } => Some(Effect::FanProfile),
            Self::Notify | Self::CloudBackup | Self::SystemSleep | Self::CloseProcesses { .. } => None,
        }
    }
}

pub fn format_rate(kbps: u32) -> String {
    if kbps >= 1024 && kbps.is_multiple_of(1024) { format!("{} MB/sn", kbps / 1024) } else { format!("{kbps} KB/sn") }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub trigger: Trigger,
    /// `None` = any game.
    pub game_id: Option<String>,
    /// The game's current title (joined from `games`), for display.
    pub game_title: Option<String>,
    pub action: Action,
    pub enabled: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleInput {
    pub name: String,
    pub trigger: Trigger,
    pub game_id: Option<String>,
    pub action: Action,
}

/// The ready-made one-click rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Template {
    PauseDownloads,
    HighPerformance,
    LimitDownloads,
    /// One chosen game: downloads pause while it runs.
    CompetitivePause,
    /// One chosen game: downloads are limited to 512 KB/s while it runs.
    CompetitiveLimit,
    /// After a game closes, back its saves up to Google Drive.
    CloudSaveOnExit,
    NotifyWhenDownloadsDone,
    /// Sleep (after a cancellable countdown) once every download finished.
    SleepWhenDownloadsDone,
}

/// Download limit of the competitive template, KiB/s.
pub const COMPETITIVE_LIMIT_KBPS: u32 = 512;

impl Template {
    /// The competitive modes only make sense for one chosen game.
    pub fn needs_game(self) -> bool {
        matches!(self, Self::CompetitivePause | Self::CompetitiveLimit)
    }

    /// Templates the picked game narrows; the others are for any game.
    fn accepts_game(self) -> bool {
        self.needs_game() || self == Self::CloudSaveOnExit
    }

    pub fn input(self, game_id: Option<String>) -> AppResult<RuleInput> {
        let (name, trigger, action) = match self {
            Self::PauseDownloads => ("Oyun Modu: İndirmeleri Duraklat", Trigger::GameLaunched, Action::PauseDownloads),
            Self::HighPerformance => ("Oyun Modu: Yüksek Performans Güç Planı", Trigger::GameLaunched, Action::PowerPlan { plan: PowerPlan::HighPerformance }),
            Self::LimitDownloads => ("Düşük Ping: İndirmeleri 1 MB/sn Sınırla", Trigger::GameLaunched, Action::LimitDownloads { kbps: 1024 }),
            Self::CompetitivePause => ("Rekabetçi Mod: İndirmeleri Duraklat", Trigger::GameLaunched, Action::PauseDownloads),
            Self::CompetitiveLimit => ("Rekabetçi Mod: İndirmeleri Sınırla", Trigger::GameLaunched, Action::LimitDownloads { kbps: COMPETITIVE_LIMIT_KBPS }),
            Self::CloudSaveOnExit => ("Oyun Kapanınca Cloud Save Yedekle", Trigger::GameExited, Action::CloudBackup),
            Self::NotifyWhenDownloadsDone => ("İndirmeler Bitince Bildir", Trigger::AllDownloadsCompleted, Action::Notify),
            Self::SleepWhenDownloadsDone => ("İndirmeler Bitince Sistemi Uyut", Trigger::AllDownloadsCompleted, Action::SystemSleep),
        };
        let game_id = game_id.map(|g| g.trim().to_owned()).filter(|g| !g.is_empty());
        if self.needs_game() && game_id.is_none() {
            return Err(AppError::InvalidInput("Rekabetçi Mod için bir oyun seçin".into()));
        }
        let game_id = if self.accepts_game() { game_id } else { None };
        Ok(RuleInput { name: name.into(), trigger, game_id, action })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Ok,
    Skipped,
    Failed,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "ok" => Self::Ok,
            "skipped" => Self::Skipped,
            _ => Self::Failed,
        }
    }
}

/// One line of the automation history (the last 100 are kept).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: i64,
    pub rule_id: Option<String>,
    pub rule_name: Option<String>,
    /// What happened, e.g. "Oyun açıldı: Hades".
    pub event: String,
    pub outcome: Outcome,
    pub message: String,
    pub at: i64,
}

/// Payload of `vanta://automation-notice`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub title: String,
    pub message: String,
}

/// Payload of `vanta://sleep-countdown`: a countdown to sleep started
/// (`active`) or ended (cancelled, or the PC went to sleep).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepNotice {
    pub active: bool,
    /// Unix seconds at which the PC sleeps unless cancelled.
    pub deadline_at: i64,
    pub total_secs: u32,
    /// `""` when `origin` is `installs`.
    pub rule_name: String,
    pub origin: SleepOrigin,
}

/// Who asked for sleep: a rule, or "Kur ve unut" once every planned
/// install is over (`DomainEvent::SleepRequested`, Step 16.17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SleepOrigin {
    Rule,
    Installs,
}

/// What the engine is doing right now (`automation_status`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    /// The active Windows power plan; `None` when `powercfg` failed.
    pub power_plan: Option<ActivePlan>,
    /// Rules whose lasting action is in force (a game they fired for runs).
    pub active_rule_ids: Vec<String>,
    /// A sleep countdown that is running.
    pub sleep: Option<SleepNotice>,
}

pub const MAX_NAME_CHARS: usize = 60;
pub const MAX_RULES: usize = 50;
/// The temporary download limit, KiB/s.
pub const MIN_LIMIT_KBPS: u32 = 64;
pub const MAX_LIMIT_KBPS: u32 = 1_000_000;

/// A rule the engine can run: a short name, a known action that fits the
/// trigger. Lasting actions (downloads, power plan) need "game launched":
/// they are undone when that game closes.
pub fn validated(input: RuleInput) -> AppResult<RuleInput> {
    let bad = |m: &str| Err(AppError::InvalidInput(m.into()));
    let name = input.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return bad("Kurala bir ad verin");
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(AppError::InvalidInput(format!("Kural adı en fazla {MAX_NAME_CHARS} karakter olabilir")));
    }
    let mut action = input.action;
    match &mut action {
        Action::FanProfile { profile } if fan_label(profile).is_none() => return bad("Bilinmeyen fan profili"),
        Action::NetworkDpiProfile { profile } if dpi_command(profile).is_none() => return bad("Bilinmeyen DPI profili"),
        Action::CloseProcesses { names } => {
            if input.trigger != Trigger::GameLaunched {
                return bad("Odak Modu yalnızca \"Oyun açıldığında\" çalışır");
            }
            *names = focus::validated_names(names)?;
        }
        Action::CloudBackup if input.trigger != Trigger::GameExited => {
            return bad("Cloud Save yedeği yalnızca \"Oyun kapandığında\" çalışır");
        }
        Action::SystemSleep if input.trigger != Trigger::AllDownloadsCompleted => {
            return bad("Sistemi uyutma yalnızca \"Tüm indirmeler bitince\" çalışır");
        }
        Action::LimitDownloads { kbps } if !(MIN_LIMIT_KBPS..=MAX_LIMIT_KBPS).contains(kbps) => {
            return Err(AppError::InvalidInput(format!(
                "Hız sınırı {} ile {} arasında olmalı",
                format_rate(MIN_LIMIT_KBPS),
                format_rate(MAX_LIMIT_KBPS)
            )));
        }
        action if action.effect().is_some() && input.trigger != Trigger::GameLaunched => {
            return bad("İndirme, güç planı, DPI ve fan eylemleri yalnızca \"Oyun açıldığında\" çalışır; oyun kapanınca geri alınır");
        }
        _ => {}
    }
    // "All downloads completed" belongs to no game.
    let game_id = input.game_id.map(|g| g.trim().to_owned()).filter(|g| !g.is_empty() && input.trigger.has_game());
    Ok(RuleInput { name, trigger: input.trigger, game_id, action })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(trigger: Trigger, action: Action) -> RuleInput {
        RuleInput { name: "  Oyun   modu ".into(), trigger, game_id: Some(" ".into()), action }
    }

    #[test]
    fn rules_are_cleaned_and_checked_against_their_trigger() -> AppResult<()> {
        let ok = validated(input(Trigger::GameLaunched, Action::PauseDownloads))?;
        assert_eq!((ok.name.as_str(), ok.game_id), ("Oyun modu", None), "blank game = any game");
        assert!(validated(input(Trigger::SaveSynced, Action::Notify)).is_ok());
        assert!(validated(input(Trigger::GameExited, Action::PauseDownloads)).is_err(), "lasting actions need a launch");
        assert!(validated(input(Trigger::GameLaunched, Action::LimitDownloads { kbps: 10 })).is_err());
        assert!(validated(input(Trigger::GameLaunched, Action::LimitDownloads { kbps: 1024 })).is_ok());
        let fans = |profile: &str| Action::FanProfile { profile: profile.into() };
        for profile in fan_profiles::BUILTIN {
            assert!(validated(input(Trigger::GameLaunched, fans(profile))).is_ok(), "{profile}");
            assert!(validated(input(Trigger::GameExited, fans(profile))).is_err(), "undone when the game closes, so it needs a launch");
        }
        for profile in ["Quiet", "", "Gaming"] {
            assert!(validated(input(Trigger::GameLaunched, fans(profile))).is_err(), "{profile}");
        }
        let dpi = |profile: &str| Action::NetworkDpiProfile { profile: profile.into() };
        for profile in ["stop", "turkey_balanced", "turkey_disorder", "turkey_fake_ttl_low", "turkey_minimal"] {
            assert!(validated(input(Trigger::GameLaunched, dpi(profile))).is_ok(), "{profile}");
            assert!(validated(input(Trigger::GameExited, dpi(profile))).is_err(), "undone when the game closes, so it needs a launch");
        }
        for profile in ["custom", "tr", "", "restore", "Stop"] {
            assert!(validated(input(Trigger::GameLaunched, dpi(profile))).is_err(), "{profile}");
        }
        let blank = RuleInput { name: "   ".into(), ..input(Trigger::GameLaunched, Action::Notify) };
        assert!(validated(blank).is_err());
        Ok(())
    }

    #[test]
    fn templates_are_valid_game_mode_rules() -> AppResult<()> {
        for template in [Template::PauseDownloads, Template::HighPerformance, Template::LimitDownloads] {
            let rule = validated(template.input(None)?)?;
            assert_eq!(rule.trigger, Trigger::GameLaunched);
            assert!(rule.action.effect().is_some());
        }
        assert_eq!(Template::LimitDownloads.input(None)?.action, Action::LimitDownloads { kbps: 1024 });
        Ok(())
    }

    #[test]
    fn competitive_templates_need_a_game_and_are_limited_to_it() -> AppResult<()> {
        for template in [Template::CompetitivePause, Template::CompetitiveLimit] {
            assert!(matches!(template.input(None), Err(AppError::InvalidInput(_))), "no game, no competitive mode");
            assert!(template.input(Some("  ".into())).is_err());
            let rule = validated(template.input(Some("hades".into()))?)?;
            assert_eq!((rule.trigger, rule.game_id.as_deref()), (Trigger::GameLaunched, Some("hades")));
        }
        assert_eq!(Template::CompetitiveLimit.input(Some("g".into()))?.action, Action::LimitDownloads { kbps: COMPETITIVE_LIMIT_KBPS });
        assert_eq!(Template::CompetitivePause.input(Some("g".into()))?.action, Action::PauseDownloads);
        // A game picked for a template for any game is ignored.
        assert_eq!(Template::PauseDownloads.input(Some("g".into()))?.game_id, None);
        Ok(())
    }

    #[test]
    fn the_new_templates_make_valid_rules_with_their_own_triggers() -> AppResult<()> {
        let cloud = validated(Template::CloudSaveOnExit.input(None)?)?;
        assert_eq!((cloud.trigger, cloud.action), (Trigger::GameExited, Action::CloudBackup));
        assert_eq!(validated(Template::CloudSaveOnExit.input(Some("g".into()))?)?.game_id.as_deref(), Some("g"));
        let sleep = validated(Template::SleepWhenDownloadsDone.input(None)?)?;
        assert_eq!((sleep.trigger, sleep.action), (Trigger::AllDownloadsCompleted, Action::SystemSleep));
        let tell = validated(Template::NotifyWhenDownloadsDone.input(None)?)?;
        assert_eq!((tell.trigger, tell.action), (Trigger::AllDownloadsCompleted, Action::Notify));
        Ok(())
    }

    #[test]
    fn one_off_actions_are_tied_to_the_trigger_they_make_sense_for() -> AppResult<()> {
        assert!(validated(input(Trigger::GameExited, Action::CloudBackup)).is_ok());
        assert!(validated(input(Trigger::GameLaunched, Action::CloudBackup)).is_err(), "a backup needs the game closed");
        assert!(validated(input(Trigger::AllDownloadsCompleted, Action::SystemSleep)).is_ok());
        assert!(validated(input(Trigger::GameLaunched, Action::SystemSleep)).is_err(), "never sleep when a game opens");
        assert!(validated(input(Trigger::GameExited, Action::SystemSleep)).is_err());
        let close = Action::CloseProcesses { names: vec![" OneDrive.EXE".into(), "onedrive.exe".into()] };
        let ok = validated(input(Trigger::GameLaunched, close.clone()))?;
        assert_eq!(ok.action, Action::CloseProcesses { names: vec!["onedrive.exe".into()] }, "lowercased and deduplicated");
        assert!(validated(input(Trigger::GameExited, close)).is_err(), "focus mode runs when the game opens");
        let unsafe_close = Action::CloseProcesses { names: vec!["csrss.exe".into()] };
        assert!(validated(input(Trigger::GameLaunched, unsafe_close)).is_err(), "a protected process cannot be saved");
        assert!(validated(input(Trigger::GameLaunched, Action::CloseProcesses { names: vec![] })).is_err());
        // The download trigger belongs to no game.
        let any = validated(input(Trigger::AllDownloadsCompleted, Action::Notify))?;
        assert_eq!(any.game_id, None);
        let mut with_game = input(Trigger::AllDownloadsCompleted, Action::Notify);
        with_game.game_id = Some("g".into());
        assert_eq!(validated(with_game)?.game_id, None);
        Ok(())
    }

    #[test]
    fn actions_serialize_as_tagged_objects() -> Result<(), serde_json::Error> {
        let json = serde_json::to_value(Action::PowerPlan { plan: PowerPlan::HighPerformance })?;
        assert_eq!(json, serde_json::json!({ "kind": "powerPlan", "plan": "highPerformance" }));
        let back: Action = serde_json::from_value(serde_json::json!({ "kind": "limitDownloads", "kbps": 2048 }))?;
        assert_eq!(back, Action::LimitDownloads { kbps: 2048 });
        assert_eq!(Trigger::parse("saveSyncFailed"), Some(Trigger::SaveSyncFailed));
        assert_eq!(Trigger::parse("allDownloadsCompleted"), Some(Trigger::AllDownloadsCompleted));
        let close = serde_json::to_value(Action::CloseProcesses { names: vec!["a.exe".into()] })?;
        assert_eq!(close, serde_json::json!({ "kind": "closeProcesses", "names": ["a.exe"] }));
        assert_eq!(serde_json::to_value(Action::SystemSleep)?, serde_json::json!({ "kind": "systemSleep" }));
        assert_eq!(serde_json::to_value(Action::CloudBackup)?, serde_json::json!({ "kind": "cloudBackup" }));
        let dpi = Action::NetworkDpiProfile { profile: "tr".into() };
        assert_eq!(serde_json::to_value(&dpi)?, serde_json::json!({ "kind": "networkDpiProfile", "profile": "tr" }));
        assert_eq!(serde_json::from_value::<Action>(serde_json::json!({ "kind": "dpiProfile", "profile": "tr" }))?, dpi, "the old name still reads");
        assert_eq!(format_rate(1024), "1 MB/sn");
        Ok(())
    }
}
