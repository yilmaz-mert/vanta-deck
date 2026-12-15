//! "System & game readiness": a read-only look at four Windows settings that
//! matter for games — Game Mode, hardware-accelerated GPU scheduling (HAGS),
//! the active power plan and the user's startup programs. Nothing is
//! written, removed or changed, and no admin rights are needed (`HKCU` and a
//! world-readable `HKLM` key, `powercfg /getactivescheme`).
//!
//! Interpreting what was read is pure and tested; reading is a thin layer.

use serde::Serialize;

use crate::core::power::{self, ActivePlan};

const GAME_BAR_KEY: &str = r"Software\Microsoft\GameBar";
const GAME_MODE_VALUE: &str = "AutoGameModeEnabled";
const GRAPHICS_KEY: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
const HAGS_VALUE: &str = "HwSchMode";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Startup entries listed at most (a bound on a hostile or broken key).
const MAX_STARTUP: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FeatureState {
    On,
    Off,
    /// No value in the registry: the Windows default applies (or the PC does
    /// not support it).
    NotSet,
}

/// `AutoGameModeEnabled`: `1` on, `0` off.
pub fn game_mode_state(value: Option<u32>) -> FeatureState {
    match value {
        Some(1) => FeatureState::On,
        Some(0) => FeatureState::Off,
        _ => FeatureState::NotSet,
    }
}

/// `HwSchMode`: `2` on, `1` off; absent when the GPU/driver has no HAGS.
pub fn hags_state(value: Option<u32>) -> FeatureState {
    match value {
        Some(2) => FeatureState::On,
        Some(1) => FeatureState::Off,
        _ => FeatureState::NotSet,
    }
}

/// One program in the user's `Run` key. Only the program's file name is kept:
/// the command line may carry arguments with tokens or personal paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupItem {
    pub name: String,
    /// `Discord.exe`; empty when the command could not be read.
    pub program: String,
}

/// The program file name of a `Run` command: `"C:\A B\x.exe" --flag` → `x.exe`,
/// `C:\Tools\y.exe -m` → `y.exe`, `%LOCALAPPDATA%\z\z.exe` → `z.exe`.
pub fn program_of(command: &str) -> String {
    let command = command.trim();
    let path = if let Some(rest) = command.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        // Unquoted paths may contain spaces: cut after the first `.exe`.
        let lower = command.to_ascii_lowercase();
        match lower.find(".exe") {
            Some(end) => &command[..end + 4],
            None => command.split_whitespace().next().unwrap_or(""),
        }
    };
    path.rsplit(['\\', '/']).next().unwrap_or("").trim().to_owned()
}

/// The `Run` values (`name`, command) as startup items, sorted by name,
/// blank names dropped, at most [`MAX_STARTUP`].
pub fn startup_items(values: Vec<(String, String)>) -> Vec<StartupItem> {
    let mut items: Vec<StartupItem> = values
        .into_iter()
        .filter(|(name, _)| !name.trim().is_empty())
        .map(|(name, command)| StartupItem { name: name.trim().to_owned(), program: program_of(&command) })
        .collect();
    items.sort_by_key(|i| i.name.to_lowercase());
    items.truncate(MAX_STARTUP);
    items
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Readiness {
    pub game_mode: FeatureState,
    pub hags: FeatureState,
    /// The active Windows power plan; `None` when `powercfg` failed.
    pub power_plan: Option<ActivePlan>,
    pub startup: Vec<StartupItem>,
}

/// Reads everything. Blocking; each part fails on its own into "unknown".
pub fn read() -> Readiness {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};

    let dword = |hive, key: &str, value: &str| {
        RegKey::predef(hive).open_subkey_with_flags(key, KEY_READ).ok().and_then(|k| k.get_value::<u32, _>(value).ok())
    };
    let run = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN_KEY, KEY_READ)
        .map(|key| {
            key.enum_values()
                .filter_map(Result::ok)
                .map(|(name, value)| {
                    let command = <String as winreg::types::FromRegValue>::from_reg_value(&value).unwrap_or_default();
                    (name, command)
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Readiness {
        game_mode: game_mode_state(dword(HKEY_CURRENT_USER, GAME_BAR_KEY, GAME_MODE_VALUE)),
        hags: hags_state(dword(HKEY_LOCAL_MACHINE, GRAPHICS_KEY, HAGS_VALUE)),
        power_plan: power::active_plan().ok(),
        startup: startup_items(run),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_mode_and_hags_values_are_read_with_their_own_numbers() {
        assert_eq!(game_mode_state(Some(1)), FeatureState::On);
        assert_eq!(game_mode_state(Some(0)), FeatureState::Off);
        assert_eq!(game_mode_state(None), FeatureState::NotSet);
        assert_eq!(game_mode_state(Some(7)), FeatureState::NotSet, "an unknown number is not a guess");
        assert_eq!(hags_state(Some(2)), FeatureState::On, "2 = on");
        assert_eq!(hags_state(Some(1)), FeatureState::Off);
        assert_eq!(hags_state(None), FeatureState::NotSet);
    }

    #[test]
    fn a_run_command_is_reduced_to_its_program_name() {
        assert_eq!(program_of(r#""C:\Users\Ana\AppData\Local\Discord\Update.exe" --processStart Discord.exe"#), "Update.exe");
        assert_eq!(program_of(r"C:\Program Files\Some App\app.exe -minimized"), "app.exe", "unquoted path with spaces");
        assert_eq!(program_of(r"%LOCALAPPDATA%\Spotify\Spotify.EXE"), "Spotify.EXE");
        assert_eq!(program_of(r"C:\tools\run.bat /s"), "run.bat");
        assert_eq!(program_of("   "), "");
        assert_eq!(program_of(r#""C:\x\tok.exe" --token=SECRET"#), "tok.exe", "arguments never leave the machine");
    }

    #[test]
    fn startup_entries_are_sorted_trimmed_and_blank_names_dropped() {
        let items = startup_items(vec![
            ("steam".into(), r#""C:\Steam\steam.exe" -silent"#.into()),
            ("  ".into(), "x.exe".into()),
            ("Discord".into(), r#""C:\D\Update.exe" --start"#.into()),
        ]);
        assert_eq!(items.iter().map(|i| (i.name.as_str(), i.program.as_str())).collect::<Vec<_>>(), [("Discord", "Update.exe"), ("steam", "steam.exe")]);
        let many = startup_items((0..150).map(|n| (format!("app{n:03}"), "a.exe".into())).collect());
        assert_eq!(many.len(), MAX_STARTUP);
    }
}
