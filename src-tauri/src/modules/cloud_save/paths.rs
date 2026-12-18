//! Portable save-path templates: `%APPDATA%/Game/Saves` instead of
//! `C:\Users\Mert\AppData\Roaming\Game\Saves`, so a snapshot made before a
//! reinstall (or under another user name) restores to the right place.
//!
//! # Interface
//! - [`KnownFolders`] holds this PC's folders; [`KnownFolders::current`]
//!   reads them from the OS, tests build one by hand.
//! - [`KnownFolders::to_portable`] picks the longest known prefix (the
//!   game's install dir included) and writes the rest with `/`.
//! - [`KnownFolders::resolve`] turns a template back into an absolute path;
//!   unknown variables are an error, never a guess.
//! - Templates are compared case-insensitively on the prefix only.
//! - `<root:steam>` and `<root:ubisoft>` (Step 16 F9) are the stores' own
//!   folders (`core::store_roots`), where Steam keeps `userdata` and Ubisoft
//!   Connect `savegames`. A PC without that store cannot resolve them.

use std::path::{Component, Path, PathBuf};

use crate::core::error::{AppError, AppResult};
use crate::core::store_roots;

/// The game's install folder inside a template.
pub const INSTALL_DIR: &str = "<install_dir>";
/// Steam's own folder (`userdata\<account>\<app id>`).
pub const STEAM_ROOT: &str = "<root:steam>";
/// Ubisoft Connect's own folder (`savegames\<account>\<game id>`).
pub const UBISOFT_ROOT: &str = "<root:ubisoft>";

/// This PC's folders. `None` = unknown on this machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnownFolders {
    pub app_data: Option<PathBuf>,
    pub local_app_data: Option<PathBuf>,
    pub local_app_data_low: Option<PathBuf>,
    pub documents: Option<PathBuf>,
    pub saved_games: Option<PathBuf>,
    pub user_profile: Option<PathBuf>,
    pub public: Option<PathBuf>,
    pub program_data: Option<PathBuf>,
    /// The game's install dir, when the template belongs to a library game.
    pub install_dir: Option<PathBuf>,
    /// Steam's own folder, when Steam is installed.
    pub steam: Option<PathBuf>,
    /// Ubisoft Connect's own folder, when it is installed.
    pub ubisoft: Option<PathBuf>,
}

impl KnownFolders {
    /// Folders of the signed-in Windows user.
    pub fn current() -> Self {
        let user_profile = dirs::home_dir();
        let local_app_data = dirs::data_local_dir();
        Self {
            app_data: dirs::data_dir(),
            local_app_data_low: local_app_data.as_ref().and_then(|l| l.parent()).map(|p| p.join("LocalLow")),
            local_app_data,
            documents: dirs::document_dir(),
            saved_games: user_profile.as_ref().map(|h| h.join("Saved Games")),
            public: dirs::public_dir(),
            program_data: std::env::var_os("PROGRAMDATA").map(PathBuf::from),
            user_profile,
            install_dir: None,
            steam: store_roots::steam_root(),
            ubisoft: store_roots::ubisoft_root(),
        }
    }

    pub fn with_install_dir(mut self, install_dir: Option<PathBuf>) -> Self {
        self.install_dir = install_dir;
        self
    }

    /// `(variable, folder)` pairs, most specific first so that `%APPDATA%`
    /// wins over `%USERPROFILE%` for the same path.
    fn variables(&self) -> Vec<(&'static str, &Path)> {
        [
            (INSTALL_DIR, &self.install_dir),
            (STEAM_ROOT, &self.steam),
            (UBISOFT_ROOT, &self.ubisoft),
            ("%LOCALAPPDATALOW%", &self.local_app_data_low),
            ("%LOCALAPPDATA%", &self.local_app_data),
            ("%APPDATA%", &self.app_data),
            ("%SAVEDGAMES%", &self.saved_games),
            ("%DOCUMENTS%", &self.documents),
            ("%PUBLIC%", &self.public),
            ("%PROGRAMDATA%", &self.program_data),
            ("%USERPROFILE%", &self.user_profile),
        ]
        .into_iter()
        .filter_map(|(name, path)| path.as_deref().map(|p| (name, p)))
        .collect()
    }

