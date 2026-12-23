//! Masks a log line before it leaves the PC (Step 16 F5). The log file itself
//! stays raw: it never leaves this computer. What the user copies from
//! Settings → "Tanı" has gone through [`redact_line`] first, and the preview
//! shows the masks as they will be pasted (`<path>`, `<name>`…).
//!
//! Pure: no file, no environment. [`Known::from_env`] is the only reader, and
//! the caller asks it once per report.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;

use regex::Regex;

/// What is personal on this PC, read from the environment. Each is masked
/// wherever it stands, case ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    /// The Windows user name (`%USERNAME%`).
    pub user: Option<String>,
    /// The computer's name (`%COMPUTERNAME%`).
    pub computer: Option<String>,
    /// The home folder (`%USERPROFILE%`).
    pub home: Option<String>,
}

impl Known {
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        Self { user: var("USERNAME"), computer: var("COMPUTERNAME"), home: var("USERPROFILE") }
    }

    /// The names to mask: the user's, the home folder's own name (it can
    /// differ from the user name, e.g. with a Microsoft account) and the
    /// computer's. Paths are masked whole elsewhere.
    fn names(&self) -> Vec<(&str, &'static str)> {
        let folder = self.home.as_deref().and_then(|h| h.rsplit(['\\', '/']).find(|part| !part.is_empty()));
        let mut names = Vec::new();
        if let Some(user) = &self.user {
            names.push((user.as_str(), "<user>"));
        }
        if let Some(folder) = folder.filter(|f| !f.ends_with(':') && Some(*f) != self.user.as_deref()) {
            names.push((folder, "<user>"));
        }
        if let Some(pc) = &self.computer {
            names.push((pc.as_str(), "<pc>"));
        }
        names
    }
}

/// The keys whose values are the user's own names: game titles, rule names,
/// folders, hosts of a catalog they added. And a panic's text, which may hold any of them.
const NAME_KEYS: &str = "title|name|game|rule|folder|file|path|account|host|domain|source|label|panic";

struct Masks {
    stamp: Regex,
    sid: Regex,
    magnet: Regex,
    url: Regex,
    email: Regex,
    quoted: Regex,
    path_start: Regex,
    next_key: Regex,
    key_value: Regex,
    ipv4: Regex,
    ipv6: Regex,
}

