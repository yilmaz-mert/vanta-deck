//! In-process domain event bus.
//!
//! The only channel through which domain modules talk to each other: a
//! module never imports another module; it publishes a [`DomainEvent`] and
//! whoever cares subscribes.
//!
//! # Interface
//! - [`EventBus::publish`] never blocks and never fails. With no subscribers
//!   the event is dropped (returns `0`).
//! - [`EventBus::subscribe`] sees only events published *after* the call.
//! - Delivery is fan-out: every subscriber gets every event, in publish order.
//! - A subscriber more than `capacity` events behind gets
//!   `RecvError::Lagged(n)` once, then resumes from the oldest retained event.
//!   Subscribers must handle `Lagged` (log and continue), not treat it as fatal.
//! - `EventBus` is a cheap `Clone` handle; all clones share one channel.

use serde::Serialize;
use tokio::sync::broadcast::{self, error::RecvError};

/// Retained-event buffer per subscriber before it starts lagging.
pub const DEFAULT_CAPACITY: usize = 256;

/// Everything that can happen across module seams. Variants are added as
/// modules land; keep payloads small and owned (ids, not whole records).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DomainEvent {
    /// A library game process was started. `started_at` is unix seconds.
    GameLaunched { game_id: String, title: String, started_at: i64 },
    /// The tracked game (and every process it handed off to) has exited.
    /// The cloud-save module subscribes to this to snapshot saves.
    GameExited { game_id: String, title: String, duration_secs: u64 },
    /// A session ended without the game being seen to exit: it never started
    /// (Steam did not launch it in time). It is no longer "running", and its
    /// saves are not backed up automatically.
    NeverStarted { game_id: String },
    /// The user picked "Play: …" in the tray icon's menu. The library starts the
    /// game the way its own page does, or tells the user why it could not.
    GameLaunchRequested { game_id: String },
    /// A game's desktop shortcut was opened (`core::play_request`). The library
    /// starts the game, or tells the user why it could not.
    GameShortcutOpened { game_id: String },
    /// Games came into the library: imported or added by hand (a game set
    /// aside that came back with an import counts too). Cloud save links the
    /// backups an earlier install left on Drive, when the match is plain.
    GamesAdded { game_ids: Vec<String> },
    /// A save snapshot was uploaded and verified. `snapshot_id` is the Drive file id.
    SaveSynced { game_id: String, snapshot_id: String },
    /// A save backup failed. `reason` is user-facing text and never carries a secret.
    SaveSyncFailed { game_id: String, reason: String },
    /// The user asked (by clicking, never automatically) to download something
    /// with the torrent client. The torrent module previews it and asks for
    /// confirmation; nothing starts without it.
    DownloadRequested { source: DownloadSource, title: String },
    /// The automation engine asks the torrent client to step aside while a
    /// game runs, and to step back afterwards. The torrent module undoes only
    /// what such a command did (never a pause the user made).
    TorrentAutomation { command: TorrentAutomationCommand },
    /// The last running download finished and nothing unfinished is left
    /// (a paused unfinished download counts as left). `completed` is how many
    /// finished since the previous such moment. The automation engine reacts
    /// ("notify", "put the PC to sleep"); the torrent module knows nothing of it.
    AllDownloadsCompleted { completed: u32 },
    /// An automation rule asks for a Cloud Save backup of a game that just
    /// closed, even if automatic backup is off in the settings. The cloud-save
    /// module still needs a connected account and skips an ignored game.
    CloudBackupRequested { game_id: String },
    /// The automation engine asks the DPI service to step aside (or to use
    /// another profile) while a game runs, and to go back afterwards. The
    /// network module does nothing when the service is not installed or not
    /// running, and undoes only what such a command did.
    NetworkDpiAutomation { command: NetworkDpiCommand },
    /// The automation engine asks for another fan profile while a game runs,
    /// and for the user's own one afterwards. The hardware module does nothing
    /// when its service is not installed or not running, or while the user left
    /// the fans to the BIOS. Measurements never come this way: they flow
    /// through a `watch` channel.
    HardwareFanAutomation { command: FanCommand },
    /// Cloud save found play sessions of a library game on Drive that this PC
    /// does not have (played on another PC, or before a clean install). The
    /// library adds the ones it lacks, by start, and their time to the total;
    /// of one it has from Drive it takes [`PlaySpan::steam_app`] when that was unknown.
    /// Larger than other payloads on purpose: the receiver has no other way
    /// to read them, and it is rare (after a backup that found new ones).
    PlaySessionsFound { game_id: String, sessions: Vec<PlaySpan> },
    /// The torrent module put a game on the disk: a "Kur ve unut" install
    /// whose files checked out, an install the user started that ended well, or
    /// a ready game in its place. Said once for each. The library looks in
    /// `folder` (others may lie there too, the user chose it) and answers with
    /// [`DomainEvent::InstalledGameAdded`]; `title` is the name it gets.
    /// `shortcut`: the user wants one on the desktop, once it is in the library.
    GameInstalled { completed_id: i64, folder: String, title: String, shortcut: bool },
    /// The library's answer to [`DomainEvent::GameInstalled`].
    InstalledGameAdded { completed_id: i64, outcome: InstallLibraryOutcome, game_id: Option<String> },
    /// The library removed a game and nothing is left of its `folder` (its
    /// own uninstaller ran, the folder was deleted, or it was gone already).
    /// The torrent module forgets the install it made there.
    GameFolderRemoved { folder: String },
    /// The library moved a game's folder `from` one place `to` another. The
    /// torrent module follows with what it keeps of the downloads there. Said
    /// once more when the library had written `from` differently (a junction).
    GameFolderMoved { from: String, to: String },
    /// "Kur ve unut": every planned install is over and one the user marked
    /// "Hepsi bitince uyut" finished. The automation engine starts the same
    /// cancellable 60 s countdown a sleep rule does (and waits while anything
    /// is going on); the torrent module knows nothing of it.
    SleepRequested,
}

