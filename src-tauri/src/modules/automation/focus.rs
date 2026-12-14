//! Focus mode: when a game starts, close the background programs the user
//! picked (`OneDrive.exe`, a launcher, a browser helper…).
//!
//! Safety comes first, because a closed process cannot be reopened by us:
//! - the user types only a bare file name (`name.exe`: no path, no wildcard,
//!   no arguments), so a rule can never reach a program by location;
//! - a **strict protected list** is refused when the rule is saved *and*
//!   again at run time (a database row edited by hand is no way around it):
//!   critical Windows processes, the Windows security stack, every common
//!   anti-cheat service and Vanta Deck itself;
//! - our own process and its parent are never closed, nor `System` (pid 4);
//! - the call is `TerminateProcess` through `sysinfo` (no `unsafe` here); it
//!   fails by itself on processes of another user or an elevated program,
//!   because the app never runs as administrator.
//!
//! Choosing what to close is pure and tested; the process list and the kill
//! are a thin layer.

use crate::core::error::{AppError, AppResult};

/// Most programs one rule may close.
pub const MAX_NAMES: usize = 10;
const MAX_NAME_CHARS: usize = 64;

/// Never closed (compared without `.exe`, case-insensitive).
const PROTECTED: &[&str] = &[
    // Windows core
    "system", "registry", "smss", "csrss", "wininit", "winlogon", "services", "lsass", "lsm", "svchost", "explorer", "dwm",
    "fontdrvhost", "sihost", "ctfmon", "taskhostw", "runtimebroker", "audiodg", "spoolsv", "conhost", "dllhost", "wmiprvse",
    "searchhost", "searchindexer", "startmenuexperiencehost", "shellexperiencehost", "textinputhost", "taskmgr", "userinit",
    "dashost", "lockapp", "logonui", "securityhealthservice", "securityhealthsystray", "msmpeng", "nissrv", "mpdefendercoreservice",
    // Vanta Deck itself
    "vanta-deck", "vanta_deck", "msedgewebview2",
    // Anti-cheat and its services
    "vgc", "vgtray", "easyanticheat", "easyanticheat_eos", "eaanticheat.gameservice", "beservice", "bedaisy", "battleye", "faceit",
    "faceitclient", "esea", "xigncode", "xsvc", "gameguard", "npggnt", "punkbuster", "pnkbstr", "mhyprot", "equ8", "nprotect",
];

/// Anti-cheat services come in versioned families (`EasyAntiCheat_EOS`,
/// `EasyAntiCheat_Setup`, `BEService_x64`, `vgc`…): the start of the name decides.
const PROTECTED_PREFIXES: &[&str] = &["easyanticheat", "beservice", "bedaisy", "battleye", "vgc", "vgtray", "faceit", "xigncode", "gameguard", "vanta"];

/// `Discord.EXE` → `discord`.
fn stem(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
}

/// Whether `name` (with or without `.exe`) is a program a rule may never close.
pub fn is_protected(name: &str) -> bool {
    let stem = stem(name);
    PROTECTED.contains(&stem.as_str()) || PROTECTED_PREFIXES.iter().any(|p| stem.starts_with(p))
}

/// A checked, lowercase `name.exe`: letters, digits, space and `. _ - ( ) +`
/// only; never protected.
pub fn validated_name(raw: &str) -> AppResult<String> {
    let name = raw.trim().to_lowercase();
    let bad = |m: String| Err(AppError::InvalidInput(m));
    if !name.ends_with(".exe") || name.len() <= ".exe".len() {
        return bad(format!("\"{}\" bir program adı değil; yalnızca ad.exe biçimi kabul edilir", raw.trim()));
    }
    if name.chars().count() > MAX_NAME_CHARS || !name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '(' | ')' | '+')) {
        return bad(format!("\"{}\" geçerli bir dosya adı değil (yol ve özel karakter kullanmayın)", raw.trim()));
    }
    if is_protected(&name) {
        return bad(format!("{name} korumalı bir sistem, güvenlik ya da anti-hile programı; Odak Modu bunu asla kapatmaz"));
    }
    Ok(name)
}

