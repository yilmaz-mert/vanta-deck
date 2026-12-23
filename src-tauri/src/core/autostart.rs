//! "Start with Windows": Vanta Deck starts quietly in the tray when the user
//! signs in, so game tracking, automation rules and backups after a game run
//! from then on (Step 16, F10). Off until the user turns it on.
//!
//! # Interface
//! - [`launched_quietly`] — this process was started by that entry (`--tray`),
//!   or by a game's desktop shortcut (`core::play_request`): `main` is not
//!   built and the opening animation does not play.
//! - [`is_quiet`] — the same for the arguments of a second start: the running
//!   app stays where it is.
//! - [`show_next_start`] — the next start opens its window even with `--tray`
//!   (an update the user asked for restarts the app with its old arguments).
//! - Commands: `app_start_with_windows`, `app_set_start_with_windows` (`main` only).
//!
//! The truth is one value in the user's own `Run` key (`HKCU`: no admin rights,
//! no UAC prompt); nothing is stored in the database. Only our value is ever
//! written or deleted. A value that starts another copy of the app (a moved
//! install, a development build) is reported as such, never taken for ours.
//! Task Manager's Startup tab turns an entry off without deleting it: it marks
//! it in `StartupApproved\Run`. Such an entry counts as off, and turning it on
//! here removes our mark there (only ours).

use std::io;
use std::path::Path;

use serde::Serialize;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};

use super::error::AppResult;
use super::play_request;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager marks a `Run` entry as turned off; same value name.
const APPROVED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// The name of our value in the `Run` key.
const VALUE_NAME: &str = "Vanta Deck";
/// Added to the command line Windows runs at sign-in.
pub const TRAY_FLAG: &str = "--tray";

/// Mirrored by `StartWithWindows` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StartWithWindows {
    Off,
    /// Windows starts this very program.
    On,
    /// Windows starts another copy of Vanta Deck (a moved install, a development build).
    Elsewhere,
}

/// Our value in the user's `Run` key; a fake in tests, which never touch the real one.
trait RunKey {
    fn get(&self) -> io::Result<Option<String>>;
    /// Task Manager has turned our entry off.
    fn turned_off_elsewhere(&self) -> io::Result<bool>;
    /// Writes our value and drops Task Manager's mark on it.
    fn set(&self, command: &str) -> io::Result<()>;
    /// Deletes our value and Task Manager's mark on it.
    fn remove(&self) -> io::Result<()>;
}

struct UserRunKey;