/// What the library did with a game installed from a download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallLibraryOutcome {
    /// One clear game was found and added.
    Added,
    /// The library has the game already.
    Already,
    /// Several (or no) candidates: the user picks from the scan preview.
    Pick,
}

/// One finished play session (unix seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaySpan {
    pub started_at: i64,
    pub ended_at: i64,
    pub duration_secs: i64,
    /// The Steam app that counted it too; 0 = Steam did not, `None` = unknown.
    pub steam_app: Option<u32>,
}

/// What the automation engine may ask of the hardware service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FanCommand {
    /// One of `vanta_hw_service::profiles::BUILTIN`.
    UseProfile(String),
    /// Back to the profile the user chose.
    Restore,
}

/// What the automation engine may ask of the DPI service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NetworkDpiCommand {
    Stop,
    UseProfile(vanta_dpi_service::profiles::Profile),
    /// Back to what it was before the last command.
    Restore,
}

/// What the automation engine may ask of the torrent client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TorrentAutomationCommand {
    /// Pause every running download and remember which.
    PauseAll,
    /// Resume only the downloads `PauseAll` paused and that are still paused.
    ResumeAll,
    /// A temporary download limit in KiB/s; `None` restores the saved limit.
    /// Never written to the settings.
    SetTempDownloadLimit(Option<u32>),
}

/// What to download. The address may carry a private tracker passkey, so
/// neither `Debug` (the event logger) nor `Serialize` ever shows it.
#[derive(Clone, PartialEq, Eq)]
pub enum DownloadSource {
    /// A normalized magnet link (`core::magnet`).
    Magnet(String),
}

impl DownloadSource {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Magnet(_) => "magnet",
        }
    }
}

impl std::fmt::Debug for DownloadSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DownloadSource::{}(…)", self.kind())
    }
}

impl Serialize for DownloadSource {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.kind())
    }
}

#[derive(Debug, Clone)]
pub struct EventBus {
    tx: broadcast::Sender<DomainEvent>,
    capacity: usize,
}

/// Point-in-time snapshot for diagnostics UI. Mirrored in `src/lib/tauri.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventBusStats {
    pub capacity: usize,
    pub subscribers: usize,
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        let (tx, _rx) = broadcast::channel(capacity);
        Self { tx, capacity }
    }

    pub fn stats(&self) -> EventBusStats {
        EventBusStats { capacity: self.capacity, subscribers: self.tx.receiver_count() }
    }

    /// Publishes `event` to every current subscriber; returns how many received it.
    pub fn publish(&self, event: DomainEvent) -> usize {
        self.tx.send(event).unwrap_or(0)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DomainEvent> {
        self.tx.subscribe()
    }
}