    /// `C:\Users\A\AppData\Roaming\Game\Saves` → `%APPDATA%/Game/Saves`.
    /// A path under no known folder stays absolute (with `/`).
    pub fn to_portable(&self, path: &Path) -> String {
        let best = self
            .variables()
            .into_iter()
            .filter_map(|(name, base)| relative_under(path, base).map(|rest| (name, base.components().count(), rest)))
            .max_by_key(|(_, depth, _)| *depth);
        match best {
            Some((name, _, rest)) if rest.is_empty() => name.to_owned(),
            Some((name, _, rest)) => format!("{name}/{rest}"),
            None => slashed(path),
        }
    }

    /// `%APPDATA%/Game/Saves` → absolute path on this PC.
    pub fn resolve(&self, template: &str) -> AppResult<PathBuf> {
        let (head, rest) = template.split_once('/').unwrap_or((template, ""));
        let base = if head.starts_with('%') || head.starts_with('<') {
            let known = self.variables().into_iter().find(|(name, _)| name.eq_ignore_ascii_case(head));
            match known {
                Some((_, base)) => base.to_path_buf(),
                None => return Err(AppError::InvalidInput(format!("Bu bilgisayarda karşılığı olmayan yol değişkeni: {head}"))),
            }
        } else {
            let absolute = PathBuf::from(template.replace('/', "\\"));
            if !absolute.is_absolute() {
                return Err(AppError::InvalidInput("Kayıt yolu mutlak olmalı".into()));
            }
            if absolute.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
                return Err(traversal());
            }
            return Ok(absolute);
        };
        let mut out = base;
        for part in rest.split('/').filter(|p| !p.is_empty()) {
            // Each part must stay one plain folder name: `..`, `a\..\b` or
            // `C:\Windows` would otherwise climb out of (or replace) the base.
            let mut parts = Path::new(part).components();
            let single = matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none();
            if !single || part.contains([std::path::MAIN_SEPARATOR, '/', ':']) {
                return Err(traversal());
            }
            out.push(part);
        }
        Ok(out)
    }
}

/// `path` relative to `base` with `/` separators, when `path` is `base` or
/// below it (case-insensitive, component-wise).
fn relative_under(path: &Path, base: &Path) -> Option<String> {
    let mut path_parts = path.components().filter(|c| !matches!(c, Component::CurDir));
    for base_part in base.components().filter(|c| !matches!(c, Component::CurDir)) {
        let part = path_parts.next()?;
        if !part.as_os_str().eq_ignore_ascii_case(base_part.as_os_str()) {
            return None;
        }
    }
    let rest: Vec<String> = path_parts.map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    Some(rest.join("/"))
}

