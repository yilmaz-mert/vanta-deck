//! Where downloads may go and which names they may use. Pure apart from the
//! few file-system checks their names say they do.
//!
//! # Interface
//! - [`check_destination`] — an absolute, existing folder outside system folders.
//! - [`check_file_paths`] — every file path inside a torrent stays inside its
//!   folder and is a valid Windows name; otherwise the torrent is refused.
//! - [`folder_name`] / [`unique_folder`] — each torrent gets a fresh folder of
//!   its own, so nothing it writes can overwrite a file already on disk.
//! - [`remove_empty_dirs`] — after deleting a torrent's files, only empty
//!   folders are removed, bottom-up; nothing is removed recursively blind.

use std::path::{Component, Path, PathBuf};

use crate::core::error::{AppError, AppResult};

const MAX_FOLDER_CHARS: usize = 120;
const MAX_SAME_NAME: u32 = 999;
/// Device names Windows reserves, with or without an extension.
const RESERVED: [&str; 24] = [
    "con", "prn", "aux", "nul", "conin$", "conout$", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9",
    "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Folders a download must never land in.
#[derive(Debug, Clone, Default)]
pub struct Forbidden {
    /// The folder itself and everything below it (Windows, Program Files…).
    pub trees: Vec<PathBuf>,
    /// Only the folder itself (the system drive's root).
    pub exactly: Vec<PathBuf>,
}

impl Forbidden {
    /// The system folders of this machine, from the environment.
    pub fn of_this_system() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let trees = ["SystemRoot", "windir", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"]
            .iter()
            .filter_map(|name| var(name))
            .collect();
        // `C:` names the current folder on that drive; the root is `C:\`.
        let exactly = var("SystemDrive")
            .map(|drive| vec![PathBuf::from(format!("{}\\", drive.to_string_lossy()))])
            .unwrap_or_default();
        Self { trees, exactly }
    }
}

/// Lower-cased path parts, so `C:\WINDOWS` and `c:\windows\` compare equal.
fn parts(path: &Path) -> Vec<String> {
    path.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

/// Where `path` is once the folder `from` went to `to` (Windows case rules);
/// `None` when it is neither that folder nor in it.
pub fn relocated(path: &str, from: &Path, to: &Path) -> Option<String> {
    let (path, depth) = (Path::new(path), parts(from).len());
    if depth == 0 || !parts(path).starts_with(&parts(from)) {
        return None;
    }
    let rest: PathBuf = path.components().filter(|c| !matches!(c, Component::CurDir)).skip(depth).collect();
    let moved = if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) };
    Some(moved.to_string_lossy().into_owned())
}

/// `\\?\C:\x` → `C:\x`, `\\?\UNC\host\share` → `\\host\share` (what `canonicalize` returns).
fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy().into_owned();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

fn is_forbidden(path: &Path, forbidden: &Forbidden, resolve: impl Fn(&Path) -> PathBuf) -> bool {
    let wanted = parts(path);
    let inside = forbidden.trees.iter().any(|root| {
        let root = parts(&resolve(root));
        !root.is_empty() && wanted.starts_with(&root)
    });
    inside || forbidden.exactly.iter().any(|root| parts(&resolve(root)) == wanted)
}

/// A folder the user may download into. Checked twice: as written, then as
/// the folder it really is (`canonicalize`: `\\?\`, trailing dots, 8.3 short
/// names and junctions resolved), so another spelling of a system folder
/// does not get through. Returns the resolved folder.
pub fn check_destination(raw: &str, forbidden: &Forbidden) -> AppResult<PathBuf> {
    let path = PathBuf::from(raw.trim());
    if !path.is_absolute() {
        return Err(AppError::InvalidInput("İndirme klasörü tam bir yol olmalı (ör. D:\\İndirilenler)".into()));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(AppError::InvalidInput("İndirme klasörü yolunda \"..\" olamaz".into()));
    }
    let system = || AppError::InvalidInput("Sistem klasörlerine (Windows, Program Files, ProgramData, sistem sürücüsünün kökü) indirilemez".into());
    if is_forbidden(&path, forbidden, Path::to_path_buf) {
        return Err(system());
    }
    let real = match std::fs::canonicalize(&path) {
        Ok(real) if real.is_dir() => plain(real),
        _ => return Err(AppError::InvalidInput("İndirme klasörü bulunamadı".into())),
    };
    let resolve = |root: &Path| std::fs::canonicalize(root).map_or_else(|_| root.to_path_buf(), plain);
    if is_forbidden(&real, forbidden, resolve) {
        return Err(system());
    }
    Ok(real)
}

