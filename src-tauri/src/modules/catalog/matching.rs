//! Catalog entries ↔ library games. Pure.
//!
//! A game matches an entry when the cleaned base names agree
//! (`core::title::normalize_title` of `title_clean::clean`), from the game's
//! title or its install folder's name. The entry may be an update when it
//! names a newer version than the folder does, or — with no comparable
//! versions — when it was uploaded after the game was added.

use super::model::LibraryMatch;
use super::title_clean;
use crate::core::title::normalize_title;

/// A library game as matching needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryGame {
    /// Comparison keys (title and folder name), never empty strings.
    pub keys: Vec<String>,
    pub added_at: i64,
    /// The version the install folder's name carries (`Game v1.2`), if any.
    pub version: Option<String>,
}

impl LibraryGame {
    pub fn new(title: &str, install_dir: &str, added_at: i64) -> Self {
        let folder = install_dir.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default();
        let from_folder = title_clean::clean(folder);
        let mut keys = Vec::new();
        for name in [title_clean::clean(title).title, from_folder.title] {
            let key = normalize_title(&name);
            if !key.is_empty() && !keys.contains(&key) {
                keys.push(key);
            }
        }
        Self { keys, added_at, version: from_folder.version }
    }
}

/// The library status of an entry with cover key `key`.
pub fn library_match(key: &str, upload_ts: Option<i64>, version: Option<&str>, games: &[LibraryGame]) -> LibraryMatch {
    let Some(game) = games.iter().find(|g| g.keys.iter().any(|k| k == key)) else {
        return LibraryMatch::None;
    };
    if let (Some(theirs), Some(ours)) = (version.and_then(parse_version), game.version.as_deref().and_then(parse_version))
        && theirs.0 == ours.0
    {
        return if theirs.1 > ours.1 { LibraryMatch::PossibleUpdate } else { LibraryMatch::Installed };
    }
    if upload_ts.is_some_and(|t| t > game.added_at) {
        return LibraryMatch::PossibleUpdate;
    }
    match (version, game.version.as_deref()) {
        (Some(a), Some(b)) if !a.eq_ignore_ascii_case(b) => LibraryMatch::PossibleUpdate,
        _ => LibraryMatch::Installed,
    }
}

/// `v1.2.10` → (`false`, [1, 2, 10]); `Build 123` → (`true`, [123]).
/// Builds and versions do not compare with each other.
fn parse_version(text: &str) -> Option<(bool, Vec<u64>)> {
    let lower = text.trim().to_ascii_lowercase();
    let (is_build, rest) = match lower.strip_prefix("build") {
        Some(rest) => (true, rest.trim()),
        None => (false, lower.trim_start_matches('v')),
    };
    let numbers: Vec<u64> = rest
        .split(|c: char| !c.is_ascii_digit())
        .take_while(|part| !part.is_empty())
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    (!numbers.is_empty()).then_some((is_build, numbers))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(title: &str, dir: &str, added_at: i64) -> LibraryGame {
        LibraryGame::new(title, dir, added_at)
    }

    #[test]
    fn names_match_through_cleaning_and_folders() {
        let g = game("ELDEN RING", "D:\\Games\\Elden Ring Deluxe Edition v1.10\\", 100);
        assert_eq!(g.keys, ["elden ring"]);
        assert_eq!(g.version.as_deref(), Some("v1.10"));
        let by_folder = game("eldenring", "D:\\Games\\Elden Ring", 100);
        assert!(by_folder.keys.contains(&"elden ring".to_owned()), "{:?}", by_folder.keys);
        assert_eq!(library_match("hades", None, None, &[g]), LibraryMatch::None);
    }

    #[test]
    fn installed_versus_possible_update() {
        let games = [game("Hollow Knight: Silksong", "D:\\Games\\Hollow Knight Silksong v1.0.28324", 1_000)];
        let key = "hollow knight silksong";
        assert_eq!(library_match(key, Some(5_000), Some("v1.0.28324"), &games), LibraryMatch::Installed, "same version, later upload");
        assert_eq!(library_match(key, Some(500), Some("v1.0.29000"), &games), LibraryMatch::PossibleUpdate, "newer version wins over dates");
        assert_eq!(library_match(key, Some(5_000), Some("v1.0.20000"), &games), LibraryMatch::Installed, "an older release is not an update");

        let plain = [game("Hades", "C:\\Games\\Hades", 1_000)];
        assert_eq!(library_match("hades", Some(999), None, &plain), LibraryMatch::Installed);
        assert_eq!(library_match("hades", Some(1_001), None, &plain), LibraryMatch::PossibleUpdate, "uploaded after the game was added");
        assert_eq!(library_match("hades", None, Some("v1.38"), &plain), LibraryMatch::Installed, "no installed version to compare");

        let built = [game("Hades II", "C:\\Games\\Hades II Build 100", 1_000)];
        assert_eq!(library_match("hades 2", Some(10), Some("v1.2"), &built), LibraryMatch::PossibleUpdate, "build and version differ");
        assert_eq!(library_match("hades 2", Some(10), Some("Build 99"), &built), LibraryMatch::Installed);
        assert_eq!(library_match("hades 2", Some(10), Some("Build 101"), &built), LibraryMatch::PossibleUpdate);
    }

    #[test]
    fn versions_parse_by_kind() {
        assert_eq!(parse_version("v1.2.10"), Some((false, vec![1, 2, 10])));
        assert_eq!(parse_version("Build 15466681"), Some((true, vec![15_466_681])));
        assert_eq!(parse_version("1.0.28324"), Some((false, vec![1, 0, 28_324])));
        assert_eq!(parse_version("v4.04a_redkit_update_2"), Some((false, vec![4, 4])));
        assert_eq!(parse_version("beta"), None);
    }
}
