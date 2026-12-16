//! `auto-learned.json`: the names the detector found. The file is the truth:
//! Vanta Deck removes a name by removing it here, and the service follows.

use serde::{Deserialize, Serialize};

use crate::detector::{BlockSign, Detected};
use crate::domains::normalize_domain;

pub const MAX_LEARNED: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnedDomain {
    pub domain: String,
    /// Unix seconds.
    pub learned_at: u64,
    pub reason: BlockSign,
}

/// Oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoList {
    pub domains: Vec<LearnedDomain>,
}

impl AutoList {
    /// Entries that are not domain names are skipped: at worst a name is
    /// learned again.
    pub fn parse(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let mut list: Self = serde_json::from_slice(bytes)?;
        list.domains.retain(|entry| normalize_domain(&entry.domain).as_ref() == Some(&entry.domain));
        list.trim();
        Ok(list)
    }

    pub fn add(&mut self, detected: &Detected, learned_at: u64) {
        if self.domains.iter().any(|entry| entry.domain == detected.domain) {
            return;
        }
        self.domains.push(LearnedDomain { domain: detected.domain.clone(), learned_at, reason: detected.sign });
        self.trim();
    }

    fn trim(&mut self) {
        let excess = self.domains.len().saturating_sub(MAX_LEARNED);
        self.domains.drain(..excess);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detected(domain: &str) -> Detected {
        Detected { domain: domain.into(), sign: BlockSign::TcpReset }
    }

    #[test]
    fn it_keeps_the_newest_five_hundred_without_repeats() {
        let mut list = AutoList::default();
        for i in 0..600 {
            list.add(&detected(&format!("{i}.net")), i);
            list.add(&detected(&format!("{i}.net")), i);
        }
        assert_eq!(list.domains.len(), MAX_LEARNED);
        assert_eq!(list.domains.first().map(|entry| entry.domain.as_str()), Some("100.net"));
    }

    #[test]
    fn it_survives_the_file_and_skips_what_is_not_a_domain() -> Result<(), serde_json::Error> {
        let mut list = AutoList::default();
        list.add(&detected("blocked.net"), 7);
        let json = serde_json::to_string(&list)?;
        assert_eq!(json, r#"{"domains":[{"domain":"blocked.net","learnedAt":7,"reason":"tcp_reset"}]}"#);
        assert_eq!(AutoList::parse(json.as_bytes())?, list);
        let odd = json.replace("blocked.net", "not a domain");
        assert!(AutoList::parse(odd.as_bytes())?.domains.is_empty());
        assert!(AutoList::parse(b"{").is_err());
        Ok(())
    }
}
