//! IPC commands of the feeds module. Thin: each forwards to [`Feeds`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::model::{Feed, FeedItem, FeedSettings, ItemFilter, ItemPage, RefreshReport};
use super::service::Feeds;
use crate::core::error::AppResult;

#[tauri::command]
pub async fn list_feeds(feeds: State<'_, Feeds>) -> AppResult<Vec<Feed>> {
    feeds.list().await
}

#[tauri::command]
pub async fn add_feed(feeds: State<'_, Feeds>, url: String, search_url_template: Option<String>) -> AppResult<Feed> {
    feeds.add(url, search_url_template).await
}

/// Sets the source's `{query}` search address (blank clears it).
#[tauri::command]
pub async fn set_feed_search_template(feeds: State<'_, Feeds>, id: i64, template: String) -> AppResult<Feed> {
    feeds.set_search_template(id, template).await
}

/// Searches the source's own site (never stored); results carry negative ids.
#[tauri::command]
pub async fn search_remote_feeds(feeds: State<'_, Feeds>, query: String, feed_id: Option<i64>) -> AppResult<Vec<FeedItem>> {
    feeds.search_remote(query, feed_id).await
}

/// Page `page` (2 to 50) of a source's own listing, fetched live and never
/// stored; cards carry negative ids like search results.
#[tauri::command]
pub async fn fetch_feed_page(feeds: State<'_, Feeds>, feed_id: Option<i64>, page: u32) -> AppResult<Vec<FeedItem>> {
    feeds.fetch_page(feed_id, page).await
}

#[tauri::command]
pub async fn remove_feed(feeds: State<'_, Feeds>, id: i64) -> AppResult<()> {
    feeds.remove(id).await
}

#[tauri::command]
pub async fn list_feed_items(feeds: State<'_, Feeds>, filter: ItemFilter) -> AppResult<ItemPage> {
    feeds.items(filter).await
}

#[tauri::command]
pub async fn refresh_feeds(feeds: State<'_, Feeds>) -> AppResult<RefreshReport> {
    Ok(feeds.refresh_all().await)
}

#[tauri::command]
pub async fn mark_feed_items_read(feeds: State<'_, Feeds>, ids: Vec<i64>) -> AppResult<()> {
    feeds.mark_read(ids).await
}

#[tauri::command]
pub async fn mark_all_feed_items_read(feeds: State<'_, Feeds>, feed_id: Option<i64>) -> AppResult<()> {
    feeds.mark_all_read(feed_id).await
}

#[tauri::command]
pub async fn get_feed_settings(feeds: State<'_, Feeds>) -> AppResult<FeedSettings> {
    feeds.settings().await
}

#[tauri::command]
pub async fn set_feed_settings(feeds: State<'_, Feeds>, settings: FeedSettings) -> AppResult<FeedSettings> {
    feeds.set_settings(settings).await
}

#[tauri::command]
pub async fn open_feed_item(feeds: State<'_, Feeds>, id: i64) -> AppResult<()> {
    feeds.open_item(id).await
}

/// Sends the item's magnet / `.torrent` to the torrent client's confirmation
/// dialog. Only the id crosses IPC.
#[tauri::command]
pub async fn download_feed_item(feeds: State<'_, Feeds>, id: i64) -> AppResult<()> {
    feeds.download(id).await
}
