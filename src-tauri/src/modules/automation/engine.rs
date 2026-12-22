//! Which rules an event fires and what must be undone. Pure: the service
//! turns the steps into torrent commands, `powercfg` calls, notices and logs.
//!
//! A lasting action (downloads, power plan) is *held* by the games that asked
//! for it. The first game applies it; later games only join the hold; it is
//! undone when the last holder closes (or never started). So two games
//! running at once do not restore the power plan when the first one closes.
//! Of the rules one launch fires, the game's own go before those for every game.

use std::collections::{HashMap, HashSet};

use super::game_mode::HOLDER;
use super::model::{Action, Effect, Rule, Trigger};

/// A domain event, as far as automation cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Happened {
    Launched { game_id: String },
    /// The game's session ended. `exited` is false when it never started
    /// (Steam did not open it): holds are released, "game exited" rules do not fire.
    Ended { game_id: String, exited: bool },
    SaveSynced { game_id: String },
    SaveFailed { game_id: String },
    /// The last running download finished; no game is involved.
    DownloadsDone,
}

impl Happened {
    fn game_id(&self) -> Option<&str> {
        match self {
            Self::Launched { game_id } | Self::Ended { game_id, .. } | Self::SaveSynced { game_id } | Self::SaveFailed { game_id } => Some(game_id),
            Self::DownloadsDone => None,
        }
    }

