//! How long Steam says its games were played, by the accounts on this PC.
//!
//! # Interface
//! - [`accounts`] — the Steam accounts that were used here, with the name they
//!   show. Never opens the file that holds the playtime.
//! - [`read`] — the minutes of the wanted games, added up over the accounts
//!   the user picked.
//!
//! Both read the disk: call them off the runtime. Steam's folder comes from
//! `core::store_roots::steam_root`.
//!
//! `localconfig.vdf` also holds the friends list and sign-in data. Only the
//! numbers under `apps` leave this file: the text is dropped as soon as it was
//! walked, nothing that holds it can be printed, and the log gets counts and
//! kinds of errors, never a path (it holds the account's id) or a name.

use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, Read as _};
use std::path::Path;

/// `steamid64` = this + the account's id, for a person's account.
const FIRST_PERSON: u64 = 76_561_197_960_265_728;
/// Steam's own file is far below this.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// Steam's files are about ten blocks deep.
const MAX_DEPTH: usize = 64;
/// Fifty years. Steam's number only ever rises here, so one broken value would stay.
const MAX_MINUTES: u64 = 50 * 366 * 24 * 60;
const MAX_NAME_CHARS: usize = 64;

/// A Steam account that was used on this PC.
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub struct Account {
    pub id: u32,
    /// The name it shows; the one it signs in with is never read.
    pub name: Option<String>,
}

pub struct Read {
    /// By Steam app id; a game without playtime is not in it.
    pub minutes: HashMap<u32, u64>,
    /// `false`: a file could not be used, so the minutes may be too low.
    pub whole: bool,
}

/// Every account with settings of its own on this PC, by id.
pub fn accounts(root: &Path) -> Vec<Account> {
    let Ok(folders) = std::fs::read_dir(root.join("userdata")) else { return Vec::new() };
    let mut names = names(root);
    let mut found: Vec<Account> = folders
        .flatten()
        .filter_map(|folder| {
            let name = folder.file_name();
            // Spelled as `read` will spell it: not "007".
            let id = name.to_str().and_then(number).filter(|id| *id > 0 && id.to_string().as_str() == name)?;
            let id = u32::try_from(id).ok()?;
            folder.path().join("config").join("localconfig.vdf").is_file().then(|| Account { id, name: names.remove(&id) })
        })
        .collect();
    found.sort_by_key(|account| account.id);
    found
}

/// A file that is not there counts as nothing; one that cannot be used is left
/// out and said (`whole`).
pub fn read(root: &Path, accounts: &[u32], wanted: &HashSet<u32>) -> Read {
    let mut minutes: HashMap<u32, u64> = HashMap::new();
    let (mut files, mut with_games, mut unusable) = (0_usize, 0_usize, 0_usize);
    // An account that is named twice is read once.
    for id in accounts.iter().collect::<HashSet<_>>() {
        let file = root.join("userdata").join(id.to_string()).join("config").join("localconfig.vdf");
        let text = match text_of(&file) {
            Ok(Some(text)) => text,
            Ok(None) => continue,
            Err(kind) => {
                tracing::warn!(?kind, "an account's Steam playtime could not be read");
                unusable += 1;
                continue;
            }
        };
        files += 1;
        let Some(played) = minutes_in(&text, wanted) else {
            tracing::warn!("a Steam playtime file is cut off or not in the known form");
            unusable += 1;
            continue;
        };
        let Some(played) = played else { continue };
        with_games += 1;
        for (app, more) in played {
            let sum = minutes.entry(app).or_default();
            *sum = sum.saturating_add(more);
        }
    }
    // Files, but no list of games in any of them: Steam may have moved it.
    let whole = unusable == 0 && (files == 0 || with_games > 0);
    tracing::debug!(files, with_games, unusable, games = minutes.len(), "read Steam's playtime");
    Read { minutes, whole }
}

