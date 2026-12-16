//! `config.json`: written by Vanta Deck, read by the service.

use serde::{Deserialize, Serialize};

use crate::domains::{DomainMatcher, ScopeMode, normalize_domain};
use crate::error::{DpiError, DpiResult};
use crate::profiles::Profile;
use crate::strategy::{DiscordUdpVoice, QuicDropMode, Strategy};

const VERSION: u32 = 1;
const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_LIST_ENTRIES: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Config {
    pub version: u32,
    pub profile: Profile,
    /// Only with `profile: "custom"`.
    pub strategy: Option<Strategy>,
    /// Overrides the profile's choice.
    pub quic_drop_mode: Option<QuicDropMode>,
    /// Overrides the profile's choice: `true` gives a profile without the
    /// technique the usual values, `false` takes it away.
    pub discord_udp_voice: Option<bool>,
    pub scope_mode: ScopeMode,
    pub auto_learn: bool,
    /// On top of the built-in lists.
    pub exclude: Vec<String>,
    pub include: Vec<String>,
    /// Built-in entries (of either list) the user switched off.
    pub disabled_defaults: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: VERSION,
            profile: Profile::default(),
            strategy: None,
            quic_drop_mode: None,
            discord_udp_voice: None,
            scope_mode: ScopeMode::default(),
            auto_learn: true,
            exclude: Vec::new(),
            include: Vec::new(),
            disabled_defaults: Vec::new(),
        }
    }
}

/// A checked config, as the engine uses it.
#[derive(Debug, Clone)]
pub struct Policy {
    pub strategy: Strategy,
    pub matcher: DomainMatcher,
    pub auto_learn: bool,
}

impl Config {
    pub fn parse(bytes: &[u8]) -> DpiResult<Self> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(DpiError::InvalidConfig("dosya 1 MB'tan büyük".into()));
        }
        // Windows editors and PowerShell put a BOM in front.
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let config: Self = serde_json::from_slice(bytes).map_err(|err| DpiError::InvalidConfig(err.to_string()))?;
        if config.version != VERSION {
            return Err(DpiError::InvalidConfig(format!("desteklenmeyen sürüm: {}", config.version)));
        }
        Ok(config)
    }

    pub fn policy(&self) -> DpiResult<Policy> {
        let mut strategy = match (self.profile.strategy(), &self.strategy) {
            (Some(strategy), None) => strategy,
            (None, Some(strategy)) => strategy.clone(),
            (Some(_), Some(_)) => {
                return Err(DpiError::InvalidConfig("strategy yalnızca profile \"custom\" iken yazılır".into()));
            }
            (None, None) => return Err(DpiError::InvalidConfig("profile \"custom\" için strategy gerekli".into())),
        };
        strategy.quic_drop_mode = self.quic_drop_mode.unwrap_or(strategy.quic_drop_mode);
        strategy.discord_udp_voice = match self.discord_udp_voice {
            Some(true) => strategy.discord_udp_voice.or(Some(DiscordUdpVoice::USUAL)),
            Some(false) => None,
            None => strategy.discord_udp_voice,
        };
        strategy.validate().map_err(DpiError::InvalidConfig)?;
        let exclude = normalized("exclude", &self.exclude)?;
        let include = normalized("include", &self.include)?;
        let disabled = normalized("disabledDefaults", &self.disabled_defaults)?;
        Ok(Policy {
            strategy,
            matcher: DomainMatcher::new(&exclude, &include, &disabled, self.scope_mode),
            auto_learn: self.auto_learn,
        })
    }
}

