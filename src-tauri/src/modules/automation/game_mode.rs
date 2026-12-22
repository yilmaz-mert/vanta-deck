//! Game mode (Step 16.16): one switch that gives the PC to the game. Pure:
//! the settings, the virtual rules they make, the session's state machine and
//! what became of each part. The service runs the rules through the same
//! `engine::plan` → apply / revert path as the user's own rules.
//!
//! Game mode is one more *holder* of the engine (`HOLDER`, game ids are UUIDs
//! and cannot collide): the first holder of an effect applies it, later ones
//! join, the last one to end undoes it. So a user's rule and game mode never
//! fight: whoever came first wins, and nothing is undone while the other still
//! holds it. Its rules are never stored; its settings are one JSON value in
//! `automation_state` (`SETTINGS_KEY`). "On" is never stored: the app always
//! starts with game mode off.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use vanta_hw_service::profiles as fan_profiles;

use super::model::{Action, Outcome, PowerPlan, Rule, Trigger};
use crate::core::error::{AppError, AppResult};

/// The engine's holder id of game mode.
pub const HOLDER: &str = "game-mode";
/// The history's rule id and name of every game mode line (`automation_logs` has no foreign key).
pub const LOG_ID: &str = "game-mode";
pub const LOG_NAME: &str = "Oyun modu";
/// `automation_state` key of the settings (JSON).
pub const SETTINGS_KEY: &str = "game_mode";
/// Prefix of the virtual rules' ids; `EngineStatus.active_rule_ids` leaves them out.
const RULE_PREFIX: &str = "game-mode:";

/// Fan profiles game mode may ask for: never `bios` (that is "leave the fans alone").
const FAN_CHOICES: [&str; 4] = [fan_profiles::SILENT, fan_profiles::BALANCED, fan_profiles::GAMING, fan_profiles::MAX];

/// What game mode does with the network DPI engine (not a mouse's DPI).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DpiChoice {
    /// The default: Discord voice needs the engine in Türkiye, and it never touches game traffic.
    #[default]
    Leave,
    Stop,
    /// The engine's lightest ready-made profile (`turkey_minimal`).
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GameModeSettings {
    /// Turn on by itself when a game starts (off when the last one ends).
    pub auto_on_launch: bool,
    pub pause_downloads: bool,
    /// The built-in High Performance plan; the one before comes back.
    pub high_performance: bool,
    /// `None` = leave the fans alone.
    pub fan_profile: Option<String>,
    pub dpi: DpiChoice,
}

impl Default for GameModeSettings {
    fn default() -> Self {
        Self { auto_on_launch: false, pause_downloads: true, high_performance: true, fan_profile: Some(fan_profiles::GAMING.to_owned()), dpi: DpiChoice::Leave }
    }
}

/// Settings game mode can run: a known fan profile, never the BIOS one.
pub fn validated(settings: GameModeSettings) -> AppResult<GameModeSettings> {
    if let Some(profile) = &settings.fan_profile
        && !FAN_CHOICES.contains(&profile.as_str())
    {
        return Err(AppError::InvalidInput("Bilinmeyen fan profili".into()));
    }
    Ok(settings)
}

/// The stored settings; `None` = unreadable (the caller logs it and uses the defaults).
pub fn parse_stored(raw: &str) -> Option<GameModeSettings> {
    serde_json::from_str::<GameModeSettings>(raw).ok().and_then(|s| validated(s).ok())
}

/// The parts of the PC game mode changes, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    Downloads,
    Power,
    Fans,
    Dpi,
}

impl Part {
    const ALL: [Self; 4] = [Self::Downloads, Self::Power, Self::Fans, Self::Dpi];

    fn as_str(self) -> &'static str {
        match self {
            Self::Downloads => "downloads",
            Self::Power => "power",
            Self::Fans => "fans",
            Self::Dpi => "dpi",
        }
    }

    fn rule_id(self) -> String {
        format!("{RULE_PREFIX}{}", self.as_str())
    }

    /// The part a virtual rule's id stands for.
    pub fn of_rule(id: &str) -> Option<Self> {
        let name = id.strip_prefix(RULE_PREFIX)?;
        Self::ALL.into_iter().find(|p| p.as_str() == name)
    }
}

