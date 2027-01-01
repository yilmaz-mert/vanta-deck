//! What the app is in the middle of, read from the modules that know.
//!
//! # Interface
//! - [`Busy::watch`]: a module's `init` hands in a function that reads its own
//!   live state (its tracker, its install slot…). Nothing is copied here, so
//!   an activity can never be left marked as running.
//! - [`Busy::ends_with_app`]: what closing the app now would cut short.
//!   `shell::request_quit` asks the user before it does.
//! - [`Busy::current`]: everything going on. Putting the PC to sleep would
//!   interrupt any of it, so the automation engine waits until it is empty.
//!
//! `core` knows the kinds of work, never the modules: they stay unaware of
//! each other and of who asks. `Busy` is a cheap `Clone` handle.

use std::sync::{Arc, PoisonError, RwLock};

use serde::Serialize;

/// Mirrored by `BusyKind` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BusyKind {
    /// A library game is running.
    Game,
    /// The Vanta install engine is unpacking a repack: it ends with the app.
    Install,
    /// A repack's own setup wizard is open: it goes on without the app.
    SetupWizard,
    /// A game's folder is being moved: undone when the app closes.
    GameMove,
    /// A game's folder is being deleted: what is left stays when the app closes.
    GameRemoval,
    /// A game's own uninstaller is open: it goes on without the app.
    Uninstaller,
    /// A snapshot is being put back over a game's saves.
    SaveRestore,
    /// A game's saves are being backed up, or are about to be.
    SaveBackup,
    /// A download is running (one stuck for long is not reported).
    Download,
    /// A film or an episode plays in the player's window: it goes on without the app.
    Watching,
    /// One that is still downloading: we hand it to the player, so it closes with the app.
    WatchingDownload,
}

impl BusyKind {
    /// Closing the app would cut it short.
    pub fn ends_with_app(self) -> bool {
        matches!(self, Self::Install | Self::GameMove | Self::GameRemoval | Self::SaveRestore | Self::WatchingDownload)
    }

    /// The user looks at it on the whole screen: no Windows notification and
    /// no question for admin rights comes over it.
    pub fn fills_the_screen(self) -> bool {
        matches!(self, Self::Game | Self::Watching | Self::WatchingDownload)
    }
}

/// One thing going on. Mirrored by `BusyItem` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BusyItem {
    pub kind: BusyKind,
    /// The game (or download) it is about.
    pub title: String,
}

type Source = Arc<dyn Fn() -> Vec<BusyItem> + Send + Sync>;

#[derive(Clone, Default)]
pub struct Busy {
    sources: Arc<RwLock<Vec<Source>>>,
}

impl Busy {
    /// `source` is called whenever someone asks: it must be quick and must
    /// not ask `Busy` itself.
    pub fn watch(&self, source: impl Fn() -> Vec<BusyItem> + Send + Sync + 'static) {
        self.sources.write().unwrap_or_else(PoisonError::into_inner).push(Arc::new(source));
    }

    pub fn current(&self) -> Vec<BusyItem> {
        // Called without the lock: a source may take its module's own locks.
        let sources = self.sources.read().unwrap_or_else(PoisonError::into_inner).clone();
        sources.iter().flat_map(|source| source()).collect()
    }

    pub fn ends_with_app(&self) -> Vec<BusyItem> {
        self.current().into_iter().filter(|item| item.kind.ends_with_app()).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    fn item(kind: BusyKind, title: &str) -> BusyItem {
        BusyItem { kind, title: title.into() }
    }

    #[test]
    fn it_reads_every_module_live_and_keeps_no_copy() {
        let busy = Busy::default();
        assert!(busy.current().is_empty(), "nobody reports anything");
        let installing = Arc::new(AtomicBool::new(false));
        let flag = installing.clone();
        busy.watch(|| vec![item(BusyKind::Game, "Hades")]);
        busy.clone().watch(move || if flag.load(Ordering::SeqCst) { vec![item(BusyKind::Install, "Celeste")] } else { Vec::new() });

        assert_eq!(busy.current(), [item(BusyKind::Game, "Hades")]);
        installing.store(true, Ordering::SeqCst);
        assert_eq!(busy.current(), [item(BusyKind::Game, "Hades"), item(BusyKind::Install, "Celeste")]);
        installing.store(false, Ordering::SeqCst);
        assert_eq!(busy.current().len(), 1, "over as soon as its module says so");
    }

    #[test]
    fn quitting_only_cuts_short_what_lives_inside_the_app() {
        use BusyKind::{Download, Game, GameMove, GameRemoval, Install, SaveBackup, SaveRestore, SetupWizard, Uninstaller, Watching, WatchingDownload};
        let busy = Busy::default();
        let all = [Game, Install, SetupWizard, GameMove, GameRemoval, Uninstaller, SaveRestore, SaveBackup, Download, Watching, WatchingDownload];
        busy.watch(move || all.iter().map(|kind| item(*kind, "x")).collect());
        let ends: Vec<BusyKind> = busy.ends_with_app().into_iter().map(|i| i.kind).collect();
        assert_eq!(
            ends,
            [Install, GameMove, GameRemoval, SaveRestore, WatchingDownload],
            "a game, a wizard, an uninstaller and a whole film go on, a download resumes, a backup is owed until it is done"
        );
        assert_eq!(busy.current().len(), all.len(), "but all of it keeps the PC awake");
    }

    #[test]
    fn items_reach_the_frontend_in_camel_case() -> Result<(), serde_json::Error> {
        let json = serde_json::to_value(item(BusyKind::GameMove, "Hades"))?;
        assert_eq!(json, serde_json::json!({ "kind": "gameMove", "title": "Hades" }));
        Ok(())
    }
}
