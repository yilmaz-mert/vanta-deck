//! The command line of a game's desktop shortcut: Vanta Deck's own program,
//! [`PLAY_FLAG`] and the game's id. Pure.
//!
//! # Interface
//! - [`arguments`]: what the shortcut hands over.
//! - [`game_to_play`]: the game a start was asked for. Whoever finds one says
//!   `DomainEvent::GameShortcutOpened`; the library starts the game.
//!
//! Anyone can write a command line: the id is only looked up in the library,
//! which knows what starts that game.

const PLAY_FLAG: &str = "--play";
const MAX_ID: usize = 64;

pub fn arguments(game_id: &str) -> String {
    format!("{PLAY_FLAG} {game_id}")
}

/// The id after [`PLAY_FLAG`]; `None` when there is none, or it cannot be one.
pub fn game_to_play<S: AsRef<str>>(args: impl IntoIterator<Item = S>) -> Option<String> {
    let mut args = args.into_iter().skip_while(|arg| arg.as_ref() != PLAY_FLAG);
    args.next()?;
    let id = args.next()?.as_ref().to_owned();
    let plain = (1..=MAX_ID).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    plain.then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\x\vanta-deck.exe";

    #[test]
    fn a_shortcut_names_its_game() {
        let handed = arguments("0f2c-ab");
        let args = [EXE].into_iter().chain(handed.split(' '));
        assert_eq!(game_to_play(args).as_deref(), Some("0f2c-ab"));
    }

    #[test]
    fn anything_else_asks_for_no_game() {
        assert_eq!(game_to_play([EXE]), None);
        assert_eq!(game_to_play([EXE, "--tray"]), None);
        assert_eq!(game_to_play([EXE, "--play"]), None);
        assert_eq!(game_to_play([EXE, "--play", ""]), None);
        assert_eq!(game_to_play([EXE, "--play", r"..\x"]), None);
        assert_eq!(game_to_play([EXE, "--play", &"a".repeat(65)]), None);
        assert_eq!(game_to_play([EXE, "--played", "a"]), None);
    }
}