fn is_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim().to_lowercase();
    RESERVED.contains(&stem.as_str())
}

fn bad_char(c: char) -> bool {
    c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
}

/// One part of a path inside a torrent. Trailing dots and spaces are refused
/// too: Windows drops them, so `".. "` would become `".."`.
pub fn is_safe_part(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.ends_with(['.', ' '])
        && !part.chars().any(bad_char)
        && !is_reserved(part)
}

/// Every file of a torrent, as its path parts. One unsafe part refuses the
/// whole torrent: no escaping its folder (`..`, absolute paths, drive letters,
/// alternate data streams) and no names Windows cannot create.
pub fn check_file_paths<P: AsRef<[String]>>(files: &[P]) -> AppResult<()> {
    for file in files {
        let parts = file.as_ref();
        if parts.is_empty() || !parts.iter().all(|p| is_safe_part(p)) {
            let shown: String = parts.join("/").chars().filter(|c| !c.is_control()).take(120).collect();
            return Err(AppError::InvalidInput(format!(
                "Torrent güvenli olmayan ya da Windows'ta geçersiz bir dosya yolu içeriyor, eklenmedi: {shown}"
            )));
        }
    }
    Ok(())
}

/// A folder name for a torrent: invalid characters become `_`, trailing dots
/// and spaces go, reserved device names get a `_` prefix; `fallback` when
/// nothing is left.
pub fn folder_name(name: &str, fallback: &str) -> String {
    let cleaned: String = name.chars().map(|c| if bad_char(c) { '_' } else { c }).take(MAX_FOLDER_CHARS).collect();
    let cleaned = cleaned.trim().trim_end_matches(['.', ' ']).to_owned();
    if cleaned.is_empty() || cleaned == "." || cleaned.chars().all(|c| c == '_') {
        return fallback.to_owned();
    }
    if is_reserved(&cleaned) { format!("_{cleaned}") } else { cleaned }
}

/// `dir\name`, or `dir\name (2)`, `(3)`… when that already exists.
pub fn unique_folder(dir: &Path, name: &str) -> AppResult<PathBuf> {
    let first = dir.join(name);
    if !first.exists() {
        return Ok(first);
    }
    (2..=MAX_SAME_NAME)
        .map(|n| dir.join(format!("{name} ({n})")))
        .find(|candidate| !candidate.exists())
        .ok_or_else(|| AppError::Conflict("Bu adla çok fazla klasör var; başka bir indirme klasörü seçin".into()))
}

