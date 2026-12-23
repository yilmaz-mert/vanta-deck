//! Local game library: scanning, records, artwork, launching and playtime.
//!
//! # Interface
//! - [`init`] wires the module into the app: manages the [`Library`] state
//!   the `commands` use and starts the playtime tracker.
//! - `commands::*` are the IPC surface (registered in `lib.rs`).
//! - The technical strip comes from PCGamingWiki's public API (`pcgw`),
//!   cached per game for a week; screenshots are found read-only in the known
//!   Steam / NVIDIA / AMD / Game Bar folders (`screenshots`) and shown through
//!   small copies in the app data dir.
//! - A game's folder can be moved to another drive (`mover`): copied, checked
//!   file by file, the record switched, and only then the original deleted.
//!   [`shutdown`] stops a running move and waits for its clean-up.
//! - An installed game can be removed from the disk (`uninstall`): by Steam, by
//!   its own uninstaller, or by deleting its folder for good.
//! - A game removed in Steam leaves the library by itself (`presence`), looked
//!   for when `main` gets the focus ([`on_window_event`]) and after Steam or
//!   Windows was asked to remove it. Its record is set aside, not deleted.
//! - A game's pictures come from SteamGridDB when a key is stored, else (and
//!   for what it has not) from Steam and the Xbox store, without any key
//!   (`store_art`).
//! - A folder the scan is not sure of counts as a game when Steam or the Xbox
//!   store knows a game of its name (`name_check`).
//! - Patch notes come from Steam's public endpoints (`news`), cached per game.
//! - Games of other stores (Epic, GOG, Ubisoft Connect, Xbox; Step 16 F1) are
//!   read from the stores' own records (`stores`, read-only) and added only
//!   from the user's pick in a preview. Epic and Ubisoft games may start
//!   through their store's link, Xbox games only through Windows
//!   (`shell:AppsFolder`); an Xbox game is never moved or deleted by us.
//! - Publishes `DomainEvent::GameLaunched` / `DomainEvent::GameExited` on the
//!   event bus and pushes `vanta://game-status` / `vanta://library-changed`
//!   to every window — also for library games started outside Vanta Deck
//!   (Steam, shortcuts), which a passive watcher finds while the
//!   `capture_external` setting is on. A favourite or play state change
//!   pushes only `vanta://library-game-changed` with the updated game.
//! - Publishes `DomainEvent::GamesAdded` when an import or a manual add brings
//!   new games (Cloud Save then links the backups an earlier install left).
//! - Adds play sessions Cloud Save found on Drive (`DomainEvent::PlaySessionsFound`),
//!   by start, so the same session never counts twice.
//! - The same game in several copies (Steam, a repack, one that was removed)
//!   stays several records; the user joins their playtime once, and it is
//!   added up only in `copies`. A deleted record leaves its hours. Who packed
//!   a game of no store is told by its download or its folder (`origin`).
//! - Steam's own playtime counts for the accounts the user picked in Settings
//!   (none at first): read from Steam's files (`steam_hours`), kept on this PC.
//! - Looks at a game installed from a download, by "Kur ve unut" or by the
//!   user, or put in its place (`DomainEvent::GameInstalled`, `installed`):
//!   adds it when one clear game is there (`scanner::clear_game`) and answers
//!   with `DomainEvent::InstalledGameAdded` (`added | already | pick`).
//! - Tells the tray icon's menu which game was played last (`core::tray_menu`),
//!   whenever that may have changed, and starts it when it is picked there
//!   (`DomainEvent::GameLaunchRequested`).
//! - A game's desktop shortcut (`shortcut`): made on the game's page or after
//!   an install that asked for one, it starts the game through us
//!   (`core::play_request`, `DomainEvent::GameShortcutOpened`) and goes with it.
//! - Reports running games, a move and a removal to `core::busy`, so quitting asks first
//!   and the PC is not put to sleep meanwhile.
//! - A game whose exe demands admin rights (or that the user marked "run as
//!   administrator") starts through the Windows UAC prompt; the app itself
//!   never runs elevated.
//!
//! Depends only on `core` (db, secrets, event bus, errors).

mod artwork;
pub mod commands;
mod copies;
mod installed;
mod launcher;
mod model;
mod mover;
mod name_check;
mod news;
mod origin;
mod patch_blocks;
mod pcgw;
mod presence;
mod repo;
mod scan_evidence;
mod scanner;
mod screenshots;
mod service;
mod shortcut;
mod steam;
mod steam_hours;
mod store_art;
mod stores;
mod tracker;
mod tray_play;
mod uninstall;
mod watcher;

use std::path::Path;
use std::time::Duration;

use tauri::{AppHandle, Manager, Window, WindowEvent};

use crate::core::away_log::{self, Keep};
use crate::core::busy::Busy;
use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::EventBus;
use crate::core::held_folders::HeldFolders;
use crate::core::shell::MAIN_WINDOW;
use service::Library;

/// Folder under the app data dir holding cached artwork. Must match the
/// asset-protocol scope in `tauri.conf.json` (`$APPDATA/covers/**`).
const COVERS_DIR: &str = "covers";
/// Screenshot previews; in the asset scope as `$APPDATA/screenshot-thumbs/**`.
const PREVIEWS_DIR: &str = "screenshot-thumbs";
/// The first look in the Steam manifests and the stores' records waits for
/// the window to settle: it is not needed to show the library.
const FIRST_DISCOVERY_AFTER: Duration = Duration::from_secs(5);

pub fn init(app: &AppHandle, db: Db, bus: EventBus, busy: &Busy, holders: &HeldFolders, data_dir: &Path) -> AppResult<()> {
    let covers_dir = data_dir.join(COVERS_DIR);
    let previews_dir = data_dir.join(PREVIEWS_DIR);
    std::fs::create_dir_all(&covers_dir)?;
    std::fs::create_dir_all(&previews_dir)?;
    let manifest_index = news::manifest_index_path(data_dir);
    let library = Library::new(app.clone(), db, bus, holders.clone(), covers_dir, previews_dir, manifest_index)?;
    library.recover_open_sessions()?;
    library.load_settings()?;
    library.spawn_tracker();
    library.spawn_session_listener();
    library.spawn_last_game();
    library.tidy_old_artwork();
    let watched = library.clone();
    busy.watch(move || watched.busy());
    let discovery = library.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_DISCOVERY_AFTER).await;
        discovery.discover_steam_ids().await;
        discovery.fetch_first_artwork().await;
    });
    app.manage(library);
    // Games Steam removed or put back while `main` slept.
    away_log::keep(app, service::PRESENCE_EVENT, Keep::Every);
    Ok(())
}

/// Route every window event here: games may have been removed (or installed)
/// while the user was in another program.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() == MAIN_WINDOW
        && matches!(event, WindowEvent::Focused(true))
        && let Some(library) = window.try_state::<Library>()
    {
        library.look_who_is_gone();
    }
}

/// Called once on `RunEvent::Exit`: a running move is cancelled and gets a
/// few seconds to remove its partial copy; deleting gets them to finish.
pub async fn shutdown(app: &AppHandle) {
    if let Some(library) = app.try_state::<Library>() {
        library.stop_move().await;
    }
}
