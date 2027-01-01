//! Pure rules of the updater: what an update waits for, which version text
//! may go into an address.

use crate::core::busy::{BusyItem, BusyKind};

/// The project's releases. The app's own address: never one from the webview.
pub const RELEASES_URL: &str = "https://github.com/yilmaz-mert/vanta-deck/releases";

/// What installing now would cut short or leave half done. Installing closes
/// the app: a game, a film, an install, a wizard, a move, a removal, an
/// uninstaller, a backup and a restore are named in the question. A download is not: it picks up
/// where it was after the restart.
pub fn blockers(going_on: Vec<BusyItem>) -> Vec<BusyItem> {
    going_on.into_iter().filter(|item| item.kind != BusyKind::Download).collect()
}

/// `x.y.z` and nothing else: the only version text that goes into an address.
pub fn plain_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3 && parts.iter().all(|part| !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit()))
}

/// The page that says what a version brings; the list when the version is
/// unknown or not plain.
pub fn notes_url(version: Option<&str>) -> String {
    match version {
        Some(version) if plain_version(version) => format!("{RELEASES_URL}/tag/v{version}"),
        _ => RELEASES_URL.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: BusyKind) -> BusyItem {
        BusyItem { kind, title: "x".into() }
    }

    #[test]
    fn everything_but_a_download_is_waited_for() {
        use BusyKind::{Download, Game, GameMove, GameRemoval, Install, SaveBackup, SaveRestore, SetupWizard, Uninstaller, Watching, WatchingDownload};
        let all = [Game, Install, SetupWizard, GameMove, GameRemoval, Uninstaller, SaveRestore, SaveBackup, Download, Watching, WatchingDownload];
        let waiting: Vec<BusyKind> = blockers(all.iter().map(|kind| item(*kind)).collect()).into_iter().map(|i| i.kind).collect();
        assert_eq!(waiting, [Game, Install, SetupWizard, GameMove, GameRemoval, Uninstaller, SaveRestore, SaveBackup, Watching, WatchingDownload]);
        assert!(blockers(vec![item(Download), item(Download)]).is_empty(), "downloads resume after the restart");
        assert!(blockers(Vec::new()).is_empty());
    }


    #[test]
    fn only_a_plain_version_reaches_an_address() {
        assert_eq!(notes_url(Some("0.2.0")), "https://github.com/yilmaz-mert/vanta-deck/releases/tag/v0.2.0");
        assert_eq!(notes_url(None), RELEASES_URL);
        for odd in ["0.2", "0.2.0.1", "v0.2.0", "0.2.0-beta", "0..1", "0.2.0/../x", "1.2.3?a", "1234567890.0.0", ""] {
            assert!(!plain_version(odd), "{odd}");
            assert_eq!(notes_url(Some(odd)), RELEASES_URL, "{odd}");
        }
    }
}
