//! A game's shortcut on the desktop. It starts Vanta Deck with the game's id
//! (`core::play_request`), so that the time played counts and saves are backed
//! up as after "Oyna"; its picture is the game's own.
//!
//! # Interface
//! - [`create`]: writes a new shortcut; a file that has its name already stays.
//! - [`rewrite`]: the same file with the game's new program (its picture).
//! - [`starts_here`]: ours, and it starts the copy of Vanta Deck that runs now
//!   (not one that was installed elsewhere, or a development build).
//! - [`take_over`]: ours, from another copy, starts this one again.
//! - [`is_ours`] / [`remove`]: only a file that starts this very game through
//!   us is ever changed or deleted. One the user renamed or moved is theirs.
//!
//! Windows itself writes the file: System32's PowerShell runs one fixed script
//! as the user, every value goes through the environment. All blocking.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::core::elevate::powershell;
use crate::core::error::{AppError, AppResult};
use crate::core::play_request;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The title in a file name, in characters: the Desktop's path comes before it.
const MAX_NAME: usize = 100;
/// `Title.lnk`, `Title (2).lnk`, …: how many names are tried.
const MAX_TRIES: u32 = 50;
/// A shortcut is about 1–3 KB; anything far larger is not one of ours.
const MAX_BYTES: u64 = 256 * 1024;

/// Fills in the blank shortcut at `VANTA_LINK`. `Shell.Application` takes every
/// letter; `WScript.Shell` only those of the computer's old code page.
const FILL: &str = "$ErrorActionPreference = 'Stop'; \
$dir = [IO.Path]::GetDirectoryName($env:VANTA_LINK); \
$name = [IO.Path]::GetFileName($env:VANTA_LINK); \
$link = (New-Object -ComObject Shell.Application).NameSpace($dir).ParseName($name).GetLink; \
$link.Path = $env:VANTA_EXE; \
$link.WorkingDirectory = $env:VANTA_DIR; \
$link.Arguments = $env:VANTA_ARGS; \
$link.SetIconLocation($env:VANTA_ICON, 0); \
$link.Description = 'Vanta Deck'; \
$link.Save($env:VANTA_LINK)";

/// The game a shortcut is for.
#[derive(Debug, Clone, Copy)]
pub struct Wanted<'a> {
    pub id: &'a str,
    pub title: &'a str,
    /// Gives the shortcut its picture.
    pub exe: &'a Path,
}

/// Puts a shortcut that starts `program` (Vanta Deck) for `game` into
/// `desktop`; returns the file.
pub fn create(desktop: &Path, program: &Path, game: Wanted<'_>) -> AppResult<PathBuf> {
    let bytes = shortcut_bytes(program, game)?;
    let name = file_name(game.title);
    for turn in 1..=MAX_TRIES {
        let path = desktop.join(if turn == 1 { format!("{name}.lnk") } else { format!("{name} ({turn}).lnk") });
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(err) = file.write_all(&bytes) {
                    drop(file);
                    if let Err(left) = std::fs::remove_file(&path) {
                        tracing::warn!(error = %left, "could not take back a shortcut that was not written");
                    }
                    return Err(err.into());
                }
                return Ok(path);
            }
            // Ours from an earlier time (its record is gone).
            // Written anew: it may start a copy of Vanta Deck that is gone.
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists && is_ours(&path, game.id) => {
                overwrite(&path, &bytes)?;
                return Ok(path);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err.into()),
        }
    }
    Err(AppError::Conflict("Masaüstünde bu adla çok fazla kısayol var".into()))
}

/// Writes the shortcut at `path` anew, when it is still ours and starts
/// `program`. `false`: it does not.
pub fn rewrite(path: &Path, program: &Path, game: Wanted<'_>) -> AppResult<bool> {
    if !starts_here(path, program, game.id) {
        return Ok(false);
    }
    overwrite(path, &shortcut_bytes(program, game)?)?;
    Ok(true)
}

/// The shortcut at `path` starts `program` from now on, whichever copy of
/// Vanta Deck it started, when it is ours. `false`: it is not.
pub fn take_over(path: &Path, program: &Path, game: Wanted<'_>) -> AppResult<bool> {
    if !is_ours(path, game.id) {
        return Ok(false);
    }
    overwrite(path, &shortcut_bytes(program, game)?)?;
    Ok(true)
}

