//! Library records as they cross the IPC seam. Mirrored in `src/lib/tauri.ts`.
//! Timestamps are unix seconds; paths are absolute Windows paths.

use serde::{Deserialize, Serialize};

pub use super::stores::Store;

/// A game by name, for a message about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameName {
    pub id: String,
    pub title: String,
}

/// Games that left the library because they are not on this PC any more, and
/// those that are back. Mirrored by `LibraryPresence` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PresenceChange {
    pub gone: Vec<GameName>,
    pub back: Vec<GameName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    pub title: String,
    pub exe_path: String,
    pub install_dir: String,
    pub launch_args: String,
    pub cover_path: Option<String>,
    pub hero_path: Option<String>,
    pub logo_path: Option<String>,
    /// `#rrggbb` derived from the cover (or hero) for the ambient glow.
    pub accent_color: Option<String>,
    pub steamgriddb_id: Option<i64>,
    /// Every source of pictures answered for this title: a slot that is still
    /// empty was looked for, not merely not reached yet.
    pub art_looked: bool,
    /// With the time of the copies the user joined, and Steam's own where it
    /// is counted (`library::copies`). The column of that name holds only what
    /// this record was played.
    pub total_playtime_secs: i64,
    pub last_played_at: Option<i64>,
    pub is_favorite: bool,
    /// What the user says about the game (Step 16.19); `None` until they do.
    pub play_state: Option<PlayState>,
    /// When `play_state` was last changed to what it is.
    pub play_state_at: Option<i64>,
    pub added_at: i64,
    pub updated_at: i64,
    /// From the Steam library's `appmanifest_*.acf`.
    pub steam_app_id: Option<u32>,
    /// Ask Steam to start the game (when the app id is known).
    pub launch_via_steam: bool,
    /// Where the game came from (Step 16 F1): stored for the other stores,
    /// worked out for Steam (`steam_app_id`, a `steamapps\common` folder).
    /// `None`: a folder scan or added by hand.
    pub store: Option<Store>,
    /// The store's own id: Steam's app id, Epic's `namespace:item:app`, GOG's
    /// and Ubisoft's number, Xbox's `PFN!AppId`.
    pub store_id: Option<String>,
    /// Ask Epic or Ubisoft Connect to start it (Steam: `launch_via_steam`).
    pub launch_via_store: bool,
    /// Who packed a game without a store; `None`: not known.
    pub origin: Option<Origin>,
    /// Its other copies; `None` for an ordinary game.
    pub copies: Option<GameCopies>,
    /// Start the exe through the Windows UAC prompt (Step 4.4).
    pub run_as_admin: bool,
    /// The user's own notes: plain text, at most [`MAX_NOTES_CHARS`].
    pub notes: String,
}

pub const MAX_NOTES_CHARS: usize = 10_000;

/// Who packed a game that came from no store (`games.origin`). Mirrored in
/// `src/lib/tauri.ts`; the stored names are identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Fitgirl,
    Dodi,
    Elamigos,
    Kaos,
}

impl Origin {
    pub const ALL: [Origin; 4] = [Origin::Fitgirl, Origin::Dodi, Origin::Elamigos, Origin::Kaos];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fitgirl => "fitgirl",
            Self::Dodi => "dodi",
            Self::Elamigos => "elamigos",
            Self::Kaos => "kaos",
        }
    }

    /// An unknown stored name reads as not known.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|o| o.as_str() == name)
    }
}

/// Where a copy is from, as one word: its store, who packed it, or `other`.
/// Mirrored by `Source` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Store(Store),
    Origin(Origin),
    Other,
}

impl Source {
    pub fn of(store: Option<Store>, origin: Option<Origin>) -> Self {
        store.map(Self::Store).or(origin.map(Self::Origin)).unwrap_or(Self::Other)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Store(store) => store.as_str(),
            Self::Origin(origin) => origin.as_str(),
            Self::Other => "other",
        }
    }

    pub fn parse(name: &str) -> Self {
        Self::of(Store::parse(name), Origin::parse(name))
    }
}

impl Serialize for Source {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// What there is to say about the other copies of a game. A copy goes by its
/// node (`library::copies`): an opaque name the page only sends back.
/// Mirrored by `GameCopies` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameCopies {
    /// The same for all copies that are joined: their time is one time.
    pub group: String,
    /// Another record of this game is in the library now.
    pub twin: bool,
    /// What the shown time is made of, largest first; only when joined.
    pub parts: Vec<PlaytimePart>,
    /// The copies this one is joined with.
    pub joined: Vec<String>,
    /// Copies the user has not been asked about.
    pub offered: Vec<OtherCopy>,
    /// Copies the user keeps apart.
    pub apart: Vec<String>,
}

/// `removed`: no record of that copy is in the library now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaytimePart {
    pub source: Source,
    pub removed: bool,
    pub secs: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherCopy {
    pub node: String,
    pub title: String,
    pub source: Source,
    pub removed: bool,
    /// Its own time.
    pub secs: i64,
}

/// "Oynuyorum / Bitirdim / Bıraktım" (Step 16.19). Set only by the user,
/// never by the tracker. Mirrored by `PlayState` in `src/lib/tauri.ts`; the
/// stored names are identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayState {
    Playing,
    Finished,
    Dropped,
}

impl PlayState {
    pub const ALL: [PlayState; 3] = [PlayState::Playing, PlayState::Finished, PlayState::Dropped];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playing => "playing",
            Self::Finished => "finished",
            Self::Dropped => "dropped",
        }
    }

    /// An unknown stored name reads as nothing said.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == name)
    }
}

