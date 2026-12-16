//! The three-tier domain list. A name matches an entry when it is the entry or
//! a subdomain of it; one hash lookup per label, however long the lists are.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Built-in entries that belong together; the UI names the group. Each one can
/// be switched off by name (`disabledDefaults` in `config.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultGroup {
    /// A stable identity, never shown.
    pub id: &'static str,
    pub domains: &'static [&'static str],
}

/// Tier 1: never touched, whatever the other tiers say.
pub const DEFAULT_EXCLUDE: &[DefaultGroup] = &[
    DefaultGroup { id: "public", domains: &["gov.tr", "edu.tr", "pol.tr", "tsk.tr", "bel.tr"] },
    DefaultGroup {
        id: "banks",
        domains: &[
            "ziraatbank.com.tr", "isbank.com.tr", "garantibbva.com.tr", "garanti.com.tr", "akbank.com", "akbank.com.tr",
            "yapikredi.com.tr", "halkbank.com.tr", "vakifbank.com.tr", "qnb.com.tr", "qnbfinansbank.com", "denizbank.com",
            "teb.com.tr", "ing.com.tr", "hsbc.com.tr", "kuveytturk.com.tr", "turkiyefinans.com.tr", "albaraka.com.tr",
            "sekerbank.com.tr", "fibabanka.com.tr", "odeabank.com.tr", "alternatifbank.com.tr", "anadolubank.com.tr",
            "burgan.com.tr", "ziraatkatilim.com.tr", "vakifkatilim.com.tr", "emlakkatilim.com.tr", "enpara.com",
            "papara.com", "bkm.com.tr",
        ],
    },
    DefaultGroup {
        id: "games",
        domains: &[
            "steampowered.com", "steamcommunity.com", "epicgames.com", "riotgames.com", "battle.net", "ea.com", "ubisoft.com",
        ],
    },
    // Windows itself, its updates, Defender and the "is there internet?" test.
    DefaultGroup {
        id: "windows",
        domains: &["microsoft.com", "windowsupdate.com", "windows.com", "msftconnecttest.com", "msftncsi.com"],
    },
];

/// Tier 2: always bypassed.
pub const DEFAULT_INCLUDE: &[DefaultGroup] = &[DefaultGroup {
    id: "discord",
    domains: &[
        "discord.com", "discord.gg", "discordapp.com", "discordapp.net", "discord.media", "discordcdn.com",
        "discordstatus.com", "gateway.discord.gg",
    ],
}];
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeMode {
    /// `include` and `auto_learned`.
    #[default]
    ListOnly,
    AllExceptExcluded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Excluded,
    Bypass,
    /// On no list: sent as it is, but watched by the detector.
    Unlisted,
}

#[derive(Debug, Clone, Default)]
pub struct DomainMatcher {
    exclude: HashSet<String>,
    include: HashSet<String>,
    auto_learned: HashSet<String>,
    scope: ScopeMode,
}

impl DomainMatcher {
    /// The user's entries on top of the defaults, without the defaults they
    /// switched off. All of them must already be [`normalize_domain`]d.
    pub fn new(exclude: &[String], include: &[String], disabled_defaults: &[String], scope: ScopeMode) -> Self {
        let with = |defaults: &[DefaultGroup], own: &[String]| {
            let defaults = defaults.iter().flat_map(|group| group.domains).map(|domain| (*domain).to_owned());
            defaults.filter(|domain| !disabled_defaults.contains(domain)).chain(own.iter().cloned()).collect()
        };
        Self {
            exclude: with(DEFAULT_EXCLUDE, exclude),
            include: with(DEFAULT_INCLUDE, include),
            auto_learned: HashSet::new(),
            scope,
        }
    }

    pub fn set_auto_learned(&mut self, domains: impl IntoIterator<Item = String>) {
        self.auto_learned = domains.into_iter().collect();
    }

    pub fn learn(&mut self, domain: String) {
        self.auto_learned.insert(domain);
    }

    pub fn decide(&self, host: &str) -> Decision {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let listed = |list: &HashSet<String>| suffixes(&host).any(|suffix| list.contains(suffix));
        if listed(&self.exclude) {
            Decision::Excluded
        } else if self.scope == ScopeMode::AllExceptExcluded || listed(&self.include) || listed(&self.auto_learned) {
            Decision::Bypass
        } else {
            Decision::Unlisted
        }
    }
}

/// `a.b.c` → `a.b.c`, `b.c`, `c`.
fn suffixes(host: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(host), |rest| rest.split_once('.').map(|(_, parent)| parent))
}

