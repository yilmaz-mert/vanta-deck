//! Test-only helpers shared by modules' tests (fresh scratch folders,
//! directory junctions). Compiled only for `cargo test`.

use std::path::{Path, PathBuf};

use crate::core::error::{AppError, AppResult};

/// A new empty folder under the system temp folder.
pub fn scratch(name: &str) -> AppResult<PathBuf> {
    let dir = std::env::temp_dir().join(format!("vd-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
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
