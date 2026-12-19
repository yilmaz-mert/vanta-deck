//! Xbox app (PC Game Pass and bought games): each drive the Xbox app installs
//! to has a `.GamingRoot` file naming its folders (`XboxGames`). A game is a
//! folder there whose `Content` holds `appxmanifest.xml` and
//! `MicrosoftGame.config`; an app without the latter is not a game. Nothing
//! is asked online: the name comes from these files or the folder.
//!
//! Started only by Windows: `explorer.exe shell:AppsFolder\<PFN>!<AppId>`,
//! the package family name worked out from the manifest's identity. Xbox
//! games keep their files in a package: Vanta never moves or deletes them,
//! and runs them neither elevated nor with arguments.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

use regex::Regex;
use sha2::{Digest, Sha256};

use super::records::{Records, decode_text, folders_in, read_capped};
use super::{Shelf, Store, StoreRecord, inside};
use crate::modules::library::scanner;

const MAX_ROOT_BYTES: u64 = 64 * 1024;
const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;
/// More games than one folder holds: a folder of something else is not walked.
const MAX_GAMES_PER_ROOT: usize = 1_000;

/// The folder names in a `.GamingRoot`: `RGBX`, a little-endian count, then
/// that many NUL-terminated UTF-16 LE names relative to the drive's root.
pub fn parse_gaming_root(bytes: &[u8]) -> Vec<String> {
    let Some(rest) = bytes.strip_prefix(b"RGBX") else { return Vec::new() };
    let Some((count, names)) = rest.split_first_chunk::<4>() else { return Vec::new() };
    let count = u32::from_le_bytes(*count) as usize;
    let units: Vec<u16> = names.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
    units
        .split(|unit| *unit == 0)
        .filter(|name| !name.is_empty())
        .take(count.min(32))
        .filter_map(|name| String::from_utf16(name).ok())
        .filter(|name| is_plain_relative(name))
        .collect()
}

/// `XboxGames` or `Games\Xbox`; never `..`, a drive or an absolute path.
fn is_plain_relative(name: &str) -> bool {
    let path = Path::new(name);
    !name.trim().is_empty() && !path.is_absolute() && !name.contains(':') && path.components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Patterns built from a name, compiled once per name: the names are a
/// fixed few, and a store read parses every game's two files.
type Compiled = Mutex<HashMap<&'static str, Option<Regex>>>;

fn compiled(cache: &Compiled, name: &'static str, source: impl FnOnce(&str) -> String) -> Option<Regex> {
    // Entries are only ever added whole: a poisoned lock is consistent.
    let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
    cache.entry(name).or_insert_with(|| Regex::new(&source(&regex::escape(name))).ok()).clone()
}

/// The attributes of the first start tag named `element` (namespace prefix ignored).
fn start_tag<'a>(xml: &'a str, element: &'static str) -> Option<&'a str> {
    static TAGS: LazyLock<Compiled> = LazyLock::new(Compiled::default);
    let pattern = compiled(&TAGS, element, |name| format!(r"<(?:[A-Za-z0-9_.-]+:)?{name}\b([^>]*)>"))?;
    pattern.captures(xml).and_then(|c| c.get(1)).map(|m| m.as_str())
}

fn attribute(tag: &str, name: &'static str) -> Option<String> {
    static ATTRIBUTES: LazyLock<Compiled> = LazyLock::new(Compiled::default);
    let pattern = compiled(&ATTRIBUTES, name, |name| format!(r#"(?:^|\s){name}\s*=\s*(?:"([^"]*)"|'([^']*)')"#))?;
    let found = pattern.captures(tag)?;
    let raw = found.get(1).or_else(|| found.get(2))?.as_str();
    Some(unescape(raw)).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn unescape(raw: &str) -> String {
    static ENTITY: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"&(#x[0-9A-Fa-f]+|#[0-9]+|amp|lt|gt|quot|apos);").ok());
    let Some(entity) = ENTITY.as_ref() else { return raw.to_owned() };
    entity
        .replace_all(raw, |c: &regex::Captures<'_>| match &c[1] {
            "amp" => "&".to_owned(),
            "lt" => "<".to_owned(),
            "gt" => ">".to_owned(),
            "quot" => "\"".to_owned(),
            "apos" => "'".to_owned(),
            code => {
                let number = code.strip_prefix("#x").map(|h| u32::from_str_radix(h, 16)).unwrap_or_else(|| code[1..].parse());
                number.ok().and_then(char::from_u32).map(String::from).unwrap_or_default()
            }
        })
        .into_owned()
}

fn without_comments(xml: &str) -> String {
    static COMMENT: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->").ok());
    COMMENT.as_ref().map_or_else(|| xml.to_owned(), |c| c.replace_all(xml, "").into_owned())
}

/// A resource reference is not a name a person can read.
fn readable(name: Option<String>) -> Option<String> {
    name.filter(|n| !n.to_ascii_lowercase().starts_with("ms-resource:"))
}

/// What `appxmanifest.xml` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appx {
    pub name: String,
    pub publisher: String,
    pub app_id: String,
    pub executable: Option<String>,
    pub display_name: Option<String>,
}