/// Never makes the file: one the user deleted meanwhile stays deleted.
fn overwrite(path: &Path, bytes: &[u8]) -> io::Result<()> {
    OpenOptions::new().write(true).truncate(true).open(path)?.write_all(bytes)
}

/// Deletes the shortcut at `path`, when it is still ours. `false`: it is not
/// (or it is gone already).
pub fn remove(path: &Path, id: &str) -> io::Result<bool> {
    if !is_ours(path, id) {
        return Ok(false);
    }
    std::fs::remove_file(path)?;
    Ok(true)
}

/// The file at `path` is a shortcut that starts game `id` through us.
pub fn is_ours(path: &Path, id: &str) -> bool {
    read_plain(path).is_some_and(|bytes| holds(&bytes, &play_request::arguments(id)))
}

/// [`is_ours`], and it starts `program`: another copy of Vanta Deck lies in
/// another folder.
pub fn starts_here(path: &Path, program: &Path, id: &str) -> bool {
    let folder = program.parent().unwrap_or(program).to_string_lossy();
    read_plain(path).is_some_and(|bytes| holds(&bytes, &play_request::arguments(id)) && holds_path(&bytes, &folder))
}

fn read_plain(path: &Path) -> Option<Vec<u8>> {
    let plain = std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_BYTES);
    if plain { std::fs::read(path).ok() } else { None }
}

/// A shortcut keeps its texts as UTF-16.
fn holds(bytes: &[u8], text: &str) -> bool {
    let wanted: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    bytes.windows(wanted.len()).any(|part| part == wanted)
}

/// `path` is one of the shortcut's texts, whole: its length comes before it.
/// Case is ignored, as in Windows: it depends on how the program was started.
fn holds_path(bytes: &[u8], path: &str) -> bool {
    let units = path.encode_utf16().count();
    let Ok(length) = u16::try_from(units) else { return false };
    let wanted = path.to_lowercase();
    bytes.windows(2 + 2 * units).filter(|part| part.starts_with(&length.to_le_bytes())).any(|part| {
        let text: Vec<u16> = part.chunks_exact(2).skip(1).map(|unit| u16::from_le_bytes([unit[0], unit[1]])).collect();
        String::from_utf16_lossy(&text).to_lowercase() == wanted
    })
}

/// `title` as a file name Windows takes.
fn file_name(title: &str) -> String {
    let kept: String = title.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { ' ' } else { c }).collect();
    let words: String = kept.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME).collect();
    let name = words.trim_matches(|c: char| c == '.' || c == ' ');
    if name.is_empty() {
        return "Vanta Deck".into();
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_ascii_uppercase();
    let numbered = |kind: &str| stem.strip_prefix(kind).is_some_and(|rest| rest.len() == 1 && rest.chars().all(|c| c.is_ascii_digit()));
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT");
    if reserved { format!("_{name}") } else { name.to_owned() }
}

