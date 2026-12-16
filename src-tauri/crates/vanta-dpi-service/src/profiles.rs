//! Ready-made strategies for Turkish ISPs.

use serde::{Deserialize, Serialize};

use crate::strategy::{DiscordUdpVoice, HttpHostMix, Strategy, TlsFake, TlsSplit};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    #[default]
    TurkeyBalanced,
    /// For Superonline / Türk Telekom lines where the default fails.
    TurkeyDisorder,
    TurkeyFakeTtlLow,
    /// For light blocking (TurkNet): nothing but one split.
    TurkeyMinimal,
    /// The config's own `strategy`.
    Custom,
}

impl Profile {
    /// In the order they are tried and shown: the default first.
    pub const READY_MADE: [Self; 4] = [Self::TurkeyBalanced, Self::TurkeyDisorder, Self::TurkeyFakeTtlLow, Self::TurkeyMinimal];

    /// `None` for [`Profile::Custom`].
    pub fn strategy(self) -> Option<Strategy> {
        let split = |split_offset, disorder| Some(TlsSplit { split_offset, disorder });
        let fake = |fake_ttl, bad_checksum| Some(TlsFake { fake_ttl, bad_checksum, delay_ms: 0 });
        match self {
            Self::TurkeyBalanced => Some(Strategy {
                tls_split: split(None, false),
                tls_fake: fake(Some(5), false),
                http: Some(HttpHostMix { mix_host: true, split_offset: Some(2) }),
                ..Default::default()
            }),
            Self::TurkeyDisorder => {
                Some(Strategy { tls_split: split(None, true), tls_fake: fake(None, true), ..Default::default() })
            }
            Self::TurkeyFakeTtlLow => Some(Strategy {
                tls_split: split(Some(2), false),
                tls_fake: fake(Some(3), false),
                discord_udp_voice: Some(DiscordUdpVoice::USUAL),
                ..Default::default()
            }),
            Self::TurkeyMinimal => Some(Strategy { tls_split: split(None, false), ..Default::default() }),
            Self::Custom => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ready_made_profile_is_a_valid_strategy_under_its_published_name() -> Result<(), serde_json::Error> {
        let names = ["turkey_balanced", "turkey_disorder", "turkey_fake_ttl_low", "turkey_minimal"];
        for (name, expected) in names.into_iter().zip(Profile::READY_MADE) {
            let profile: Profile = serde_json::from_value(name.into())?;
            assert_eq!(profile, expected);
            assert_eq!(profile.strategy().map(|strategy| strategy.validate()), Some(Ok(())), "{name}");
        }
        Ok(())
    }
}