pub fn parse_appx_manifest(xml: &str) -> Option<Appx> {
    let xml = without_comments(xml);
    let identity = start_tag(&xml, "Identity")?;
    let application = start_tag(&xml, "Application")?;
    static DISPLAY_NAME: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?s)<(?:[A-Za-z0-9_.-]+:)?DisplayName>\s*([^<]*?)\s*<").ok());
    let display_name = start_tag(&xml, "Properties").and_then(|_| {
        let re = DISPLAY_NAME.as_ref()?;
        re.captures(&xml).and_then(|c| c.get(1)).map(|m| unescape(m.as_str()))
    });
    Some(Appx {
        name: attribute(identity, "Name")?,
        publisher: attribute(identity, "Publisher")?,
        app_id: attribute(application, "Id")?,
        executable: attribute(application, "Executable"),
        display_name: readable(display_name.filter(|n| !n.is_empty())),
    })
}

/// What `MicrosoftGame.config` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameConfig {
    pub executable: Option<String>,
    pub display_name: Option<String>,
}

pub fn parse_game_config(xml: &str) -> Option<GameConfig> {
    let xml = without_comments(xml);
    start_tag(&xml, "Game")?;
    let executable = start_tag(&xml, "Executable").and_then(|t| attribute(t, "Name"));
    let display_name = readable(start_tag(&xml, "ShellVisuals").and_then(|t| attribute(t, "DefaultDisplayName")));
    Some(GameConfig { executable, display_name })
}

/// The 13-letter publisher id of a package family name: SHA-256 of the
/// publisher (UTF-16 LE), its first 64 bits and a zero bit in base 32.
pub fn publisher_id(publisher: &str) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let bytes: Vec<u8> = publisher.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let digest = Sha256::digest(&bytes);
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    let bits = u128::from(u64::from_be_bytes(first)) << 1;
    (0..13).map(|i| char::from(ALPHABET[((bits >> (60 - 5 * i)) & 0x1f) as usize])).collect()
}

/// `Name_publisherid!AppId`, checked part by part.
pub fn is_id(id: &str) -> bool {
    static ID: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9.-]{1,50}_[a-z0-9]{13}![A-Za-z][A-Za-z0-9.]{0,63}$").ok());
    ID.as_ref().is_some_and(|re| re.is_match(id))
}

/// What Windows is asked to open; `None` for anything but a checked id.
pub fn apps_folder_target(id: &str) -> Option<String> {
    is_id(id).then(|| format!(r"shell:AppsFolder\{id}"))
}