impl Masks {
    fn new() -> Result<Self, regex::Error> {
        Ok(Self {
            // `2026-12-18T13:02:11.123456Z` at the start of a line (tracing's default).
            stamp: Regex::new(r"^\d{4}-(\d{2}-\d{2})T(\d{2}:\d{2}:\d{2})(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})")?,
            sid: Regex::new(r"\bS-1-\d+(?:-\d+){1,14}\b")?,
            magnet: Regex::new(r"(?i)\bmagnet:\?[^\s\x22'<>]+")?,
            url: Regex::new(r"(?i)\b[a-z][a-z0-9+.\-]{1,15}://[^\s\x22'<>]+")?,
            email: Regex::new(r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)*\.[A-Za-z]{2,}\b")?,
            // A Debug-quoted string, escapes included.
            quoted: Regex::new(r#""(?:[^"\\]|\\.)*""#)?,
            // `C:\`, `C:/`, `\\host\…` and `\\?\C:\`; Debug doubles the backslashes.
            path_start: Regex::new(r"(?:\\{2,4}\?\\{1,2})?(?:[A-Za-z]:(?:\\{1,2}|/)|\\{2,4}[^\\\s\x22:<>|?*]+\\)")?,
            // Where the next field starts: ` key=`.
            next_key: Regex::new(r" [A-Za-z_][A-Za-z0-9_.]*=")?,
            key_value: Regex::new(&format!(r"(^|[\s{{(,])({NAME_KEYS})(=|: )"))?,
            ipv4: Regex::new(r"\d{1,3}(?:\.\d{1,3}){3}")?,
            ipv6: Regex::new(r"[0-9A-Fa-f]{0,4}(?::[0-9A-Fa-f]{0,4}){2,7}(?:\d{1,3}(?:\.\d{1,3}){3})?(?:%\w+)?")?,
        })
    }
}

static MASKS: LazyLock<Result<Masks, regex::Error>> = LazyLock::new(Masks::new);

/// Shown instead of a line when the masks could not be built: nothing
/// unmasked may leave (never happens; the tests build them).
pub const HIDDEN: &str = "<line hidden>";

/// One log line as it may leave the PC. In this order: the time is shortened
/// and the crate's own module prefix dropped; then SIDs, `magnet:` links,
/// addresses (`scheme://…`), e-mails, drive/UNC paths and quoted values
/// holding one, the values of [`NAME_KEYS`], IP addresses, and last the
/// user's, the home folder's and the computer's names.
pub fn redact_line(line: &str, known: &Known) -> String {
    let Ok(m) = &*MASKS else { return HIDDEN.to_owned() };
    let mut out = m.stamp.replace(line, "$1 $2").into_owned();
    out = out.replace("vanta_deck_lib::modules::", "").replace("vanta_deck_lib::", "");
    out = m.sid.replace_all(&out, "<sid>").into_owned();
    out = m.magnet.replace_all(&out, "<magnet>").into_owned();
    out = m.url.replace_all(&out, |c: &regex::Captures<'_>| format!("<url>{}", trailing(&c[0]).1)).into_owned();
    out = m.email.replace_all(&out, "<email>").into_owned();
    out = mask_quoted_paths(m, &out);
    out = mask_paths(m, &out);
    out = mask_key_values(m, &out);
    out = mask_ips(m, &out);
    // The longer first: a computer called `MERT-PC` keeps its name whole when the user is `Mert`.
    let mut names = known.names();
    names.sort_by_key(|(name, _)| std::cmp::Reverse(name.chars().count()));
    for (name, mask) in names {
        out = replace_word(&out, name, mask);
    }
    out
}

/// Splits off what ends a sentence rather than an address or a path: `.`,
/// `,`, `;`, `:`, `!` and a `)` or `]` that nothing inside opened.
fn trailing(text: &str) -> (&str, &str) {
    let mut body = text;
    loop {
        let trimmed = body.trim_end_matches(['.', ',', ';', ':', '!']).trim_end();
        let unopened = |open: char, close: char| trimmed.ends_with(close) && trimmed.matches(open).count() < trimmed.matches(close).count();
        let trimmed = if unopened('(', ')') || unopened('[', ']') { &trimmed[..trimmed.len() - 1] } else { trimmed };
        if trimmed.len() == body.len() {
            return (body, &text[body.len()..]);
        }
        body = trimmed;
    }
}

/// A Debug-quoted value that is a path becomes `<path>`, its quotes too.
fn mask_quoted_paths(m: &Masks, line: &str) -> String {
    m.quoted
        .replace_all(line, |c: &regex::Captures<'_>| {
            let whole = &c[0];
            let inner = &whole[1..whole.len() - 1];
            match m.path_start.find(inner) {
                Some(found) if found.start() == 0 => "<path>".to_owned(),
                _ => whole.to_owned(),
            }
        })
        .into_owned()
}

/// A path runs from its drive (or `\\host\`) over spaces and non-ASCII
/// letters until a character no Windows path may hold (`:"<>|?*`), the next
/// ` key=` field or the end of the line.
fn mask_paths(m: &Masks, line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(found) = m.path_start.find(rest) {
        let start = found.start();
        // `C:\` glued to a word is not a path (`abc:\`).
        if rest[..start].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            out.push_str(&rest[..found.end()]);
            rest = &rest[found.end()..];
            continue;
        }
        let tail = &rest[found.end()..];
        let mut len = tail.find([':', '"', '<', '>', '|', '?', '*', '\t', '\r', '\n']).unwrap_or(tail.len());
        if let Some(key) = m.next_key.find(&tail[..len]) {
            len = key.start();
        }
        // std's ` (os error 5)` ends the path too, and so does `, ` unless the path
        // goes on after it (`D:\Papers, Please\save.dat`). A path that ends in such
        // a folder cannot be told from a sentence: there the comma ends it.
        if let Some(at) = tail[..len].find(" (os error ") {
            len = at;
        }
        let last_part = tail[..len].rfind(['\\', '/']).map_or(0, |at| at + 1);
        if let Some(at) = tail[last_part..len].find(", ") {
            len = last_part + at;
        }
        let (body, _) = trailing(tail[..len].trim_end());
        out.push_str(&rest[..start]);
        out.push_str("<path>");
        rest = &tail[body.len()..];
    }
    out.push_str(rest);
    out
}

