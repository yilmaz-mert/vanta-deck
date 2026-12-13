//! Game titles as they are compared across sources (manifest, SteamGridDB,
//! the Steam store), which spell the same game differently.
//!
//! # Interface
//! - [`normalize_title`] — the comparison key.
//! - [`match_score`] — how well a search result's name fits the title we are
//!   looking for; `None` for a companion product (toolkit, soundtrack, demo…)
//!   the title does not ask for.

/// Lowercase alphanumeric words; apostrophes and ™®© vanish, `&` → `and`,
/// roman numerals II–X → digits.
pub fn normalize_title(title: &str) -> String {
    let mut text = String::with_capacity(title.len());
    for ch in title.chars() {
        match ch {
            '&' => text.push_str(" and "),
            // `cloud_save` hashes this key into `sa-` ids: changing what it
            // yields orphans existing backups.
            '\'' | '’' | '™' | '®' | '©' => {}
            c if c.is_alphanumeric() => text.extend(c.to_lowercase()),
            _ => text.push(' '),
        }
    }
    text.split_whitespace()
        .map(|w| match w {
            "ii" => "2",
            "iii" => "3",
            "iv" => "4",
            "v" => "5",
            "vi" => "6",
            "vii" => "7",
            "viii" => "8",
            "ix" => "9",
            "x" => "10",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Words (or word pairs) that mark something sold next to a game.
const COMPANIONS: &[&str] = &[
    "toolkit",
    "sdk",
    "mod",
    "soundtrack",
    "ost",
    "artbook",
    "art book",
    "dedicated server",
    "demo",
    "beta",
    "test server",
    "playtest",
    "dlc",
];

/// `phrase` appears in `key` as whole words.
pub fn has_words(key: &str, phrase: &str) -> bool {
    format!(" {key} ").contains(&format!(" {phrase} "))
}

/// Higher is better. `None` rejects the candidate outright.
pub fn match_score(wanted: &str, candidate: &str) -> Option<u32> {
    let (wanted, candidate) = (normalize_title(wanted), normalize_title(candidate));
    if wanted.is_empty() || candidate.is_empty() {
        return None;
    }
    if COMPANIONS.iter().any(|c| has_words(&candidate, c) && !has_words(&wanted, c)) {
        return None;
    }
    if candidate == wanted || candidate.replace(' ', "") == wanted.replace(' ', "") {
        return Some(1000);
    }
    if candidate.starts_with(&format!("{wanted} ")) {
        return Some(600);
    }
    if wanted.starts_with(&format!("{candidate} ")) {
        return Some(400);
    }
    let words: Vec<&str> = wanted.split(' ').collect();
    let shared = words.iter().filter(|w| has_words(&candidate, w)).count();
    // A result sharing no word may still be right (abbreviated folder names).
    Some(1 + u32::try_from(shared * 300 / words.len()).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn punctuation_does_not_tell_titles_apart() {
        assert_eq!(normalize_title("Baldur's Gate 3"), normalize_title("Baldurs Gate 3"));
        assert_eq!(match_score("Baldurs Gate 3", "Baldur’s Gate III"), Some(1000));
        assert_eq!(match_score("Helldivers 2", "HELLDIVERS™ 2"), Some(1000));
        assert_eq!(match_score("Oxygen Not Included", "OxygenNotIncluded"), Some(1000));
    }

    #[test]
    fn companion_products_are_rejected() {
        for name in ["Baldur's Gate 3 Toolkit", "Baldur's Gate 3 SDK", "Baldur's Gate 3 - Soundtrack"] {
            assert_eq!(match_score("Baldurs Gate 3", name), None, "{name}");
        }
        assert_eq!(match_score("Valheim", "Valheim Dedicated Server"), None);
        assert_eq!(match_score("PEAK", "PEAK Playtest"), None);
    }

    #[test]
    fn a_title_may_ask_for_a_companion_word_itself() {
        assert_eq!(match_score("Beta Decay", "Beta Decay"), Some(1000));
        assert!(match_score("Portal Demo", "Portal Demo").is_some());
        // "Modern" is not "mod".
        assert!(match_score("Warfare", "Modern Warfare").is_some());
    }

    #[test]
    fn closer_names_score_higher() {
        let score = |c| match_score("Rainbow Six Siege", c).unwrap_or(0);
        assert!(score("Rainbow Six Siege") > score("Rainbow Six Siege X"));
        assert!(score("Rainbow Six Siege X") > score("Rainbow Six Vegas"));
        assert!(score("Rainbow Six Vegas") > score("Something Else"));
    }
}
