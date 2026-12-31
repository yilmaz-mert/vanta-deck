//! IPC commands of the torrent module. Thin: each forwards to [`Torrents`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::installer::VerifyReport;
use super::model::{
    CompletedDownload, DeletedSetup, DestinationSpace, FilmFolder, InspectSource, InstallOptionsInput,
    InstallPlan, InstallProgress, InstallTarget, PartialInstall, PlacedGame, ProbeReport, TakenFilm, TorrentRow,
    TorrentSettings, TorrentSettingsInput,
};
use super::service::Torrents;
use crate::core::error::AppResult;

/// Starts a preview; its steps arrive as `vanta://torrent-confirm`.
#[tauri::command]
pub async fn torrent_inspect(torrents: State<'_, Torrents>, source: InspectSource) -> AppResult<u64> {
    torrents.inspect(source).await
}

#[tauri::command]
pub fn torrent_cancel_inspect(torrents: State<'_, Torrents>, id: u64) {
    torrents.cancel_inspect(id);
}

/// Adds a confirmed preview. `destination` overrides the settings' folder;
/// `selected_files` (positions in the previewed list) limits what is
/// downloaded; `plan` ("Bitince kur") installs it once it finishes.
#[tauri::command]
pub async fn torrent_add(
    torrents: State<'_, Torrents>,
    id: u64,
    destination: Option<String>,
    selected_files: Option<Vec<usize>>,
    plan: Option<InstallPlan>,
) -> AppResult<()> {
    torrents.add(id, destination, selected_files, plan).await
}

/// "Bitince kur" on (`Some`), changed or off for a running download.
#[tauri::command]
pub async fn torrent_set_install_plan(torrents: State<'_, Torrents>, id: usize, plan: Option<InstallPlan>) -> AppResult<()> {
    torrents.set_install_plan(id, plan).await
}

/// "Vazgeç" on a finished download's "Kur ve unut" chain that waits,
/// needs its wizard or stopped; refused while a step of it runs.
#[tauri::command]
pub async fn torrent_cancel_auto_install(torrents: State<'_, Torrents>, id: i64) -> AppResult<()> {
    torrents.cancel_auto_install(id).await
}

/// "İzin ver ve kur" / "Yeniden dene" on a chain that stopped for want of
/// Windows' permission or of room: back in line with the same choices. In any
/// other state nothing changes.
#[tauri::command]
pub async fn torrent_retry_auto_install(torrents: State<'_, Torrents>, id: i64) -> AppResult<()> {
    torrents.retry_auto_install(id).await
}

/// The room for a new download (`None` = the settings' folder, the one for
/// films with `film`). Reads only; refuses a folder `torrent_add` would refuse.
#[tauri::command]
pub async fn torrent_destination_space(torrents: State<'_, Torrents>, destination: Option<String>, film: bool) -> AppResult<DestinationSpace> {
    torrents.destination_space(destination, film).await
}

/// Tries every download; an error (`torrent.notPaused { count }`) says how
/// many still run.
#[tauri::command]
pub async fn torrent_pause_all(torrents: State<'_, Torrents>) -> AppResult<()> {
    torrents.pause_all().await
}

/// Tries every download; an error (`torrent.notResumed { count }`) says how
/// many did not start.
#[tauri::command]
pub async fn torrent_resume_all(torrents: State<'_, Torrents>) -> AppResult<()> {
    torrents.resume_all().await
}

#[tauri::command]
pub fn torrent_list(torrents: State<'_, Torrents>) -> Vec<TorrentRow> {
    torrents.list()
}

#[tauri::command]
pub async fn torrent_pause(torrents: State<'_, Torrents>, id: usize) -> AppResult<()> {
    torrents.pause(id).await
}

#[tauri::command]
pub async fn torrent_resume(torrents: State<'_, Torrents>, id: usize) -> AppResult<()> {
    torrents.resume(id).await
}

#[tauri::command]
pub async fn torrent_remove(torrents: State<'_, Torrents>, id: usize, delete_files: bool) -> AppResult<()> {
    torrents.remove(id, delete_files).await
}

#[tauri::command]
pub async fn torrent_open_folder(torrents: State<'_, Torrents>, id: usize) -> AppResult<()> {
    torrents.open_folder(id).await
}

/// "Dosya kilidini bırak": a finished download leaves the engine, files kept.
#[tauri::command]
pub async fn torrent_release(torrents: State<'_, Torrents>, id: usize) -> AppResult<CompletedDownload> {
    torrents.release(id).await
}

#[tauri::command]
pub async fn torrent_completed_list(torrents: State<'_, Torrents>) -> AppResult<Vec<CompletedDownload>> {
    torrents.completed(true).await
}

/// Returns the bytes freed (`0` without `delete_files`).
#[tauri::command]
pub async fn torrent_completed_remove(torrents: State<'_, Torrents>, id: i64, delete_files: bool) -> AppResult<u64> {
    torrents.remove_completed(id, delete_files).await
}