/// The one spelling a domain is stored in: lower case, no `*.`, no outer dots.
/// `None` for anything that is not a domain name with at least two labels
/// (punycode is fine, other scripts are the caller's to convert).
pub fn normalize_domain(input: &str) -> Option<String> {
    let domain = input.trim().to_ascii_lowercase();
    let domain = domain.strip_prefix("*.").unwrap_or(&domain);
    let domain = domain.strip_prefix('.').unwrap_or(domain);
    let domain = domain.strip_suffix('.').unwrap_or(domain);
    let is_label = |label: &str| {
        (1..=63).contains(&label.len())
            && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    };
    let top_level = domain.rsplit('.').next()?;
    let valid = domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(is_label)
        && !top_level.bytes().all(|byte| byte.is_ascii_digit()); // an IPv4 address
    valid.then(|| domain.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(domains: &[&str]) -> Vec<String> {
        domains.iter().map(|domain| (*domain).to_owned()).collect()
    }

    #[test]
    fn the_defaults_bypass_discord_and_nothing_protected() {
        let matcher = DomainMatcher::new(&[], &[], &[], ScopeMode::ListOnly);
        for host in ["gateway.discord.gg", "discord.com", "cdn.DISCORDAPP.com", "discord.com."] {
            assert_eq!(matcher.decide(host), Decision::Bypass, "{host}");
        }
        for host in ["turkiye.gov.tr", "sub.gov.tr", "gov.tr", "steampowered.com", "store.steampowered.com", "www.isbank.com.tr", "wdcp.microsoft.com", "windowsupdate.com"] {
            assert_eq!(matcher.decide(host), Decision::Excluded, "{host}");
        }
        for host in ["notdiscord.com", "discord.com.evil.net", "com", "", "example.org"] {
            assert_eq!(matcher.decide(host), Decision::Unlisted, "{host}");
        }
    }

    #[test]
    fn exclude_beats_include_and_learned_in_both_scopes() {
        for scope in [ScopeMode::ListOnly, ScopeMode::AllExceptExcluded] {
            let mut matcher = DomainMatcher::new(&own(&["example.org"]), &own(&["turkiye.gov.tr", "www.example.org"]), &[], scope);
            matcher.set_auto_learned(own(&["store.steampowered.com", "a.example.org"]));
            for host in ["turkiye.gov.tr", "www.example.org", "store.steampowered.com", "a.example.org"] {
                assert_eq!(matcher.decide(host), Decision::Excluded, "{host}");
            }
        }
    }

    #[test]
    fn the_scope_decides_about_unlisted_names_and_learned_ones_count() {
        let mut matcher = DomainMatcher::new(&[], &[], &[], ScopeMode::ListOnly);
        assert_eq!(matcher.decide("www.blocked.net"), Decision::Unlisted);
        matcher.learn("blocked.net".into());
        assert_eq!(matcher.decide("www.blocked.net"), Decision::Bypass);
        assert_eq!(DomainMatcher::new(&[], &[], &[], ScopeMode::AllExceptExcluded).decide("any.net"), Decision::Bypass);
    }

    #[test]
    fn domains_have_one_spelling_and_everything_else_is_refused() {
        for (input, expected) in [
            (" *.Discord.COM. ", Some("discord.com")),
            (".a.b", Some("a.b")),
            ("xn--trke-1ra7b.com", Some("xn--trke-1ra7b.com")),
            ("com", None),
            ("", None),
            ("a..b", None),
            ("https://a.b/c", None),
            ("a.b:443", None),
            ("türkçe.com", None),
            ("10.0.0.1", None),
        ] {
            assert_eq!(normalize_domain(input).as_deref(), expected, "{input:?}");
        }
        let too_long = format!("{}.com", "a".repeat(64));
        assert_eq!(normalize_domain(&too_long), None);
    }

    #[test]
    fn a_default_can_be_switched_off_by_name_in_either_tier() {
        let off = own(&["steamcommunity.com", "discord.media", "unknown.net"]);
        let matcher = DomainMatcher::new(&[], &[], &off, ScopeMode::ListOnly);
        assert_eq!(matcher.decide("steamcommunity.com"), Decision::Unlisted);
        assert_eq!(matcher.decide("eu.discord.media"), Decision::Unlisted);
        assert_eq!(matcher.decide("steampowered.com"), Decision::Excluded);
        assert_eq!(matcher.decide("discord.com"), Decision::Bypass);
    }

    #[test]
    fn the_default_lists_are_in_normal_form_and_name_nothing_twice() {
        let all: Vec<&str> = DEFAULT_EXCLUDE.iter().chain(DEFAULT_INCLUDE).flat_map(|group| group.domains).copied().collect();
        for domain in &all {
            assert_eq!(normalize_domain(domain).as_deref(), Some(*domain));
            assert_eq!(all.iter().filter(|other| *other == domain).count(), 1, "{domain}");
        }
    }
}
