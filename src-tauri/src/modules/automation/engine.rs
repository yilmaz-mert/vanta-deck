//! Which rules an event fires and what must be undone. Pure: the service
//! turns the steps into torrent commands, `powercfg` calls, notices and logs.
//!
//! A lasting action (downloads, power plan) is *held* by the games that asked
//! for it. The first game applies it; later games only join the hold; it is
//! undone when the last holder closes (or never started). So two games
//! running at once do not restore the power plan when the first one closes.

use std::collections::{HashMap, HashSet};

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
}

impl Happened {
    fn game_id(&self) -> &str {
        match self {
            Self::Launched { game_id } | Self::Ended { game_id, .. } | Self::SaveSynced { game_id } | Self::SaveFailed { game_id } => game_id,
        }
    }

    fn trigger(&self) -> Option<Trigger> {
        match self {
            Self::Launched { .. } => Some(Trigger::GameLaunched),
            Self::Ended { exited: true, .. } => Some(Trigger::GameExited),
            Self::Ended { exited: false, .. } => None,
            Self::SaveSynced { .. } => Some(Trigger::SaveSynced),
            Self::SaveFailed { .. } => Some(Trigger::SaveSyncFailed),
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
    /// The rule fired but had nothing to do (logged).
    Skip { rule: RuleRef, reason: &'static str },
}

/// Which running games hold each lasting effect.
#[derive(Debug, Default)]
pub struct Holds {
    by_effect: HashMap<Effect, HashSet<String>>,
}

impl Holds {
    /// The effect could not be applied: nobody holds it, nothing to undo.
    pub fn forget(&mut self, effect: Effect) {
        self.by_effect.remove(&effect);
    }

    #[cfg(test)]
    pub fn is_held(&self, effect: Effect) -> bool {
        self.by_effect.get(&effect).is_some_and(|games| !games.is_empty())
    }
}

/// The steps `happened` causes under `rules` (in rule order), updating the holds.
pub fn plan(happened: &Happened, rules: &[Rule], holds: &mut Holds) -> Vec<Step> {
    let game = happened.game_id();
    let mut steps = Vec::new();

    if let Happened::Ended { .. } = happened {
        let mut released: Vec<Effect> = holds
            .by_effect
            .iter_mut()
            .filter_map(|(effect, games)| (games.remove(game) && games.is_empty()).then_some(*effect))
            .collect();
        released.sort_by_key(|e| *e as u8);
        holds.by_effect.retain(|_, games| !games.is_empty());
        steps.extend(released.into_iter().map(|effect| Step::Revert { effect }));
    }

    let Some(trigger) = happened.trigger() else { return steps };
    for rule in rules.iter().filter(|r| r.enabled && r.trigger == trigger && r.game_id.as_deref().is_none_or(|g| g == game)) {
        let rule_ref = RuleRef { id: rule.id.clone(), name: rule.name.clone() };
        match rule.action.effect() {
            None if rule.action == Action::Notify => steps.push(Step::Notify { rule: rule_ref }),
            None => steps.push(Step::Skip { rule: rule_ref, reason: "Bu eylem Faz 3'te gelecek" }),
            Some(_) if trigger != Trigger::GameLaunched => {
                steps.push(Step::Skip { rule: rule_ref, reason: "Bu eylem yalnızca oyun açılınca çalışır" });
            }
            Some(effect) => {
                let games = holds.by_effect.entry(effect).or_default();
                if games.is_empty() {
                    games.insert(game.to_owned());
                    steps.push(Step::Apply { rule: rule_ref, action: rule.action.clone() });
                } else {
                    let reason = if games.insert(game.to_owned()) { "Başka bir oyun için zaten etkin" } else { "Bu oyun için zaten etkin" };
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
    fn a_failed_apply_is_forgotten_and_phase_three_actions_only_log() {
        let rules = vec![
            rule("power", Trigger::GameLaunched, None, Action::PowerPlan { plan: PowerPlan::HighPerformance }),
            rule("fan", Trigger::GameLaunched, None, Action::FanProfile { profile: "Quiet".into() }),
        ];
        let mut holds = Holds::default();
        assert_eq!(ids(&plan(&launched("a"), &rules, &mut holds)), ["apply:power", "skip:fan"]);
        holds.forget(Effect::PowerPlan);
        assert!(plan(&exited("a"), &rules, &mut holds).is_empty(), "nothing was applied, nothing to undo");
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
}