/// One game folder (`<root>\<Game>`), or `None` when it is not an Xbox game.
fn game_in(dir: &Path) -> Option<StoreRecord> {
    let content = dir.join("Content");
    let text = |name: &str| read_capped(&content.join(name), MAX_MANIFEST_BYTES).and_then(|b| decode_text(&b));
    let config = parse_game_config(&text("MicrosoftGame.config")?)?;
    let appx = parse_appx_manifest(&text("appxmanifest.xml")?)?;
    let id = format!("{}_{}!{}", appx.name, publisher_id(&appx.publisher), appx.app_id);
    if !is_id(&id) {
        return None;
    }
    let exe = config.executable.as_deref().or(appx.executable.as_deref()).and_then(|e| inside(&content, e));
    let folder = dir.file_name().map(|f| scanner::clean_title(&f.to_string_lossy()));
    let title = config.display_name.or(appx.display_name).or(folder)?;
    Some(StoreRecord { store: Store::Xbox, store_id: id, title, install_dir: dir.to_path_buf(), exe, size: None })
}

pub fn read(records: &dyn Records) -> Shelf {
    let mut present = false;
    let mut games = Vec::new();
    for drive in records.drive_roots() {
        let Some(bytes) = read_capped(&drive.join(".GamingRoot"), MAX_ROOT_BYTES) else { continue };
        present = true;
        for folder in parse_gaming_root(&bytes) {
            let root: PathBuf = drive.join(folder);
            for dir in folders_in(&root).unwrap_or_default().into_iter().take(MAX_GAMES_PER_ROOT) {
                games.extend(game_in(&dir));
            }
        }
    }
    if present { Shelf::Read(games) } else { Shelf::NotInstalled }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::records::fake::FakePc;
    use super::*;
    use crate::core::error::{AppError, AppResult};
    use crate::core::test_support::scratch;

    pub const MICROSOFT: &str = "CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US";

    pub fn appx(name: &str, display: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10">
  <!-- <Identity Name="Commented.Out" Publisher="CN=Nobody" /> -->
  <Identity Name="{name}" Publisher="{MICROSOFT}" Version="3.645.1.0" ProcessorArchitecture="x64" />
  <Properties>
    <DisplayName>{display}</DisplayName>
    <PublisherDisplayName>Xbox Game Studios</PublisherDisplayName>
  </Properties>
  <Applications>
    <Application Id="Game" Executable="gamelaunchhelper.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="ms-resource:AppDisplayName" />
    </Application>
  </Applications>
</Package>"#
        )
    }

    pub const CONFIG: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Game configVersion="1">
  <Identity Name="Microsoft.Ara" Publisher="CN=Microsoft Corporation" Version="1.0.0.0" />
  <ExecutableList>
    <Executable Name="Ara.exe" TargetDeviceFamily="PC" Id="Game" />
  </ExecutableList>
  <ShellVisuals DefaultDisplayName="Ara: History Untold" PublisherDisplayName="Xbox Game Studios" />
