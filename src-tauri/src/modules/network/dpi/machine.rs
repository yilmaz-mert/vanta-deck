//! This computer, as far as the DPI engine is concerned: the service control
//! manager, the running programs, the installed files and the UAC prompt.
//! Behind [`Machine`], so `service` is tested without touching any of it.
//! Everything but `run_elevated` works with a normal user's rights.

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

use super::installer::OTHER_TOOLS;
use super::lock::{DLL, DRIVER, SERVICE_EXE};
use crate::core::win_service::{InstalledFiles, ServiceControl, WindowsService};

pub const SERVICE: WindowsService = WindowsService("VantaDeckDpi");

pub trait Machine: ServiceControl + Send + Sync + 'static {
    /// Names of [`OTHER_TOOLS`] that run now.
    fn other_tools(&self) -> Vec<String>;
    fn files(&self) -> InstalledFiles;
}

/// `goodbyedpi` for `GoodbyeDPI.exe`.
fn tool_name(process: &str) -> Option<&'static str> {
    let name = process.to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    OTHER_TOOLS.iter().find(|tool| **tool == name).copied()
}

impl Machine for WindowsService {
    fn other_tools(&self) -> Vec<String> {
        let Ok(mut system) = System::new() else { return Vec::new() };
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        let mut names: Vec<String> = system.processes().values().filter_map(|p| tool_name(&p.name().to_string_lossy())).map(str::to_owned).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    fn files(&self) -> InstalledFiles {
        InstalledFiles::read("dpi", SERVICE_EXE, [DLL, DRIVER])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::win_service::Found;

    #[test]
    fn other_tools_are_known_by_their_process_names() {
        assert_eq!(tool_name("GoodbyeDPI.exe"), Some("goodbyedpi"));
        assert_eq!(tool_name("winws.exe"), Some("winws"));
        assert_eq!(tool_name("breeze-flow"), Some("breeze-flow"));
        for other in ["winword.exe", "vanta-dpi-service.exe", "goodbyedpi.exe.txt", ""] {
            assert_eq!(tool_name(other), None, "{other}");
        }
    }

    /// Read-only: works on whatever PC runs the tests and changes nothing.
    #[test]
    fn this_computer_can_be_asked_without_admin_rights() {
        assert_eq!(SERVICE.find() == Found::NotInstalled, SERVICE.starts_with_windows().is_none());
        let tools = SERVICE.other_tools();
        assert!(tools.iter().all(|name| OTHER_TOOLS.contains(&name.as_str())));
    }
}
