//! Ubisoft Connect: `HKLM\SOFTWARE\Ubisoft\Launcher` (the 32-bit view) is
//! there while it is installed; `Installs\<id>\InstallDir` per game. The
//! game's name is its uninstall key's (`Uplay Install <id>`), else its folder's.
//! The launcher names no `.exe`: the folder's best one is picked like a scan's.
//!
//! Started through `uplay://launch/<id>/0`, the id a number.

use super::records::{Hive, Records};
use super::{Shelf, Store, StoreRecord, UNINSTALL_KEYS};
use crate::modules::library::scanner;

const LAUNCHER_KEYS: [&str; 2] = [r"SOFTWARE\WOW6432Node\Ubisoft\Launcher", r"SOFTWARE\Ubisoft\Launcher"];

/// A Ubisoft game id is a number.
pub fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 10 && id.parse::<u32>().is_ok()
}

pub fn launch_url(id: &str) -> Option<String> {
    is_id(id).then(|| format!("uplay://launch/{id}/0"))
}

pub fn read(records: &dyn Records) -> Shelf {
    let Some(launcher) = LAUNCHER_KEYS.into_iter().find(|k| records.subkeys(Hive::Machine, k).is_some()) else {
        return Shelf::NotInstalled;
    };
    let installs = format!(r"{launcher}\Installs");
    let mut games = Vec::new();
    for id in records.subkeys(Hive::Machine, &installs).unwrap_or_default() {
        if !is_id(&id) {
            continue;
        }
        let Some(dir) = records.value(Hive::Machine, &format!(r"{installs}\{id}"), "InstallDir").and_then(|p| crate::core::store_roots::absolute(&p))
        else {
            continue;
        };
        let named = UNINSTALL_KEYS.iter().find_map(|key| {
            records.value(Hive::Machine, &format!(r"{key}\Uplay Install {id}"), "DisplayName").map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
        });
        let title = named.unwrap_or_else(|| dir.file_name().map(|f| scanner::clean_title(&f.to_string_lossy())).unwrap_or_else(|| id.clone()));
        games.push(StoreRecord { store: Store::Ubisoft, store_id: id, title, install_dir: dir, exe: None, size: None });
    }
    Shelf::Read(games)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::records::fake::FakePc;
    use super::*;
    use crate::core::error::{AppError, AppResult};

    #[test]
    fn games_are_read_from_installs_and_named_by_their_uninstall_key() -> AppResult<()> {
        let mut pc = FakePc::default();
        assert!(matches!(read(&pc), Shelf::NotInstalled));
        pc.key(Hive::Machine, LAUNCHER_KEYS[0], &[("InstallDir", r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\")]);
        assert!(matches!(read(&pc), Shelf::Read(ref g) if g.is_empty()), "installed, Installs empty: as on this PC");

        let installs = format!(r"{}\Installs", LAUNCHER_KEYS[0]);
        pc.key(Hive::Machine, &format!(r"{installs}\4553"), &[("InstallDir", "C:/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Anno 1800/")]);
        pc.key(Hive::Machine, &format!(r"{installs}\5059"), &[("InstallDir", "D:/Ubisoft/Assassins_Creed_Mirage/")]);
        pc.key(Hive::Machine, &format!(r"{installs}\nope"), &[("InstallDir", "D:/X/")]);
        pc.key(Hive::Machine, &format!(r"{}\Uplay Install 4553", UNINSTALL_KEYS[0]), &[("DisplayName", "Anno 1800")]);
        let Shelf::Read(games) = read(&pc) else { return Err(AppError::NotFound("shelf".into())) };
        let got: Vec<_> = games.iter().map(|g| (g.store_id.as_str(), g.title.as_str(), g.install_dir.clone())).collect();
        assert_eq!(
            got,
            [
                ("4553", "Anno 1800", PathBuf::from(r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games\Anno 1800")),
                ("5059", "Assassins Creed Mirage", PathBuf::from(r"D:\Ubisoft\Assassins_Creed_Mirage")),
            ]
        );
        Ok(())
    }

    #[test]
    fn the_link_takes_a_number_only() {
        assert_eq!(launch_url("4553").as_deref(), Some("uplay://launch/4553/0"));
        for bad in ["", "45a", "1/../2", "99999999999"] {
            assert_eq!(launch_url(bad), None, "{bad}");
        }
    }
}
