//! Gives the user rights on a folder an administrator is about to write into.
//!
//! The install engine runs elevated: what it writes belongs to Administrators,
//! and the user gets only what the folder hands down. On a drive where users
//! may read and create but not change what others put there (how old Windows
//! formatted a drive), neither Vanta nor the user could then delete the game
//! without admin rights. A right given on the folder **before** anything is in
//! it is handed down to every file; afterwards only an administrator could.
//!
//! Without admin rights: the user made the folder, so Windows lets them change
//! its rights. No `unsafe`: System32's `icacls`, never through a shell.

use std::path::Path;
use std::process::{Command, Stdio};

use super::elevate::CREATE_NO_WINDOW;
use super::error::{AppError, AppResult};
use super::links::is_link;
use super::power::system_tool;
use super::win_service::UserSid;

/// Adds "change" (read, write, run, delete) on `dir` for the user the app runs
/// as, handed down to all that is put into it from now on. Nobody else's
/// rights and not the owner are touched, nothing is taken away. `dir` must be
/// a new or empty folder of its own: a link or a relative path is refused. A
/// drive without rights (exFAT) or a folder somebody else owns is an error the
/// caller can live with. Blocking.
pub fn let_user_change(dir: &Path) -> AppResult<()> {
    use std::os::windows::process::CommandExt;
    if !dir.is_absolute() {
        return Err(AppError::InvalidInput("Klasör yolu tam değil".into()));
    }
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() || is_link(&meta) {
        return Err(AppError::InvalidInput("Bir klasör değil ya da bağlantı".into()));
    }
    let user = UserSid::current().ok_or_else(|| AppError::Remote("Windows kullanıcısı okunamadı".into()))?;
    let done = Command::new(system_tool("icacls.exe"))
        .arg(dir)
        .arg("/grant")
        .arg(format!("*{}:(OI)(CI)M", user.as_str()))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    // Its text names the folder; the exit code says enough.
    if done.success() { Ok(()) } else { Err(AppError::Remote(format!("Klasör izni verilemedi (icacls {})", done.code().unwrap_or(-1)))) }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;
    use crate::core::folder_remove::remove_tree;
    use crate::core::test_support::{OldStyleDrive, junction, rights_of, scratch};

    /// "Change" on a folder, for all that comes into it; and as a file or a
    /// folder in it got it.
    const GIVEN: &str = "A;OICI;0x1301bf";
    const INHERITED: &str = "A;ID;0x1301bf";

    /// The entries of `path`'s rights that name the user.
    fn mine(path: &Path) -> AppResult<Vec<String>> {
        let user = UserSid::current().ok_or_else(|| AppError::NotFound("user".into()))?;
        // The PC's own administrator account has a short name here.
        let who = |ace: &str| ace.ends_with(user.as_str()) || (user.as_str().ends_with("-500") && ace.ends_with(";LA"));
        Ok(rights_of(path)?.iter().filter(|ace| who(ace)).filter_map(|ace| ace.split_once(";;;")).map(|(entry, _)| entry.to_owned()).collect())
    }

    #[test]
    fn what_is_put_into_the_folder_later_can_be_deleted_by_the_user() -> AppResult<()> {
        let drive = OldStyleDrive::new("rights")?;
        let game = drive.path().join("Çay Ocağı & Oyun (1)");
        let without = drive.path().join("Without");
        for folder in [&game, &without] {
            fs::create_dir(folder)?;
        }
        let_user_change(&game)?;
        assert_eq!(mine(&game)?, [GIVEN], "all of it: {:?}", rights_of(&game)?);
        for folder in [&game, &without] {
            fs::create_dir_all(folder.join("x64").join("data"))?;
            fs::write(folder.join("x64").join("data").join("level0"), b"level")?;
        }
        let deep = game.join("x64").join("data").join("level0");
        assert_eq!(mine(&deep)?, [INHERITED], "two levels below");
        assert_eq!(mine(&without.join("x64").join("data").join("level0"))?, Vec::<String>::new());

        let removed = remove_tree(&game);
        assert!(removed.is_done() && !removed.empty_folders && !game.exists(), "{removed:?}");
        assert!(fs::remove_file(without.join("x64").join("data").join("level0")).is_err(), "this is what the right is for");
        Ok(())
    }

    #[test]
    fn a_verbatim_path_is_the_same_folder() -> AppResult<()> {
        let base = scratch("rights-verbatim")?;
        let real = fs::canonicalize(&base)?;
        assert!(real.to_string_lossy().starts_with(r"\\?\"));
        let_user_change(&real)?;
        // Where the temp folder gives the user everything already, "change" adds nothing to it.
        assert!(mine(&base)?.iter().any(|right| [GIVEN, "A;OICI;FA"].contains(&right.as_str())), "all of it: {:?}", rights_of(&base)?);
        Ok(fs::remove_dir(&base)?)
    }

    #[test]
    fn a_link_a_relative_path_and_a_missing_folder_are_refused() -> AppResult<()> {
        let base = scratch("rights-refused")?;
        let real = base.join("real");
        fs::create_dir(&real)?;
        let link = base.join("link");
        junction(&link, &real)?;
        let before = rights_of(&real)?;
        assert!(matches!(let_user_change(&link), Err(AppError::InvalidInput(_))));
        assert_eq!(rights_of(&real)?, before, "what the link leads to keeps its rights");
        assert!(matches!(let_user_change(&PathBuf::from("real")), Err(AppError::InvalidInput(_))));
        assert!(let_user_change(&base.join("gone")).is_err());
        fs::remove_dir(&link)?;
        Ok(fs::remove_dir_all(&base)?)
    }
}