/// `title=…`, `name: "…"`: the value (quoted, or up to the next ` key=`)
/// becomes `<name>`, unless an earlier mask already replaced it.
fn mask_key_values(m: &Masks, line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(c) = m.key_value.captures(rest) {
        let Some(whole) = c.get(0) else { break };
        out.push_str(&rest[..whole.end()]);
        let tail = &rest[whole.end()..];
        let colon = c.get(3).is_some_and(|sep| sep.as_str() == ": ");
        let len = if tail.starts_with('"') {
            m.quoted.find(tail).filter(|q| q.start() == 0).map_or(tail.len(), |q| q.end())
        } else if colon {
            // `key: value` only in Debug output, where a name is always quoted.
            0
        } else {
            m.next_key.find(tail).map_or(tail.len(), |k| k.start())
        };
        let value = tail[..len].trim_end();
        if value.is_empty() || is_mask(value) {
            rest = tail;
            continue;
        }
        out.push_str("<name>");
        rest = &tail[value.len()..];
    }
    out.push_str(rest);
    out
}

/// `<path>`, `<url>`… or a quoted one.
fn is_mask(value: &str) -> bool {
    let v = value.trim_matches('"');
    v.starts_with('<') && v.ends_with('>') && v[1..v.len() - 1].chars().all(|c| c.is_ascii_lowercase())
}

/// IPv4 and IPv6 addresses, checked by parsing: `13:02:11`, `0.1.0` and
/// `core::db` are none.
fn mask_ips(m: &Masks, line: &str) -> String {
    let v4 = replace_checked(&m.ipv4, line, |s| s.parse::<Ipv4Addr>().is_ok(), |c| c.is_ascii_digit() || c == '.');
    replace_checked(
        &m.ipv6,
        &v4,
        |s| s.split('%').next().is_some_and(|a| a.contains(|c: char| c.is_ascii_hexdigit()) && a.parse::<Ipv6Addr>().is_ok()),
        |c| c.is_alphanumeric() || c == '_' || c == ':' || c == '.',
    )
}

/// Replaces with `<ip>` each match that `ok` accepts and that no `glued`
/// character touches on either side.
fn replace_checked(re: &Regex, line: &str, ok: impl Fn(&str) -> bool, glued: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(line.len());
    let mut last = 0;
    for found in re.find_iter(line) {
        let before = line[..found.start()].chars().next_back();
        let after = line[found.end()..].chars().next();
        if before.is_some_and(&glued) || after.is_some_and(&glued) || !ok(found.as_str()) {
            continue;
        }
        out.push_str(&line[last..found.start()]);
        out.push_str("<ip>");
        last = found.end();
    }
    out.push_str(&line[last..]);
    out
}

/// Every place `word` stands on its own (no letter or digit glued to it),
/// case ignored, becomes `mask`. Shorter than 3 characters is left alone.
fn replace_word(line: &str, word: &str, mask: &str) -> String {
    if word.chars().count() < 3 {
        return line.to_owned();
    }
    // Lower-casing may change a letter's length (`İ`): then compare char by char instead.
    let keeps_length = |s: &str| s.chars().all(|c| c.to_lowercase().map(char::len_utf8).sum::<usize>() == c.len_utf8());
    if !keeps_length(line) || !keeps_length(word) {
        return replace_word_slow(line, word, mask);
    }
    let hay = line.to_lowercase();
    let needle = word.to_lowercase();
    let mut out = String::with_capacity(line.len());
    let mut last = 0;
    let mut from = 0;
    while let Some(at) = hay[from..].find(&needle).map(|i| i + from) {
        let end = at + needle.len();
        let before = line[..at].chars().next_back();
        let after = line[end..].chars().next();
        let glued = |c: char| c.is_alphanumeric() || c == '_';
        if before.is_some_and(glued) || after.is_some_and(glued) {
            from = at + needle.chars().next().map_or(1, char::len_utf8);
            continue;
        }
        out.push_str(&line[last..at]);
        out.push_str(mask);
        last = end;
        from = end;
    }
    out.push_str(&line[last..]);
    out
}