</Game>"#;

    #[test]
    fn the_publisher_id_is_windows_own() {
        // Every Microsoft package family name ends in it (`Microsoft.WindowsCalculator_8wekyb3d8bbwe`).
        assert_eq!(publisher_id(MICROSOFT), "8wekyb3d8bbwe");
    }

    #[test]
    fn a_gaming_root_lists_its_folders() {
        let mut bytes = b"RGBX".to_vec();
        bytes.extend(2u32.to_le_bytes());
        for name in ["XboxGames", r"..\Windows"] {
            bytes.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        assert_eq!(parse_gaming_root(&bytes), ["XboxGames"], "a name that climbs out is dropped");
        // As on this PC: `RGBX`, 1, `XboxGames`.
        let real = [b"RGBX".as_slice(), &1u32.to_le_bytes(), &"XboxGames\0".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()].concat();
        assert_eq!(parse_gaming_root(&real), ["XboxGames"]);
        assert!(parse_gaming_root(b"XXXX").is_empty());
        assert!(parse_gaming_root(b"RGBX\x01").is_empty());
    }

    #[test]
    fn the_manifests_give_the_identity_and_the_name() {
        let parsed = parse_appx_manifest(&appx("Microsoft.Ara", "Ara &amp; More"));
        assert_eq!(
            parsed,
            Some(Appx {
                name: "Microsoft.Ara".into(),
                publisher: MICROSOFT.into(),
                app_id: "Game".into(),
                executable: Some("gamelaunchhelper.exe".into()),
                display_name: Some("Ara & More".into()),
            })
        );
        assert_eq!(parse_appx_manifest(&appx("X", "ms-resource:Title")).and_then(|a| a.display_name), None);
        assert_eq!(parse_game_config(CONFIG), Some(GameConfig { executable: Some("Ara.exe".into()), display_name: Some("Ara: History Untold".into()) }));
        assert_eq!(parse_game_config("<Package/>"), None, "an app, not a game");
    }

    #[test]
    fn tags_and_attributes_are_found_on_every_call() {
        // The patterns are compiled once per name; each call still reads its own text.
        for _ in 0..2 {
            let tag = start_tag(r#"<a:Executable Name='Ara &amp; Co.exe' Id="Game">"#, "Executable");
            assert_eq!(tag, Some(r#" Name='Ara &amp; Co.exe' Id="Game""#));
            assert_eq!(tag.and_then(|t| attribute(t, "Name")).as_deref(), Some("Ara & Co.exe"));
            assert_eq!(tag.and_then(|t| attribute(t, "Id")).as_deref(), Some("Game"));
        }
        assert_eq!(start_tag("<ExecutableList>", "Executable"), None, "a longer name is another tag");
        assert_eq!(attribute(r#" DefaultDisplayName="X""#, "Name"), None, "a longer name is another attribute");
    }

    #[test]
    fn only_checked_ids_reach_windows() {
        assert_eq!(apps_folder_target("Microsoft.Ara_8wekyb3d8bbwe!Game").as_deref(), Some(r"shell:AppsFolder\Microsoft.Ara_8wekyb3d8bbwe!Game"));
        for bad in ["Microsoft.Ara!Game", "Microsoft.Ara_8wekyb3d8bbwe", "a b_8wekyb3d8bbwe!Game", "X_8wekyb3d8bbwe!Game&calc", "X_8WEKYB3D8BBWE!Game"] {
            assert_eq!(apps_folder_target(bad), None, "{bad}");
        }
    }

    #[test]
    fn games_are_found_under_each_gaming_root_and_apps_are_not() -> AppResult<()> {
        let drive = scratch("xbox")?;
        let mut pc = FakePc { drives: vec![drive.clone()], ..FakePc::default() };
        assert!(matches!(read(&pc), Shelf::NotInstalled));
        let root = [b"RGBX".as_slice(), &1u32.to_le_bytes(), &"XboxGames\0".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()].concat();
        std::fs::write(drive.join(".GamingRoot"), root)?;
        std::fs::create_dir_all(drive.join(r"XboxGames\GameSave"))?;
        assert!(matches!(read(&pc), Shelf::Read(ref g) if g.is_empty()), "as on this PC: a root, no game");

        let game = drive.join(r"XboxGames\Ara History Untold\Content");
        std::fs::create_dir_all(&game)?;
        std::fs::write(game.join("appxmanifest.xml"), appx("Microsoft.Ara", "ms-resource:Name"))?;
        std::fs::write(game.join("MicrosoftGame.config"), CONFIG)?;
        let app = drive.join(r"XboxGames\Some App\Content");
        std::fs::create_dir_all(&app)?;
        std::fs::write(app.join("appxmanifest.xml"), appx("Some.App", "Some App"))?;
        pc.drives.push(drive.join("unplugged"));

        let Shelf::Read(games) = read(&pc) else { return Err(AppError::NotFound("shelf".into())) };
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].store_id, "Microsoft.Ara_8wekyb3d8bbwe!Game");
        assert_eq!(games[0].title, "Ara: History Untold");
        assert_eq!(games[0].install_dir, drive.join(r"XboxGames\Ara History Untold"));
        assert_eq!(games[0].exe, Some(game.join("Ara.exe")));
        std::fs::remove_dir_all(drive)?;
        Ok(())
    }
}