    fn trigger(&self) -> Option<Trigger> {
        match self {
            Self::Launched { .. } => Some(Trigger::GameLaunched),
            Self::Ended { exited: true, .. } => Some(Trigger::GameExited),
            Self::Ended { exited: false, .. } => None,
            Self::SaveSynced { .. } => Some(Trigger::SaveSynced),
            Self::SaveFailed { .. } => Some(Trigger::SaveSyncFailed),
            Self::DownloadsDone => Some(Trigger::AllDownloadsCompleted),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Carry out a lasting action (the first holder of its effect).
    Apply { rule: RuleRef, action: Action },
    /// The last holder closed: undo the effect.
    Revert { effect: Effect },
    Notify { rule: RuleRef },
    /// An action done once, nothing to undo (Cloud Save backup, sleep
    /// countdown, focus mode). `game_id` is the game of the event, if any.
    Run { rule: RuleRef, action: Action, game_id: Option<String> },
    /// The rule fired but had nothing to do (logged).
    Skip { rule: RuleRef, reason: &'static str },
}

/// Which running games hold each lasting effect.
#[derive(Debug, Default)]
pub struct Holds {
    by_effect: HashMap<Effect, HashSet<String>>,
    /// The action that was applied for each held effect.
    in_force: HashMap<Effect, Action>,
    /// The rules whose lasting action is in force right now, per effect.
    rules_by_effect: HashMap<Effect, HashSet<String>>,
}

impl Holds {
    /// The effect could not be applied: nobody holds it, nothing to undo.
    pub fn forget(&mut self, effect: Effect) {
        self.by_effect.remove(&effect);
        self.in_force.remove(&effect);
        self.rules_by_effect.remove(&effect);
    }

    /// Ids of the rules whose lasting action is in force (a game they fired
    /// for is still running), sorted: the "active" badge of the rule list.
    pub fn active_rules(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.rules_by_effect.values().flatten().cloned().collect::<HashSet<_>>().into_iter().collect();
        ids.sort();
        ids
    }

    #[cfg(test)]
    pub fn is_held(&self, effect: Effect) -> bool {
        self.by_effect.get(&effect).is_some_and(|games| !games.is_empty())
    }
}

/// The steps `happened` causes under `rules`, updating the holds. In rule
/// order, but the game's own lasting actions first: they win over a general rule.
pub fn plan(happened: &Happened, rules: &[Rule], holds: &mut Holds) -> Vec<Step> {
    let game = happened.game_id();
    let mut steps = Vec::new();

    if let (Happened::Ended { .. }, Some(game)) = (happened, game) {
        let mut released: Vec<Effect> = holds
            .by_effect
            .iter_mut()
            .filter_map(|(effect, games)| (games.remove(game) && games.is_empty()).then_some(*effect))
            .collect();
        released.sort_by_key(|e| *e as u8);
        holds.by_effect.retain(|_, games| !games.is_empty());
        holds.in_force.retain(|effect, _| holds.by_effect.contains_key(effect));
        holds.rules_by_effect.retain(|effect, _| holds.by_effect.contains_key(effect));
        steps.extend(released.into_iter().map(|effect| Step::Revert { effect }));
    }

    let Some(trigger) = happened.trigger() else { return steps };
    let mut fired: Vec<&Rule> = rules.iter().filter(|r| r.enabled && r.trigger == trigger && r.game_id.as_deref().is_none_or(|g| Some(g) == game)).collect();
    fired.sort_by_key(|r| r.game_id.is_none() || r.action.effect().is_none());
    for rule in fired {
        let rule_ref = RuleRef { id: rule.id.clone(), name: rule.name.clone() };
        match rule.action.effect() {
            None if rule.action == Action::Notify => steps.push(Step::Notify { rule: rule_ref }),
            None => steps.push(Step::Run { rule: rule_ref, action: rule.action.clone(), game_id: game.map(str::to_owned) }),
            Some(_) if trigger != Trigger::GameLaunched => {
                steps.push(Step::Skip { rule: rule_ref, reason: "Bu eylem yalnızca oyun açılınca çalışır" });
            }
            Some(effect) => {
                // A lasting action always has a game (validation ties it to "game launched").
                let game = game.unwrap_or_default();
                let games = holds.by_effect.entry(effect).or_default();
                if games.is_empty() {
                    games.insert(game.to_owned());
                    holds.in_force.insert(effect, rule.action.clone());
                    holds.rules_by_effect.entry(effect).or_default().insert(rule.id.clone());
                    steps.push(Step::Apply { rule: rule_ref, action: rule.action.clone() });
                } else {
                    // Game mode is a holder too (`game_mode::HOLDER`): say so, it is not "another game".
                    let joined = games.insert(game.to_owned());
                    // The rule is in force only if it asks for what was applied.
                    let same = holds.in_force.get(&effect) == Some(&rule.action);
                    let active = holds.rules_by_effect.entry(effect).or_default();
                    if same {
                        active.insert(rule.id.clone());
                    } else {
                        // It may have been in force earlier, with the value it had then.
                        active.remove(&rule.id);
                    }
                    let reason = match (same, game == HOLDER, games.contains(HOLDER), joined) {
                        (true, true, ..) => "Bir kural için zaten etkin; ikisi de bitince geri alınır",
                        (true, false, true, _) => "Oyun modu için zaten etkin",
                        (true, false, false, true) => "Başka bir oyun için zaten etkin",
                        (true, false, false, false) => "Bu oyun için zaten etkin",
                        (false, true, ..) => "Bir kuralın ayarı geçerli",
                        (false, false, true, _) => "Oyun modunun ayarı geçerli",
                        (false, false, false, true) => "Başka bir oyunun ayarı geçerli",
                        (false, false, false, false) => "Bu oyun için başka bir kural geçerli",
                    };
                    steps.push(Step::Skip { rule: rule_ref, reason });
                }
            }
        }
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::automation::model::PowerPlan;

    fn rule(id: &str, trigger: Trigger, game: Option<&str>, action: Action) -> Rule {
        Rule {
            id: id.into(),
            name: id.into(),
            trigger,
            game_id: game.map(str::to_owned),
            game_title: None,
            action,
            enabled: true,
            created_at: 0,
        }
    }

    fn launched(game: &str) -> Happened {
        Happened::Launched { game_id: game.into() }
    }

    fn exited(game: &str) -> Happened {
        Happened::Ended { game_id: game.into(), exited: true }
    }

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

    #[test]
    fn rules_match_their_trigger_and_game_and_only_when_enabled() {
        let mut off = rule("off", Trigger::GameLaunched, None, Action::Notify);
        off.enabled = false;
        let rules = vec![
            rule("any", Trigger::GameLaunched, None, Action::Notify),
            rule("hades", Trigger::GameLaunched, Some("hades"), Action::Notify),
            rule("exit", Trigger::GameExited, None, Action::Notify),
            off,
        ];
        let mut holds = Holds::default();
        assert_eq!(ids(&plan(&launched("hades"), &rules, &mut holds)), ["notify:any", "notify:hades"]);
        assert_eq!(ids(&plan(&launched("celeste"), &rules, &mut holds)), ["notify:any"]);
        assert_eq!(ids(&plan(&exited("celeste"), &rules, &mut holds)), ["notify:exit"]);
        let saved = Happened::SaveSynced { game_id: "hades".into() };
        assert!(plan(&saved, &rules, &mut holds).is_empty());
    }

    #[test]
    fn a_lasting_action_is_undone_when_its_game_closes() {
        let rules = vec![
            rule("pause", Trigger::GameLaunched, None, Action::PauseDownloads),
            rule("power", Trigger::GameLaunched, None, Action::PowerPlan { plan: PowerPlan::HighPerformance }),
        ];
        let mut holds = Holds::default();
        assert_eq!(ids(&plan(&launched("a"), &rules, &mut holds)), ["apply:pause", "apply:power"]);
        assert!(holds.is_held(Effect::PowerPlan));
        assert_eq!(ids(&plan(&exited("a"), &rules, &mut holds)), ["revert:PauseDownloads", "revert:PowerPlan"]);
        assert!(!holds.is_held(Effect::PowerPlan));
        assert!(plan(&exited("a"), &rules, &mut holds).is_empty(), "nothing left to undo");
    }

    #[test]
    fn two_games_share_a_hold_and_the_last_one_to_close_undoes_it() {
        let rules = vec![rule("pause", Trigger::GameLaunched, None, Action::PauseDownloads)];
        let mut holds = Holds::default();
        assert_eq!(ids(&plan(&launched("a"), &rules, &mut holds)), ["apply:pause"]);
        assert_eq!(ids(&plan(&launched("b"), &rules, &mut holds)), ["skip:pause"], "already paused");
        assert!(plan(&exited("a"), &rules, &mut holds).is_empty(), "b still plays");
        assert_eq!(ids(&plan(&exited("b"), &rules, &mut holds)), ["revert:PauseDownloads"]);
    }

    #[test]
    fn a_game_that_never_started_releases_its_holds_without_exit_rules() {
        let rules = vec![
            rule("limit", Trigger::GameLaunched, None, Action::LimitDownloads { kbps: 1024 }),
            rule("bye", Trigger::GameExited, None, Action::Notify),
        ];
        let mut holds = Holds::default();
        plan(&launched("a"), &rules, &mut holds);
        let never = Happened::Ended { game_id: "a".into(), exited: false };
        assert_eq!(ids(&plan(&never, &rules, &mut holds)), ["revert:LimitDownloads"]);
    }

    #[test]
    fn a_failed_apply_is_forgotten() {
        let rules = vec![rule("power", Trigger::GameLaunched, None, Action::PowerPlan { plan: PowerPlan::HighPerformance })];
        let mut holds = Holds::default();
        assert_eq!(ids(&plan(&launched("a"), &rules, &mut holds)), ["apply:power"]);
        holds.forget(Effect::PowerPlan);
        assert!(plan(&exited("a"), &rules, &mut holds).is_empty(), "nothing was applied, nothing to undo");
    }

    /// No rule, no command: nothing is ever asked of the DPI engine on its own.
    #[test]
    fn the_dpi_engine_is_asked_only_by_a_rule_and_for_its_game() {
        let dpi = |profile: &str| Action::NetworkDpiProfile { profile: profile.into() };
        let mut holds = Holds::default();
        assert!(plan(&launched("valorant"), &[], &mut holds).is_empty() && plan(&exited("valorant"), &[], &mut holds).is_empty());

        let rules = vec![rule("stop", Trigger::GameLaunched, Some("valorant"), dpi("stop")), rule("light", Trigger::GameLaunched, None, dpi("turkey_minimal"))];
        assert_eq!(ids(&plan(&launched("valorant"), &rules, &mut holds)), ["apply:stop", "skip:light"], "one of them at a time");
        assert_eq!(ids(&plan(&exited("valorant"), &rules, &mut holds)), ["revert:NetworkDpi"]);
        assert_eq!(ids(&plan(&launched("hades"), &rules, &mut holds)), ["apply:light"]);
    }

    #[test]
    fn a_fan_profile_is_held_by_its_games_like_every_lasting_action() {
        let fans = |profile: &str| Action::FanProfile { profile: profile.into() };
        let rules = vec![rule("loud", Trigger::GameLaunched, None, fans("gaming")), rule("quiet", Trigger::GameLaunched, Some("b"), fans("silent"))];
        let mut holds = Holds::default();
        assert_eq!(ids(&plan(&launched("a"), &rules, &mut holds)), ["apply:loud"]);
        assert_eq!(ids(&plan(&launched("b"), &rules, &mut holds)), ["skip:quiet", "skip:loud"], "the first game's profile stays");
        assert!(plan(&exited("a"), &rules, &mut holds).is_empty());
        assert_eq!(ids(&plan(&exited("b"), &rules, &mut holds)), ["revert:FanProfile"]);
    }

    #[test]
    fn a_games_own_rule_beats_an_older_one_for_every_game() {
        let dpi = |profile: &str| Action::NetworkDpiProfile { profile: profile.into() };
        let rules = vec![
            rule("tell", Trigger::GameLaunched, None, Action::Notify),
            rule("light", Trigger::GameLaunched, None, dpi("turkey_minimal")),
            rule("stop", Trigger::GameLaunched, Some("valorant"), dpi("stop")),
        ];
        let mut holds = Holds::default();
        let steps = plan(&launched("valorant"), &rules, &mut holds);
        assert_eq!(ids(&steps), ["apply:stop", "notify:tell", "skip:light"]);
        assert!(matches!(&steps[2], Step::Skip { reason, .. } if *reason == "Bu oyun için başka bir kural geçerli"));
        assert_eq!(holds.active_rules(), ["stop"], "the rule that lost is not in force");
        assert_eq!(ids(&plan(&exited("valorant"), &rules, &mut holds)), ["revert:NetworkDpi"]);
    }

    #[test]
    fn a_rule_that_asks_for_what_is_already_so_counts_as_in_force_another_value_does_not() {
        let limit = |kbps| Action::LimitDownloads { kbps };
        let rules = vec![
            rule("slow", Trigger::GameLaunched, None, limit(512)),
            rule("slow-too", Trigger::GameLaunched, None, limit(512)),
            rule("fast", Trigger::GameLaunched, None, limit(4096)),
            rule("fast-b", Trigger::GameLaunched, Some("b"), limit(4096)),
        ];
        let mut holds = Holds::default();
        assert_eq!(ids(&plan(&launched("a"), &rules, &mut holds)), ["apply:slow", "skip:slow-too", "skip:fast"]);
        assert_eq!(holds.active_rules(), ["slow", "slow-too"]);
        let steps = plan(&launched("b"), &rules, &mut holds);
        assert!(matches!(&steps[0], Step::Skip { rule, reason } if rule.id == "fast-b" && *reason == "Başka bir oyunun ayarı geçerli"));
        assert_eq!(holds.active_rules(), ["slow", "slow-too"]);
        plan(&exited("a"), &rules, &mut holds);
        plan(&exited("b"), &rules, &mut holds);
        assert_eq!(ids(&plan(&launched("b"), &rules, &mut holds)), ["apply:fast-b", "skip:slow", "skip:slow-too", "skip:fast"]);
        assert_eq!(holds.active_rules(), ["fast", "fast-b"], "what held before is forgotten");
    }

    #[test]
    fn save_events_fire_their_rules() {
        let rules = vec![
            rule("ok", Trigger::SaveSynced, None, Action::Notify),
            rule("fail", Trigger::SaveSyncFailed, Some("a"), Action::Notify),
        ];
        let mut holds = Holds::default();
        assert_eq!(ids(&plan(&Happened::SaveFailed { game_id: "a".into() }, &rules, &mut holds)), ["notify:fail"]);
        assert_eq!(ids(&plan(&Happened::SaveSynced { game_id: "b".into() }, &rules, &mut holds)), ["notify:ok"]);
    }

    #[test]
    fn one_off_actions_run_once_with_their_game() {
        let rules = vec![
            rule("cloud", Trigger::GameExited, None, Action::CloudBackup),
            rule("focus", Trigger::GameLaunched, Some("a"), Action::CloseProcesses { names: vec!["onedrive.exe".into()] }),
        ];
        let mut holds = Holds::default();
        let steps = plan(&launched("a"), &rules, &mut holds);
        assert_eq!(ids(&steps), ["run:focus"]);
        assert!(plan(&launched("b"), &rules, &mut holds).is_empty(), "the focus rule is for game a only");
        let steps = plan(&exited("b"), &rules, &mut holds);
        assert_eq!(ids(&steps), ["run:cloud"]);
        assert!(matches!(&steps[0], Step::Run { game_id: Some(g), .. } if g == "b"), "the backup is for the game that closed");
        assert!(!holds.is_held(Effect::PauseDownloads), "one-off actions hold nothing");
    }

    #[test]
    fn all_downloads_completed_fires_only_download_rules() {
        let rules = vec![
            rule("sleep", Trigger::AllDownloadsCompleted, None, Action::SystemSleep),
            rule("tell", Trigger::AllDownloadsCompleted, None, Action::Notify),
            rule("launch", Trigger::GameLaunched, None, Action::Notify),
        ];
        let mut holds = Holds::default();
        let steps = plan(&Happened::DownloadsDone, &rules, &mut holds);
        assert_eq!(ids(&steps), ["run:sleep", "notify:tell"]);
        assert!(matches!(&steps[0], Step::Run { game_id: None, .. }));
    }

    #[test]
    fn rules_whose_lasting_action_is_in_force_are_listed_until_the_game_closes() {
        let rules = vec![
            rule("pause", Trigger::GameLaunched, None, Action::PauseDownloads),
            rule("power", Trigger::GameLaunched, Some("zzz"), Action::PowerPlan { plan: PowerPlan::HighPerformance }),
        ];
        let mut holds = Holds::default();
        assert!(holds.active_rules().is_empty());
        plan(&launched("a"), &rules, &mut holds);
        assert_eq!(holds.active_rules(), ["pause"], "the power rule belongs to another game");
        plan(&launched("b"), &rules, &mut holds);
        plan(&exited("a"), &rules, &mut holds);
        assert_eq!(holds.active_rules(), ["pause"], "b still holds it");
        plan(&exited("b"), &rules, &mut holds);
        assert!(holds.active_rules().is_empty());
    }
}