fn replace_word_slow(line: &str, word: &str, mask: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let needle: Vec<char> = word.chars().collect();
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let glued = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        let fits = i + needle.len() <= chars.len()
            && chars[i..i + needle.len()].iter().zip(&needle).all(|(&a, &b)| same(a, b))
            && !(i > 0 && glued(chars[i - 1]))
            && !chars.get(i + needle.len()).is_some_and(|&c| glued(c));
        if fits {
            out.push_str(mask);
            i += needle.len();
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_times_of_the_start_and_the_windows_leave_as_they_are() {
        for line in [
            "Vanta Deck ready version=0.2.4 build=\"dev\" total_ms=812 steps=tauri_ms:90,db_ms:12,main_window_ms:180",
            "opening animation over shown_ms=310 played_ms=2700 over_ms=5000 ended_by=\"limit\"",
            "tray widget built window_ms=120 drawn_ms=395 script_ms=60 commit_ms=81 data_ms=90 sent_ms=97",
            "download added kind=\"catalog\" bytes=1048576 all_files=true",
        ] {
            assert_eq!(redact_line(line, &Known::default()), line);
        }
    }

    fn known() -> Known {
        Known { user: Some("Mert Y".into()), computer: Some("MERT-PC".into()), home: Some(r"C:\Users\Mert Y".into()) }
    }

    fn r(line: &str) -> String {
        redact_line(line, &known())
    }

    #[test]
    fn the_masks_build() {
        assert!(MASKS.is_ok());
    }

    #[test]
    fn masks_what_is_personal() {
        let cases: &[(&str, &str)] = &[
            // Time and module prefix.
            (
                "2026-12-18T13:02:11.123456Z  INFO vanta_deck_lib::core::db: migrations up to date version=41",
                "12-18 13:02:11  INFO core::db: migrations up to date version=41",
            ),
            (
                "2026-12-18T13:02:12.5Z  INFO vanta_deck_lib::modules::library::service: scan done games=42",
                "12-18 13:02:12  INFO library::service: scan done games=42",
            ),
            (
                r"2026-12-18T13:10:03.000001Z  WARN vanta_deck_lib::modules::torrent::engine: disk full on write path=E:\İndirilenler\Hades II free_bytes=0",
                "12-18 13:10:03  WARN torrent::engine: disk full on write path=<path> free_bytes=0",
            ),
            // SIDs.
            ("user sid S-1-5-21-3623811015-3361044348-30300820-1013 checked", "user sid <sid> checked"),
            ("sid=S-1-5-18", "sid=<sid>"),
            // E-mails.
            ("drive signed in account=oyuncu.42@gmail.com", "drive signed in account=<email>"),
            ("mail me at a.b+c@example.co.uk.", "mail me at <email>."),
            // Magnet links.
            ("magnet:?xt=urn:btih:ABCDEF0123&dn=Game&tr=udp://t.example:80 added", "<magnet> added"),
            // Addresses.
            ("error=Network error: error sending request for url (https://example.com/x?token=abc)", "error=Network error: error sending request for url (<url>)"),
            ("catalog at http://192.168.1.5:8080/list.json refused", "catalog at <url> refused"),
            // Drive paths: spaces, Turkish letters, `(x86)`, forward slashes.
            (r"data dir C:\Users\Oyuncu\AppData\Roaming\dev.vantadeck.app", "data dir <path>"),
            (r"path=D:\Oyunlar\Çay Ocağı\Şehir İşleri files=41", "path=<path> files=41"),
            (r"exe at C:\Program Files (x86)\Steam\steam.exe started", "exe at <path>"),
            (r"moved to E:/Games/Baldur's Gate 3, done", "moved to <path>, done"),
            (r"could not open D:\Oyunlar\Ağ (os error 5)", "could not open <path> (os error 5)"),
            (r"open D:\x\y: Access is denied", "open <path>: Access is denied"),
            // A comma inside a folder's name.
            (r"error=Hedef bir klasör: D:\Oyunlar\Papers, Please\save.dat", "error=Hedef bir klasör: <path>"),
            (r"kept D:\A, B\C, D\save 1.dat, D:\Oyunlar\x and one more", "kept <path>, <path>"),
            (r"in D:\Papers, Please\save.dat (os error 5), skipped", "in <path> (os error 5), skipped"),
            // UNC and verbatim paths.
            (r"share \\NAS-01\Oyunlar\Çay unreachable", "share <path>"),
            (r"engine=\\?\C:\Temp\Vanta Run\events.jsonl", "engine=<path>"),
            // Debug-quoted paths (backslashes doubled).
            (r#"finding=Moved { install_dir: "D:\\SteamLibrary\\common\\Hades II", exe_path: "D:\\SteamLibrary\\common\\Hades II\\Hades2.exe" }"#, "finding=Moved { install_dir: <path>, exe_path: <path> }"),
            (r#"path="\\\\NAS\\games\\x""#, "path=<path>"),
            // Values of name keys.
            ("download added id=7 title=Baldur's Gate 3 files=41", "download added id=7 title=<name> files=41"),
            (r#"rule="Oyun açılınca" fired"#, "rule=<name> fired"),
            ("verifying host=my-catalog.example.org", "verifying host=<name>"),
            ("label=Kasa fanı 2 rpm=900", "label=<name> rpm=900"),
            // Files that could not be deleted (`core::folder_remove`).
            (r#"left=2 held=1 refused=1 file="Hades.exe | x64\\big file=1.pak""#, "left=2 held=1 refused=1 file=<name>"),
            (r#"event=GameLaunched { title: "Hollow Knight", game_id: "a1" }"#, r#"event=GameLaunched { title: <name>, game_id: "a1" }"#),
            (r#"a thread panicked at=librqbit-9.1.0\src\session.rs:12 panic="no file D:\\Oyunlar\\Hades II""#, r"a thread panicked at=librqbit-9.1.0\src\session.rs:12 panic=<name>"),
            // IP addresses.
            ("peer 85.105.12.200:51413 left", "peer <ip>:51413 left"),
            ("dns servers 1.1.1.1 and 2606:4700:4700::1111", "dns servers <ip> and <ip>"),
            ("link-local fe80::1c2b:3a4d%12 up", "link-local <ip> up"),
            ("loopback ::1 ok", "loopback <ip> ok"),
            // The user's and the computer's own names.
            ("signed in as Mert Y on MERT-PC", "signed in as <user> on <pc>"),
            ("home is C:\\Users\\Mert Y\\Belgeler", "home is <path>"),
            ("mert y said hi", "<user> said hi"),
        ];
        for (line, want) in cases {
            assert_eq!(&r(line), want, "{line}");
        }
    }

    #[test]
    fn leaves_what_is_not_personal() {
        let same = [
            "core::db: migrations up to date version=0.1.0",
            "INFO library::tracker: heartbeat at 13:02:11",
            "update check status=503 took_ms=812",
            "dpi profile=turkey_balanced scope=all",
            "Windows 11 Pro 25H2 (26100.2605) build 10.0.26100",
            "hardware::service: fan=2 rpm=1200 duty=45%",
            "game_id=0e4a6f5c-2b55-4b7e-9d0a-5b2d4b2f8c11 duration_secs=3600",
            "source_id=3 titles=12",
            "shortcut=Alt+Shift+V registered",
            "pid=4242 exit=Some(0) phase=Done",
            "insert into games; Mert Yılmaz is not the user",
            "S-1 is not a SID",
            "librqbit::session: ratio 1.5:1",
            "abc:\\notapath",
        ];
        for line in same {
            assert_eq!(r(line), line);
        }
    }

    #[test]
    fn short_or_missing_names_mask_nothing() {
        let none = Known::default();
        assert_eq!(redact_line("Mert Y on MERT-PC", &none), "Mert Y on MERT-PC");
        let short = Known { user: Some("ab".into()), ..Known::default() };
        assert_eq!(redact_line("ab cd", &short), "ab cd");
    }

    #[test]
    fn the_home_folder_name_and_a_longer_computer_name_are_masked_whole() {
        let k = Known { user: Some("Mert".into()), computer: Some("MERT-PC".into()), home: Some(r"C:\Users\merty_000".into()) };
        assert_eq!(redact_line("profile merty_000 of Mert on MERT-PC", &k), "profile <user> of <user> on <pc>");
    }

    #[test]
    fn names_whose_case_changes_length_are_found() {
        let k = Known { user: Some("İLKER".into()), ..Known::default() };
        assert_eq!(redact_line("hello İlker and i̇lker!", &k).matches("<user>").count(), 1);
        assert_eq!(redact_line("by İLKER.", &k), "by <user>.");
    }
}
