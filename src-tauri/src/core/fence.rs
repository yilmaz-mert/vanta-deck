//! Folders of the user and of Windows that nothing Vanta moves or deletes may
//! take along. Shared by the game mover (`library::mover`) and by the films
//! taken from another folder (`torrent::film_folder`).

use std::path::{Path, PathBuf};

use super::folder_move::resolved_or_gone;

/// Lower-case parts of a path, links and short names on the way resolved.
fn parts(path: &Path) -> Vec<String> {
    resolved_or_gone(path).components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect()
}

/// Folders a move must keep away from.
#[derive(Debug, Clone, Default)]
pub struct Fence {
    /// Nothing is moved into these or anything below them (Windows).
    pub trees: Vec<PathBuf>,
    /// Nothing is moved directly into these (Program Files, the system
    /// drive's root); a folder below them is fine.
    pub exactly: Vec<PathBuf>,
    /// A source that is or holds one of these is no folder of its own
    /// (the user's profile, Desktop, Downloads, the app itself…).
    pub personal: Vec<PathBuf>,
}

impl Fence {
    pub fn of_this_pc() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let mut exactly: Vec<PathBuf> =
            ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"].into_iter().filter_map(var).collect();
        if let Some(drive) = var("SystemDrive") {
            // `C:` names the current folder on that drive; the root is `C:\`.
            let root = PathBuf::from(format!("{}\\", drive.to_string_lossy()));
            exactly.push(root.join("Users"));
            exactly.push(root);
        }
        let trees: Vec<PathBuf> = ["SystemRoot", "windir"].into_iter().filter_map(var).collect();
        let own_folder = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
        let personal = [
            dirs::home_dir(),
            dirs::desktop_dir(),
            dirs::document_dir(),
            dirs::download_dir(),
            dirs::picture_dir(),
            dirs::video_dir(),
            dirs::audio_dir(),
            dirs::public_dir(),
            dirs::data_dir(),
            dirs::data_local_dir(),
            own_folder,
        ];
        let clouds = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].into_iter().filter_map(var);
        let personal = personal.into_iter().flatten().chain(clouds).chain(trees.iter().cloned()).chain(exactly.iter().cloned()).collect();
        Self { trees, exactly, personal }
    }

    /// Whether `folder` is or holds a personal, shared or system folder:
    /// moved or deleted, it would take other files along. Blocking.
    pub fn guards(&self, folder: &Path) -> bool {
        let folder = parts(folder);
        self.personal.iter().any(|kept| parts(kept).starts_with(&folder))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_is_or_holds_a_personal_one_is_guarded() {
        let fence = Fence { personal: vec![PathBuf::from(r"Q:\Users\Me\Desktop")], ..Fence::default() };
        for folder in [r"q:\users\me\desktop", r"Q:\Users\Me", r"Q:\"] {
            assert!(fence.guards(Path::new(folder)), "{folder}");
        }
        for folder in [r"Q:\Users\Me\Desktop\Film", r"Q:\Users\Me\Desk", r"R:\Users"] {
            assert!(!fence.guards(Path::new(folder)), "{folder}");
        }
    }
}