/// "Temizle" in the install's result window: only the downloaded files go;
/// the record stays while its game is not in the library.
#[tauri::command]
pub async fn torrent_delete_setup(torrents: State<'_, Torrents>, id: i64) -> AppResult<DeletedSetup> {
    torrents.delete_setup(id).await
}

#[tauri::command]
pub async fn torrent_completed_open_folder(torrents: State<'_, Torrents>, id: i64) -> AppResult<()> {
    torrents.open_completed_folder(id).await
}

#[tauri::command]
pub async fn torrent_install_target(torrents: State<'_, Torrents>, path: String) -> AppResult<InstallTarget> {
    torrents.install_target(path).await
}

#[tauri::command]
pub async fn torrent_verify_setup(torrents: State<'_, Torrents>, id: i64) -> AppResult<VerifyReport> {
    torrents.verify_setup(id).await
}

/// Puts a ready game into `target` (moved, only from the user's confirmed
/// dialog), or with no target leaves it where it is; either way its folder is
/// the game's from then on.
#[tauri::command]
pub async fn torrent_place_ready(torrents: State<'_, Torrents>, id: i64, target: Option<String>) -> AppResult<PlacedGame> {
    torrents.place_ready(id, target).await
}

/// Asks the running move of a ready game to stop; the copy is removed.
#[tauri::command]
pub fn torrent_cancel_place(torrents: State<'_, Torrents>, id: i64) -> AppResult<()> {
    torrents.cancel_place(id)
}

/// What taking the picked folder into the film folder would do ("Başka
/// klasörden al"); a folder that may not be taken is refused. Changes nothing.
#[tauri::command]
pub async fn torrent_film_look(torrents: State<'_, Torrents>, source: String) -> AppResult<FilmFolder> {
    torrents.film_look(source).await
}

/// Moves the folder, checked again (only from the user's confirmed dialog).
#[tauri::command]
pub async fn torrent_film_take(torrents: State<'_, Torrents>, source: String) -> AppResult<TakenFilm> {
    torrents.film_take(source).await
}

/// Asks the running move into the film folder to stop; the copy is removed.
#[tauri::command]
pub fn torrent_film_cancel(torrents: State<'_, Torrents>) -> AppResult<()> {
    torrents.film_cancel()
}

/// What the Vanta install engine would do with this repack (runs its
/// `probe` as the user; changes nothing).
#[tauri::command]
pub async fn torrent_install_probe(torrents: State<'_, Torrents>, id: i64, target: String) -> AppResult<ProbeReport> {
    torrents.install_probe(id, target).await
}

/// Installs a finished download — only from the user's confirmed dialog:
/// the Vanta install engine or the repack's own `setup.exe` wizard.
#[tauri::command]
pub async fn torrent_install_start(
    torrents: State<'_, Torrents>,
    id: i64,
    target: String,
    options: InstallOptionsInput,
) -> AppResult<InstallProgress> {
    torrents.install_start(id, target, options).await
}

/// Asks the running engine install to stop (its cancel file).
#[tauri::command]
pub fn torrent_install_cancel(torrents: State<'_, Torrents>, id: i64) -> AppResult<InstallProgress> {
    torrents.install_cancel(id)
}

/// The folder and size of an unfinished engine install, for the question
/// asked before `torrent_install_clean_partial`. Reads only.
#[tauri::command]
pub async fn torrent_install_partial_info(torrents: State<'_, Torrents>, id: i64) -> AppResult<PartialInstall> {
    torrents.install_partial_info(id).await
}

/// Removes an unfinished engine install's files (fresh folder only);
/// returns the bytes freed.
#[tauri::command]
pub async fn torrent_install_clean_partial(torrents: State<'_, Torrents>, id: i64) -> AppResult<u64> {
    torrents.install_clean_partial(id).await
}

/// Read-only MD5 check of the game the last install put on disk.
#[tauri::command]
pub async fn torrent_verify_installed(torrents: State<'_, Torrents>, id: i64) -> AppResult<VerifyReport> {
    torrents.verify_installed(id).await
}

#[tauri::command]
pub fn torrent_install_status(torrents: State<'_, Torrents>) -> Option<InstallProgress> {
    torrents.install_status()
}

/// "Takibi bırak": stops following the running installer; nothing is ended.
#[tauri::command]
pub fn torrent_install_dismiss(torrents: State<'_, Torrents>, id: i64) -> AppResult<InstallProgress> {
    torrents.install_dismiss(id)
}

#[tauri::command]
pub async fn torrent_settings(torrents: State<'_, Torrents>) -> AppResult<TorrentSettings> {
    torrents.settings().await
}

#[tauri::command]
pub async fn set_torrent_settings(
    torrents: State<'_, Torrents>,
    settings: TorrentSettingsInput,
) -> AppResult<TorrentSettings> {
    torrents.set_settings(settings).await
}
