//! Whether this PC is on the internet, as Windows sees it. Asked of Windows
//! (its Network List Manager, what the icon by the clock shows too), so the
//! app itself sends nothing anywhere. Reads only.

use super::power::run_hidden;

/// Exit codes of the script below; any other means that nobody could say.
const ONLINE: i32 = 10;
const OFFLINE: i32 = 11;

/// `NetworkListManager.IsConnectedToInternet`. Without `unsafe`: fixed text
/// for System32's PowerShell.
const SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
$list = [Activator]::CreateInstance([Type]::GetTypeFromCLSID([Guid]'DCB00C01-570F-4A9B-8D69-199FDBA5723B')); \
if ($list.IsConnectedToInternet) { exit 10 } else { exit 11 }";

fn read(code: Option<i32>) -> Option<bool> {
    match code {
        Some(ONLINE) => Some(true),
        Some(OFFLINE) => Some(false),
        _ => None,
    }
}

/// `None`: Windows gave no answer. Blocking (a PowerShell start).
pub fn connected() -> Option<bool> {
    match run_hidden(SCRIPT) {
        Ok(status) => read(status.code()),
        Err(err) => {
            tracing::warn!(error = %err, "could not ask Windows for the internet connection");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_answer_counts() {
        assert_eq!(read(Some(ONLINE)), Some(true));
        assert_eq!(read(Some(OFFLINE)), Some(false));
        assert_eq!(read(Some(1)), None, "the script failed");
        assert_eq!(read(None), None);
        assert!(SCRIPT.contains(&format!("exit {ONLINE} }}")) && SCRIPT.contains(&format!("exit {OFFLINE} }}")));
    }
}
