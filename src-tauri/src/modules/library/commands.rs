//! IPC commands of the library module. Thin: each forwards to [`Library`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::artwork::{ArtworkOption, SgdbGame};
use super::news::PatchNotes;
use super::model::{
    ArtworkBatchReport, ArtworkKind, Game, GameMoveReport, GamePatch, GameStatus, IgnoredPath, ImportReport, LibrarySettings, NewGame,
    PlayState, ScanRoot, SteamAccounts,
};
use super::pcgw::{PcgwInfo, ReferenceTarget};
use super::scanner::ScanReport;
use super::screenshots::Screenshot;
use super::service::Library;
use super::stores::{StoreFind, StoreKey};
use super::uninstall::{Method, UninstallPlan, UninstallReport};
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

/// The launch arguments and notes of the detail page, checked in Rust;
/// `None` leaves that one as it is.
#[tauri::command]
pub async fn library_update_game_extras(
    library: State<'_, Library>,
    game_id: String,
    launch_args: Option<String>,
    notes: Option<String>,
) -> AppResult<Game> {
    library.update_extras(game_id, launch_args, notes).await
}

#[tauri::command]
pub async fn library_get_pcgw_info(library: State<'_, Library>, game_id: String, force_refresh: bool) -> AppResult<PcgwInfo> {
    library.pcgw_info(game_id, force_refresh).await
}

/// Moves the game's folder into `target_parent_dir` (copy, check, switch the
/// record, delete the original); answers when it is done. Progress:
/// `vanta://game-move-progress`.
#[tauri::command]
pub async fn library_move_game(library: State<'_, Library>, game_id: String, target_parent_dir: String) -> AppResult<GameMoveReport> {
    library.move_game(game_id, target_parent_dir).await
}

/// Stops the running move of this game; its partial copy is removed.
#[tauri::command]
pub fn library_cancel_game_move(library: State<'_, Library>, game_id: String) -> AppResult<()> {
    library.cancel_move(&game_id)
}

/// How this game would be removed from the disk, and what goes with it
/// (read-only). `measured`: with the size of its folder.
#[tauri::command]
pub async fn library_uninstall_plan(library: State<'_, Library>, game_id: String, measured: bool) -> AppResult<UninstallPlan> {
    library.uninstall_plan(game_id, measured).await
}

/// Removes the game the way the user was shown: `folder` and `method` must
/// still be what the plan says. Answers when it is over.
#[tauri::command]
pub async fn library_uninstall(
    library: State<'_, Library>,
    game_id: String,
    folder: String,
    method: Method,
) -> AppResult<UninstallReport> {
    library.uninstall(game_id, folder, method).await
}

/// Shows the game's folder (from its record) selected in Explorer: what Vanta
/// could not delete is deleted there.
#[tauri::command]
pub async fn library_reveal_folder(library: State<'_, Library>, game_id: String) -> AppResult<()> {
    library.reveal_folder(game_id).await
}

/// Opens the game's PCGamingWiki or HowLongToBeat page; Rust builds the URL.
#[tauri::command]
pub async fn library_open_reference_link(library: State<'_, Library>, game_id: String, target: ReferenceTarget) -> AppResult<()> {
    library.open_reference(game_id, target).await
}

#[tauri::command]
pub async fn library_list_screenshots(library: State<'_, Library>, game_id: String) -> AppResult<Vec<Screenshot>> {
    library.screenshots(game_id).await
}

/// Makes the small copy of one listed screenshot; its local path.
#[tauri::command]
pub async fn library_prepare_screenshot_thumb(library: State<'_, Library>, game_id: String, screenshot_id: String) -> AppResult<String> {
    library.screenshot_copy(game_id, screenshot_id, false).await
}

/// Makes the copy the viewer shows; its local path.
#[tauri::command]
pub async fn library_prepare_screenshot_preview(library: State<'_, Library>, game_id: String, screenshot_id: String) -> AppResult<String> {
    library.screenshot_copy(game_id, screenshot_id, true).await
}

/// Shows the original selected in Explorer (by id from the last scan).
#[tauri::command]
pub async fn library_open_screenshot_folder(library: State<'_, Library>, game_id: String, screenshot_id: String) -> AppResult<()> {
    library.reveal_screenshot(game_id, screenshot_id).await
}

