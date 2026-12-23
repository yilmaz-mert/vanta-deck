//! What the library does with a game the torrent module just put on the disk
//! (`DomainEvent::GameInstalled`).
//!
//! # Interface
//! - [`judge`]: the library has it, it is added, or the user picks. Pure.
//! - [`loose_exe`]: a program right in the folder the library does not know,
//!   which a scan passes over when it takes the folder for one of several
//!   games. Blocking.
//!
//! The folder may be one that other games live in (the user chose it): a game
//! found further down is this one only when a name says so. In doubt the user
//! picks; nothing here is guessed.

use std::collections::HashSet;
use std::path::Path;

use super::model::NewGame;
use super::scanner::{self, ScanReport, path_key};
use crate::core::title::named_alike;

/// A game of the library.
#[derive(Debug, Clone, Copy)]
pub struct Known<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub install_dir: &'a str,
    pub exe_path: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The id of the game it is.
    Already(String),
    Add(NewGame),
    Pick,
}

/// `title`: the name the download gives the game; `report`: a scan of
/// `folder`; `loose`: [`loose_exe`].
pub fn judge(folder: &str, title: &str, games: &[Known<'_>], report: &ScanReport, loose: bool) -> Verdict {
    let root = path_key(folder);
    let here = |dir: &str| path_key(dir) == root;
    let below = |path: &str| path_key(path).strip_prefix(&root).is_some_and(|rest| rest.starts_with('\\'));
    // The folder is the game's own by its name, or the other name is the game's.
    let own_folder = Path::new(folder).file_name().is_some_and(|name| named_alike(&name.to_string_lossy(), title));
    let is_it = |other: &str| own_folder || named_alike(other, title);

    let new_below = report.candidates.iter().any(|c| !c.already_added && !here(&c.install_dir));
    if !new_below && let Some(game) = games.iter().find(|g| here(g.install_dir) && is_it(g.title)) {
        return Verdict::Already(game.id.to_owned());
    }
    // A program the scan passed over may be the new game.
    let passed_over = loose && !report.candidates.iter().any(|c| here(&c.install_dir));
    if passed_over {
        return Verdict::Pick;
    }
    if report.candidates.iter().all(|c| c.already_added) {
        let mut inside = games.iter().filter(|g| here(g.install_dir) || below(g.install_dir) || below(g.exe_path));
        return match (inside.next(), inside.next()) {
            (Some(game), None) if is_it(game.title) => Verdict::Already(game.id.to_owned()),
            _ => Verdict::Pick,
        };
    }
    match scanner::clear_game(report) {
        Some((found, exe)) if here(&found.install_dir) || is_it(&found.title) => {
            Verdict::Add(NewGame { title: title.to_owned(), exe_path: exe.path.clone(), install_dir: found.install_dir.clone() })
        }
        _ => Verdict::Pick,
    }
}

/// `known`: the library's programs, in lower case.
pub fn loose_exe(folder: &Path, known: &HashSet<String>) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else { return false };
    entries.flatten().any(|entry| {
        let path = entry.path();
        let is_exe = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
        let playable = || path.file_stem().is_some_and(|stem| !scanner::is_noise(&stem.to_string_lossy()));
        is_exe && playable() && !known.contains(&path.to_string_lossy().to_lowercase())
    })
}

#[cfg(test)]
mod tests {
    use super::super::scanner::scan;
    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::scratch;

    /// The verdict on `folder` with these programs under `base` on the disk;
    /// `library` = (id, title, folder, program), as the library has them.
    fn verdict(base: &Path, exes: &[&str], folder: &str, title: &str, library: &[(&str, &str, &str, &str)]) -> AppResult<Verdict> {
        for exe in exes {
            let path = base.join(exe);
            std::fs::create_dir_all(path.parent().unwrap_or(base))?;
            std::fs::write(path, vec![0_u8; 200 * 1024])?;
        }
        let text = |path: &str| base.join(path).to_string_lossy().into_owned();
        let stored: Vec<[String; 4]> =
            library.iter().map(|(id, title, dir, exe)| [(*id).to_owned(), (*title).to_owned(), text(dir), text(exe)]).collect();
        let games: Vec<Known<'_>> =
            stored.iter().map(|[id, title, install_dir, exe_path]| Known { id, title, install_dir, exe_path }).collect();
        let known: HashSet<String> = games.iter().map(|g| g.exe_path.to_lowercase()).collect();
        let root = base.join(folder);
        let report = scan(&root, &known, &HashSet::new(), &HashSet::new());
        let found = judge(&root.to_string_lossy(), title, &games, &report, loose_exe(&root, &known));
        std::fs::remove_dir_all(base)?;
        Ok(found)
    }

