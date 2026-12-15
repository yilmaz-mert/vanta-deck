//! IPC commands of the library module. Thin: each forwards to [`Library`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::artwork::{ArtworkOption, SgdbGame};
use super::news::PatchNotes;
use super::model::{
    ArtworkBatchReport, ArtworkKind, Game, GamePatch, GameStatus, ImportReport, LibrarySettings, NewGame, ScanRoot,
};
use super::scanner::ScanReport;
use super::service::Library;
use crate::core::error::AppResult;

#[tauri::command]
pub async fn list_games(library: State<'_, Library>) -> AppResult<Vec<Game>> {
    library.list().await
}

#[tauri::command]
pub async fn scan_folder(library: State<'_, Library>, path: String) -> AppResult<ScanReport> {
    library.scan(path).await
}

#[tauri::command]
pub async fn import_games(library: State<'_, Library>, games: Vec<NewGame>) -> AppResult<ImportReport> {
    library.import(games).await
}

#[tauri::command]
pub async fn add_game_manual(library: State<'_, Library>, title: String, exe_path: String) -> AppResult<Game> {
    library.add_manual(title, exe_path).await
}

#[tauri::command]
pub async fn update_game(library: State<'_, Library>, id: String, patch: GamePatch) -> AppResult<Game> {
    library.update(id, patch).await
}

#[tauri::command]
pub async fn set_favorite(library: State<'_, Library>, id: String, favorite: bool) -> AppResult<Game> {
    library.set_favorite(id, favorite).await
}

/// "Yönetici olarak başlat": start this game through the Windows UAC prompt.
#[tauri::command]
pub async fn set_run_as_admin(library: State<'_, Library>, id: String, enabled: bool) -> AppResult<Game> {
    library.set_run_as_admin(id, enabled).await
}

#[tauri::command]
pub async fn get_library_settings(library: State<'_, Library>) -> AppResult<LibrarySettings> {
    library.settings().await
}

#[tauri::command]
pub async fn set_library_settings(library: State<'_, Library>, settings: LibrarySettings) -> AppResult<LibrarySettings> {
    library.set_settings(settings).await
}

#[tauri::command]
pub async fn remove_game(library: State<'_, Library>, id: String) -> AppResult<()> {
    library.remove(id).await
}

#[tauri::command]
pub async fn launch_game(library: State<'_, Library>, id: String) -> AppResult<GameStatus> {
    library.launch(id).await
}

#[tauri::command]
pub fn running_games(library: State<'_, Library>) -> AppResult<Vec<GameStatus>> {
    Ok(library.running())
}

#[tauri::command]
pub async fn open_game_folder(library: State<'_, Library>, id: String) -> AppResult<()> {
    library.open_folder(id).await
}

#[tauri::command]
pub async fn list_scan_roots(library: State<'_, Library>) -> AppResult<Vec<ScanRoot>> {
    library.scan_roots().await
}

#[tauri::command]
pub async fn remove_scan_root(library: State<'_, Library>, id: i64) -> AppResult<()> {
    library.remove_scan_root(id).await
}

#[tauri::command]
pub async fn search_artwork_games(library: State<'_, Library>, term: String) -> AppResult<Vec<SgdbGame>> {
    library.search_artwork_games(term).await
}

#[tauri::command]
pub async fn list_artwork(
    library: State<'_, Library>,
    sgdb_game_id: i64,
    kind: ArtworkKind,
) -> AppResult<Vec<ArtworkOption>> {
    library.artwork_options(sgdb_game_id, kind).await
}

#[tauri::command]
pub async fn apply_artwork(
    library: State<'_, Library>,
    game_id: String,
    kind: ArtworkKind,
    url: String,
    sgdb_game_id: Option<i64>,
) -> AppResult<Game> {
    library.apply_artwork(game_id, kind, url, sgdb_game_id).await
}

#[tauri::command]
pub async fn set_local_artwork(
    library: State<'_, Library>,
    game_id: String,
    kind: ArtworkKind,
    path: String,
) -> AppResult<Game> {
    library.set_local_artwork(game_id, kind, path).await
}

#[tauri::command]
pub async fn clear_artwork(library: State<'_, Library>, game_id: String, kind: ArtworkKind) -> AppResult<Game> {
    library.clear_artwork(game_id, kind).await
}

/// Whether a SteamGridDB key is stored. The key itself never leaves Rust.
#[tauri::command]
pub async fn steamgriddb_key_status(library: State<'_, Library>) -> AppResult<bool> {
    library.api_key_configured().await
}

#[tauri::command]
pub async fn set_steamgriddb_key(library: State<'_, Library>, key: String) -> AppResult<()> {
    library.set_api_key(key).await
}

#[tauri::command]
pub async fn delete_steamgriddb_key(library: State<'_, Library>) -> AppResult<()> {
    library.delete_api_key().await
}

#[tauri::command]
pub async fn fetch_missing_artwork(library: State<'_, Library>) -> AppResult<ArtworkBatchReport> {
    library.fetch_missing_artwork().await
}

#[tauri::command]
pub async fn get_game_patch_notes(
    library: State<'_, Library>,
    game_id: String,
    force_refresh: bool,
) -> AppResult<PatchNotes> {
    library.patch_notes(game_id, force_refresh).await
}

#[tauri::command]
pub async fn open_patch_note(library: State<'_, Library>, game_id: String, item_id: String) -> AppResult<()> {
    library.open_patch_note(game_id, item_id, None).await
}

#[tauri::command]
pub async fn open_patch_link(
    library: State<'_, Library>,
    game_id: String,
    item_id: String,
    block_index: usize,
) -> AppResult<()> {
    library.open_patch_note(game_id, item_id, Some(block_index)).await
}