/// Traces every domain event at `debug` level. Runs for the app's lifetime.
pub fn spawn_event_logger(bus: &EventBus) {
    let mut rx = bus.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(event) => tracing::debug!(?event, "domain event"),
                Err(RecvError::Lagged(skipped)) => {
                    tracing::warn!(skipped, "event logger lagged");
                }
                Err(RecvError::Closed) => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launched(id: &str) -> DomainEvent {
        DomainEvent::GameLaunched { game_id: id.into(), title: "Game".into(), started_at: 0 }
    }

    #[tokio::test]
    async fn fans_out_to_every_subscriber_in_order() -> Result<(), RecvError> {
        let bus = EventBus::new(8);
        let mut a = bus.subscribe();
        let mut b = bus.subscribe();

        assert_eq!(bus.publish(launched("1")), 2);
        assert_eq!(bus.publish(launched("2")), 2);

        assert_eq!(a.recv().await?, launched("1"));
        assert_eq!(a.recv().await?, launched("2"));
        assert_eq!(b.recv().await?, launched("1"));
        Ok(())
    }

    #[test]
    fn stats_track_live_subscribers() {
        let bus = EventBus::new(0);
        assert_eq!(bus.stats(), EventBusStats { capacity: 1, subscribers: 0 });
        let rx = bus.subscribe();
        assert_eq!(bus.stats().subscribers, 1);
        drop(rx);
        assert_eq!(bus.stats().subscribers, 0);
    }

    #[test]
    fn a_download_source_never_shows_its_address() -> Result<(), serde_json::Error> {
        let secret = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&tr=https://tracker.test/announce?passkey=abc123";
        let event = DomainEvent::DownloadRequested { source: DownloadSource::Magnet(secret.into()), title: "T".into() };
        let debug = format!("{event:?}");
        let json = serde_json::to_string(&event)?;
        assert!(!debug.contains("passkey") && !json.contains("passkey"), "{debug} {json}");
        assert!(debug.contains("DownloadSource::magnet"));
        Ok(())
    }

    #[test]
    fn automation_commands_serialize_with_their_payload() -> Result<(), serde_json::Error> {
        let event = DomainEvent::TorrentAutomation { command: TorrentAutomationCommand::SetTempDownloadLimit(Some(1024)) };
        assert_eq!(
            serde_json::to_value(&event)?,
            serde_json::json!({ "type": "torrentAutomation", "command": { "setTempDownloadLimit": 1024 } })
        );
        let pause = DomainEvent::TorrentAutomation { command: TorrentAutomationCommand::PauseAll };
        assert_eq!(serde_json::to_value(&pause)?["command"], "pauseAll");
        let profile = NetworkDpiCommand::UseProfile(vanta_dpi_service::profiles::Profile::TurkeyMinimal);
        let dpi = DomainEvent::NetworkDpiAutomation { command: profile };
        assert_eq!(serde_json::to_value(&dpi)?, serde_json::json!({ "type": "networkDpiAutomation", "command": { "useProfile": "turkey_minimal" } }));
        let fans = DomainEvent::HardwareFanAutomation { command: FanCommand::UseProfile("gaming".into()) };
        assert_eq!(serde_json::to_value(&fans)?, serde_json::json!({ "type": "hardwareFanAutomation", "command": { "useProfile": "gaming" } }));
        Ok(())
    }

    #[test]
    fn publish_without_subscribers_is_not_an_error() {
        let bus = EventBus::new(8);
        assert_eq!(bus.publish(launched("1")), 0);
    }

    #[tokio::test]
    async fn slow_subscriber_lags_then_resumes() {
        let bus = EventBus::new(2);
        let mut rx = bus.subscribe();
        for i in 0..5 {
            bus.publish(launched(&i.to_string()));
        }
        assert!(matches!(rx.recv().await, Err(RecvError::Lagged(3))));
        assert!(matches!(rx.recv().await, Ok(e) if e == launched("3")));
    }

    #[test]
    fn serializes_with_type_tag_and_camel_case() -> Result<(), serde_json::Error> {
        let event =
            DomainEvent::GameExited { game_id: "g".into(), title: "Hades".into(), duration_secs: 42 };
        let json = serde_json::to_value(&event)?;
        assert_eq!(
            json,
            serde_json::json!({ "type": "gameExited", "gameId": "g", "title": "Hades", "durationSecs": 42 })
        );
        Ok(())
    }
}
