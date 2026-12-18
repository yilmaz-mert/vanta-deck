//! Epic Games Launcher: one `.item` JSON per installed game in
//! `%ProgramData%\Epic\EpicGamesLauncher\Data\Manifests`. The launcher
//! itself leaves `HKCU\Software\Epic Games\EpicGamesLauncher`.
//!
//! Started through `com.epicgames.launcher://apps/<namespace>%3A<item>%3A<app>?action=launch&silent=true`
//! (the form Playnite uses), built only from the three checked ids.

use std::path::PathBuf;

use serde::Deserialize;

use super::records::{Hive, Records, decode_text, read_capped};
use super::{Shelf, Store, StoreRecord, inside};

const LAUNCHER_KEY: &str = r"Software\Epic Games\EpicGamesLauncher";
const MAX_ITEM_BYTES: u64 = 1024 * 1024;
/// More `.item` files than any library has: a folder full of something else is not read.
const MAX_ITEMS: usize = 2_000;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawItem {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    install_location: Option<String>,
    #[serde(default)]
    launch_executable: Option<String>,
    #[serde(default)]
    app_name: Option<String>,
    #[serde(default)]
    catalog_namespace: Option<String>,
    #[serde(default)]
    catalog_item_id: Option<String>,
    #[serde(default)]
    main_game_app_name: Option<String>,
    #[serde(default, rename = "bIsIncompleteInstall")]
    incomplete: Option<bool>,
    #[serde(default)]
    app_categories: Option<Vec<String>>,
    #[serde(default)]
    install_size: Option<u64>,
}

/// An installed, complete game (not a DLC, not an engine or a plug-in).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    pub install_dir: PathBuf,
    /// Relative to `install_dir`, as Epic names it.
    pub executable: Option<String>,
    /// `namespace:item:app`.
    pub id: String,
    pub size: Option<u64>,
}

/// One part of an Epic id: what reaches the link is never anything else.
pub fn is_id_part(part: &str) -> bool {
    !part.is_empty() && part.len() <= 128 && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

pub fn parse_item(text: &str) -> Option<Item> {
    let raw: RawItem = serde_json::from_str(text).ok()?;
    if raw.incomplete == Some(true) {
        return None;
    }
    let app = raw.app_name.filter(|a| is_id_part(a))?;
    if raw.main_game_app_name.as_deref().is_some_and(|main| !main.eq_ignore_ascii_case(&app)) {
        return None;
    }
    if raw.app_categories.as_ref().is_some_and(|c| !c.is_empty() && !c.iter().any(|c| c.eq_ignore_ascii_case("games"))) {
        return None;
    }
    let namespace = raw.catalog_namespace.filter(|n| is_id_part(n))?;
    let item = raw.catalog_item_id.filter(|i| is_id_part(i))?;
    let install_dir = crate::core::store_roots::absolute(raw.install_location.as_deref()?)?;
    let title = raw.display_name.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).unwrap_or_else(|| app.clone());
    Some(Item {
        title,
        install_dir,
        executable: raw.launch_executable.map(|e| e.trim().to_owned()).filter(|e| !e.is_empty()),
        id: format!("{namespace}:{item}:{app}"),
        size: raw.install_size.filter(|s| *s > 0),
    })
}

/// The launcher's link for a stored id; `None` for anything else.
pub fn launch_url(id: &str) -> Option<String> {
    let parts: Vec<&str> = id.split(':').collect();
    let [namespace, item, app] = parts.as_slice() else { return None };
    [namespace, item, app]
        .iter()
        .all(|p| is_id_part(p))
        .then(|| format!("com.epicgames.launcher://apps/{namespace}%3A{item}%3A{app}?action=launch&silent=true"))
}

pub fn read(records: &dyn Records) -> Shelf {
    let manifests = records.program_data().map(|dir| dir.join(r"Epic\EpicGamesLauncher\Data\Manifests"));
    let launcher = records.subkeys(Hive::User, LAUNCHER_KEY).is_some();
    let Some(dir) = manifests.filter(|dir| dir.exists()) else {
        return if launcher { Shelf::Read(Vec::new()) } else { Shelf::NotInstalled };
    };
    let Ok(entries) = std::fs::read_dir(&dir) else { return Shelf::Unreadable };
    let mut games = Vec::new();
    for entry in entries.filter_map(Result::ok).take(MAX_ITEMS) {
        let path = entry.path();
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("item")) {
            continue;
        }
        let Some(item) = read_capped(&path, MAX_ITEM_BYTES).and_then(|b| decode_text(&b)).and_then(|t| parse_item(&t)) else { continue };
        games.push(record(item));
    }
    Shelf::Read(games)
}