/// Whether the id is one of game mode's virtual rules (not a row of the rule list).
pub fn is_virtual(rule_id: &str) -> bool {
    rule_id.starts_with(RULE_PREFIX)
}

/// What became of one part when game mode came on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PartOutcome {
    /// Done (or asked of its module: fans and the DPI engine act only when their service runs).
    Applied,
    /// A rule (or a game) had already done it; it is undone when the last of them ends.
    Shared,
    /// A rule holds it with another value, and that one applies; undone when the last of them ends.
    Overruled,
    /// Not possible on this PC (no High Performance plan); nothing changed, not a failure.
    Skipped,
    Failed,
    /// Set to "Dokunma".
    Untouched,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartResult {
    pub part: Part,
    pub outcome: PartOutcome,
}

/// The virtual rules `settings` make, and the parts that get none (untouched,
/// or the plan this PC lacks). `high_performance_available`: whether Windows
/// has the High Performance plan.
pub fn rules(settings: &GameModeSettings, high_performance_available: bool) -> (Vec<Rule>, Vec<PartResult>) {
    let mut rules = Vec::new();
    let mut left = Vec::new();
    let mut add = |part: Part, action: Option<Action>, outcome_without: PartOutcome| match action {
        Some(action) => rules.push(Rule {
            id: part.rule_id(),
            name: LOG_NAME.into(),
            trigger: Trigger::GameLaunched,
            game_id: None,
            game_title: None,
            action,
            enabled: true,
            created_at: 0,
        }),
        None => left.push(PartResult { part, outcome: outcome_without }),
    };
    add(Part::Downloads, settings.pause_downloads.then_some(Action::PauseDownloads), PartOutcome::Untouched);
    let power = settings.high_performance.then_some(Action::PowerPlan { plan: PowerPlan::HighPerformance });
    let missing = settings.high_performance && !high_performance_available;
    add(Part::Power, power.filter(|_| !missing), if missing { PartOutcome::Skipped } else { PartOutcome::Untouched });
    add(Part::Fans, settings.fan_profile.clone().map(|profile| Action::FanProfile { profile }), PartOutcome::Untouched);
    let dpi = match settings.dpi {
        DpiChoice::Leave => None,
        DpiChoice::Stop => Some("stop"),
        DpiChoice::Light => Some("turkey_minimal"),
    };
    add(Part::Dpi, dpi.map(|profile| Action::NetworkDpiProfile { profile: profile.into() }), PartOutcome::Untouched);
    (rules, left)
}

/// Every part's result, in order: `left` from [`rules`] and the history
/// outcome of each virtual rule's step (an engine `Skip` = another holder had
/// it: with the same value when the rule is among `in_force`).
pub fn results(left: &[PartResult], done: &[(String, Outcome)], in_force: &[String]) -> Vec<PartResult> {
    let mut out: Vec<PartResult> = left.to_vec();
    for (id, outcome) in done {
        let Some(part) = Part::of_rule(id) else { continue };
        let outcome = match outcome {
            Outcome::Ok => PartOutcome::Applied,
            Outcome::Skipped if in_force.contains(id) => PartOutcome::Shared,
            Outcome::Skipped => PartOutcome::Overruled,
            Outcome::Failed => PartOutcome::Failed,
        };
        out.retain(|r| r.part != part);
        out.push(PartResult { part, outcome });
    }
    out.sort_by_key(|r| r.part);
    out
}

/// How a session began.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// The tray, the title bar, the palette or Settings.
    Manual,
    /// A game started while "turn on when a game starts" was set.
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    pub source: Source,
    /// Unix seconds.
    pub since: i64,
}

/// What the service has to do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Start(Source),
    End,
}

/// The session's state machine. The games are the ones seen *launched* in this
/// run of the app; one already running at start-up is never in the set.
#[derive(Debug, Default)]
pub struct GameMode {
    session: Option<Session>,
    running: BTreeSet<String>,
    /// Switched off by hand while games ran: auto does not turn it on again until none runs.
    suppressed: bool,
    results: Vec<PartResult>,
}

impl GameMode {
    /// A game started; `auto_on`: the setting.
    pub fn on_launched(&mut self, game_id: &str, auto_on: bool) -> Option<Change> {
        self.running.insert(game_id.to_owned());
        (self.session.is_none() && auto_on && !self.suppressed).then_some(Change::Start(Source::Auto))
    }