#[tauri::command]
pub async fn set_favorite(library: State<'_, Library>, id: String, favorite: bool) -> AppResult<Game> {
    library.set_favorite(id, favorite).await
}

/// "Oynuyorum / Bitirdim / Bıraktım" or `null` to clear (Step 16.19).
#[tauri::command]
pub async fn library_set_play_state(library: State<'_, Library>, id: String, state: Option<PlayState>) -> AppResult<Game> {
    library.set_play_state(id, state).await
}

/// "Mağazalardan bul": the games the stores' own records list that the
/// library has not. Reads only; nothing is written to a store.
#[tauri::command]
pub async fn library_find_store_games(library: State<'_, Library>) -> AppResult<StoreFind> {
    library.find_store_games().await
}

/// Adds the picked store games; only `(store, storeId)` comes from the
/// webview, Rust reads the records again for the folder and the `.exe`.
#[tauri::command]
pub async fn library_import_store_games(library: State<'_, Library>, keys: Vec<StoreKey>) -> AppResult<ImportReport> {
    library.import_store_games(keys).await
}

/// "<Mağaza> üzerinden başlat" (Steam, Epic, Ubisoft Connect).
#[tauri::command]
pub async fn library_set_launch_via_store(library: State<'_, Library>, game_id: String, enabled: bool) -> AppResult<Game> {
    library.set_launch_via_store(game_id, enabled).await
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

/// The Steam accounts used on this PC and which of them count.
#[tauri::command]
pub async fn library_steam_accounts(library: State<'_, Library>) -> AppResult<SteamAccounts> {
    library.steam_accounts().await
}

/// Whose playtime on Steam counts; ids that are not on this PC are left out.
#[tauri::command]
pub async fn library_set_steam_accounts(library: State<'_, Library>, ids: Vec<u32>) -> AppResult<SteamAccounts> {
    library.set_steam_accounts(ids).await
}

/// "Topla" / "Ayrı kalsın" / "Ayır" on a game's page: whether its copies
/// named in `others` are the same game. Rust takes only the names it lists for
/// that game itself, and never two Steam games as one.
#[tauri::command]
pub async fn library_answer_copies(library: State<'_, Library>, game_id: String, others: Vec<String>, same: bool) -> AppResult<()> {
    library.answer_copies(game_id, others, same).await
}

/// Whether the game's own desktop shortcut is there.
#[tauri::command]
pub async fn library_shortcut(library: State<'_, Library>, id: String) -> AppResult<bool> {
    library.has_shortcut(id).await
}

/// Puts a shortcut for the game on the desktop, or takes away the one Vanta made.
#[tauri::command]
pub async fn library_set_shortcut(library: State<'_, Library>, id: String, on: bool) -> AppResult<bool> {
    library.set_shortcut(id, on).await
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
pub async fn remove_scan_root(library: State<'_, Library>, id: i64) -> AppResult<Vec<ScanRoot>> {
    library.remove_scan_root(id).await
}

#[tauri::command]
pub async fn library_ignored_paths(library: State<'_, Library>) -> AppResult<Vec<IgnoredPath>> {
    library.ignored_paths().await
}

/// "Not a game": hides a folder of the scan preview from later scans.
#[tauri::command]
pub async fn library_ignore_path(library: State<'_, Library>, path: String) -> AppResult<Vec<IgnoredPath>> {
    library.ignore_path(path).await
}

/// "Not a game" for a library entry: forgets its record and hides its folder.
#[tauri::command]
pub async fn library_ignore_game(library: State<'_, Library>, game_id: String) -> AppResult<Vec<IgnoredPath>> {
    library.ignore_game(game_id).await
}

#[tauri::command]
pub async fn library_unignore_path(library: State<'_, Library>, id: i64) -> AppResult<Vec<IgnoredPath>> {
    library.unignore_path(id).await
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

/// Opens SteamGridDB's key page in the browser; the address is fixed here.
#[tauri::command]
pub async fn open_steamgriddb_key_page(library: State<'_, Library>) -> AppResult<()> {
    library.open_key_page().await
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