/// One bad entry refuses the whole config: silently skipping a name the user
/// excluded would touch exactly the traffic they protected.
fn normalized(list: &str, domains: &[String]) -> DpiResult<Vec<String>> {
    if domains.len() > MAX_LIST_ENTRIES {
        return Err(DpiError::InvalidConfig(format!("{list}: en fazla {MAX_LIST_ENTRIES} alan adı")));
    }
    domains
        .iter()
        .map(|domain| {
            normalize_domain(domain)
                .ok_or_else(|| DpiError::InvalidConfig(format!("{list}: geçersiz alan adı \"{domain}\"")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domains::Decision;

    fn policy(json: &str) -> DpiResult<Policy> {
        Config::parse(json.as_bytes())?.policy()
    }

    #[test]
    fn an_empty_object_is_the_default_config() -> DpiResult<()> {
        assert_eq!(Config::parse(b"\xEF\xBB\xBF{}")?, Config::default());
        let policy = policy("{}")?;
        assert_eq!(Some(policy.strategy), Profile::TurkeyBalanced.strategy());
        assert!(policy.auto_learn);
        Ok(())
    }

    #[test]
    fn every_field_is_read_under_its_published_name() -> DpiResult<()> {
        let policy = policy(
            r#"{ "version": 1, "profile": "custom", "scopeMode": "list_only", "autoLearn": false,
                 "quicDropMode": "all_443", "exclude": ["*.Kept.example"], "include": ["open.example"],
                 "strategy": { "tlsSplit": { "splitOffset": 2, "disorder": true },
                               "tlsFake": { "fakeTtl": 4, "badChecksum": true, "delayMs": 1 },
                               "http": { "mixHost": true, "splitOffset": 2 },
                               "discordUdpVoice": { "fakeTtl": 3, "repeats": 2 } } }"#,
        )?;
        assert_eq!(policy.strategy.quic_drop_mode, QuicDropMode::All443);
        assert_eq!(policy.strategy.tls_split.and_then(|split| split.split_offset), Some(2));
        assert_eq!(policy.matcher.decide("a.kept.example"), Decision::Excluded);
        assert_eq!(policy.matcher.decide("open.example"), Decision::Bypass);
        assert!(!policy.auto_learn);
        Ok(())
    }

    #[test]
    fn discord_voice_and_the_defaults_can_be_overridden() -> DpiResult<()> {
        let voice = |json: &str| Ok::<_, DpiError>(policy(json)?.strategy.discord_udp_voice);
        assert_eq!(voice("{}")?, None);
        assert_eq!(voice(r#"{ "discordUdpVoice": true }"#)?, Some(DiscordUdpVoice::USUAL));
        let low = r#"{ "profile": "turkey_fake_ttl_low", "discordUdpVoice": false }"#;
        assert_eq!(voice(low)?, None);
        assert!(voice(&low.replace("false", "true"))?.is_some() && voice(&low.replace("false", "null"))?.is_some());

        let policy = policy(r#"{ "disabledDefaults": ["ea.com"] }"#)?;
        assert_eq!(policy.matcher.decide("www.ea.com"), Decision::Unlisted);
        assert_eq!(policy.matcher.decide("ubisoft.com"), Decision::Excluded);
        Ok(())
    }

    #[test]
    fn mistakes_are_refused_not_guessed_at() {
        for json in [
            "",
            r#"{ "version": 2 }"#,
            r#"{ "profile": "turkey_turbo" }"#,
            r#"{ "autolearn": true }"#,
            r#"{ "profile": "custom" }"#,
            r#"{ "strategy": {} }"#,
            r#"{ "exclude": ["gov tr"] }"#,
            r#"{ "include": ["10.0.0.1"] }"#,
            r#"{ "quicDropMode": "games" }"#,
            r#"{ "discordUdpVoice": "on" }"#,
            r#"{ "disabledDefaults": ["gov tr"] }"#,
            r#"{ "profile": "custom", "strategy": { "tlsFake": {} } }"#,
            r#"{ "profile": "custom", "strategy": { "tlsFake": { "fakeTtl": 64 } } }"#,
            r#"{ "profile": "custom", "strategy": { "tlsSplit": { "splitOffset": 0 } } }"#,
        ] {
            assert!(matches!(policy(json), Err(DpiError::InvalidConfig(_))), "{json}");
        }
    }
}