    /// A game's session ended; `exited` is false when it never started.
    /// An auto session ends with the last game; a manual one only with a real
    /// exit (Steam failing to open a game must not drop it).
    pub fn on_ended(&mut self, game_id: &str, exited: bool) -> Option<Change> {
        self.running.remove(game_id);
        let none_left = self.running.is_empty();
        if none_left {
            self.suppressed = false;
        }
        match self.session?.source {
            Source::Auto if none_left => Some(Change::End),
            Source::Manual if exited && none_left => Some(Change::End),
            _ => None,
        }
    }

    /// The user's switch; `None` = already so.
    pub fn turn(&mut self, on: bool) -> Option<Change> {
        match (on, self.session) {
            (true, None) => Some(Change::Start(Source::Manual)),
            (false, Some(_)) => {
                self.suppressed = !self.running.is_empty();
                Some(Change::End)
            }
            _ => None,
        }
    }

    /// The service carried out `Change::Start`.
    pub fn started(&mut self, source: Source, now: i64, results: Vec<PartResult>) {
        self.session = Some(Session { source, since: now });
        self.results = results;
    }

    /// The service carried out `Change::End`.
    pub fn ended(&mut self) {
        self.session = None;
        self.results.clear();
    }

    pub fn view(&self, settings: GameModeSettings, high_performance_available: bool) -> GameModeView {
        GameModeView {
            on: self.session.is_some(),
            source: self.session.map(|s| s.source),
            since: self.session.map(|s| s.since),
            settings,
            parts: self.results.clone(),
            high_performance_available,
        }
    }
}

