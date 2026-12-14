//! Which game runtimes are installed: Visual C++ 2015–2022 (x64, x86) from
//! the registry, .NET Desktop Runtime and the legacy DirectX files from
//! system folders. Read-only, no admin rights. Deciding the state from what
//! was read is pure and tested; reading is a thin layer over it.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuntimeId {
    VcRedistX64,
    VcRedistX86,
    DotnetDesktop,
    DirectX,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RuntimeState {
    Installed,
    /// Present but old, or only some of its parts.
    Partial,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub id: RuntimeId,
    pub name: String,
    pub state: RuntimeState,
    /// Versions found or what is missing, for display.
    pub detail: String,
}

/// The official download page of each runtime. The webview sends only the
/// id; this is the only place a runtime address comes from.
pub fn download_url(id: RuntimeId) -> &'static str {
    match id {
        RuntimeId::VcRedistX64 | RuntimeId::VcRedistX86 => "https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist",
        RuntimeId::DotnetDesktop => "https://dotnet.microsoft.com/download/dotnet",
        // Microsoft publishes the legacy DirectX runtime only on its Download Center.
        RuntimeId::DirectX => "https://www.microsoft.com/download/details.aspx?id=8109",
    }
}

/// `v14.40.33810.00` → `(14, 40, 33810)`.
pub fn parse_vc_version(raw: &str) -> Option<(u32, u32, u32)> {
    let mut parts = raw.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.parse::<u32>().ok());
    Some((parts.next()??, parts.next()??, parts.next().flatten().unwrap_or(0)))
}

/// The 2015–2022 runtime is version 14.x; before 14.30 (VS 2022) newer games may fail to start.
pub fn vc_status(installed: Option<u32>, version: Option<&str>) -> (RuntimeState, String) {
    let parsed = version.and_then(parse_vc_version);
    match (installed, parsed) {
        (Some(1), Some((14, minor, build))) if minor >= 30 => (RuntimeState::Installed, format!("14.{minor}.{build}")),
        (Some(1), Some((14, minor, build))) => (RuntimeState::Partial, format!("14.{minor}.{build} — güncelleme önerilir")),
        (Some(1), _) => (RuntimeState::Partial, "Sürüm okunamadı".into()),
        _ => (RuntimeState::Missing, "Kurulu değil".into()),
    }
}

/// Versions are the folder names under `shared\Microsoft.WindowsDesktop.App`;
/// supported games need 6.0 or newer.
pub fn dotnet_status(mut versions: Vec<String>) -> (RuntimeState, String) {
    let major = |v: &str| v.split('.').next().and_then(|m| m.parse::<u32>().ok());
    versions.retain(|v| major(v).is_some());
    versions.sort_by_key(|v| v.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>());
    versions.dedup();
    let modern = versions.iter().any(|v| major(v).is_some_and(|m| m >= 6));
    match (versions.is_empty(), modern) {
        (true, _) => (RuntimeState::Missing, "Kurulu değil".into()),
        (false, true) => (RuntimeState::Installed, versions.join(" · ")),
        (false, false) => (RuntimeState::Partial, format!("{} — 6.0 veya üstü önerilir", versions.join(" · "))),
    }
}

/// Legacy DirectX 9–11 helper libraries many older games still load. DirectX
/// 12 itself ships with Windows.
pub const DIRECTX_FILES: [&str; 4] = ["d3dx9_43.dll", "d3dx11_43.dll", "xinput1_3.dll", "D3DCompiler_43.dll"];

/// `present` = which of [`DIRECTX_FILES`] are in both System32 and SysWOW64.
pub fn directx_status(present: &[(&str, bool)]) -> (RuntimeState, String) {
    let missing: Vec<&str> = present.iter().filter(|(_, here)| !here).map(|(name, _)| *name).collect();
    match missing.len() {
        0 => (RuntimeState::Installed, "DirectX 12 (Windows ile gelir) · eski D3DX/XInput bileşenleri tam".into()),
        n if n == present.len() => (RuntimeState::Missing, "Eski D3DX/XInput bileşenleri yok (DirectX 9–11 oyunları için)".into()),
        _ => (RuntimeState::Partial, format!("Eksik: {}", missing.join(", "))),
    }
}

// ── Reading the system ───────────────────────────────────────────────────

fn read_vc(subkey: &str) -> (Option<u32>, Option<String>) {
    use winreg::RegKey;
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(subkey, KEY_READ) else { return (None, None) };
    (key.get_value::<u32, _>("Installed").ok(), key.get_value::<String, _>("Version").ok())
}