    fn already(id: &str) -> Verdict {
        Verdict::Already(id.into())
    }

    #[test]
    fn a_new_game_is_added_under_the_name_of_its_download() -> AppResult<()> {
        let base = scratch("installed-new")?;
        let found = verdict(&base, &[r"Hades\x64\Hades.exe"], "Hades", "Hades", &[])?;
        let text = |path: &str| base.join(path).to_string_lossy().into_owned();
        assert_eq!(found, Verdict::Add(NewGame { title: "Hades".into(), exe_path: text(r"Hades\x64\Hades.exe"), install_dir: text("Hades") }));
        assert_eq!(verdict(&scratch("installed-none")?, &[r"Hades\unins000.exe"], "Hades", "Hades", &[])?, Verdict::Pick, "nothing to play was found");
        Ok(())
    }

    #[test]
    fn a_game_installed_again_is_the_one_the_library_has() -> AppResult<()> {
        let own = ("h", "Hades", "Hades", r"Hades\Hades.exe");
        assert_eq!(verdict(&scratch("installed-again")?, &[r"Hades\Hades.exe"], "Hades", "Hades", &[own])?, already("h"));
        let renamed = ("h", "My roguelike", "Hades", r"Hades\Hades.exe");
        assert_eq!(verdict(&scratch("installed-renamed")?, &[r"Hades\Hades.exe"], "Hades", "Hades", &[renamed])?, already("h"), "its folder says it");
        let other_exe = ("h", "Hades", "Hades", r"Hades\old.exe");
        assert_eq!(verdict(&scratch("installed-old-exe")?, &[r"Hades\Hades.exe"], "Hades", "Hades", &[other_exe])?, already("h"), "not a second entry");
        let deeper = ("h", "Hades", r"Hades\Hades v1", r"Hades\Hades v1\Hades.exe");
        assert_eq!(verdict(&scratch("installed-deeper")?, &[r"Hades\Hades v1\Hades.exe"], "Hades", "Hades", &[deeper])?, already("h"));
        Ok(())
    }

    #[test]
    fn another_game_in_a_shared_folder_is_never_taken_for_the_new_one() -> AppResult<()> {
        let celeste = ("c", "Celeste", r"Games\Celeste", r"Games\Celeste\Celeste.exe");
        let there = r"Games\Celeste\Celeste.exe";
        let tool = ("t", "Tool", "Games", r"Games\Tool.exe");
        for (name, exes, library) in [
            ("beside it", vec![there, r"Games\Hades.exe"], vec![celeste]),
            ("in a folder of its own", vec![there, r"Games\Hades\Hades.exe"], vec![celeste]),
            ("not found by the scan", vec![there, r"Games\Hades\unins000.exe"], vec![celeste]),
            ("the folder belongs to another entry", vec![r"Games\Tool.exe", r"Games\Hades.exe"], vec![tool]),
            ("and holds more", vec![r"Games\Tool.exe", r"Games\Hades\Hades.exe"], vec![tool]),
            ("a neighbour nobody added", vec![there, r"Games\Hades.exe"], vec![]),
        ] {
            let found = verdict(&scratch("installed-shared")?, &exes, "Games", "Hades", &library)?;
            let its_own = matches!(&found, Verdict::Add(game) if game.exe_path.ends_with(r"\Hades.exe"));
            assert!(found == Verdict::Pick || its_own, "{name}: {found:?}");
        }
        Ok(())
    }
}