/// Payload of `automation_game_mode` and `vanta://game-mode`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameModeView {
    pub on: bool,
    pub source: Option<Source>,
    /// Unix seconds it came on.
    pub since: Option<i64>,
    pub settings: GameModeSettings,
    /// What each part did when it came on; empty while off.
    pub parts: Vec<PartResult>,
    /// Whether Windows has the High Performance plan (some laptops hide it).
    pub high_performance_available: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::automation::engine::{self, Happened, Holds, Step};
    use crate::modules::automation::model::Effect;

    fn ids(steps: &[Step]) -> Vec<String> {
        steps
            .iter()
            .map(|s| match s {
                Step::Apply { rule, .. } => format!("apply:{}", rule.id),
                Step::Revert { effect } => format!("revert:{effect:?}"),
                Step::Notify { rule } => format!("notify:{}", rule.id),
                Step::Run { rule, .. } => format!("run:{}", rule.id),
                Step::Skip { rule, .. } => format!("skip:{}", rule.id),
            })
            .collect()
    }

    fn on() -> Happened {
        Happened::Launched { game_id: HOLDER.into() }
    }

    fn off() -> Happened {
        Happened::Ended { game_id: HOLDER.into(), exited: false }
    }

    fn user_rule(id: &str, action: Action) -> Rule {
        Rule { id: id.into(), name: id.into(), trigger: Trigger::GameLaunched, game_id: None, game_title: None, action, enabled: true, created_at: 0 }
    }

    #[test]
    fn settings_default_and_unreadable_or_unknown_values_are_refused() -> AppResult<()> {
        let d = GameModeSettings::default();
        assert_eq!((d.auto_on_launch, d.pause_downloads, d.high_performance, d.fan_profile.as_deref(), d.dpi), (false, true, true, Some("gaming"), DpiChoice::Leave));
        assert_eq!(parse_stored("{}"), Some(GameModeSettings::default()), "missing fields take the defaults");
        assert_eq!(parse_stored("not json"), None);
        assert_eq!(parse_stored(r#"{"fanProfile":"bios"}"#), None, "never the BIOS profile");
        assert_eq!(parse_stored(r#"{"dpi":"turbo"}"#), None);
        let stored = parse_stored(r#"{"autoOnLaunch":true,"fanProfile":null,"dpi":"light"}"#).ok_or_else(|| AppError::InvalidInput("x".into()))?;
        assert_eq!((stored.auto_on_launch, stored.fan_profile, stored.dpi), (true, None, DpiChoice::Light), "null = leave the fans alone");
        for profile in ["silent", "balanced", "gaming", "max"] {
            assert!(validated(GameModeSettings { fan_profile: Some(profile.into()), ..d.clone() }).is_ok(), "{profile}");
        }
        for profile in ["bios", "Gaming", ""] {
            assert!(validated(GameModeSettings { fan_profile: Some(profile.into()), ..d.clone() }).is_err(), "{profile}");
        }
        let json = serde_json::to_value(&d).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        assert_eq!(json, serde_json::json!({ "autoOnLaunch": false, "pauseDownloads": true, "highPerformance": true, "fanProfile": "gaming", "dpi": "leave" }));
        Ok(())
    }

    #[test]
    fn each_setting_makes_its_rule_and_leave_makes_none() {
        let (rules, left) = rules(&GameModeSettings::default(), true);
        let actions: Vec<_> = rules.iter().map(|r| (r.id.as_str(), r.action.clone())).collect();
        assert_eq!(
            actions,
            [
                ("game-mode:downloads", Action::PauseDownloads),
                ("game-mode:power", Action::PowerPlan { plan: PowerPlan::HighPerformance }),
                ("game-mode:fans", Action::FanProfile { profile: "gaming".into() }),
            ]
        );
        assert!(rules.iter().all(|r| r.trigger == Trigger::GameLaunched && r.enabled && r.game_id.is_none()));
        assert_eq!(left, [PartResult { part: Part::Dpi, outcome: PartOutcome::Untouched }], "the DPI engine is left alone by default");

        let stop = GameModeSettings { dpi: DpiChoice::Stop, ..GameModeSettings::default() };
        assert!(rules_of(&stop).contains(&Action::NetworkDpiProfile { profile: "stop".into() }));
        let light = GameModeSettings { dpi: DpiChoice::Light, ..GameModeSettings::default() };
        assert!(rules_of(&light).contains(&Action::NetworkDpiProfile { profile: "turkey_minimal".into() }));
        let none = GameModeSettings { pause_downloads: false, high_performance: false, fan_profile: None, ..GameModeSettings::default() };
        let (rules, left) = super::rules(&none, true);
        assert!(rules.is_empty());
        assert!(left.iter().all(|r| r.outcome == PartOutcome::Untouched) && left.len() == 4);
    }

    fn rules_of(settings: &GameModeSettings) -> Vec<Action> {
        rules(settings, true).0.into_iter().map(|r| r.action).collect()
    }

    #[test]
    fn a_missing_high_performance_plan_is_skipped_not_failed() {
        let (rules, left) = rules(&GameModeSettings::default(), false);
        assert!(rules.iter().all(|r| r.id != "game-mode:power"), "powercfg is never asked for a plan that is not there");
        assert!(left.contains(&PartResult { part: Part::Power, outcome: PartOutcome::Skipped }));
        let untouched = GameModeSettings { high_performance: false, ..GameModeSettings::default() };
        assert!(super::rules(&untouched, false).1.contains(&PartResult { part: Part::Power, outcome: PartOutcome::Untouched }), "not asked for: untouched");
    }

    #[test]
    fn results_come_in_order_from_the_steps() {
        let left = [PartResult { part: Part::Dpi, outcome: PartOutcome::Untouched }, PartResult { part: Part::Power, outcome: PartOutcome::Skipped }];
        let done = [("game-mode:fans".to_owned(), Outcome::Failed), ("game-mode:downloads".to_owned(), Outcome::Skipped), ("rule-x".to_owned(), Outcome::Ok)];
        let out = results(&left, &done, &["game-mode:downloads".to_owned()]);
        let parts: Vec<_> = out.iter().map(|r| (r.part, r.outcome)).collect();
        assert_eq!(
            parts,
            [(Part::Downloads, PartOutcome::Shared), (Part::Power, PartOutcome::Skipped), (Part::Fans, PartOutcome::Failed), (Part::Dpi, PartOutcome::Untouched)]
        );
        assert!(is_virtual("game-mode:power") && !is_virtual("game-mode") && Part::of_rule("game-mode:nope").is_none());
    }

    #[test]
    fn manual_on_stays_until_switched_off_or_the_last_real_exit() {
        let mut gm = GameMode::default();
        assert_eq!(gm.turn(false), None, "already off");
        assert_eq!(gm.turn(true), Some(Change::Start(Source::Manual)));
        gm.started(Source::Manual, 100, vec![]);
        assert_eq!(gm.turn(true), None, "already on");
        assert_eq!(gm.on_launched("a", false), None);
        assert_eq!(gm.on_ended("a", false), None, "Steam failing to open the game does not drop it");
        assert_eq!(gm.on_launched("a", false), None);
        assert_eq!(gm.on_launched("b", false), None);
        assert_eq!(gm.on_ended("a", true), None, "b still runs");
        assert_eq!(gm.on_ended("b", true), Some(Change::End), "the last game closed");
        gm.ended();
        assert!(!gm.view(GameModeSettings::default(), true).on);

        let mut gm = GameMode::default();
        gm.started(Source::Manual, 0, vec![]);
        assert_eq!(gm.on_ended("ran-before-start-up", true), Some(Change::End), "a game seen only exiting still ends it");
        let mut gm = GameMode::default();
        gm.started(Source::Manual, 0, vec![]);
        assert_eq!(gm.turn(false), Some(Change::End));
    }

    #[test]
    fn auto_starts_with_the_first_game_and_ends_with_the_last() {
        let mut gm = GameMode::default();
        assert_eq!(gm.on_launched("a", false), None, "the setting is off by default");
        assert_eq!(gm.on_ended("a", true), None);
        assert_eq!(gm.on_launched("a", true), Some(Change::Start(Source::Auto)));
        gm.started(Source::Auto, 5, vec![PartResult { part: Part::Power, outcome: PartOutcome::Applied }]);
        let view = gm.view(GameModeSettings::default(), true);
        assert_eq!((view.on, view.source, view.since, view.parts.len()), (true, Some(Source::Auto), Some(5), 1));
        assert_eq!(gm.on_launched("b", true), None, "already on");
        assert_eq!(gm.on_ended("a", true), None);
        assert_eq!(gm.on_ended("b", false), Some(Change::End), "never-started counts for auto: no game is left");
        gm.ended();

        // Switched off by hand while a game runs: not again until no game runs.
        assert_eq!(gm.on_launched("c", true), Some(Change::Start(Source::Auto)));
        gm.started(Source::Auto, 9, vec![]);
        assert_eq!(gm.turn(false), Some(Change::End));
        gm.ended();
        assert_eq!(gm.on_launched("d", true), None, "suppressed");
        assert_eq!(gm.on_ended("d", true), None);
        assert_eq!(gm.on_ended("c", true), None);
        assert_eq!(gm.on_launched("e", true), Some(Change::Start(Source::Auto)), "no game ran in between: auto again");
    }

    /// The user's rule fires first on the launch; game mode joins its hold;
    /// switching game mode off while the game runs undoes nothing; the exit does, once.
    #[test]
    fn a_user_rule_first_then_game_mode_joins_and_the_last_holder_undoes() {
        let user = [user_rule("power", Action::PowerPlan { plan: PowerPlan::HighPerformance })];
        let (gm_rules, _) = rules(&GameModeSettings { pause_downloads: false, fan_profile: None, ..GameModeSettings::default() }, true);
        let mut holds = Holds::default();
        let launch = Happened::Launched { game_id: "a".into() };
        assert_eq!(ids(&engine::plan(&launch, &user, &mut holds)), ["apply:power"]);
        let steps = engine::plan(&on(), &gm_rules, &mut holds);
        assert_eq!(ids(&steps), ["skip:game-mode:power"], "the rule got there first");
        assert!(matches!(&steps[0], Step::Skip { reason, .. } if reason.contains("kural")));
        assert!(engine::plan(&off(), &[], &mut holds).is_empty(), "the game still holds it");
        assert!(holds.is_held(Effect::PowerPlan));
        assert_eq!(ids(&engine::plan(&Happened::Ended { game_id: "a".into(), exited: true }, &user, &mut holds)), ["revert:PowerPlan"]);
    }

    /// Two rules of the game came first: one with game mode's own value, one with another.
    #[test]
    fn a_part_is_shared_only_when_the_rule_asks_for_the_same() {
        let user = [user_rule("power", Action::PowerPlan { plan: PowerPlan::HighPerformance }), user_rule("quiet", Action::FanProfile { profile: "silent".into() })];
        let (gm_rules, left) = rules(&GameModeSettings { fan_profile: Some("max".into()), ..GameModeSettings::default() }, true);
        let mut holds = Holds::default();
        engine::plan(&Happened::Launched { game_id: "a".into() }, &user, &mut holds);
        let done: Vec<(String, Outcome)> = engine::plan(&on(), &gm_rules, &mut holds)
            .into_iter()
            .filter_map(|step| match step {
                Step::Apply { rule, .. } => Some((rule.id, Outcome::Ok)),
                Step::Skip { rule, .. } => Some((rule.id, Outcome::Skipped)),
                _ => None,
            })
            .collect();
        let parts: Vec<_> = results(&left, &done, &holds.active_rules()).iter().map(|r| (r.part, r.outcome)).collect();
        assert_eq!(
            parts,
            [(Part::Downloads, PartOutcome::Applied), (Part::Power, PartOutcome::Shared), (Part::Fans, PartOutcome::Overruled), (Part::Dpi, PartOutcome::Untouched)]
        );
    }

    /// Game mode came on before the game: the rule's step is a logged skip and
    /// the plan stays until both are over.
    #[test]
    fn game_mode_first_then_a_rule_of_the_game_skips() {
        let user = [user_rule("quiet", Action::FanProfile { profile: "silent".into() })];
        let (gm_rules, _) = rules(&GameModeSettings::default(), true);
        let mut holds = Holds::default();
        assert_eq!(ids(&engine::plan(&on(), &gm_rules, &mut holds)), ["apply:game-mode:downloads", "apply:game-mode:power", "apply:game-mode:fans"]);
        let steps = engine::plan(&Happened::Launched { game_id: "a".into() }, &user, &mut holds);
        assert_eq!(ids(&steps), ["skip:quiet"]);
        assert!(matches!(&steps[0], Step::Skip { reason, .. } if reason.contains("Oyun modu")));
        assert!(engine::plan(&Happened::Ended { game_id: "a".into(), exited: true }, &user, &mut holds).is_empty(), "game mode still holds the fans");
        assert_eq!(ids(&engine::plan(&off(), &[], &mut holds)), ["revert:PauseDownloads", "revert:PowerPlan", "revert:FanProfile"]);
        assert!(holds.active_rules().is_empty());
    }

    #[test]
    fn game_mode_changed_and_turned_on_again_during_a_game_does_not_count_as_shared() {
        let user = [user_rule("quiet", Action::FanProfile { profile: "silent".into() })];
        let fans = |profile: &str| rules(&GameModeSettings { fan_profile: Some(profile.into()), ..GameModeSettings::default() }, true);
        let mut holds = Holds::default();
        engine::plan(&on(), &fans("max").0, &mut holds);
        engine::plan(&Happened::Launched { game_id: "a".into() }, &user, &mut holds);
        engine::plan(&off(), &[], &mut holds);
        let (again, left) = fans("balanced");
        engine::plan(&on(), &again, &mut holds);
        let done = [(Part::Fans.rule_id(), Outcome::Skipped)];
        let fans_now = results(&left, &done, &holds.active_rules()).into_iter().find(|r| r.part == Part::Fans);
        assert_eq!(fans_now.map(|r| r.outcome), Some(PartOutcome::Overruled), "the game still holds what was set first");
    }

    #[test]
    fn a_failed_part_is_forgotten_and_not_undone() {
        let (gm_rules, _) = rules(&GameModeSettings::default(), true);
        let mut holds = Holds::default();
        engine::plan(&on(), &gm_rules, &mut holds);
        holds.forget(Effect::PowerPlan);
        assert_eq!(ids(&engine::plan(&off(), &[], &mut holds)), ["revert:PauseDownloads", "revert:FanProfile"]);
    }

    #[test]
    fn the_virtual_rules_are_not_rows_of_the_rule_list() {
        let (gm_rules, _) = rules(&GameModeSettings::default(), true);
        let mut holds = Holds::default();
        engine::plan(&Happened::Launched { game_id: "a".into() }, &[user_rule("pause", Action::PauseDownloads)], &mut holds);
        engine::plan(&on(), &gm_rules, &mut holds);
        let visible: Vec<String> = holds.active_rules().into_iter().filter(|id| !is_virtual(id)).collect();
        assert_eq!(visible, ["pause"]);
    }
}