fn dotnet_versions() -> Vec<String> {
    let mut versions = Vec::new();
    for root in ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(std::env::var_os) {
        let dir = Path::new(&root).join("dotnet").join("shared").join("Microsoft.WindowsDesktop.App");
        if let Ok(entries) = std::fs::read_dir(dir) {
            versions.extend(entries.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()));
        }
    }
    versions
}

fn directx_present() -> Vec<(&'static str, bool)> {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let in_both = |name: &str| ["System32", "SysWOW64"].iter().all(|dir| Path::new(&windows).join(dir).join(name).is_file());
    DIRECTX_FILES.iter().map(|name| (*name, in_both(name))).collect()
}

/// The state of every runtime. Blocking (registry and file system).
pub fn audit() -> Vec<RuntimeStatus> {
    let status = |id, name: &str, (state, detail): (RuntimeState, String)| RuntimeStatus { id, name: name.into(), state, detail };
    let (x64_on, x64_version) = read_vc(r"SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64");
    let (x86_on, x86_version) = read_vc(r"SOFTWARE\WOW6432Node\Microsoft\VisualStudio\14.0\VC\Runtimes\x86");
    vec![
        status(RuntimeId::VcRedistX64, "Visual C++ 2015–2022 (x64)", vc_status(x64_on, x64_version.as_deref())),
        status(RuntimeId::VcRedistX86, "Visual C++ 2015–2022 (x86)", vc_status(x86_on, x86_version.as_deref())),
        status(RuntimeId::DotnetDesktop, ".NET Desktop Runtime", dotnet_status(dotnet_versions())),
        status(RuntimeId::DirectX, "DirectX", directx_status(&directx_present())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_cpp_versions_from_the_registry_are_judged() {
        assert_eq!(parse_vc_version("v14.40.33810.00"), Some((14, 40, 33810)));
        assert_eq!(parse_vc_version("14.29"), Some((14, 29, 0)));
        assert_eq!(parse_vc_version("garbage"), None);
        assert_eq!(vc_status(Some(1), Some("v14.42.34433.00")), (RuntimeState::Installed, "14.42.34433".into()));
        assert_eq!(vc_status(Some(1), Some("v14.29.30139.00")).0, RuntimeState::Partial, "2019 runtime: update");
        assert_eq!(vc_status(Some(1), None).0, RuntimeState::Partial);
        assert_eq!(vc_status(Some(0), Some("v14.40.1.0")).0, RuntimeState::Missing, "Installed = 0");
        assert_eq!(vc_status(None, None).0, RuntimeState::Missing);
    }

    #[test]
    fn dotnet_versions_are_sorted_and_judged() {
        let (state, detail) = dotnet_status(vec!["8.0.11".into(), "6.0.36".into(), "8.0.2".into(), "notes".into()]);
        assert_eq!(state, RuntimeState::Installed);
        assert_eq!(detail, "6.0.36 · 8.0.2 · 8.0.11", "numeric order, junk folders ignored");
        assert_eq!(dotnet_status(vec!["5.0.17".into()]).0, RuntimeState::Partial);
        assert_eq!(dotnet_status(vec![]).0, RuntimeState::Missing);
    }

    #[test]
    fn directx_parts_are_counted() {
        assert_eq!(directx_status(&[("a", true), ("b", true)]).0, RuntimeState::Installed);
        assert_eq!(directx_status(&[("a", true), ("b", false)]), (RuntimeState::Partial, "Eksik: b".into()));
        assert_eq!(directx_status(&[("a", false), ("b", false)]).0, RuntimeState::Missing);
    }

    #[test]
    fn download_pages_are_official_https_microsoft_hosts() -> crate::core::error::AppResult<()> {
        for id in [RuntimeId::VcRedistX64, RuntimeId::VcRedistX86, RuntimeId::DotnetDesktop, RuntimeId::DirectX] {
            let url = reqwest::Url::parse(download_url(id)).map_err(|e| crate::core::error::AppError::InvalidInput(e.to_string()))?;
            assert_eq!(url.scheme(), "https");
            assert!(matches!(url.host_str(), Some("learn.microsoft.com" | "dotnet.microsoft.com" | "www.microsoft.com")), "{url}");
        }
        Ok(())
    }

    #[test]
    fn the_audit_reads_this_machine_without_failing() {
        let all = audit();
        assert_eq!(all.len(), 4);
        assert!(all.iter().all(|r| !r.detail.is_empty()));
    }
}