/// Every name checked, lowercased, without repeats; 1 to [`MAX_NAMES`] of them.
pub fn validated_names(names: &[String]) -> AppResult<Vec<String>> {
    let mut checked: Vec<String> = Vec::new();
    for raw in names.iter().filter(|n| !n.trim().is_empty()) {
        let name = validated_name(raw)?;
        if !checked.contains(&name) {
            checked.push(name);
        }
    }
    if checked.is_empty() {
        return Err(AppError::InvalidInput("Kapatılacak en az bir program adı girin".into()));
    }
    if checked.len() > MAX_NAMES {
        return Err(AppError::InvalidInput(format!("En fazla {MAX_NAMES} program eklenebilir")));
    }
    Ok(checked)
}

/// A running process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
}

/// Which of `running` to close for `wanted`: an exact (case-insensitive)
/// name match, never a protected program, never one of `keep` (our own
/// process and its parent), never pid 0 or 4.
pub fn select(wanted: &[String], running: &[Proc], keep: &[u32]) -> Vec<Proc> {
    running
        .iter()
        .filter(|p| p.pid > 4 && !keep.contains(&p.pid) && !is_protected(&p.name))
        .filter(|p| wanted.iter().any(|w| w.eq_ignore_ascii_case(&p.name)))
        .cloned()
        .collect()
}

/// A program per wanted name that is protected (for the dry run).
pub fn protected_among(wanted: &[String]) -> Vec<String> {
    wanted.iter().filter(|w| is_protected(w)).cloned().collect()
}

/// The result of a close.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Closed {
    /// Names closed (once per name, however many processes).
    pub names: Vec<String>,
    /// Processes that refused (another user, elevated, already gone).
    pub failed: usize,
}

/// A fresh look at the running processes; `None` if Windows refused.
fn snapshot() -> Option<sysinfo::System> {
    let mut system = sysinfo::System::new().ok()?;
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    Some(system)
}

/// The processes of a snapshot, and the pids never to close (ours and our parent's).
fn listing(system: &sysinfo::System) -> (Vec<Proc>, Vec<u32>) {
    let own = sysinfo::Pid::from_u32(std::process::id());
    let mut keep = vec![own.as_u32()];
    keep.extend(system.process(own).and_then(sysinfo::Process::parent).map(sysinfo::Pid::as_u32));
    let list = system.processes().iter().map(|(pid, p)| Proc { pid: pid.as_u32(), name: p.name().to_string_lossy().into_owned() }).collect();
    (list, keep)
}

/// The processes running now. Blocking.
pub fn running() -> (Vec<Proc>, Vec<u32>) {
    snapshot().map(|system| listing(&system)).unwrap_or_default()
}