/// `None` when the key or the value is not there.
fn read_value<T>(path: &str, get: impl FnOnce(&RegKey) -> io::Result<T>) -> io::Result<Option<T>> {
    let key = match RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(path, KEY_READ) {
        Ok(key) => key,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    match get(&key) {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Deletes our value under `path`; one that is not there is fine.
fn delete_value(path: &str) -> io::Result<()> {
    let key = match RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(path, KEY_SET_VALUE) {
        Ok(key) => key,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    match key.delete_value(VALUE_NAME) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// Task Manager's mark: binary, the first byte odd when the entry is turned off.
fn marked_off(mark: &[u8]) -> bool {
    mark.first().is_some_and(|flags| flags & 1 == 1)
}

impl RunKey for UserRunKey {
    fn get(&self) -> io::Result<Option<String>> {
        read_value(RUN_KEY, |key| key.get_value::<String, _>(VALUE_NAME))
    }

    fn turned_off_elsewhere(&self) -> io::Result<bool> {
        let mark = read_value(APPROVED_KEY, |key| key.get_raw_value(VALUE_NAME).map(|raw| marked_off(&raw.bytes)))?;
        Ok(mark.unwrap_or(false))
    }

    fn set(&self, command: &str) -> io::Result<()> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
        key.set_value(VALUE_NAME, &command)?;
        delete_value(APPROVED_KEY)
    }

    fn remove(&self) -> io::Result<()> {
        delete_value(RUN_KEY)?;
        delete_value(APPROVED_KEY)
    }
}

/// Whether these process arguments come from our `Run` value.
pub fn is_quiet<S: AsRef<str>>(args: impl IntoIterator<Item = S>) -> bool {
    args.into_iter().any(|arg| arg.as_ref() == TRAY_FLAG)
}

/// This process was started by Windows at sign-in or by a game's shortcut, and
/// nobody asked the window to open this time ([`show_next_start`]): a restart
/// comes with the old arguments, and must not start that game again.
pub fn launched_quietly(data_dir: &Path) -> bool {
    let shown = data_dir.join(SHOW_NEXT_START);
    let asked = shown.is_file();
    if asked && let Err(err) = std::fs::remove_file(&shown) {
        tracing::warn!(error = %err, "could not clear the request to show the window");
    }
    !asked && (is_quiet(std::env::args()) || play_request::game_to_play(std::env::args()).is_some())
}

/// Marks that the next start shows its window, `--tray` or not. Read and
/// cleared by [`launched_quietly`].
pub fn show_next_start(data_dir: &Path) -> io::Result<()> {
    std::fs::write(data_dir.join(SHOW_NEXT_START), b"")
}

const SHOW_NEXT_START: &str = "show-next-start";

/// The command Windows runs at sign-in: this program, quoted, and [`TRAY_FLAG`].
fn command_line(exe: &Path) -> String {
    format!("\"{}\" {TRAY_FLAG}", exe.display())
}

/// The program a `Run` command starts: the quoted path, or (unquoted paths may
/// hold spaces) everything up to the first `.exe`.
fn program_path(command: &str) -> &str {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("");
    }
    match command.to_ascii_lowercase().find(".exe") {
        Some(end) => &command[..end + 4],
        None => command.split_whitespace().next().unwrap_or(""),
    }
}

/// Windows paths compare without case, either slash, with or without `\\?\`.
fn same_path(a: &str, b: &str) -> bool {
    let plain = |p: &str| p.trim().trim_start_matches(r"\\?\").replace('/', "\\").to_lowercase();
    plain(a) == plain(b)
}

fn state_of(value: Option<&str>, turned_off: bool, exe: &Path) -> StartWithWindows {
    match value {
        None => StartWithWindows::Off,
        // Windows will not run it, whichever copy it names.
        Some(_) if turned_off => StartWithWindows::Off,
        Some(command) if same_path(program_path(command), &exe.to_string_lossy()) => StartWithWindows::On,
        Some(_) => StartWithWindows::Elsewhere,
    }
}

fn read(key: &impl RunKey, exe: &Path) -> AppResult<StartWithWindows> {
    Ok(state_of(key.get()?.as_deref(), key.turned_off_elsewhere()?, exe))
}

/// Turns it on for this program (replacing a value that started another copy)
/// or off; answers with what the key says afterwards.
fn set(key: &impl RunKey, exe: &Path, on: bool) -> AppResult<StartWithWindows> {
    if on {
        key.set(&command_line(exe))?;
    } else {
        key.remove()?;
    }
    let now = read(key, exe)?;
    tracing::info!(state = ?now, "start with Windows changed");
    Ok(now)
}

#[tauri::command]
pub async fn app_start_with_windows() -> AppResult<StartWithWindows> {
    tauri::async_runtime::spawn_blocking(|| read(&UserRunKey, &std::env::current_exe()?)).await?
}

#[tauri::command]
pub async fn app_set_start_with_windows(on: bool) -> AppResult<StartWithWindows> {
    tauri::async_runtime::spawn_blocking(move || set(&UserRunKey, &std::env::current_exe()?, on)).await?
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use super::*;

    #[derive(Default)]
    struct FakeKey {
        value: RefCell<Option<String>>,
        turned_off: RefCell<bool>,
    }

    impl RunKey for FakeKey {
        fn get(&self) -> io::Result<Option<String>> {
            Ok(self.value.borrow().clone())
        }
        fn turned_off_elsewhere(&self) -> io::Result<bool> {
            Ok(*self.turned_off.borrow())
        }
        fn set(&self, command: &str) -> io::Result<()> {
            *self.value.borrow_mut() = Some(command.to_owned());
            *self.turned_off.borrow_mut() = false;
            Ok(())
        }
        fn remove(&self) -> io::Result<()> {
            *self.value.borrow_mut() = None;
            *self.turned_off.borrow_mut() = false;
            Ok(())
        }
    }

    fn exe() -> PathBuf {
        PathBuf::from(r"C:\Program Files\Vanta Deck\vanta-deck.exe")
    }

    #[test]
    fn the_command_quotes_the_program_and_asks_for_the_tray() {
        assert_eq!(command_line(&exe()), r#""C:\Program Files\Vanta Deck\vanta-deck.exe" --tray"#);
        assert_eq!(program_path(&command_line(&exe())), r"C:\Program Files\Vanta Deck\vanta-deck.exe");
        assert_eq!(program_path(r"C:\Apps\Vanta Deck\vanta-deck.exe --tray"), r"C:\Apps\Vanta Deck\vanta-deck.exe");
    }

    #[test]
    fn turning_it_on_and_off_writes_and_removes_only_our_value() -> AppResult<()> {
        let key = FakeKey::default();
        assert_eq!(read(&key, &exe())?, StartWithWindows::Off);
        assert_eq!(set(&key, &exe(), true)?, StartWithWindows::On);
        assert_eq!(key.value.borrow().as_deref(), Some(command_line(&exe()).as_str()));
        assert_eq!(set(&key, &exe(), false)?, StartWithWindows::Off);
        assert_eq!(*key.value.borrow(), None);
        Ok(())
    }

    #[test]
    fn a_value_for_another_copy_is_not_taken_for_ours() -> AppResult<()> {
        let key = FakeKey::default();
        key.set(r#""E:\dev\vanta-deck\src-tauri\target\debug\vanta-deck.exe" --tray"#)?;
        assert_eq!(read(&key, &exe())?, StartWithWindows::Elsewhere);
        // Turning it on points Windows at this copy.
        assert_eq!(set(&key, &exe(), true)?, StartWithWindows::On);
        Ok(())
    }

    #[test]
    fn our_path_is_recognised_however_it_is_written() {
        for written in [
            r#""c:\program files\vanta deck\VANTA-DECK.EXE" --tray"#,
            r"C:/Program Files/Vanta Deck/vanta-deck.exe --tray",
            r#""\\?\C:\Program Files\Vanta Deck\vanta-deck.exe""#,
        ] {
            assert_eq!(state_of(Some(written), false, &exe()), StartWithWindows::On, "{written}");
        }
        assert_eq!(state_of(Some(""), false, &exe()), StartWithWindows::Elsewhere);
    }

    #[test]
    fn an_entry_turned_off_in_task_manager_counts_as_off_until_turned_on_here() -> AppResult<()> {
        let key = FakeKey::default();
        set(&key, &exe(), true)?;
        *key.turned_off.borrow_mut() = true;
        assert_eq!(read(&key, &exe())?, StartWithWindows::Off);
        assert_eq!(set(&key, &exe(), true)?, StartWithWindows::On);
        Ok(())
    }

    #[test]
    fn task_managers_mark_is_read_from_its_first_byte() {
        assert!(!marked_off(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(marked_off(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!marked_off(&[6]));
        assert!(marked_off(&[7]));
        assert!(!marked_off(&[]));
    }

    #[test]
    fn only_the_tray_flag_makes_a_start_quiet() {
        assert!(is_quiet([r"C:\x\vanta-deck.exe", "--tray"]));
        assert!(!is_quiet([r"C:\x\vanta-deck.exe"]));
        assert!(!is_quiet([r"C:\x\vanta-deck.exe", "--tray-widget"]));
    }

    #[test]
    fn a_requested_window_shows_once() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("show-next-start")?;
        assert!(!launched_quietly(&dir), "tests do not run with --tray");
        show_next_start(&dir)?;
        assert!(dir.join(SHOW_NEXT_START).is_file());
        assert!(!launched_quietly(&dir));
        assert!(!dir.join(SHOW_NEXT_START).exists(), "used up by the start that read it");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
