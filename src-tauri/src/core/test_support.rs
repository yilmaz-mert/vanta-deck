//! Test-only helpers shared by modules' tests (fresh scratch folders,
//! directory junctions, a program that works in a folder, folder rights). Compiled only for `cargo test`.

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::core::error::{AppError, AppResult};
use crate::core::power::system_tool;
use crate::core::win_service::UserSid;

/// A new empty folder under the system temp folder.
pub fn scratch(name: &str) -> AppResult<PathBuf> {
    let dir = std::env::temp_dir().join(format!("vd-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// `shell` (cmd.exe or a copy of it), running with `folder` as its working
/// directory until [`end_program`].
pub fn program_in(shell: &Path, folder: &Path) -> AppResult<Child> {
    let mut program =
        Command::new(shell).args(["/C", "echo ready& set /p x="]).current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    // It opens its working directory only once it runs.
    if let Some(said) = program.stdout.as_mut() {
        std::io::BufReader::new(said).read_line(&mut String::new())?;
    }
    Ok(program)
}

/// It ends with its input.
pub fn end_program(mut program: Child) -> AppResult<()> {
    drop(program.stdin.take());
    program.wait()?;
    Ok(())
}

/// Windows' own cmd.exe.
pub fn shell() -> PathBuf {
    std::env::var_os("ComSpec").map_or_else(|| PathBuf::from("cmd.exe"), PathBuf::from)
}

/// Windows' own icacls.exe, quietly; whether it succeeded.
fn icacls(path: &Path, args: &[&str]) -> AppResult<bool> {
    Ok(Command::new(system_tool("icacls.exe")).arg(path).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status()?.success())
}

/// A folder like the root of a drive old Windows formatted: users may read and
/// create in it, but not change or delete what is in there, however it got
/// there. Its rights are put back and it is deleted when dropped.
pub struct OldStyleDrive(PathBuf);

impl OldStyleDrive {
    pub fn new(name: &str) -> AppResult<Self> {
        let drive = Self(scratch(name)?);
        // Every signed-in user: read; new folders everywhere, new files below the root.
        let rights = ["*S-1-5-11:(OI)(CI)(RX)", "*S-1-5-11:(CI)(AD)", "*S-1-5-11:(CI)(IO)(WD)"];
        let done = icacls(&drive.0, &["/inheritance:r", "/grant", rights[0], "/grant", rights[1], "/grant", rights[2]])?;
        // Where the temp folder hands out rights by name (GitHub's build PC), those stay without this.
        let user = UserSid::current().ok_or_else(|| AppError::NotFound("user".into()))?;
        let named = [format!("*{}", user.as_str()), "*S-1-5-32-544".into(), "*S-1-5-18".into()];
        let done = done && icacls(&drive.0, &["/remove:g", &named[0], &named[1], &named[2]])?;
        if done { Ok(drive) } else { Err(AppError::Io(std::io::Error::other("icacls /grant failed"))) }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for OldStyleDrive {
    fn drop(&mut self) {
        drop(icacls(&self.0, &["/reset", "/T", "/C"]));
        drop(std::fs::remove_dir_all(&self.0));
    }
}

/// Who may do what with `path`: the entries of its access list as Windows
/// writes them (`A;OICI;0x1301bf;;;S-1-5-21-…`), whatever language it speaks.
pub fn rights_of(path: &Path) -> AppResult<Vec<String>> {
    let saved = std::env::temp_dir().join(format!("vd-rights-{}", uuid::Uuid::new_v4()));
    let done = icacls(path, &["/save", &saved.to_string_lossy()])?;
    let bytes = std::fs::read(&saved)?;
    std::fs::remove_file(&saved)?;
    let text = String::from_utf16_lossy(&bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>());
    let list = text.lines().last().and_then(|sddl| sddl.split_once('(')).map(|(_, rest)| rest.trim_end().trim_end_matches(')').to_owned());
    let list = list.filter(|_| done).ok_or_else(|| AppError::Io(std::io::Error::other("icacls /save failed")))?;
    Ok(list.split(")(").map(str::to_owned).collect())
}

/// The root of a drive that is not there (`Q:\`), if a letter is free.
pub fn drive_away() -> Option<PathBuf> {
    ('A'..='Z').rev().map(|letter| PathBuf::from(format!(r"{letter}:\"))).find(|root| !root.is_dir())
}

/// A directory junction (no admin rights or developer mode needed). Remove
/// it with `std::fs::remove_dir`, which leaves the target alone.
pub fn junction(link: &Path, target: &Path) -> AppResult<()> {
    let status = std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .status()?;
    if status.success() { Ok(()) } else { Err(AppError::Io(std::io::Error::other("mklink /J failed"))) }
}