/// Closes every running program in `wanted` that [`select`] allows. Blocking.
pub fn close(wanted: &[String]) -> Closed {
    let Some(system) = snapshot() else { return Closed::default() };
    let (list, keep) = listing(&system);
    let mut closed = Closed::default();
    for target in select(wanted, &list, &keep) {
        let killed = system.process(sysinfo::Pid::from_u32(target.pid)).is_some_and(sysinfo::Process::kill);
        if killed {
            let name = target.name.to_lowercase();
            if !closed.names.contains(&name) {
                closed.names.push(name);
            }
        } else {
            closed.failed += 1;
        }
    }
    closed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn critical_windows_and_anticheat_programs_are_protected() {
        for name in [
            "csrss.exe", "lsass.exe", "wininit.exe", "svchost.exe", "explorer.exe", "dwm.exe", "smss.exe", "services.exe", "winlogon.exe",
            "vgc.exe", "vgtray.exe", "vanta-deck.exe", "EasyAntiCheat.exe", "EasyAntiCheat_EOS.exe", "BEService.exe", "BEService_x64.exe",
            "BEDaisy.exe", "FACEITClient.exe", "MsMpEng.exe", "SecurityHealthService.exe", "svchost", "SVCHOST.EXE", "vanta_deck.exe", "System", "msedgewebview2.exe",
        ] {
            assert!(is_protected(name), "{name} must be protected");
        }
        for name in ["onedrive.exe", "discord.exe", "chrome.exe", "spotify.exe", "teams.exe", "steamwebhelper.exe"] {
            assert!(!is_protected(name), "{name} is an ordinary program");
        }
    }

    #[test]
    fn a_protected_program_cannot_be_saved_in_a_rule_in_any_spelling() {
        for raw in ["csrss.exe", "CSRSS.EXE", "  lsass.exe ", "explorer.exe", "dwm.exe", "svchost.exe", "vgc.exe", "VGTRAY.exe", "vanta-deck.exe", "EasyAntiCheat_EOS.exe"] {
            assert!(matches!(validated_name(raw), Err(AppError::InvalidInput(_))), "{raw}");
        }
        assert!(validated_names(&names(&["onedrive.exe", "winlogon.exe"])).is_err(), "one bad name refuses the whole rule");
    }

    #[test]
    fn only_a_bare_exe_file_name_is_accepted() {
        assert_eq!(validated_name("  OneDrive.EXE ").ok().as_deref(), Some("onedrive.exe"));
        assert_eq!(validated_name("My App (x64).exe").ok().as_deref(), Some("my app (x64).exe"));
        for raw in ["", ".exe", "onedrive", "onedrive.com", r"C:\Windows\x.exe", "..\\x.exe", "a/b.exe", "x*.exe", "a&b.exe", "x.exe --kill", "a:b.exe"] {
            assert!(validated_name(raw).is_err(), "{raw:?}");
        }
        assert!(validated_name(&format!("{}.exe", "a".repeat(80))).is_err(), "too long");
    }

    #[test]
    fn the_list_is_deduplicated_lowercased_and_bounded() -> AppResult<()> {
        assert_eq!(validated_names(&names(&["OneDrive.exe", "onedrive.exe", "", "Spotify.exe"]))?, ["onedrive.exe", "spotify.exe"]);
        assert!(validated_names(&[]).is_err());
        assert!(validated_names(&names(&["  "])).is_err());
        let many: Vec<String> = (0..11).map(|n| format!("app{n}.exe")).collect();
        assert!(validated_names(&many).is_err());
        Ok(())
    }

    #[test]
    fn selection_matches_exact_names_and_never_touches_protected_or_own_processes() {
        let running = vec![
            Proc { pid: 100, name: "OneDrive.exe".into() },
            Proc { pid: 101, name: "onedrive.exe".into() },
            Proc { pid: 102, name: "OneDriveSetup.exe".into() },
            Proc { pid: 200, name: "csrss.exe".into() },
            Proc { pid: 300, name: "Discord.exe".into() },
            Proc { pid: 400, name: "vanta-deck.exe".into() },
            Proc { pid: 4, name: "onedrive.exe".into() },
            Proc { pid: 500, name: "onedrive.exe".into() },
        ];
        // A hand-edited rule that lists protected names is still held back at run time.
        let wanted = names(&["onedrive.exe", "csrss.exe", "vanta-deck.exe"]);
        let picked: Vec<u32> = select(&wanted, &running, &[500]).iter().map(|p| p.pid).collect();
        assert_eq!(picked, [100, 101], "exact name only; not csrss, not Vanta Deck, not pid 4, not a kept pid");
        assert_eq!(protected_among(&wanted), ["csrss.exe", "vanta-deck.exe"]);
        assert!(select(&names(&["nothing.exe"]), &running, &[]).is_empty());
    }
}
