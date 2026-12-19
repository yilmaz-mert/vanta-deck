//! The suggested catalogs (Step 16.25): a list kept in its own public
//! repository, `yilmaz-mert/vanta-deck-catalogs` (`catalogs.json`), apart from
//! the app's repository so that losing it never touches the releases the
//! updater reads. Read only when the user asks; the user adds what it lists
//! through `catalog_add_source`, one address at a time, as if typed.
//!
//! Pure: the fetch is in `service`. What comes back is checked like an
//! address the user types (`net::parse_https_url`), each once, at most
//! [`MAX_ENTRIES`], names cut and without control characters.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::core::error::{AppError, AppResult};
use crate::core::net;

/// The only address this reads; never one from the webview.
pub const LIST_URL: &str = "https://raw.githubusercontent.com/yilmaz-mert/vanta-deck-catalogs/main/catalogs.json";
/// A list of a few dozen lines; anything bigger is not it.
pub const MAX_LIST_BYTES: usize = 64 * 1024;
const MAX_ENTRIES: usize = 50;
const MAX_NAME_CHARS: usize = 60;
const MAX_URL_CHARS: usize = 2_048;

#[derive(Deserialize)]
struct List {
    version: u32,
    catalogs: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(default)]
    name: String,
    url: String,
    /// Added turned on (`true`) or off, for later.
    #[serde(default = "on")]
    enabled: bool,
}

const fn on() -> bool {
    true
}

/// One suggested catalog, mirrored in `src/lib/tauri.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedCatalog {
    pub name: String,
    /// As `catalog_add_source` stores it, so the webview can tell which are already added.
    pub url: String,
    pub enabled: bool,
}

/// The list in `body`. Entries that are not a public `https` address, or that
/// repeat one, are left out; a list of another version is refused.
pub fn parse(body: &[u8]) -> AppResult<Vec<SuggestedCatalog>> {
    let list: List = serde_json::from_slice(body).map_err(|_| AppError::Remote("Önerilen katalog listesi okunamadı".into()))?;
    if list.version != 1 {
        return Err(AppError::Remote("Önerilen katalog listesinin biçimi bu sürümde okunamıyor; uygulamayı güncelle".into()));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for entry in list.catalogs {
        if out.len() == MAX_ENTRIES {
            break;
        }
        let Ok(url) = net::parse_https_url(&entry.url) else { continue };
        let host = url.host_str().unwrap_or_default().to_owned();
        let url = url.to_string();
        if url.chars().count() > MAX_URL_CHARS || !seen.insert(url.clone()) {
            continue;
        }
        let name: String = entry.name.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(MAX_NAME_CHARS).collect();
        out.push(SuggestedCatalog { name: if name.is_empty() { host } else { name }, url, enabled: entry.enabled });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_in_order_with_its_switches() -> AppResult<()> {
        let body = br#"{ "version": 1, "catalogs": [
            { "name": "FitGirl", "url": "https://hydralinks.cloud/sources/fitgirl.json", "enabled": true },
            { "name": "GOG", "url": "https://hydralinks.cloud/sources/gog.json", "enabled": false },
            { "url": "https://example.com/c.json" }
        ] }"#;
        let list = parse(body)?;
        assert_eq!(list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["FitGirl", "GOG", "example.com"]);
        assert_eq!(list.iter().map(|c| c.enabled).collect::<Vec<_>>(), [true, false, true]);
        assert_eq!(list[0].url, "https://hydralinks.cloud/sources/fitgirl.json");
        Ok(())
    }

    #[test]
    fn leaves_out_what_is_not_a_public_https_address_and_repeats() -> AppResult<()> {
        let body = br#"{ "version": 1, "catalogs": [
            { "name": "a", "url": "http://example.com/c.json" },
            { "name": "b", "url": "https://127.0.0.1/c.json" },
            { "name": "c", "url": "file:///C:/x.json" },
            { "name": "d", "url": "not a url" },
            { "name": "e", "url": "https://example.com/c.json" },
            { "name": "f", "url": " https://example.com/c.json " }
        ] }"#;
        let list = parse(body)?;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "e");
        Ok(())
    }

    #[test]
    fn names_are_cut_and_cleaned_and_the_list_is_capped() -> AppResult<()> {
        let long = "x".repeat(200);
        let entries: Vec<String> = (0..80).map(|i| format!(r#"{{ "name": "  {long}\u0007 ", "url": "https://example.com/{i}.json" }}"#)).collect();
        let body = format!(r#"{{ "version": 1, "catalogs": [{}] }}"#, entries.join(","));
        let list = parse(body.as_bytes())?;
        assert_eq!(list.len(), MAX_ENTRIES);
        assert_eq!(list[0].name.chars().count(), MAX_NAME_CHARS);
        assert!(list[0].name.chars().all(|c| c == 'x'));
        Ok(())
    }

    #[test]
    fn another_version_or_no_list_is_refused() {
        assert!(parse(br#"{ "version": 2, "catalogs": [] }"#).is_err());
        assert!(parse(b"<html>404</html>").is_err());
        assert!(parse(br#"{ "catalogs": [] }"#).is_err());
    }
}
