//! GOG: Galaxy (or the offline installer) leaves `HKLM\SOFTWARE\GOG.com\Games\<id>`
//! (`gameID`, `gameName`, `path`, `exe`, `dependsOn`), and every install has an
//! Inno uninstall key `<id>_is1` with `Publisher` = `GOG.com`. The game's own
//! `goggame-<id>.info` names its primary play task. Read without Galaxy: GOG
//! games start from their `.exe`, so there is no link and no switch.

use std::path::PathBuf;

use serde::Deserialize;

use super::records::{Hive, Records, decode_text, read_capped};
use super::{Shelf, Store, StoreRecord, UNINSTALL_KEYS, inside};

const GAMES_KEYS: [&str; 2] = [r"SOFTWARE\WOW6432Node\GOG.com\Games", r"SOFTWARE\GOG.com\Games"];
const ROOT_KEYS: [&str; 2] = [r"SOFTWARE\WOW6432Node\GOG.com", r"SOFTWARE\GOG.com"];
const MAX_INFO_BYTES: u64 = 256 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawInfo {
    #[serde(default)]
    game_id: Option<String>,
    #[serde(default)]
    root_game_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    play_tasks: Vec<RawTask>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTask {
    #[serde(default)]
    is_primary: bool,
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

/// What `goggame-<id>.info` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub name: Option<String>,
    /// The primary play task's file, relative to the game's folder.
    pub play: Option<String>,
    /// A DLC names another game as its root.
    pub is_dlc: bool,
}

pub fn parse_goggame_info(text: &str) -> Option<Info> {
    let raw: RawInfo = serde_json::from_str(text).ok()?;
    let is_dlc = matches!((&raw.game_id, &raw.root_game_id), (Some(id), Some(root)) if id != root);
    let play = raw
        .play_tasks
        .iter()
        .find(|t| t.is_primary && t.kind.as_deref().is_none_or(|k| k.eq_ignore_ascii_case("FileTask")))
        .and_then(|t| t.path.clone())
        .filter(|p| !p.trim().is_empty());
    Some(Info { name: raw.name.filter(|n| !n.trim().is_empty()), play, is_dlc })
}

/// A GOG product id is a number.
pub fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.parse::<u64>().is_ok()
}

