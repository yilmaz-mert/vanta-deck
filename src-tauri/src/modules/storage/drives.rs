//! Pure arithmetic of the storage page: which drive a path is on, how a
//! drive's used space splits, and the "big and long unplayed" order.

use std::path::{Component, Path, Prefix};

use super::model::Breakdown;

/// `C:\` for any path on drive C (also `\\?\C:\…`); `None` for UNC or relative paths.
pub fn drive_of(path: &Path) -> Option<String> {
    match path.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(format!("{}:\\", char::from(letter).to_ascii_uppercase())),
            _ => None,
        },
        _ => None,
    }
}

/// Splits the used space. Known parts never add up past what is used (a
/// folder counted twice, or a drive whose numbers moved meanwhile); `other`
/// is the rest.
pub fn breakdown(total: u64, free: u64, games: u64, downloads: u64, app_data: u64) -> Breakdown {
    let used = total.saturating_sub(free);
    let games = games.min(used);
    let downloads = downloads.min(used - games);
    let app_data = app_data.min(used - games - downloads);
    Breakdown { games_bytes: games, downloads_bytes: downloads, app_data_bytes: app_data, other_bytes: used - games - downloads - app_data }
}

/// Bigger and longer unplayed games rank higher: size × (1 + idle months).
/// Never played counts from when it was added.
pub fn idle_rank(size_bytes: u64, last_played_at: Option<i64>, added_at: i64, now: i64) -> f64 {
    let idle_days = (now - last_played_at.unwrap_or(added_at)).max(0) as f64 / 86_400.0;
    size_bytes as f64 * (1.0 + idle_days / 30.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_map_to_their_drive() {
        assert_eq!(drive_of(Path::new(r"d:\Games\Hades")).as_deref(), Some("D:\\"));
        assert_eq!(drive_of(Path::new(r"\\?\E:\SteamLibrary")).as_deref(), Some("E:\\"));
        assert_eq!(drive_of(Path::new(r"\\server\share\x")), None);
        assert_eq!(drive_of(Path::new(r"Games\x")), None);
    }

    #[test]
    fn known_parts_never_exceed_the_used_space() {
        let b = breakdown(1000, 400, 300, 100, 50);
        assert_eq!((b.games_bytes, b.downloads_bytes, b.app_data_bytes, b.other_bytes), (300, 100, 50, 150));
        let over = breakdown(1000, 900, 300, 100, 50);
        assert_eq!((over.games_bytes, over.downloads_bytes, over.app_data_bytes, over.other_bytes), (100, 0, 0, 0));
        assert_eq!(breakdown(0, 10, 5, 5, 5), Breakdown::default(), "odd numbers do not underflow");
    }

    #[test]
    fn big_and_long_unplayed_games_come_first() {
        let now = 100 * 86_400;
        let gb = 1_000_000_000;
        let fresh_big = idle_rank(50 * gb, Some(now), 0, now);
        let stale_big = idle_rank(50 * gb, Some(now - 90 * 86_400), 0, now);
        let stale_small = idle_rank(gb, Some(now - 90 * 86_400), 0, now);
        let never = idle_rank(50 * gb, None, 0, now);
        assert!(stale_big > fresh_big && fresh_big > stale_small);
        assert!(never > stale_big, "never played since it was added 100 days ago");
    }
}
