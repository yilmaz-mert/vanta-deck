//! Who packed a game that came from no store.
//!
//! # Interface
//! - [`of_download`] — from the finished download that was installed into the
//!   game's folder: its name carries the group's. Pure.
//! - [`in_folder`] — from what a repack leaves in the game's folder. Reads the
//!   disk: call it off the runtime.
//!
//! What neither of them says stays unknown; a folder that several games share
//! says nothing about any of them.

use std::path::Path;

use super::model::Origin;
use super::scanner::path_key;

/// A finished download that was installed (`completed_torrents`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub name: String,
    pub folder: String,
}

/// The group that packed the game in `install_dir`. `installed`: newest first.
/// `folders`: those of every game of the library, this one's too.
///
/// An old installer may name the folder above the game's: that one counts
/// while no other game lies in it. The closest folder wins.
pub fn of_download(install_dir: &str, installed: &[Installed], folders: &[String]) -> Option<Origin> {
    let game = path_key(install_dir);
    let within = |dir: &str, folder: &str| dir.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'));
    let its_own = |folder: &str| game == folder || folders.iter().filter(|dir| within(&path_key(dir), folder)).count() == 1;
    let mut closest: Option<(usize, &str)> = None;
    for download in installed {
        let folder = path_key(&download.folder);
        if !folder.is_empty() && within(&game, &folder) && closest.is_none_or(|(len, _)| folder.len() > len) && its_own(&folder) {
            closest = Some((folder.len(), &download.name));
        }
    }
    named_in(closest?.1)
}

/// The one group a download's name names; two of them say nothing.
fn named_in(name: &str) -> Option<Origin> {
    let mut found = None;
    for word in name.split(|c: char| !c.is_alphanumeric()) {
        let Some(origin) = group(word) else { continue };
        if found.is_some_and(|other| other != origin) {
            return None;
        }
        found = Some(origin);
    }
    found
}

fn group(word: &str) -> Option<Origin> {
    // KaOs sign with their whole name too.
    let word = if word.eq_ignore_ascii_case("KaOsKrew") { "kaos" } else { word };
    Origin::ALL.into_iter().find(|origin| word.eq_ignore_ascii_case(origin.as_str()))
}

/// FitGirl leaves the list of the game's files in its folder. An uninstaller's
/// folder (DODI) is no proof: others have one too.
pub fn in_folder(install_dir: &str) -> Option<Origin> {
    Path::new(install_dir).join("_Redist").join("fitgirl.md5").is_file().then_some(Origin::Fitgirl)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(name: &str, folder: &str) -> Installed {
        Installed { name: name.into(), folder: folder.into() }
    }

    fn folders(dirs: &[&str]) -> Vec<String> {
        dirs.iter().map(|d| (*d).to_owned()).collect()
    }

    #[test]
    fn the_origin_comes_from_the_download_or_the_folder() -> std::io::Result<()> {
        let hades = r"D:\Games\Hades";
        let of = |name: &str| of_download(hades, &[installed(name, "d:/games/hades/")], &folders(&[hades]));
        assert_eq!(of("Hades (v1.38, MULTi12) [FitGirl Repack]"), Some(Origin::Fitgirl));
        assert_eq!(of("Hades-[DODI Repack]"), Some(Origin::Dodi));
        assert_eq!(of("Hades.MULTi12-ElAmigos"), Some(Origin::Elamigos));
        assert_eq!(of("Hades.REPACK-KaOs"), Some(Origin::Kaos));
        assert_eq!(of("Hades v1.38 KaOsKrew"), Some(Origin::Kaos));
        assert_eq!(of("Hades"), None);
        assert_eq!(of("Hades: The Melodist"), None, "only a whole word");
        assert_eq!(of("Hades FitGirl vs DODI"), None, "two groups");
        assert_eq!(of_download(hades, &[installed("Hades II FitGirl", r"D:\Games\Hades II")], &folders(&[hades])), None, "another folder");

        // The closest folder wins, and of one folder the last installation.
        let twice = [
            installed("Hades DODI", hades),
            installed("Hades FitGirl", hades),
            installed("Hades KaOs", r"D:\Games"),
        ];
        assert_eq!(of_download(hades, &twice, &folders(&[hades])), Some(Origin::Dodi));

        let root = std::env::temp_dir().join(format!("vanta-origin-{}", uuid::Uuid::new_v4()));
        let game = root.to_string_lossy().into_owned();
        std::fs::create_dir_all(root.join("_Redist"))?;
        assert_eq!(in_folder(&game), None);
        std::fs::write(root.join("_Redist").join("fitgirl.md5"), "")?;
        let found = in_folder(&game);
        std::fs::remove_dir_all(&root)?;
        assert_eq!(found, Some(Origin::Fitgirl));
        Ok(())
    }

    #[test]
    fn a_shared_folder_says_nothing() {
        let (hades, celeste) = (r"D:\Games\Hades", r"D:\Games\Celeste");
        let shared = [installed("Celeste FitGirl", r"D:\Games")];
        assert_eq!(of_download(hades, &shared, &folders(&[hades, celeste])), None);
        assert_eq!(of_download(celeste, &shared, &folders(&[celeste])), Some(Origin::Fitgirl), "the only game in it");
        assert_eq!(of_download(r"D:\Games2\Hades", &shared, &folders(&[r"D:\Games2\Hades"])), None, "only a similar name");
        assert_eq!(of_download(hades, &[installed("Hades FitGirl", hades)], &folders(&[hades, r"D:\Games\Hades\Mod"])), Some(Origin::Fitgirl), "its own folder");
    }
}