/// Removes `root` and the folders below it that are empty, deepest first.
/// Files, and links/junctions (never followed), are left in place together
/// with every folder that still holds something.
pub fn remove_empty_dirs(root: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(root)?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Ok(());
    }
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() && !kind.is_symlink() {
            remove_empty_dirs(&entry.path())?;
        }
    }
    if std::fs::read_dir(root)?.next().is_none() {
        std::fs::remove_dir(root)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> AppResult<PathBuf> {
        let dir = std::env::temp_dir().join(format!("vd-paths-{name}-{}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    fn files(paths: &[&str]) -> Vec<Vec<String>> {
        paths.iter().map(|p| p.split('/').map(str::to_owned).collect()).collect()
    }

    fn windows_like() -> Forbidden {
        Forbidden {
            trees: vec![PathBuf::from(r"C:\Windows"), PathBuf::from(r"C:\Program Files"), PathBuf::from(r"C:\ProgramData")],
            exactly: vec![PathBuf::from(r"C:\")],
        }
    }

    #[test]
    fn system_folders_and_the_system_drive_root_are_refused() {
        for raw in [r"C:\Windows", r"c:\windows\Temp", r"C:\PROGRAM FILES\x", r"C:\ProgramData", r"C:\", r"c:\"] {
            let err = check_destination(raw, &windows_like());
            assert!(matches!(err, Err(AppError::InvalidInput(ref m)) if m.contains("Sistem")), "{raw}: {err:?}");
        }
    }

    #[test]
    fn other_spellings_of_a_system_folder_are_refused() -> AppResult<()> {
        let base = temp("spellings")?;
        let sub = base.join("Sys").join("sub");
        std::fs::create_dir_all(&sub)?;
        let fence = Forbidden { trees: vec![base.join("Sys")], exactly: vec![] };
        let base_text = base.to_string_lossy().into_owned();
        for raw in [format!(r"\\?\{base_text}\Sys\sub"), format!(r"{base_text}\Sys.\sub"), format!(r"{base_text}\SYS\sub\.")] {
            assert!(check_destination(&raw, &fence).is_err(), "{raw} should be refused");
        }
        // The machine's own folders, through a verbatim prefix or an 8.3 short name.
        let system = Forbidden::of_this_system();
        assert!(check_destination(r"\\?\C:\Windows\Temp", &system).is_err());
        if Path::new(r"C:\PROGRA~1").is_dir() {
            assert!(check_destination(r"C:\PROGRA~1", &system).is_err());
        }
        std::fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn relative_parent_and_missing_folders_are_refused() -> AppResult<()> {
        assert!(check_destination(r"Downloads\x", &windows_like()).is_err());
        assert!(check_destination(r"D:\Downloads\..\Windows", &windows_like()).is_err());
        let base = temp("missing")?;
        let missing = base.join("nope");
        assert!(matches!(check_destination(&missing.to_string_lossy(), &windows_like()), Err(AppError::InvalidInput(m)) if m.contains("bulunamadı")));
        // A real folder outside the system ones is fine; a similarly named one is not confused with Windows.
        // Compared with the folder as Windows resolves it: a temp folder may come as an 8.3 short name
        // (`C:\Users\RUNNER~1\…` on CI), and the check returns the long one.
        assert_eq!(check_destination(&base.to_string_lossy(), &windows_like())?, plain(std::fs::canonicalize(&base)?));
        let lookalike = base.join("Windows Games");
        std::fs::create_dir_all(&lookalike)?;
        assert!(check_destination(&lookalike.to_string_lossy(), &Forbidden { trees: vec![base.join("Windows")], exactly: vec![] }).is_ok());
        std::fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn escaping_or_invalid_file_paths_refuse_the_torrent() {
        for bad in ["../evil.exe", "a/../../b", "/abs", "C:/Windows/x.dll", "a/C:x", "file.txt:stream", "a//b", "CON", "folder/nul.txt",
            "trailing. ", "dots..", "a/.. ", "tab\there", "q?.txt", ""]
        {
            assert!(check_file_paths(&files(&[bad])).is_err(), "{bad:?} should be refused");
        }
        assert!(check_file_paths(&[Vec::<String>::new()]).is_err(), "a file needs a name");
    }

    #[test]
    fn ordinary_file_paths_are_accepted() {
        let ok = files(&["archlinux-2026.12.01-x86_64.iso", "Game/Data/level 1.pak", "Öğe/çok güzel (v2).txt", ".hidden", "con-figure.ini"]);
        assert!(check_file_paths(&ok).is_ok());
    }

    #[test]
    fn folder_names_are_made_safe() {
        assert_eq!(folder_name("My: Game? <v2>", "x"), "My_ Game_ _v2_");
        assert_eq!(folder_name("name. . ", "x"), "name");
        assert_eq!(folder_name("CON", "x"), "_CON");
        assert_eq!(folder_name("  ", "hash"), "hash");
        assert_eq!(folder_name("..", "hash"), "hash");
        assert_eq!(folder_name("??", "hash"), "hash");
        assert_eq!(folder_name(&"a".repeat(300), "x").chars().count(), MAX_FOLDER_CHARS);
    }

    #[test]
    fn a_taken_folder_name_gets_a_number() -> AppResult<()> {
        let base = temp("unique")?;
        assert_eq!(unique_folder(&base, "Game")?, base.join("Game"));
        std::fs::create_dir_all(base.join("Game"))?;
        std::fs::create_dir_all(base.join("Game (2)"))?;
        assert_eq!(unique_folder(&base, "Game")?, base.join("Game (3)"));
        std::fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn only_empty_folders_are_removed() -> AppResult<()> {
        let base = temp("prune")?;
        let root = base.join("Torrent");
        std::fs::create_dir_all(root.join("a/b/c"))?;
        std::fs::create_dir_all(root.join("keep/deep"))?;
        std::fs::write(root.join("keep/deep/user-file.txt"), b"x")?;
        remove_empty_dirs(&root)?;
        assert!(!root.join("a").exists(), "empty branch removed");
        assert!(root.join("keep/deep/user-file.txt").exists(), "files stay");
        assert!(root.exists(), "a folder that still holds something stays");
        std::fs::remove_file(root.join("keep/deep/user-file.txt"))?;
        remove_empty_dirs(&root)?;
        assert!(!root.exists(), "the torrent folder goes once empty");
        std::fs::remove_dir_all(base)?;
        Ok(())
    }
}