pub fn read(records: &dyn Records) -> Shelf {
    let mut games: Vec<StoreRecord> = Vec::new();
    let mut present = ROOT_KEYS.iter().any(|k| records.subkeys(Hive::Machine, k).is_some());
    for key in GAMES_KEYS {
        for id in records.subkeys(Hive::Machine, key).unwrap_or_default() {
            let at = format!(r"{key}\{id}");
            let value = |name: &str| records.value(Hive::Machine, &at, name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
            let id = value("gameID").unwrap_or(id);
            if !is_id(&id) || value("dependsOn").is_some() || games.iter().any(|g| g.store_id == id) {
                continue;
            }
            let Some(dir) = value("path").and_then(|p| crate::core::store_roots::absolute(&p)) else { continue };
            let info = info_of(&dir, &id);
            if info.as_ref().is_some_and(|i| i.is_dlc) {
                continue;
            }
            let exe = value("exe")
                .and_then(|e| crate::core::store_roots::absolute(&e))
                .or_else(|| info.as_ref().and_then(|i| i.play.as_deref()).and_then(|p| inside(&dir, p)));
            let title = value("gameName").or_else(|| info.and_then(|i| i.name)).unwrap_or_else(|| id.clone());
            games.push(StoreRecord { store: Store::Gog, store_id: id, title, install_dir: dir, exe, size: None });
        }
    }
    // The offline installers write only their uninstall key.
    for key in UNINSTALL_KEYS {
        for name in records.subkeys(Hive::Machine, key).unwrap_or_default() {
            let Some(id) = name.strip_suffix("_is1").filter(|id| is_id(id)) else { continue };
            let at = format!(r"{key}\{name}");
            if records.value(Hive::Machine, &at, "Publisher").is_none_or(|p| p.trim() != "GOG.com") {
                continue;
            }
            present = true;
            if games.iter().any(|g| g.store_id == id) {
                continue;
            }
            let Some(dir) = records.value(Hive::Machine, &at, "InstallLocation").and_then(|p| crate::core::store_roots::absolute(&p)) else { continue };
            let info = info_of(&dir, id);
            if info.as_ref().is_some_and(|i| i.is_dlc) {
                continue;
            }
            let exe = info.as_ref().and_then(|i| i.play.as_deref()).and_then(|p| inside(&dir, p));
            let title = records
                .value(Hive::Machine, &at, "DisplayName")
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
                .or_else(|| info.and_then(|i| i.name))
                .unwrap_or_else(|| id.to_owned());
            games.push(StoreRecord { store: Store::Gog, store_id: id.to_owned(), title, install_dir: dir, exe, size: None });
        }
    }
    if games.is_empty() && !present { Shelf::NotInstalled } else { Shelf::Read(games) }
}

fn info_of(dir: &std::path::Path, id: &str) -> Option<Info> {
    let path: PathBuf = dir.join(format!("goggame-{id}.info"));
    read_capped(&path, MAX_INFO_BYTES).and_then(|b| decode_text(&b)).and_then(|t| parse_goggame_info(&t))
}

#[cfg(test)]
mod tests {
    use super::super::records::fake::FakePc;
    use super::*;
    use crate::core::error::{AppError, AppResult};
    use crate::core::test_support::scratch;

    const INFO: &str = r#"{
        "gameId": "1423049311", "rootGameId": "1423049311", "name": "Cyberpunk 2077",
        "playTasks": [
            { "category": "launcher", "isPrimary": false, "path": "REDprelauncher.exe", "type": "FileTask" },
            { "category": "game", "isPrimary": true, "path": "bin\\x64\\Cyberpunk2077.exe", "type": "FileTask" }
        ]
    }"#;

    #[test]
    fn the_info_file_names_the_primary_task() {
        assert_eq!(
            parse_goggame_info(INFO),
            Some(Info { name: Some("Cyberpunk 2077".into()), play: Some(r"bin\x64\Cyberpunk2077.exe".into()), is_dlc: false })
        );
        let dlc = INFO.replace("\"rootGameId\": \"1423049311\"", "\"rootGameId\": \"1\"");
        assert!(parse_goggame_info(&dlc).is_some_and(|i| i.is_dlc));
        assert_eq!(parse_goggame_info("not json"), None);
    }

    #[test]
    fn games_come_from_galaxy_keys_or_offline_installers() -> AppResult<()> {
        let root = scratch("gog")?;
        let cyberpunk = root.join("Cyberpunk 2077");
        let disco = root.join("Disco Elysium");
        std::fs::create_dir_all(&cyberpunk)?;
        std::fs::create_dir_all(&disco)?;
        std::fs::write(cyberpunk.join("goggame-1423049311.info"), INFO)?;

        let mut pc = FakePc::default();
        assert!(matches!(read(&pc), Shelf::NotInstalled));
        let galaxy = format!(r"{}\1423049311", GAMES_KEYS[0]);
        pc.key(Hive::Machine, &galaxy, &[("gameID", "1423049311"), ("gameName", "Cyberpunk 2077"), ("path", &cyberpunk.to_string_lossy())]);
        pc.key(Hive::Machine, &format!(r"{}\1256", GAMES_KEYS[0]), &[("gameID", "1256"), ("path", &cyberpunk.to_string_lossy()), ("dependsOn", "1423049311")]);
        let offline = format!(r"{}\1771589310_is1", UNINSTALL_KEYS[0]);
        pc.key(Hive::Machine, &offline, &[("Publisher", "GOG.com"), ("DisplayName", "Disco Elysium"), ("InstallLocation", &disco.to_string_lossy())]);
        pc.key(Hive::Machine, &format!(r"{}\42_is1", UNINSTALL_KEYS[0]), &[("Publisher", "Someone else"), ("InstallLocation", r"C:\X")]);

        let Shelf::Read(games) = read(&pc) else { return Err(AppError::NotFound("shelf".into())) };
        let got: Vec<_> = games.iter().map(|g| (g.store_id.as_str(), g.title.as_str(), g.exe.clone())).collect();
        assert_eq!(
            got,
            [
                ("1423049311", "Cyberpunk 2077", Some(cyberpunk.join(r"bin\x64\Cyberpunk2077.exe"))),
                ("1771589310", "Disco Elysium", None),
            ]
        );
        std::fs::remove_dir_all(root)?;
        Ok(())
    }
}