/// An empty shortcut (MS-SHLLINK): its header alone, Unicode texts to follow.
fn blank() -> Vec<u8> {
    const HEADER: usize = 0x4C;
    let mut bytes = vec![0x4C, 0, 0, 0];
    bytes.extend([0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    bytes.extend([0x80, 0, 0, 0]);
    // Attributes, three times and the size of the target: none yet.
    bytes.resize(HEADER, 0);
    if let Some(show_normally) = bytes.get_mut(60) {
        *show_normally = 1;
    }
    bytes
}

/// The finished shortcut, made in the temporary folder.
fn shortcut_bytes(program: &Path, game: Wanted<'_>) -> AppResult<Vec<u8>> {
    let link = std::env::temp_dir().join(format!("vanta-deck-{}-{}.lnk", std::process::id(), uuid::Uuid::new_v4()));
    let made = fill(&link, program, game);
    if let Err(err) = std::fs::remove_file(&link)
        && err.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(error = %err, "could not delete a temporary shortcut");
    }
    made
}

fn fill(link: &Path, program: &Path, game: Wanted<'_>) -> AppResult<Vec<u8>> {
    use std::os::windows::process::CommandExt;
    std::fs::write(link, blank())?;
    let status = Command::new(powershell())
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", FILL])
        .env("VANTA_LINK", link)
        .env("VANTA_EXE", program)
        .env("VANTA_DIR", program.parent().unwrap_or(program))
        .env("VANTA_ARGS", play_request::arguments(game.id))
        .env("VANTA_ICON", game.exe)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    let bytes = std::fs::read(link)?;
    if !status.success() || !holds(&bytes, &play_request::arguments(game.id)) {
        tracing::warn!(code = ?status.code(), "Windows did not write the shortcut");
        return Err(AppError::Remote("Windows kısayolu oluşturamadı".into()));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::scratch;

    #[test]
    fn a_title_becomes_a_name_windows_takes() {
        assert_eq!(file_name("Hades II"), "Hades II");
        assert_eq!(file_name("Elden Ring: Nightreign"), "Elden Ring Nightreign");
        assert_eq!(file_name("  What/if?..  "), "What if");
        assert_eq!(file_name("İğüş ラグ"), "İğüş ラグ");
        assert_eq!(file_name("???"), "Vanta Deck");
        assert_eq!(file_name("con"), "_con");
        assert_eq!(file_name("COM4.x"), "_COM4.x");
        assert_eq!(file_name("Command"), "Command");
        assert_eq!(file_name(&"a".repeat(300)).len(), MAX_NAME);
    }

    /// Windows writes a real shortcut here, into a folder of its own; the
    /// Desktop is not touched.
    #[test]
    fn only_our_own_shortcut_is_changed_or_deleted() -> AppResult<()> {
        let desktop = scratch("shortcut-İğüş")?;
        let program = std::env::current_exe()?;
        let game = Wanted { id: "0f2c-ab", title: "Oyun: ラグ", exe: Path::new(r"D:\Oyunlar\İğüş\oyun.exe") };
        let theirs = desktop.join("Oyun ラグ.lnk");
        std::fs::write(&theirs, b"another program's")?;

        let ours = create(&desktop, &program, game)?;
        assert_eq!(ours, desktop.join("Oyun ラグ (2).lnk"), "a file that is there keeps its name");
        assert!(is_ours(&ours, "0f2c-ab") && !is_ours(&ours, "ffff-ab") && !is_ours(&theirs, "0f2c-ab"));
        assert!(holds(&std::fs::read(&ours)?, r"D:\Oyunlar\İğüş\oyun.exe"), "the game's own picture");
        assert_eq!(create(&desktop, &program, game)?, ours, "no second one");
        assert!(starts_here(&ours, &program, game.id) && !starts_here(&ours, &program, "ffff-ab"));
        let other_copy = desktop.join("vanta-deck.exe");
        assert!(!starts_here(&ours, &other_copy, game.id) && !rewrite(&ours, &other_copy, game)?, "another copy's");
        std::fs::copy(&program, &other_copy)?;
        assert_eq!(create(&desktop, &other_copy, game)?, ours, "taken over");
        assert!(starts_here(&ours, &other_copy, game.id) && !starts_here(&ours, &program, game.id));
        assert!(take_over(&ours, &program, game)? && !take_over(&theirs, &program, game)?);
        let shouted = PathBuf::from(program.to_string_lossy().to_uppercase());
        assert!(starts_here(&ours, &program, game.id) && starts_here(&ours, &shouted, game.id));

        let moved = Wanted { exe: Path::new(r"E:\Yeni\oyun.exe"), ..game };
        assert!(rewrite(&ours, &program, moved)?);
        assert!(holds(&std::fs::read(&ours)?, r"E:\Yeni\oyun.exe"));
        assert!(!rewrite(&theirs, &program, moved)? && !remove(&theirs, game.id)?);
        assert!(remove(&ours, game.id)? && !ours.exists());
        assert!(!remove(&ours, game.id)?, "gone already");
        assert_eq!(std::fs::read(&theirs)?, b"another program's");
        std::fs::remove_dir_all(&desktop)?;
        Ok(())
    }
}
