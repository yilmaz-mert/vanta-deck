//! The user's Torznab address, normalized, and the request URLs built on it. Pure.
//!
//! Prowlarr shows `http://host:9696/<id>/`, Jackett
//! `http://host:9117/api/v2.0/indexers/all/results/torznab/`; both answer at
//! `<that>/api`. The API key is never kept in the address: a pasted
//! `?apikey=` is dropped and the key comes from Credential Manager.

use reqwest::Url;

use crate::core::error::{AppError, AppResult};
use crate::core::net::Origin;

/// Results asked for per search.
pub const SEARCH_LIMIT: u32 = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    api: Url,
    origin: Origin,
}

impl Endpoint {
    pub fn parse(raw: &str) -> AppResult<Self> {
        let mut api = Url::parse(raw.trim())
            .map_err(|_| AppError::InvalidInput("Geçerli bir Torznab adresi girin (ör. http://localhost:9696/1/)".into()))?;
        let origin = Origin::of(&api)?;
        api.set_query(None);
        api.set_fragment(None);
        let path = api.path().trim_end_matches('/').to_owned();
        if !path.ends_with("/api") {
            api.set_path(&format!("{path}/api"));
        }
        Ok(Self { api, origin })
    }

    pub fn as_str(&self) -> &str {
        self.api.as_str()
    }

    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    /// `t=caps`: the server's name and categories.
    pub fn caps(&self, key: &str) -> Url {
        self.with(&[("t", "caps")], key)
    }

    /// `t=search` for `query`, optionally only in `categories`.
    pub fn search(&self, key: &str, query: &str, categories: &[u32]) -> Url {
        let cat = categories.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let limit = SEARCH_LIMIT.to_string();
        let mut pairs = vec![("t", "search"), ("q", query), ("limit", limit.as_str())];
        if !cat.is_empty() {
            pairs.push(("cat", cat.as_str()));
        }
        self.with(&pairs, key)
    }

    fn with(&self, pairs: &[(&str, &str)], key: &str) -> Url {
        let mut url = self.api.clone();
        url.query_pairs_mut().extend_pairs(pairs).append_pair("apikey", key);
        url
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prowlarr_and_jackett_addresses_end_at_api() -> AppResult<()> {
        for (raw, api) in [
            ("http://localhost:9696/1/", "http://localhost:9696/1/api"),
            ("  http://localhost:9696/1  ", "http://localhost:9696/1/api"),
            ("http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/", "http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/api"),
            ("http://192.168.1.5:9696/3/api", "http://192.168.1.5:9696/3/api"),
            ("https://idx.example.com", "https://idx.example.com/api"),
        ] {
            assert_eq!(Endpoint::parse(raw)?.as_str(), api, "{raw}");
        }
        Ok(())
    }

    #[test]
    fn a_pasted_key_is_dropped_and_bad_addresses_are_refused() -> AppResult<()> {
        let endpoint = Endpoint::parse("http://localhost:9696/1/api?t=search&apikey=SECRET#top")?;
        assert!(!endpoint.as_str().contains("SECRET") && !endpoint.as_str().contains('#'));
        for bad in ["localhost:9696", "ftp://127.0.0.1/", "http://u:p@127.0.0.1/", "http://8.8.8.8:9696/", "not a url"] {
            assert!(Endpoint::parse(bad).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn requests_carry_the_query_the_categories_and_the_key() -> AppResult<()> {
        let endpoint = Endpoint::parse("http://localhost:9696/1/")?;
        assert_eq!(endpoint.caps("k1").as_str(), "http://localhost:9696/1/api?t=caps&apikey=k1");
        let search = endpoint.search("k1", "half life & co", &[2000, 4050]);
        assert_eq!(search.as_str(), "http://localhost:9696/1/api?t=search&q=half+life+%26+co&limit=100&cat=2000%2C4050&apikey=k1");
        assert!(!endpoint.search("k", "x", &[]).as_str().contains("cat="), "no category = everything");
        Ok(())
    }
}
