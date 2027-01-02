//! IPC commands of the library of films. Thin: each forwards to [`Library`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`. `main` window only.
//! Titles and files are named by their ids; no path leaves Rust but those of the
//! folders the user picked.

use tauri::{AppHandle, State};

use super::model::{FilePlace, MediaList, MediaRoot, MediaScan, ScanAdded, TitleFacts, TitlePage};
use super::{Library, SCAN_EVENT};
use crate::core::error::{AppError, AppResult};
use crate::core::shell;
use crate::modules::media::player::Films;

#[tauri::command]
pub async fn media_list(library: State<'_, Library>) -> AppResult<MediaList> {
    library.list().await
}

#[tauri::command]
pub async fn media_title(library: State<'_, Library>, id: String) -> AppResult<TitlePage> {
    library.title(id).await
}

/// The page was opened: a file may have gone or come back since, and a film may
/// have gone on without us. What the player knows of that comes as a change.
#[tauri::command]
pub async fn media_look(library: State<'_, Library>, player: State<'_, Films>) -> AppResult<()> {
    library.visit();
    player.catch_up().await;
    Ok(())
}

/// What the user says a title is. Gives its id: another one when there was such a title already.
#[tauri::command]
pub async fn media_rename(library: State<'_, Library>, id: String, facts: TitleFacts) -> AppResult<String> {
    library.rename(id, facts).await
}

/// The user has seen these files already, or not yet.
#[tauri::command]
pub async fn media_mark(library: State<'_, Library>, file_ids: Vec<String>, watched: bool) -> AppResult<()> {
    library.mark(file_ids, watched).await
}

/// Two entries are one.
#[tauri::command]
pub async fn media_merge(library: State<'_, Library>, id: String, into: String) -> AppResult<String> {
    library.merge(id, into).await
}

/// Where a file belongs. Gives the id of its title.
#[tauri::command]
pub async fn media_place_file(library: State<'_, Library>, file_id: String, place: FilePlace) -> AppResult<String> {
    library.place(file_id, place).await
}

/// The folders that are read for films.
#[tauri::command]
pub async fn media_roots(library: State<'_, Library>) -> AppResult<Vec<MediaRoot>> {
    library.roots().await
}

/// A folder is not read any more; nothing in it is touched.
#[tauri::command]
pub async fn media_root_remove(library: State<'_, Library>, id: i64) -> AppResult<Vec<MediaRoot>> {
    library.remove_root(id).await?;
    library.roots().await
}

/// What is in a folder the user picked. Nothing is written down.
#[tauri::command]
pub async fn media_scan(app: AppHandle, library: State<'_, Library>, path: String, token: String) -> AppResult<MediaScan> {
    library.scan(path, token, move |seen| shell::emit_to_main(&app, SCAN_EVENT, seen)).await
}

#[tauri::command]
pub fn media_scan_cancel(library: State<'_, Library>, token: String) {
    library.cancel_scan(&token);
}

/// What the user chose of it comes into the list, and the folder is read from now on.
/// `anime`: whether what lies in it is anime.
#[tauri::command]
pub async fn media_scan_add(library: State<'_, Library>, token: String, groups: Vec<usize>, anime: bool) -> AppResult<ScanAdded> {
    library.add_found(token, groups, anime).await
}

/// A title leaves the list, or comes back; its files stay.
#[tauri::command]
pub async fn media_leave_out(library: State<'_, Library>, id: String, out: bool) -> AppResult<()> {
    library.leave_out(id, out).await
}

/// The file selected in Explorer.
#[tauri::command]
pub async fn media_reveal(library: State<'_, Library>, file_id: String) -> AppResult<()> {
    let path = library.path_of(file_id).await?;
    tauri::async_runtime::spawn_blocking(move || {
        tauri_plugin_opener::reveal_item_in_dir(&path).map_err(|_| {
            tracing::warn!("could not show a film's file in Explorer");
            AppError::NotFound("Dosya".into())
        })
    })
    .await?
}