/// `None`: the text is damaged, nothing in it counts. `Some(None)`: it is
/// fine, but has no list of games (an account that never played).
fn minutes_in(text: &str, wanted: &HashSet<u32>) -> Option<Option<HashMap<u32, u64>>> {
    const APPS: [&str; 4] = ["Software", "Valve", "Steam", "apps"];
    let below = |path: &[&str], names: &[&str]| path.len() == names.len() && path.iter().zip(names).all(|(a, b)| a.eq_ignore_ascii_case(b));
    let mut listed = false;
    let mut minutes = HashMap::new();
    let closed = walk(text, |path, key, value| match (path, value) {
        // The first block's name is not looked at.
        ([_, apps @ ..], None) if below(apps, &APPS[..3]) && key.eq_ignore_ascii_case(APPS[3]) => listed = true,
        ([_, apps @ .., app], Some(value)) if below(apps, &APPS) && key.eq_ignore_ascii_case("Playtime") => {
            let app = number(app).and_then(|app| u32::try_from(app).ok()).filter(|app| wanted.contains(app));
            let played = number(value).filter(|played| (1..=MAX_MINUTES).contains(played));
            if let (Some(app), Some(played)) = (app, played) {
                // A key that is there twice: Steam uses the first one.
                minutes.entry(app).or_insert(played);
            }
        }
        _ => {}
    });
    closed.then_some(listed.then_some(minutes))
}

/// The names the accounts show, by account id.
fn names(root: &Path) -> HashMap<u32, String> {
    let text = match text_of(&root.join("config").join("loginusers.vdf")) {
        Ok(Some(text)) => text,
        Ok(None) => return HashMap::new(),
        Err(kind) => {
            tracing::warn!(?kind, "the names of the Steam accounts could not be read");
            return HashMap::new();
        }
    };
    let mut names = HashMap::new();
    let closed = walk(&text, |path, key, value| {
        if let ([users, account], Some(value)) = (path, value)
            && users.eq_ignore_ascii_case("users")
            && key.eq_ignore_ascii_case("PersonaName")
            && let Some(id) = number(account).and_then(|id| u32::try_from(id.checked_sub(FIRST_PERSON)?).ok()).filter(|id| *id > 0)
            && let Some(name) = shown(value)
        {
            names.entry(id).or_insert(name);
        }
    });
    if closed { names } else { HashMap::new() }
}

/// A name as Steam shows it: without the file's escapes and control characters, not endless.
fn shown(raw: &str) -> Option<String> {
    let mut letters = raw.chars();
    let plain = std::iter::from_fn(|| match letters.next()? {
        '\\' => Some(match letters.next() {
            Some('n' | 't') => '\n',
            Some(escaped) => escaped,
            None => '\\',
        }),
        letter => Some(letter),
    });
    let name: String = plain.filter(|c| !c.is_control()).take(MAX_NAME_CHARS).collect();
    Some(name.trim().to_owned()).filter(|name| !name.is_empty())
}

/// Digits only: no sign, no spaces, nothing that does not fit.
fn number(text: &str) -> Option<u64> {
    text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse().ok()).flatten()
}

/// `Ok(None)`: there is no such file.
fn text_of(path: &Path) -> Result<Option<String>, ErrorKind> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.kind()),
    };
    if file.metadata().map_err(|e| e.kind())?.len() > MAX_BYTES {
        return Err(ErrorKind::FileTooLarge);
    }
    let mut bytes = Vec::new();
    // One that grows meanwhile is cut here, and then found not to be closed.
    file.take(MAX_BYTES).read_to_end(&mut bytes).map_err(|e| e.kind())?;
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

enum Token<'a> {
    Text(&'a str),
    Open,
    Close,
    End,
    Damaged,
}

