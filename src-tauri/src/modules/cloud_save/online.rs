//! Which games keep no save on this computer, so cloud save can leave them out.
//!
//! # Interface
//! - [`is_known_online`] — a short built-in list of online-only games.
//! - [`is_online_only`] — what Steam's store categories say about an app.
//! - [`StoreCategories`] is the network seam: [`SteamStore`] in the app.

use std::time::Duration;

use serde_json::Value;

use crate::core::error::{AppError, AppResult};
use crate::core::title::normalize_title;

const KNOWN_ONLINE: &[&str] = &[
    "League of Legends",
    "Teamfight Tactics",
    "Valorant",
    "Counter-Strike 2",
    "Dota 2",
    "Apex Legends",
    "Fortnite",
    "Overwatch 2",
    "World of Warcraft",
    "Tom Clancy's Rainbow Six Siege",
    "Tom Clancy's Rainbow Six Siege X",
    "Rainbow Six Siege",
    "Rainbow Six Siege X",
    "Helldivers 2",
    "PUBG: Battlegrounds",
    "PUBG",
    "Destiny 2",
    "Rocket League",
    "Warframe",
    "Escape from Tarkov",
];

/// Steam store category ids.
const MULTI_PLAYER: u64 = 1;
const SINGLE_PLAYER: u64 = 2;
const MMO: u64 = 20;
const STEAM_CLOUD: u64 = 23;
const ONLINE_PVP: u64 = 36;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

pub fn is_known_online(title: &str) -> bool {
    let key = normalize_title(title);
    KNOWN_ONLINE.iter().any(|known| normalize_title(known) == key)
}

/// Multiplayer with neither a single-player mode nor Steam Cloud.
pub fn is_online_only(categories: &[u64]) -> bool {
    let has = |id| categories.contains(&id);
    !has(SINGLE_PLAYER) && !has(STEAM_CLOUD) && (has(MULTI_PLAYER) || has(MMO) || has(ONLINE_PVP))
}

/// Category ids in a Steam `appdetails` reply; `None` if it says nothing.
fn parse_categories(app_id: u32, body: &Value) -> Option<Vec<u64>> {
    let app = body.get(app_id.to_string())?;
    if app.get("success")?.as_bool()? {
        let list = app.get("data")?.get("categories")?.as_array()?;
        Some(list.iter().filter_map(|c| c.get("id")?.as_u64()).collect())
    } else {
        None
    }
}

pub trait StoreCategories {
    async fn categories(&self, app_id: u32) -> AppResult<Option<Vec<u64>>>;
}

/// The public store API; no key.
#[derive(Clone)]
pub struct SteamStore {
    http: reqwest::Client,
}

impl SteamStore {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }
}

impl StoreCategories for SteamStore {
    async fn categories(&self, app_id: u32) -> AppResult<Option<Vec<u64>>> {
        let url = format!("https://store.steampowered.com/api/appdetails?filters=categories&appids={app_id}");
        let mut response = self.http.get(url).timeout(Duration::from_secs(10)).send().await?;
        if !response.status().is_success() {
            return Err(AppError::Remote(format!("Steam yanıt vermedi (HTTP {})", response.status().as_u16())));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if body.len() + chunk.len() > MAX_BODY_BYTES {
                return Err(AppError::Remote("Steam yanıtı beklenenden büyük".into()));
            }
            body.extend_from_slice(&chunk);
        }
        let body = serde_json::from_slice(&body).map_err(|_| AppError::Remote("Steam yanıtı okunamadı".into()))?;
        Ok(parse_categories(app_id, &body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_online_games_match_however_they_are_spelled() {
        for title in ["League of Legends", "VALORANT", "Tom Clancy's Rainbow Six® Siege X", "PUBG: BATTLEGROUNDS", "HELLDIVERS™ 2"] {
            assert!(is_known_online(title), "{title}");
        }
        for title in ["Hades", "Slay the Spire 2", "Counter-Strike", "Destiny", ""] {
            assert!(!is_known_online(title), "{title}");
        }
    }

    #[test]
    fn only_multiplayer_without_saves_is_online_only() {
        assert!(is_online_only(&[1, 36, 49]));
        assert!(is_online_only(&[20]));
        assert!(!is_online_only(&[2, 1, 36]), "has single-player");
        assert!(!is_online_only(&[1, 23]), "has Steam Cloud");
        assert!(!is_online_only(&[]));
        assert!(!is_online_only(&[9, 38]), "co-op alone says nothing");
    }

    #[test]
    fn a_store_reply_is_read_or_ignored() {
        let reply = serde_json::json!({ "10": { "success": true, "data": { "categories": [{ "id": 1 }, { "id": 36 }] } } });
        assert_eq!(parse_categories(10, &reply), Some(vec![1, 36]));
        assert_eq!(parse_categories(11, &reply), None);
        assert_eq!(parse_categories(10, &serde_json::json!({ "10": { "success": false } })), None);
    }
}
