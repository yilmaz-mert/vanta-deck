//! SQL of the indexer module. Reads `feed_settings.blocked_json` read-only
//! (the user's "hidden titles" apply to search results too).

use rusqlite::{Connection, params};

use super::model::IndexerSettings;
use crate::core::error::AppResult;

pub fn settings(c: &Connection) -> AppResult<IndexerSettings> {
    let (base_url, categories): (Option<String>, String) =
        c.query_row("SELECT base_url, categories FROM indexer_settings WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(IndexerSettings { base_url, categories: categories.split(',').filter_map(|c| c.trim().parse().ok()).collect() })
}

pub fn set_settings(c: &Connection, s: &IndexerSettings) -> AppResult<()> {
    let categories = s.categories.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    c.execute("UPDATE indexer_settings SET base_url = ?1, categories = ?2 WHERE id = 1", params![s.base_url, categories])?;
    Ok(())
}

/// The news page's "hidden titles" (none if that table says nothing usable).
pub fn blocked_terms(c: &Connection) -> AppResult<Vec<String>> {
    let json: String = c.query_row("SELECT blocked_json FROM feed_settings WHERE id = 1", [], |r| r.get(0))?;
    Ok(serde_json::from_str(&json).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;

    #[test]
    fn settings_round_trip_and_the_blocklist_is_read_from_the_news_settings() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            assert_eq!(settings(c)?, IndexerSettings::default());
            let s = IndexerSettings { base_url: Some("http://localhost:9696/1/api".into()), categories: vec![2000, 4050] };
            set_settings(c, &s)?;
            assert_eq!(settings(c)?, s);

            assert!(blocked_terms(c)?.is_empty());
            c.execute("UPDATE feed_settings SET blocked_json = ?1 WHERE id = 1", [r#"["cam rip","repack"]"#])?;
            assert_eq!(blocked_terms(c)?, ["cam rip", "repack"]);
            Ok(())
        })
    }
}
