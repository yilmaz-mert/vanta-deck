//! A page (or a whole window) whose drawing failed says so here, for the log:
//! React takes it off the screen, and in a release build nothing else would
//! keep the reason.
//!
//! The words come from a webview and may quote what was being drawn, so only
//! what can be told apart goes in: names, paths and addresses stay out of the
//! log file itself, not only of its copy (`core::redact`).

use serde::Deserialize;
use tauri::Window;

use super::redact::{Known, redact_line};

/// Longer messages are cut.
const MESSAGE_CHARS: usize = 200;

/// Errors of the engine and of React, whose texts are about code. Any other
/// one (a refused command, say) may tell of a game or a folder: only its kind is kept.
const ABOUT_CODE: [&str; 6] = ["Error", "TypeError", "RangeError", "ReferenceError", "SyntaxError", "EvalError"];

/// Mirrored by `PageFailure` in `src/lib/page-failure.ts`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PageFailure {
    /// The page's id; `None`: the whole window.
    page: Option<String>,
    /// The error's class.
    kind: String,
    message: String,
    /// `LibraryPage-Bx1.js:1:2345`; `None`: not known.
    at: Option<String>,
}

#[tauri::command]
pub fn page_failed(window: Window, failure: PageFailure) {
    let PageFailure { page, kind, message, at } = failure.cleaned(&Known::from_env());
    tracing::error!(window = window.label(), page, kind, at, error = message, "the interface could not be drawn");
}

impl PageFailure {
    /// As it may stand in the log.
    fn cleaned(self, known: &Known) -> Self {
        let kind = if is_word(&self.kind, 40) { self.kind } else { "unknown".to_owned() };
        let message = if ABOUT_CODE.contains(&kind.as_str()) { without_names(&self.message, known) } else { String::new() };
        Self { page: self.page.filter(|p| is_word(p, 24)), kind, message, at: self.at.filter(|a| is_place(a)) }
    }
}

fn is_word(text: &str, longest: usize) -> bool {
    !text.is_empty() && text.len() <= longest && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// `<script file>:<line>:<column>`.
fn is_place(text: &str) -> bool {
    let mut parts = text.rsplitn(3, ':');
    let mut number = || parts.next().is_some_and(|n| !n.is_empty() && n.len() <= 9 && n.chars().all(|c| c.is_ascii_digit()));
    number() && number() && parts.next().is_some_and(|file| !file.is_empty() && file.len() <= 80 && file.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)))
}

/// The first line without what it quotes (from the first quote to the last:
/// a name may hold one itself), then masked like a line that is copied.
fn without_names(message: &str, known: &Known) -> String {
    let line: String = message.lines().next().unwrap_or_default().chars().filter(|c| !c.is_control()).take(MESSAGE_CHARS).collect();
    if quotes_only_a_field(&line) {
        return line;
    }
    let quotes: Vec<(usize, char)> = line.char_indices().filter(|&(at, c)| is_quote(&line, at, c)).collect();
    let line = match (quotes.first(), quotes.last()) {
        (Some(&(from, _)), Some(&(to, last))) if to > from => format!("{}<name>{}", &line[..from], &line[to + last.len_utf8()..]),
        // Opened and never closed (cut).
        (Some(&(from, _)), _) => format!("{}<name>", &line[..from]),
        _ => line,
    };
    redact_line(&line, known)
}

/// The most usual one of all, which quotes only a field's name:
/// `Cannot read properties of undefined (reading 'title')`.
fn quotes_only_a_field(line: &str) -> bool {
    ["Cannot read properties of undefined (reading '", "Cannot read properties of null (reading '"]
        .iter()
        .filter_map(|start| line.strip_prefix(start)?.strip_suffix("')"))
        .any(|field| is_word(field, 40))
}

/// An apostrophe inside a word (`can't`) opens nothing.
fn is_quote(line: &str, at: usize, c: char) -> bool {
    match c {
        '"' | '`' | '“' | '”' | '‘' => true,
        '\'' | '’' => {
            let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
            !(letter(line[..at].chars().next_back()) && letter(line[at + c.len_utf8()..].chars().next()))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn cleaned(kind: &str, message: &str) -> String {
        let known = Known { user: Some("Oyuncu".into()), computer: None, home: None };
        PageFailure { kind: kind.into(), message: message.into(), ..PageFailure::default() }.cleaned(&known).message
    }

    #[test]
    fn the_reason_stays_and_names_and_paths_go() {
        for (said, want) in [
            ("Cannot read properties of undefined (reading 'installDir')", "Cannot read properties of undefined (reading 'installDir')"),
            ("games.map is not a function", "games.map is not a function"),
            ("Can't find the key 'Hades II' here", "Can't find the key <name> here"),
            ("Unexpected token 'H', \"Hades II\" is not valid JSON", "Unexpected token <name> is not valid JSON"),
            ("No row for 'Baldur's Gate 3' in 'games'", "No row for <name>"),
            ("Bad title \"Hades", "Bad title <name>"),
            (r"No picture at D:\Oyunlar\Hades II\cover.jpg", "No picture at <path>"),
            ("Minified React error #310; visit https://react.dev/errors/310?args[]=Hades for the full message", "Minified React error #310; visit <url> for the full message"),
            ("Failed to fetch dynamically imported module: LibraryPage-Bx1.js", "Failed to fetch dynamically imported module: LibraryPage-Bx1.js"),
            ("Nothing here for oyuncu\nat Hades", "Nothing here for <user>"),
        ] {
            assert_eq!(cleaned("TypeError", said), want, "{said}");
        }
        assert_eq!(cleaned("Error", &"x".repeat(900)).len(), MESSAGE_CHARS);
    }

    #[test]
    fn an_error_that_may_tell_of_a_game_leaves_only_its_kind() {
        let failure = PageFailure { kind: "IpcCallError".into(), message: "Hades II taşınamadı".into(), ..PageFailure::default() };
        let failure = failure.cleaned(&Known::default());
        assert_eq!((failure.kind.as_str(), failure.message.as_str()), ("IpcCallError", ""));
    }

    #[test]
    fn what_does_not_look_right_is_left_out() -> Result<(), serde_json::Error> {
        let read = |said| serde_json::from_value::<PageFailure>(said).map(|f| f.cleaned(&Known::default()));
        let good = read(json!({ "page": "cloud-save", "kind": "TypeError", "message": "x", "at": "CloudSavePage-D_4x.js:1:2345" }))?;
        assert_eq!((good.page.as_deref(), good.at.as_deref()), (Some("cloud-save"), Some("CloudSavePage-D_4x.js:1:2345")));
        let odd = read(json!({ "page": "Hades II", "kind": "two words", "message": "Hades II", "at": "D:\\Hades II\\x.js:1:2" }))?;
        assert_eq!((odd.page, odd.kind.as_str(), odd.message.as_str(), odd.at), (None, "unknown", "", None));
        assert_eq!(read(json!({}))?.kind, "unknown");
        Ok(())
    }
}