/// A game about to be inserted (from a scan confirmation or manual add).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewGame {
    pub title: String,
    pub exe_path: String,
    pub install_dir: String,
}

/// User-editable fields from the "Düzenle" dialog.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GamePatch {
    pub title: String,
    pub exe_path: String,
    pub launch_args: String,
    pub launch_via_steam: bool,
}

/// Validated values written by an edit (`GamePatch` after path checks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameDetails {
    pub title: String,
    pub exe_path: String,
    pub install_dir: String,
    pub launch_args: String,
    pub launch_via_steam: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub added: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanRoot {
    pub id: i64,
    pub path: String,
    pub added_at: i64,
}

/// A folder the user called "not a game": scans leave it out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IgnoredPath {
    pub id: i64,
    pub path: String,
    pub added_at: i64,
}

/// Outcome of `library_move_game`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameMoveReport {
    /// The record with its new paths.
    pub game: Game,
    pub moved_bytes: u64,
    pub moved_files: u64,
    /// Links and junctions left in the old folder (never followed or copied).
    pub skipped_links: u64,
    /// The old folder, when something in it could not be deleted (locked by
    /// another program, changed meanwhile, or a link): the user may delete it.
    pub source_cleanup_warning: Option<String>,
    /// Starting through the store was on and is now off: the store's own
    /// record still names the old folder (`mover::store_record_left_behind`).
    pub store_launch_turned_off: bool,
}

/// Which artwork slot an image fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtworkKind {
    Cover,
    Hero,
    Logo,
}

impl ArtworkKind {
    pub fn column(self) -> &'static str {
        match self {
            Self::Cover => "cover_path",
            Self::Hero => "hero_path",
            Self::Logo => "logo_path",
        }
    }

    pub fn file_stem(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Hero => "hero",
            Self::Logo => "logo",
        }
    }

    /// The longer side (px) a picture is stored with at most: what the largest
    /// place that shows it needs. WebView2 decodes a picture at its own size,
    /// so a 3840 px hero costs 19 MB wherever it is shown.
    pub fn largest(self) -> u32 {
        match self {
            // SteamGridDB's own size (600 × 900).
            Self::Cover => 900,
            Self::Hero => 1_920,
            Self::Logo => 960,
        }
    }
}

/// The library's own settings (one row, `library_settings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySettings {
    /// Watch for library games started outside Vanta Deck (Steam, shortcuts).
    pub capture_external: bool,
}

/// A Steam account used on this PC, as Settings lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SteamAccount {
    pub id: u32,
    /// The name it shows in Steam; `None`: Steam's file does not say.
    pub name: Option<String>,
    /// The user picked it: its time counts for the games in the library.
    pub counted: bool,
}

/// Whose playtime counts. Mirrored by `SteamAccounts` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SteamAccounts {
    pub accounts: Vec<SteamAccount>,
    /// The last time a picked account's playtime could not be read.
    pub unreadable: bool,
}

/// Where a play session came from (`play_sessions.source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionSource {
    /// Started by Vanta Deck (directly, elevated or through Steam).
    App,
    /// Found running; started from Steam, Epic, a shortcut…
    External,
    /// Played on another PC or before a clean install; Cloud Save found it on Drive.
    Cloud,
}

impl SessionSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::External => "external",
            Self::Cloud => "cloud",
        }
    }
}

/// Live status pushed to every window on `vanta://game-status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStatus {
    pub game_id: String,
    pub running: bool,
    /// Where the timer of the time played starts: the session's start, later
    /// by what the PC slept meanwhile.
    pub started_at: Option<i64>,
    /// Someone else (Steam, Windows) was asked to start it and it has not been
    /// seen yet: nothing is played, so no window calls it playing or shows a timer.
    pub awaiting: bool,
}

/// The artwork slots of `game` that have no image.
pub fn missing_artwork(game: &Game) -> Vec<ArtworkKind> {
    [
        (ArtworkKind::Cover, &game.cover_path),
        (ArtworkKind::Hero, &game.hero_path),
        (ArtworkKind::Logo, &game.logo_path),
    ]
    .into_iter()
    .filter_map(|(kind, path)| path.is_none().then_some(kind))
    .collect()
}

/// Payload of `vanta://artwork-progress`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkProgress {
    pub done: u32,
    pub total: u32,
    /// The game being looked up (empty once finished).
    pub title: String,
    pub finished: bool,
}

/// Outcome of "fetch missing artwork".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkBatchReport {
    /// Games that had at least one empty slot.
    pub games: u32,
    /// Games that got at least one new image.
    pub updated: u32,
    /// Games that got none because something could not be asked.
    pub failed: u32,
    /// SteamGridDB does not know the stored key.
    pub key_refused: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_empty_slots_are_looked_up() {
        let game = Game {
            id: "g".into(),
            title: "Hades".into(),
            exe_path: "C:\\H.exe".into(),
            install_dir: "C:\\".into(),
            launch_args: String::new(),
            cover_path: Some("chosen-by-the-user.png".into()),
            hero_path: None,
            logo_path: None,
            accent_color: None,
            steamgriddb_id: None,
            art_looked: false,
            total_playtime_secs: 0,
            last_played_at: None,
            is_favorite: false,
            play_state: None,
            play_state_at: None,
            added_at: 0,
            updated_at: 0,
            steam_app_id: None,
            launch_via_steam: false,
            store: None,
            store_id: None,
            launch_via_store: false,
            origin: None,
            copies: None,
            run_as_admin: false,
            notes: String::new(),
        };
        assert_eq!(missing_artwork(&game), [ArtworkKind::Hero, ArtworkKind::Logo]);
    }
}
