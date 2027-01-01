//! Game titles as they are compared across sources (manifest, SteamGridDB,
//! the Steam store), which spell the same game differently.
//!
//! # Interface
//! - [`normalize_title`] — the comparison key.
//! - [`match_key`] — the same for names from outside that may drop accents
//!   (`Ragnarok` for `Ragnarök`); never stored. [`match_words`] keeps how
//!   each word was written next to it.
//! - [`plain_key`] — a film's or a show's name as it is compared and stored:
//!   without accents, and its numerals stay as they are.
//! - [`match_score`] — how well a search result's name fits the title we are
//!   looking for; `None` for a companion product (toolkit, soundtrack, demo…)
//!   the title does not ask for.

/// Lowercase alphanumeric words; apostrophes and ™®© vanish, `&` → `and`,
/// roman numerals II–X → digits.
pub fn normalize_title(title: &str) -> String {
    spaced(title).split_whitespace().map(numeral).collect::<Vec<_>>().join(" ")
}

/// Lowercase words between spaces, before the numerals.
fn spaced(title: &str) -> String {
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
    text
}

fn numeral(word: &str) -> &str {
    match word {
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
    }
}

/// [`normalize_title`] of `title` with its accents taken off: a folder is
/// named `Ragnarok`, the store says `Ragnarök`. Only for comparing: stored
/// keys stay with [`normalize_title`].
pub fn match_key(title: &str) -> String {
    normalize_title(&without_accents(title))
}

/// The words of [`match_key`], each with how it was written: the X of
/// "Series X" is `("10", "x")`, a sequel's number `("10", "10")`.
pub fn match_words(title: &str) -> Vec<(String, String)> {
    spaced(&without_accents(title)).split_whitespace().map(|w| (numeral(w).to_owned(), w.to_owned())).collect()
}

/// `Kıyı Feneri` and `KIYI.FENERI` are one; `V` stays a letter and `X` too.
pub fn plain_key(title: &str) -> String {
    spaced(&without_accents(title)).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn without_accents(title: &str) -> String {
    let mut text = String::with_capacity(title.len());
    for ch in title.chars().flat_map(char::to_lowercase) {
        let plain = match ch {
            '\u{300}'..='\u{36f}' => "", // an accent of its own
            'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
            'æ' => "ae",
            'ç' | 'ć' | 'č' => "c",
            'ď' | 'ð' => "d",
            'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
            'ğ' => "g",
            'ì'..='ï' | 'ī' | 'į' | 'ı' => "i",
            'ł' => "l",
            'ñ' | 'ń' | 'ň' => "n",
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => "o",
            'œ' => "oe",
            'ř' => "r",
            'ś' | 'ş' | 'ș' | 'š' => "s",
            'ß' => "ss",
            'ţ' | 'ț' | 'ť' => "t",
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            other => {
                text.push(other);
                continue;
            }
        };
        text.push_str(plain);
    }
    text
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

/// One name holds all the words of the other ([`match_key`]): a game's folder
/// or title and the name of the download it came from.
pub fn named_alike(a: &str, b: &str) -> bool {
    let (a, b) = (match_key(a), match_key(b));
    !a.is_empty() && !b.is_empty() && (has_words(&a, &b) || has_words(&b, &a))
}

/// Higher is better. `None` rejects the candidate outright.
pub fn match_score(wanted: &str, candidate: &str) -> Option<u32> {
    let (wanted, candidate) = (match_key(wanted), match_key(candidate));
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
    fn accents_do_not_tell_titles_apart_but_stay_in_the_stored_key() {
        assert_eq!(match_score("God of War Ragnarok", "God of War Ragnarök"), Some(1000));
        assert_eq!(match_score("Pokemon", "Poke\u{301}mon"), Some(1000));
        assert_eq!(match_key("Çılgın İşler"), "cilgin isler");
        assert_eq!(normalize_title("Ragnarök"), "ragnarök", "backup ids are made of this key");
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