fn record(item: Item) -> StoreRecord {
    let exe = item.executable.as_deref().and_then(|e| inside(&item.install_dir, e));
    StoreRecord { store: Store::Epic, store_id: item.id, title: item.title, install_dir: item.install_dir, exe, size: item.size }
}

#[cfg(test)]
pub(super) fn item_json(name: &str, dir: &std::path::Path, app: &str, main: &str) -> String {
    serde_json::json!({
        "FormatVersion": 0,
        "bIsIncompleteInstall": false,
        "DisplayName": name,
        "InstallLocation": dir.to_string_lossy(),
        "LaunchExecutable": "Binaries/Win64/Game.exe",
        "AppName": app,
        "MainGameAppName": main,
        "CatalogNamespace": "a1b2c3",
        "CatalogItemId": "4f2a1c0d9e8b",
        "AppCategories": ["public", "games", "applications"],
        "InstallSize": 4_294_967_296_u64
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::records::fake::FakePc;
    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::scratch;

    #[test]
    fn an_item_gives_a_game_and_its_link() {
        let text = item_json("Alan Wake 2", Path::new(r"D:\Epic Games\AlanWake2"), "Iris", "Iris");
        let item = parse_item(&text);
        assert_eq!(
            item,
            Some(Item {
                title: "Alan Wake 2".into(),
                install_dir: PathBuf::from(r"D:\Epic Games\AlanWake2"),
                executable: Some("Binaries/Win64/Game.exe".into()),
                id: "a1b2c3:4f2a1c0d9e8b:Iris".into(),
                size: Some(4_294_967_296),
            })
        );
        assert_eq!(
            launch_url("a1b2c3:4f2a1c0d9e8b:Iris").as_deref(),
            Some("com.epicgames.launcher://apps/a1b2c3%3A4f2a1c0d9e8b%3AIris?action=launch&silent=true")
        );
    }

    #[test]
    fn dlc_unfinished_installs_and_non_games_are_left_out() {
        let dir = Path::new(r"D:\Epic Games\X");
        assert_eq!(parse_item(&item_json("X DLC", dir, "XDlc", "Iris")), None, "a DLC names its game");
        let unfinished = item_json("X", dir, "X", "X").replace("\"bIsIncompleteInstall\":false", "\"bIsIncompleteInstall\":true");
        assert_eq!(parse_item(&unfinished), None);
        let engine = item_json("UE", dir, "UE_5", "UE_5").replace("\"games\"", "\"engines\"");
        assert_eq!(parse_item(&engine), None);
        assert_eq!(parse_item(&item_json("X", Path::new("relative"), "X", "X")), None);
        assert_eq!(parse_item(&item_json("X", dir, "X&calc", "X&calc")), None, "only plain ids");
        assert_eq!(parse_item("{ not json"), None);
    }

    #[test]
    fn only_three_plain_ids_make_a_link() {
        for bad in ["a:b", "a:b:c:d", "a:b:c?x=1", "a:b:c/../d", ":b:c", "a b:c:d"] {
            assert_eq!(launch_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_manifests_folder_is_read_and_its_absence_is_told_apart() -> AppResult<()> {
        let pc_dir = scratch("epic")?;
        let mut pc = FakePc { program_data: Some(pc_dir.join("ProgramData")), ..FakePc::default() };
        assert!(matches!(read(&pc), Shelf::NotInstalled));
        pc.key(Hive::User, LAUNCHER_KEY, &[]);
        assert!(matches!(read(&pc), Shelf::Read(ref g) if g.is_empty()), "installed, no game yet");

        let manifests = pc_dir.join(r"ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
        std::fs::create_dir_all(&manifests)?;
        let game = pc_dir.join(r"Epic Games\AlanWake2");
        std::fs::write(manifests.join("A1.item"), item_json("Alan Wake 2", &game, "Iris", "Iris"))?;
        std::fs::write(manifests.join("A2.item"), item_json("Alan Wake 2 DLC", &game, "IrisDlc", "Iris"))?;
        std::fs::write(manifests.join("notes.txt"), "x")?;
        let Shelf::Read(games) = read(&pc) else { return Err(crate::core::error::AppError::NotFound("shelf".into())) };
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].exe, Some(game.join(r"Binaries\Win64\Game.exe")));
        std::fs::remove_dir_all(pc_dir)?;
        Ok(())
    }
}