/// Walks Valve's KeyValues text and shows every value, and every block as it
/// begins (`None`), with the names of the blocks around it. Names and values
/// are slices, escapes still in them.
///
/// `false`: not a whole file, so what was shown must not be used. Steam writes
/// only quoted strings and braces. What else the format allows is read as
/// Valve reads it (words without quotes, `//` comments, a key and its value on
/// two lines) or refused, never guessed at:
/// - a condition (`[$WIN32]`) says that a value may not count here;
/// - text right behind a closing quote means that a quote was not escaped, and
///   from there on names and values would be mixed up.
fn walk<'a>(text: &'a str, mut visit: impl FnMut(&[&'a str], &'a str, Option<&'a str>)) -> bool {
    let mut rest = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut path: Vec<&str> = Vec::new();
    let mut key = None;
    let mut blocks = false;
    loop {
        match next(&mut rest) {
            Token::Text(word) => match key.take() {
                None => key = Some(word),
                Some(key) => visit(&path, key, Some(word)),
            },
            Token::Open => {
                let Some(name) = key.take().filter(|_| path.len() < MAX_DEPTH) else { return false };
                visit(&path, name, None);
                path.push(name);
                blocks = true;
            }
            Token::Close => {
                if key.is_some() || path.pop().is_none() {
                    return false;
                }
            }
            // An empty file is one that is being written.
            Token::End => return blocks && key.is_none() && path.is_empty(),
            Token::Damaged => return false,
        }
    }
}

/// The next token, taken off `rest`. Every byte is looked at once or twice.
fn next<'a>(rest: &mut &'a str) -> Token<'a> {
    let space = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n' | '\x0b' | '\x0c');
    let mark = |c: char| matches!(c, '"' | '{' | '}');
    loop {
        *rest = rest.trim_start_matches(space);
        if !rest.starts_with("//") {
            break;
        }
        *rest = rest.find('\n').map_or("", |end| &rest[end..]);
    }
    let text = *rest;
    let (token, after) = if let Some(after) = text.strip_prefix('{') {
        (Token::Open, after)
    } else if let Some(after) = text.strip_prefix('}') {
        (Token::Close, after)
    } else if let Some(inside) = text.strip_prefix('"') {
        let mut escaped = false;
        let end = inside.bytes().position(|b| {
            let ends = b == b'"' && !escaped;
            escaped = b == b'\\' && !escaped;
            ends
        });
        let Some(end) = end else { return Token::Damaged };
        let after = &inside[end + 1..];
        if !after.is_empty() && !after.starts_with(|c| space(c) || mark(c)) {
            return Token::Damaged;
        }
        (Token::Text(&inside[..end]), after)
    } else if text.is_empty() {
        (Token::End, text)
    } else if text.starts_with('[') {
        return Token::Damaged;
    } else {
        let (word, after) = text.split_at(text.find(|c| space(c) || mark(c)).unwrap_or(text.len()));
        (Token::Text(word), after)
    };
    *rest = after;
    token
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::*;

    /// A made-up Steam folder.
    struct Steam(PathBuf);

    impl Steam {
        fn new() -> io::Result<Self> {
            let root = std::env::temp_dir().join(format!("vanta-steam-hours-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(root.join("config"))?;
            std::fs::create_dir_all(root.join("userdata"))?;
            Ok(Self(root))
        }

        fn account(&self, id: &str, text: impl AsRef<[u8]>) -> io::Result<PathBuf> {
            let config = self.0.join("userdata").join(id).join("config");
            std::fs::create_dir_all(&config)?;
            std::fs::write(config.join("localconfig.vdf"), text)?;
            Ok(config.join("localconfig.vdf"))
        }

        fn minutes(&self, accounts: &[u32], wanted: &[u32]) -> (Vec<(u32, u64)>, bool) {
            let read = read(&self.0, accounts, &wanted.iter().copied().collect());
            let mut minutes: Vec<_> = read.minutes.into_iter().collect();
            minutes.sort_unstable();
            (minutes, read.whole)
        }
    }

    impl Drop for Steam {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Laid out as Steam writes it, with these games.
    fn config(apps: &str) -> String {
        format!(
            "\"UserLocalConfigStore\"\n{{\n\t\"friends\"\n\t{{\n\t\t\"PersonaName\"\t\t\"Ana\"\n\t}}\n\t\"Software\"\n\t{{\n\t\t\"Valve\"\n\t\t{{\n\t\t\t\"Steam\"\n\t\t\t{{\n\t\t\t\t\"apps\"\n\t\t\t\t{{\n{apps}\n\t\t\t\t}}\n\t\t\t}}\n\t\t}}\n\t}}\n}}\n"
        )
    }

    fn game(app: &str, minutes: &str) -> String {
        format!("\t\t\t\t\t\"{app}\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1766400000\"\n\t\t\t\t\t\t\"Playtime\"\t\t\"{minutes}\"\n\t\t\t\t\t}}\n")
    }

    /// The minutes of game 620 in one file; `Err`: the file is refused.
    fn of_620(text: &str) -> Result<Option<u64>, ()> {
        let read = minutes_in(text, &HashSet::from([620])).ok_or(())?;
        Ok(read.and_then(|minutes| minutes.get(&620).copied()))
    }

    #[test]
    fn only_the_play_minutes_of_wanted_games_are_taken() -> io::Result<()> {
        let steam = Steam::new()?;
        let text = r#"
"UserLocalConfigStore"
{
	"Playtime"		"1"
	"friends"
	{
		"PersonaName"		"Ana \"apps\" { \\"
		"76561197960265999"
		{
			"name"		"Playtime"
			"620"		"7777"
			"Playtime"		"8888"
		}
		"apps"
		{
			"620"
			{
				"Playtime"		"9999"
			}
		}
	}
	"software"
	{
		"VALVE"
		{
			"Steam"
			{
				"Playtime"		"2"
				"note"		"} \"Playtime\" \"3\" {"
				"APPS"
				{
					"Playtime"		"4"
					"620"
					{
						"cloud"
						{
							"Playtime"		"5"
							"last_sync_state"		"synchronized"
						}
						"LastPlayed"		"1766400000"
						"Playtime2wks"		"60"
						"PlaytimeDisconnected"		"70"
						"playTime"		"6060"
					}
					"70"
					{
						"Playtime"		"99"
					}
					"400"
					{
						"LastPlayed"		"0"
					}
				}
				"apptickets"
				{
					"620"		"secret"
				}
			}
		}
	}
}
"#;
        steam.account("11", text)?;
        assert_eq!(steam.minutes(&[11], &[620, 400]), (vec![(620, 6060)], true));
        assert_eq!(steam.minutes(&[11], &[]), (vec![], true), "70 is not in the library");
        for other in [text.replace('\n', "\r\n"), format!("\u{feff}{text}"), text.replace("\n\t", "\n")] {
            steam.account("11", other)?;
            assert_eq!(steam.minutes(&[11], &[620]), (vec![(620, 6060)], true));
        }
        // A name that is not valid text spoils nothing else.
        let mut bytes = text.as_bytes().to_vec();
        let ana = text.find("Ana").unwrap_or_default();
        bytes[ana + 2] = 0xc3;
        steam.account("11", bytes)?;
        assert_eq!(steam.minutes(&[11], &[620]), (vec![(620, 6060)], true));
        Ok(())
    }

    #[test]
    fn a_number_that_cannot_be_right_is_not_taken() {
        for odd in ["", "0", "-5", "+5", " 5", "5.5", "0x10", "2147483647", "18446744073709551615", "99999999999999999999999999", "٥"] {
            assert_eq!(of_620(&config(&game("620", odd))), Ok(None), "{odd}");
        }
        for odd in ["", "-620", "+620", " 620", "4294967916", "99999999999999999999999999", "Playtime"] {
            assert_eq!(of_620(&config(&game(odd, "5"))), Ok(None), "{odd}");
        }
        assert_eq!(of_620(&config(&game("620", &MAX_MINUTES.to_string()))), Ok(Some(MAX_MINUTES)));
        // There twice, in its block or as a block: the first one counts, not the sum.
        assert_eq!(of_620(&config(&game("620", "5\"\n\"Playtime\" \"6"))), Ok(Some(5)));
        assert_eq!(of_620(&config(&(game("620", "5") + &game("620", "6")))), Ok(Some(5)));
    }

    #[test]
    fn the_rest_of_valves_format_gives_the_right_minutes_or_none() {
        let good = config(&game("620", "5"));
        let line = "\"Playtime\"\t\t\"5\"";
        for (same, why) in [
            (good.replace('"', ""), "words without quotes"),
            (good.replace("\t\t\"", "\""), "nothing between a key and its value"),
            (good.replace(line, "\"Playtime\"\n\n\"5\""), "a value on another line"),
            (good.replace(line, "// \"Playtime\" \"9\" }\r\n\"Playtime\" // [$X360] \"\n\"5\" // }"), "comments"),
            (format!("// the \"first\" line {{\n#base \"other.vdf\"\n{good}// the end"), "a comment and a directive around it"),
            (good.replace("\"Ana\"", r#""\\\\host\\ \"5\" \n \q { // [$X360]""#), "escapes, and marks in a string"),
            (format!("{good}\"Second\"\n{{\n}}\n"), "a second block at the top"),
        ] {
            assert_eq!(of_620(&same), Ok(Some(5)), "{why}");
        }
        for (condition, why) in [
            (good.replace(line, "\"Playtime\" \"5\" [$X360]"), "behind the value"),
            (good.replace(line, "\"Playtime\" [$WIN32] \"5\""), "before the value"),
            (good.replace("\"apps\"", "\"apps\" [!$WIN32 || $LINUX]"), "behind a block's name, with spaces"),
            (good.replace(line, "\"Playtime\" \"5\"[$X360]"), "right behind the value"),
        ] {
            assert_eq!(of_620(&condition), Err(()), "a condition {why}");
        }
        assert_eq!(of_620(&good.replace(line, "Playtime 5[$X360]")), Ok(None), "one word without quotes, and no number");
        for (odd, why) in [
            (good.replace("\"Ana\"", "\"An\"a\""), "a quote in a name"),
            (good.replace("\"Ana\"", "\"An \"a\" b\""), "two quotes in a name"),
            (good.replace("\"Ana\"", "\"C:\\\""), "a backslash that was not escaped"),
            (good.replace("\"Ana\"", ""), "a key without a value"),
            (good.replace("\"apps\"", ""), "a block without a name"),
            (good.replace("\"Ana\"", "\"Ana\"\n}"), "a brace too many"),
            (good.replace("\"Ana\"", "\"Ana"), "a string that goes on"),
        ] {
            assert_eq!(of_620(&odd), Err(()), "{why}");
        }
    }

    #[test]
    fn a_file_made_to_be_heavy_is_done_at_once() {
        let started = Instant::now();
        let many = 1_000_000;
        for heavy in [
            "a{".repeat(many),
            "}".repeat(many),
            format!("a{}{}", "{a".repeat(many), "}".repeat(many)),
            "\"".repeat(many + 1),
            "\\\"".repeat(many),
            format!("\"{}", "\\".repeat(many)),
            "// \n".repeat(many),
            "/".repeat(many),
            "[".repeat(many),
            "a b\n".repeat(many),
            "\0".repeat(many),
            " ".repeat(many),
        ] {
            assert!(!walk(&heavy, |_, _, _| {}));
        }
        let mut blocks = 0;
        assert!(walk(&"a{}".repeat(many), |_, _, _| blocks += 1));
        assert_eq!(blocks, many);
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());

        let deep = |levels: usize| format!("a{}{}", "{a".repeat(levels - 1), "{}".to_owned() + &"}".repeat(levels - 1));
        assert!(walk(&deep(MAX_DEPTH), |_, _, _| {}));
        assert!(!walk(&deep(MAX_DEPTH + 1), |_, _, _| {}));
    }

    #[test]
    fn a_cut_off_file_is_skipped_and_said() -> io::Result<()> {
        let steam = Steam::new()?;
        let good = config(&(game("620", "5") + &game("400", "6")));
        steam.account("1", &good)?;
        // Wherever it ends before the last brace, nothing of it counts.
        for end in 0..good.trim_end().len() {
            assert_eq!(of_620(&good[..end]), Err(()), "cut at {end}");
        }
        for damaged in [good[..good.len() / 2].to_owned(), String::new(), good.replace('5', "5\0").replace("}\n", "\0"), "\0".repeat(4096)] {
            steam.account("2", damaged)?;
            assert_eq!(steam.minutes(&[1, 2], &[620, 400]), (vec![(400, 6), (620, 5)], false));
            assert_eq!(steam.minutes(&[2], &[620]), (vec![], false));
        }
        let large = steam.account("2", &good)?;
        assert!(steam.minutes(&[2], &[620]).1);
        std::fs::OpenOptions::new().write(true).open(&large)?.set_len(MAX_BYTES + 1)?;
        assert_eq!(steam.minutes(&[1, 2], &[620]), (vec![(620, 5)], false), "too large");
        // Something that is there but is no file.
        std::fs::remove_file(&large)?;
        std::fs::create_dir(&large)?;
        assert_eq!(steam.minutes(&[1, 2], &[620]), (vec![(620, 5)], false));
        Ok(())
    }

    #[test]
    fn a_missing_account_or_one_without_games_stops_nothing() -> io::Result<()> {
        let steam = Steam::new()?;
        let new = "\"UserLocalConfigStore\"\n{\n\t\"friends\"\n\t{\n\t}\n}\n";
        steam.account("1", config(&game("620", "5")))?;
        steam.account("2", new)?;
        assert_eq!(steam.minutes(&[1, 2, 3], &[620]), (vec![(620, 5)], true));
        assert_eq!(steam.minutes(&[3], &[620]), (vec![], true), "nothing there");
        assert_eq!(steam.minutes(&[], &[620]), (vec![], true), "none picked");
        assert_eq!(steam.minutes(&[2], &[620]), (vec![], false), "a list of games nowhere: the format may have changed");
        steam.account("2", config(""))?;
        assert_eq!(steam.minutes(&[2], &[620]), (vec![], true), "an empty list is one");
        assert_eq!(read(&steam.0.join("gone"), &[1], &HashSet::from([620])).minutes.len(), 0);
        Ok(())
    }

    #[test]
    fn several_accounts_are_added_up() -> io::Result<()> {
        let steam = Steam::new()?;
        steam.account("1", config(&(game("620", "5") + &game("400", "7"))))?;
        steam.account("2", config(&game("620", "60")))?;
        steam.account("3", config(&game("620", "1000")))?;
        assert_eq!(steam.minutes(&[1, 2], &[620, 400]), (vec![(400, 7), (620, 65)], true));
        assert_eq!(steam.minutes(&[2, 2], &[620]), (vec![(620, 60)], true), "one account is read once");
        Ok(())
    }

    #[test]
    fn no_login_name_is_returned() -> io::Result<()> {
        let steam = Steam::new()?;
        let user = |id: u64, name: &str| format!("\t\"{}\"\n\t{{\n\t\t\"AccountName\"\t\t\"login{id}\"\n\t\t\"PersonaName\"\t\t\"{name}\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}}\n", FIRST_PERSON + id);
        let long = "ş".repeat(200);
        let users = [(11, r#"Ana \"the\" \\ 1"#), (12, " \u{7}\\n "), (13, long.as_str()), (14, ""), (0, "nobody"), (1 << 32, "a group")];
        let users: String = users.iter().map(|(id, name)| user(*id, name)).collect();
        let users = format!("\"users\"\n{{\n{users}\t\"123\"\n\t{{\n\t\t\"PersonaName\"\t\t\"too small\"\n\t}}\n}}\n");
        std::fs::write(steam.0.join("config").join("loginusers.vdf"), &users)?;
        for id in ["15", "13", "12", "11", "0", "007", "+7", "anonymous", "4294967296"] {
            // Only that the file is there matters: it is not opened.
            steam.account(id, "")?;
        }
        std::fs::create_dir_all(steam.0.join("userdata").join("14").join("config"))?;

        let named = |id, name: Option<&str>| Account { id, name: name.map(str::to_owned) };
        let found = accounts(&steam.0);
        assert_eq!(found, [named(11, Some(r#"Ana "the" \ 1"#)), named(12, None), named(13, Some(&"ş".repeat(64))), named(15, None)]);
        assert!(!format!("{found:?}").contains("login"));

        std::fs::write(steam.0.join("config").join("loginusers.vdf"), &users[..users.len() - 3])?;
        assert!(accounts(&steam.0).iter().all(|account| account.name.is_none()), "a cut-off file names nobody");
        std::fs::remove_file(steam.0.join("config").join("loginusers.vdf"))?;
        assert_eq!(accounts(&steam.0).len(), 4);
        assert_eq!(accounts(&steam.0.join("gone")), []);
        Ok(())
    }
}