fn traversal() -> AppError {
    AppError::InvalidInput("Kayıt yolu üst klasöre çıkamaz ya da başka bir sürücüye işaret edemez".into())
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn folders() -> KnownFolders {
        KnownFolders {
            app_data: Some(PathBuf::from(r"C:\Users\Mert\AppData\Roaming")),
            local_app_data: Some(PathBuf::from(r"C:\Users\Mert\AppData\Local")),
            local_app_data_low: Some(PathBuf::from(r"C:\Users\Mert\AppData\LocalLow")),
            documents: Some(PathBuf::from(r"C:\Users\Mert\Documents")),
            saved_games: Some(PathBuf::from(r"C:\Users\Mert\Saved Games")),
            user_profile: Some(PathBuf::from(r"C:\Users\Mert")),
            public: Some(PathBuf::from(r"C:\Users\Public")),
            program_data: Some(PathBuf::from(r"C:\ProgramData")),
            install_dir: Some(PathBuf::from(r"D:\Games\Hades")),
            steam: Some(PathBuf::from(r"C:\Program Files (x86)\Steam")),
            ubisoft: Some(PathBuf::from(r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher")),
        }
    }

    #[test]
    fn the_stores_own_folders_are_variables_too() -> AppResult<()> {
        let f = folders();
        let steam = Path::new(r"C:\Program Files (x86)\Steam\userdata\10000001\620\remote");
        assert_eq!(f.to_portable(steam), "<root:steam>/userdata/10000001/620/remote");
        let ubisoft = Path::new(r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\savegames\u\13504");
        assert_eq!(f.to_portable(ubisoft), "<root:ubisoft>/savegames/u/13504");
        let other = KnownFolders { steam: Some(PathBuf::from(r"D:\Steam")), ..KnownFolders::default() };
        assert_eq!(other.resolve("<root:steam>/userdata/10000001/620/remote")?, PathBuf::from(r"D:\Steam\userdata\10000001\620\remote"));
        assert!(other.resolve("<root:ubisoft>/savegames/u/13504").is_err(), "no Ubisoft Connect here: never a guess");
        Ok(())
    }

    #[test]
    fn the_most_specific_folder_wins() {
        let f = folders();
        assert_eq!(f.to_portable(Path::new(r"C:\Users\Mert\AppData\Roaming\Hades\Saves")), "%APPDATA%/Hades/Saves");
        assert_eq!(f.to_portable(Path::new(r"C:\Users\Mert\AppData\LocalLow\Team\Game")), "%LOCALAPPDATALOW%/Team/Game");
        assert_eq!(f.to_portable(Path::new(r"c:\users\mert\documents\My Games\X")), "%DOCUMENTS%/My Games/X");
        assert_eq!(f.to_portable(Path::new(r"C:\Users\Mert\.config\game")), "%USERPROFILE%/.config/game");
        assert_eq!(f.to_portable(Path::new(r"D:\Games\Hades\save")), "<install_dir>/save");
        assert_eq!(f.to_portable(Path::new(r"C:\Users\Mert\Saved Games")), "%SAVEDGAMES%");
        assert_eq!(f.to_portable(Path::new(r"E:\Elsewhere\save.dat")), "E:/Elsewhere/save.dat");
    }

    #[test]
    fn a_prefix_must_match_whole_components() {
        let f = folders();
        assert_eq!(f.to_portable(Path::new(r"C:\Users\Mert2\AppData")), "C:/Users/Mert2/AppData");
    }

    #[test]
    fn templates_resolve_on_another_pc_with_another_user_name() -> AppResult<()> {
        let template = folders().to_portable(Path::new(r"C:\Users\Mert\AppData\Roaming\Hades\Saves"));
        let other = KnownFolders {
            app_data: Some(PathBuf::from(r"C:\Users\Ayse\AppData\Roaming")),
            ..KnownFolders::default()
        };
        assert_eq!(other.resolve(&template)?, PathBuf::from(r"C:\Users\Ayse\AppData\Roaming\Hades\Saves"));
        assert_eq!(other.resolve("E:/Elsewhere/save.dat")?, PathBuf::from(r"E:\Elsewhere\save.dat"));
        Ok(())
    }

    #[test]
    fn unknown_variables_and_parent_segments_are_rejected() {
        let f = KnownFolders::default();
        assert!(f.resolve("<install_dir>/save").is_err(), "no install dir known");
        assert!(folders().resolve("%APPDATA%/../../Windows").is_err());
        assert!(folders().resolve(r"%APPDATA%/..\..\..\Windows").is_err(), "backslash traversal");
        assert!(folders().resolve(r"%APPDATA%/C:\Windows\System32").is_err(), "drive letter replaces the base");
        assert!(folders().resolve("%APPDATA%/C:").is_err(), "drive-relative part");
        assert!(folders().resolve(r"%APPDATA%/\\server\share").is_err(), "UNC part");
        assert!(folders().resolve("C:/Games/../Windows").is_err(), "absolute path with '..'");
        assert!(folders().resolve("%WHATEVER%/x").is_err());
        assert!(folders().resolve("relative/path").is_err());
    }
}
