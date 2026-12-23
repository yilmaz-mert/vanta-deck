//! Where Steam keeps an app's pictures. No key and no account: these are the
//! files its own client shows.
//!
//! # Interface
//! - [`classic`] — the address most apps have a picture at.
//! - [`assets_query`] / [`parse_assets`] — newer apps keep them under a hashed
//!   path instead, which `IStoreBrowseService` ([`STORE_ITEMS`]) names;
//!   [`hashed`] makes the address of one.
//! - [`STORE_SEARCH`] / [`parse_search`] — app ids by name.
//!
//! Pure: the callers (`catalog`, `library`) make the requests.

use serde::Deserialize;

use super::error::{AppError, AppResult};

pub const STORE_SEARCH: &str = "https://store.steampowered.com/api/storesearch/";
/// Names an app's pictures; the paths are relative to the app's folder ([`hashed`]).
pub const STORE_ITEMS: &str = "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/";

/// `file` of `app_id` at its classic address (`library_600x900.jpg`, `logo.png`…).
pub fn classic(app_id: u32, file: &str) -> String {
    format!("https://cdn.akamai.steamstatic.com/steam/apps/{app_id}/{file}")
}

/// The address of a file [`parse_assets`] named.
pub fn hashed(app_id: u32, file: &str) -> String {
    format!("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{app_id}/{file}")
}

/// `input_json` of the [`STORE_ITEMS`] request for one app's pictures.
pub fn assets_query(app_id: u32) -> String {
    serde_json::json!({
        "ids": [{ "appid": app_id }],
        "context": { "language": "english", "country_code": "US" },
        "data_request": { "include_assets": true },
    })
    .to_string()
}

/// An app's picture files, each `<hash>/<name>.jpg` and safe to put into an address.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Assets {
    pub library_capsule_2x: Option<String>,
    pub library_capsule: Option<String>,
    pub library_hero: Option<String>,
    pub header: Option<String>,
}

#[derive(Deserialize)]
struct ItemsAnswer {
    response: ItemsResponse,
}

#[derive(Deserialize)]
struct ItemsResponse {
    #[serde(default)]
    store_items: Vec<StoreItem>,
}

#[derive(Deserialize)]
struct StoreItem {
    #[serde(default)]
    assets: Option<Assets>,
}

pub fn parse_assets(body: &[u8]) -> AppResult<Assets> {
    let answer: ItemsAnswer = serde_json::from_slice(body).map_err(|_| unreadable())?;
    let found = answer.response.store_items.into_iter().next().and_then(|item| item.assets).unwrap_or_default();
    let safe = |file: Option<String>| file.filter(|file| is_asset_file(file));
    Ok(Assets {
        library_capsule_2x: safe(found.library_capsule_2x),
        library_capsule: safe(found.library_capsule),
        library_hero: safe(found.library_hero),
        header: safe(found.header),
    })
}

/// `<hex hash>/<name>.jpg`, or just the name: nothing that could lead the
/// address out of the app's folder.
fn is_asset_file(file: &str) -> bool {
    let (hash, name) = file.split_once('/').unwrap_or(("0", file));
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    !hash.is_empty()
        && hash.chars().all(|c| c.is_ascii_hexdigit())
        && name.strip_suffix(".jpg").is_some_and(|stem| !stem.is_empty() && stem.chars().all(plain))
}

#[derive(Deserialize)]
struct SearchAnswer {
    items: Vec<SearchItem>,
}

#[derive(Deserialize)]
struct SearchItem {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    id: Option<u32>,
}

/// `(app id, name)` of the games in a store search answer. Anything but such
/// an answer (a busy page, `null`) is an error, not "no results".
pub fn parse_search(body: &[u8]) -> AppResult<Vec<(u32, String)>> {
    let answer: SearchAnswer = serde_json::from_slice(body).map_err(|_| unreadable())?;
    Ok(answer.items.into_iter().filter(|i| i.kind == "app").filter_map(|i| Some((i.id?, i.name))).collect())
}

fn unreadable() -> AppError {
    AppError::Remote("Steam yanıtı okunamadı".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_apps_name_their_pictures_and_only_safe_paths_pass() -> AppResult<()> {
        let body = br#"{"response":{"store_items":[{"appid":4231820,"assets":{
            "asset_url_format":"steam/apps/4231820/${FILENAME}?t=1","header":"6b65ae/header.jpg","library_hero":"fa0525/library_hero.jpg",
            "library_capsule":"a29647/library_capsule.jpg","library_capsule_2x":"a29647/library_capsule_2x.jpg"}}]}}"#;
        assert_eq!(
            parse_assets(body)?,
            Assets {
                library_capsule_2x: Some("a29647/library_capsule_2x.jpg".into()),
                library_capsule: Some("a29647/library_capsule.jpg".into()),
                library_hero: Some("fa0525/library_hero.jpg".into()),
                header: Some("6b65ae/header.jpg".into()),
            }
        );
        let odd = br#"{"response":{"store_items":[{"assets":{"library_capsule_2x":"../../x.jpg","library_capsule":"a/b/c.jpg","header":"header.jpg"}}]}}"#;
        assert_eq!(parse_assets(odd)?, Assets { header: Some("header.jpg".into()), ..Assets::default() });
        for bad in ["//evil.test/a.jpg", "ab/..jpg", "ab/a.jpg?x=.jpg", "ab/a.png", "/a.jpg", "zz/a.jpg", ".jpg", "ab\\a.jpg"] {
            assert!(!is_asset_file(bad), "{bad}");
        }
        assert_eq!(parse_assets(br#"{"response":{"store_items":[{"appid":1}]}}"#)?, Assets::default(), "an app without pictures");
        assert_eq!(parse_assets(br#"{"response":{}}"#)?, Assets::default());
        assert!(parse_assets(b"<html>busy</html>").is_err());
        Ok(())
    }
}
