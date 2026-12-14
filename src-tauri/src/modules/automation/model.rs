//! Types of the automation module, mirrored in `src/lib/tauri.ts`.

use serde::{Deserialize, Serialize};

use crate::core::error::{AppError, AppResult};

/// The domain events a rule can react to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trigger {
    GameLaunched,
    GameExited,
    SaveSynced,
    SaveSyncFailed,
}

impl Trigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GameLaunched => "gameLaunched",
            Self::GameExited => "gameExited",
            Self::SaveSynced => "saveSynced",
            Self::SaveSyncFailed => "saveSyncFailed",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        [Self::GameLaunched, Self::GameExited, Self::SaveSynced, Self::SaveSyncFailed].into_iter().find(|t| t.as_str() == raw)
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
/// and are undone when it closes; the Phase 3 hardware actions are reserved
/// (the enum is the extension point) and cannot be saved yet.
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
    /// Phase 3 (hardware sidecar): a fan curve profile.
    FanProfile { profile: String },
    /// Phase 3 (privileged service): a mouse DPI profile.
    DpiProfile { profile: String },
}

/// The kind of lasting change an action makes; each is held by the games
/// that asked for it and undone when the last of them closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effect {
    PauseDownloads,
    LimitDownloads,
    PowerPlan,
}

impl Action {
    pub fn effect(&self) -> Option<Effect> {
        match self {
            Self::PauseDownloads => Some(Effect::PauseDownloads),
            Self::LimitDownloads { .. } => Some(Effect::LimitDownloads),
            Self::PowerPlan { .. } => Some(Effect::PowerPlan),
            Self::Notify | Self::FanProfile { .. } | Self::DpiProfile { .. } => None,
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
}

impl Template {
    pub fn input(self) -> RuleInput {
        let (name, action) = match self {
            Self::PauseDownloads => ("Oyun Modu: İndirmeleri Duraklat", Action::PauseDownloads),
            Self::HighPerformance => ("Oyun Modu: Yüksek Performans Güç Planı", Action::PowerPlan { plan: PowerPlan::HighPerformance }),
            Self::LimitDownloads => ("Düşük Ping: İndirmeleri 1 MB/sn Sınırla", Action::LimitDownloads { kbps: 1024 }),
        };
        RuleInput { name: name.into(), trigger: Trigger::GameLaunched, game_id: None, action }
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
    match &input.action {
        Action::FanProfile { .. } | Action::DpiProfile { .. } => {
            return bad("Fan ve DPI profilleri Faz 3'teki donanım servisiyle gelecek");
        }
        Action::LimitDownloads { kbps } if !(MIN_LIMIT_KBPS..=MAX_LIMIT_KBPS).contains(kbps) => {
            return Err(AppError::InvalidInput(format!(
                "Hız sınırı {} ile {} arasında olmalı",
                format_rate(MIN_LIMIT_KBPS),
                format_rate(MAX_LIMIT_KBPS)
            )));
        }
        action if action.effect().is_some() && input.trigger != Trigger::GameLaunched => {
            return bad("İndirme ve güç planı eylemleri yalnızca \"Oyun açıldığında\" çalışır; oyun kapanınca geri alınır");
        }
        _ => {}
    }
    let game_id = input.game_id.map(|g| g.trim().to_owned()).filter(|g| !g.is_empty());
    Ok(RuleInput { name, trigger: input.trigger, game_id, action: input.action })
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
        assert!(validated(input(Trigger::GameLaunched, Action::FanProfile { profile: "Quiet".into() })).is_err(), "Phase 3");
        let blank = RuleInput { name: "   ".into(), ..input(Trigger::GameLaunched, Action::Notify) };
        assert!(validated(blank).is_err());
        Ok(())
    }

    #[test]
    fn templates_are_valid_game_mode_rules() -> AppResult<()> {
        for template in [Template::PauseDownloads, Template::HighPerformance, Template::LimitDownloads] {
            let rule = validated(template.input())?;
            assert_eq!(rule.trigger, Trigger::GameLaunched);
            assert!(rule.action.effect().is_some());
        }
        assert_eq!(Template::LimitDownloads.input().action, Action::LimitDownloads { kbps: 1024 });
        Ok(())
    }

    #[test]
    fn actions_serialize_as_tagged_objects() -> Result<(), serde_json::Error> {
        let json = serde_json::to_value(Action::PowerPlan { plan: PowerPlan::HighPerformance })?;
        assert_eq!(json, serde_json::json!({ "kind": "powerPlan", "plan": "highPerformance" }));
        let back: Action = serde_json::from_value(serde_json::json!({ "kind": "limitDownloads", "kbps": 2048 }))?;
        assert_eq!(back, Action::LimitDownloads { kbps: 2048 });
        assert_eq!(Trigger::parse("saveSyncFailed"), Some(Trigger::SaveSyncFailed));
        assert_eq!(format_rate(1024), "1 MB/sn");
        Ok(())
    }
}
