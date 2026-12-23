//! What the tray icon says: its tooltip and its context menu.
//!
//! # Interface
//! - [`TrayWords`] — managed once (`lib.rs`), before the modules start: they
//!   may speak before the icon is there.
//! - [`build`] — the menu, for the icon (`tray::init`).
//! - [`last_game`] — the game "Play: …" at the top of the menu starts (`None`:
//!   no such item); [`last_game_id`] when it is clicked. The library decides
//!   which game that is and starts it (`DomainEvent::GameLaunchRequested`).
//! - [`work`] — what the tooltip says while a download or an install runs.
//! - [`relabel`] — everything in another interface language.
//!
//! Windows is told only what changed, from the main thread, and nobody waits
//! for it: a caller may hold a lock the main thread wants. While there is no
//! taskbar (Explorer starts, or starts again) it takes no tooltip, and the icon
//! comes back with the last one it took: the text is offered again for a while
//! ([`Words::tooltip_refused`]).

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, Manager, Wry};

use super::appearance::Locale;

pub const TRAY_ID: &str = "vanta-tray";
pub const MENU_PLAY: &str = "play-last";
pub const MENU_OPEN_MAIN: &str = "open-main";
pub const MENU_TOGGLE_WIDGET: &str = "toggle-widget";
pub const MENU_QUIT: &str = "quit";

/// The tooltip while nothing runs.
pub const APP: &str = "Vanta Deck";
/// A longer title would make the whole menu as wide as itself.
const TITLE_CHARS: usize = 40;
/// A tooltip Windows did not take is offered again after this long, each time
/// after twice the wait: about two minutes for Explorer to come back.
const OFFER_AGAIN: Duration = Duration::from_secs(2);
const OFFERS: u32 = 6;

/// The kind of work the tooltip names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Download,
    Install,
}

/// Work that runs now; `percent` (`0..=100`): `None` = nobody knows how far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ongoing {
    pub job: Job,
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastGame {
    pub id: String,
    pub title: String,
}

/// The menu's fixed words (the frontend's dictionaries stay in the webview).
struct MenuText {
    open: &'static str,
    widget: &'static str,
    quit: &'static str,
}

fn menu_text(locale: Locale) -> MenuText {
    match locale {
        Locale::Tr => MenuText { open: "Vanta Deck'i Aç", widget: "Mini Widget", quit: "Çıkış" },
        Locale::En => MenuText { open: "Open Vanta Deck", widget: "Mini Widget", quit: "Quit" },
    }
}

/// The menu reads `&` as "underline the next letter" and a tab as "a shortcut
/// follows".
fn play_text(locale: Locale, title: &str) -> String {
    let title: String = title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let short = if title.chars().count() > TITLE_CHARS {
        let start: String = title.chars().take(TITLE_CHARS - 1).collect();
        format!("{}…", start.trim_end())
    } else {
        title
    };
    let play = match locale {
        Locale::Tr => "Oyna",
        Locale::En => "Play",
    };
    format!("{play}: {}", short.replace('&', "&&"))
}

/// Far below the 128 UTF-16 units Windows gives a tooltip.
fn tooltip(locale: Locale, work: Option<Ongoing>) -> String {
    let Some(Ongoing { job, percent }) = work else { return APP.to_owned() };
    let doing = match (locale, job) {
        (Locale::Tr, Job::Download) => "indiriliyor",
        (Locale::Tr, Job::Install) => "kuruluyor",
        (Locale::En, Job::Download) => "downloading",
        (Locale::En, Job::Install) => "installing",
    };
    match (locale, percent) {
        (_, None) => format!("{APP}, {doing}"),
        (Locale::Tr, Some(percent)) => format!("{APP}, {doing} %{percent}"),
        (Locale::En, Some(percent)) => format!("{APP}, {doing} {percent}%"),
    }
}

/// What there is to say, and what Windows was told last.
#[derive(Debug, Default)]
struct Words {
    /// `None` until the icon is there.
    locale: Option<Locale>,
    work: Option<Ongoing>,
    game: Option<LastGame>,
    told_tooltip: Option<String>,
    /// How often in a row the tooltip was offered again, and whether the next time is set.
    offers: u32,
    offer_waits: bool,
    /// The text of the "Play: …" item; `None`: the menu has none.
    told_play: Option<String>,
}

impl Words {
    /// The tooltip, when Windows shows another one.
    fn new_tooltip(&mut self) -> Option<String> {
        let text = tooltip(self.locale?, self.work);
        if self.told_tooltip.as_ref() == Some(&text) {
            return None;
        }
        self.told_tooltip = Some(text.clone());
        Some(text)
    }

    /// Windows did not take the tooltip. When to offer it again; `None`: that is
    /// set already, or was tried often enough and waits for the next change.
    fn tooltip_refused(&mut self) -> Option<Duration> {
        self.told_tooltip = None;
        if self.offer_waits || self.offers >= OFFERS {
            return None;
        }
        self.offer_waits = true;
        self.offers += 1;
        Some(OFFER_AGAIN * 2_u32.pow(self.offers - 1))
    }

    /// The text of the "Play: …" item (`None`: it goes), when the menu has another one.
    fn new_play(&mut self) -> Option<Option<String>> {
        let locale = self.locale?;
        let text = self.game.as_ref().map(|game| play_text(locale, &game.title));
        if self.told_play == text {
            return None;
        }
        self.told_play.clone_from(&text);
        Some(text)
    }
}

#[derive(Default)]
pub struct TrayWords(Mutex<Words>);

impl TrayWords {
    fn lock(&self) -> MutexGuard<'_, Words> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The menu and the items that change.
struct Items {
    menu: Menu<Wry>,
    /// "Play: …" and the line under it, while they are in the menu.
    play: Mutex<Option<(MenuItem<Wry>, PredefinedMenuItem<Wry>)>>,
    open: MenuItem<Wry>,
    widget: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

pub fn build(app: &AppHandle, locale: Locale) -> tauri::Result<Menu<Wry>> {
    let text = menu_text(locale);
    let open = MenuItem::with_id(app, MENU_OPEN_MAIN, text.open, true, None::<&str>)?;
    let widget = MenuItem::with_id(app, MENU_TOGGLE_WIDGET, text.widget, true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, text.quit, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &widget, &separator, &quit])?;
    app.manage(Items { menu: menu.clone(), play: Mutex::default(), open, widget, quit });
    Ok(menu)
}

impl Items {
    /// On the main thread only.
    fn show_play(&self, app: &AppHandle, text: Option<String>) -> tauri::Result<()> {
        let mut play = self.play.lock().unwrap_or_else(PoisonError::into_inner);
        match text {
            Some(text) => {
                if let Some((item, _)) = play.as_ref() {
                    return item.set_text(text);
                }
                let item = MenuItem::with_id(app, MENU_PLAY, text, true, None::<&str>)?;
                let line = PredefinedMenuItem::separator(app)?;
                self.menu.insert_items(&[&item, &line], 0)?;
                *play = Some((item, line));
            }
            None => {
                if let Some((item, line)) = play.take() {
                    self.menu.remove(&item)?;
                    self.menu.remove(&line)?;
                }
            }
        }
        Ok(())
    }
}

/// Puts the menu and the tooltip into `locale`. Called once the icon is there, too.
pub fn relabel(app: &AppHandle, locale: Locale) {
    let Some(items) = app.try_state::<Items>() else { return };
    let text = menu_text(locale);
    for (item, label) in [(&items.open, text.open), (&items.widget, text.widget), (&items.quit, text.quit)] {
        if let Err(err) = item.set_text(label) {
            tracing::warn!(error = %err, "could not translate the tray menu");
        }
    }
    app.state::<TrayWords>().lock().locale = Some(locale);
    tell(app);
}

/// The work that runs now (`None`: nothing). Called as often as the caller
/// likes; only a change does anything.
pub fn work(app: &AppHandle, work: Option<Ongoing>) {
    let Some(words) = app.try_state::<TrayWords>() else { return };
    let was = std::mem::replace(&mut words.lock().work, work);
    if was != work {
        tell(app);
    }
}

/// The game played last (`None`: none yet). Only a change does anything.
pub fn last_game(app: &AppHandle, game: Option<LastGame>) {
    let Some(words) = app.try_state::<TrayWords>() else { return };
    let changed = {
        let mut words = words.lock();
        let changed = words.game != game;
        words.game = game;
        changed
    };
    if changed {
        tell(app);
    }
}

/// The game the "Play: …" item means now.
pub fn last_game_id(app: &AppHandle) -> Option<String> {
    app.try_state::<TrayWords>()?.lock().game.as_ref().map(|game| game.id.clone())
}

/// Tells Windows what is new, on the main thread. Does not wait for it.
fn tell(app: &AppHandle) {
    let handle = app.clone();
    let asked = app.run_on_main_thread(move || {
        // Read here, so that the last change wins; not held while Windows is told.
        let (tooltip, play) = {
            let words = handle.state::<TrayWords>();
            let mut words = words.lock();
            (words.new_tooltip(), words.new_play())
        };
        if let (Some(text), Some(items)) = (play, handle.try_state::<Items>())
            && let Err(err) = items.show_play(&handle, text)
        {
            tracing::warn!(error = %err, "could not put the last game into the tray menu");
        }
        if let (Some(text), Some(icon)) = (tooltip, handle.tray_by_id(TRAY_ID)) {
            let taken = icon.set_tooltip(Some(text));
            let words = handle.state::<TrayWords>();
            match taken {
                Ok(()) => words.lock().offers = 0,
                Err(err) => {
                    let again = words.lock().tooltip_refused();
                    if let Some(wait) = again {
                        tracing::warn!(error = %err, again_in_s = wait.as_secs(), "could not set the tray icon's tooltip");
                        tell_later(&handle, wait);
                    }
                }
            }
        }
    });
    if let Err(err) = asked {
        tracing::warn!(error = %err, "could not reach the tray icon");
    }
}

fn tell_later(app: &AppHandle, wait: Duration) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(wait).await;
        app.state::<TrayWords>().lock().offer_waits = false;
        tell(&app);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_speaks_the_interface_language() {
        assert_eq!((menu_text(Locale::Tr).open, menu_text(Locale::Tr).quit), ("Vanta Deck'i Aç", "Çıkış"));
        assert_eq!((menu_text(Locale::En).open, menu_text(Locale::En).quit), ("Open Vanta Deck", "Quit"));
    }

    #[test]
    fn the_last_game_is_named_as_it_is_and_never_too_wide() {
        assert_eq!(play_text(Locale::Tr, "Hades"), "Oyna: Hades");
        assert_eq!(play_text(Locale::En, "Hades"), "Play: Hades");
        assert_eq!(play_text(Locale::En, "Baldur's Gate & Co"), "Play: Baldur's Gate && Co", "one & is seen");
        assert_eq!(play_text(Locale::En, "A\tB"), "Play: A B", "no shortcut column");
        let forty = "ş".repeat(40);
        assert_eq!(play_text(Locale::Tr, &forty), format!("Oyna: {forty}"));
        assert_eq!(play_text(Locale::Tr, &"ş".repeat(41)), format!("Oyna: {}…", "ş".repeat(39)));
        let cut_at_a_space = format!("{} {}", "a".repeat(38), "b".repeat(20));
        assert_eq!(play_text(Locale::En, &cut_at_a_space), format!("Play: {}…", "a".repeat(38)));
        let ampersands = play_text(Locale::En, &"&".repeat(60));
        assert_eq!(ampersands, format!("Play: {}…", "&&".repeat(39)), "cut before they are doubled");
    }

    #[test]
    fn the_menu_gets_changes_and_forgets_a_game_that_is_gone() {
        let game = |title: &str| Some(LastGame { id: "g".into(), title: title.into() });
        let mut words = Words { game: game("Hades"), ..Words::default() };
        assert_eq!(words.new_play(), None, "the menu is not there yet");
        words.locale = Some(Locale::Tr);
        assert_eq!(words.new_play(), Some(Some("Oyna: Hades".into())));
        assert_eq!(words.new_play(), None);
        words.game = game("Hades II");
        assert_eq!(words.new_play(), Some(Some("Oyna: Hades II".into())), "renamed");
        words.locale = Some(Locale::En);
        assert_eq!(words.new_play(), Some(Some("Play: Hades II".into())));
        words.game = None;
        assert_eq!(words.new_play(), Some(None), "the item goes");
        assert_eq!(words.new_play(), None);
    }

    #[test]
    fn the_tooltip_says_what_runs_and_how_far_it_is() {
        let says = |locale, job, percent| tooltip(locale, Some(Ongoing { job, percent }));
        assert_eq!(says(Locale::Tr, Job::Download, Some(42)), "Vanta Deck, indiriliyor %42");
        assert_eq!(says(Locale::En, Job::Download, Some(42)), "Vanta Deck, downloading 42%");
        assert_eq!(says(Locale::Tr, Job::Install, Some(0)), "Vanta Deck, kuruluyor %0");
        assert_eq!(says(Locale::En, Job::Install, Some(100)), "Vanta Deck, installing 100%");
        assert_eq!(says(Locale::Tr, Job::Download, None), "Vanta Deck, indiriliyor", "nobody knows the share");
        assert_eq!(says(Locale::En, Job::Install, None), "Vanta Deck, installing");
        assert_eq!((tooltip(Locale::Tr, None), tooltip(Locale::En, None)), (APP.to_owned(), APP.to_owned()));
    }

    #[test]
    fn windows_is_told_a_tooltip_only_when_it_changes() {
        let at = |percent| Some(Ongoing { job: Job::Download, percent: Some(percent) });
        let mut words = Words { work: at(41), ..Words::default() };
        assert_eq!(words.new_tooltip(), None, "the icon is not there yet");
        words.locale = Some(Locale::Tr);
        assert_eq!(words.new_tooltip().as_deref(), Some("Vanta Deck, indiriliyor %41"), "said once it is");
        assert_eq!(words.new_tooltip(), None);
        words.work = at(42);
        assert_eq!(words.new_tooltip().as_deref(), Some("Vanta Deck, indiriliyor %42"));
        words.locale = Some(Locale::En);
        assert_eq!(words.new_tooltip().as_deref(), Some("Vanta Deck, downloading 42%"), "another language");
        words.work = None;
        assert_eq!(words.new_tooltip().as_deref(), Some(APP));
    }

    #[test]
    fn a_tooltip_windows_did_not_take_is_offered_again_for_a_while() {
        let at = |percent| Some(Ongoing { job: Job::Download, percent: Some(percent) });
        let mut words = Words { locale: Some(Locale::En), work: at(99), ..Words::default() };
        assert!(words.new_tooltip().is_some());
        // Explorer goes as the download ends.
        words.work = None;
        assert_eq!(words.new_tooltip().as_deref(), Some(APP));
        assert_eq!(words.tooltip_refused(), Some(OFFER_AGAIN));
        words.work = at(1);
        assert!(words.new_tooltip().is_some(), "a change meanwhile is offered at once");
        assert_eq!(words.tooltip_refused(), None, "one wait at a time");
        words.work = None;
        let mut waited = OFFER_AGAIN;
        for _ in 1..OFFERS {
            words.offer_waits = false;
            assert_eq!(words.new_tooltip().as_deref(), Some(APP), "what is true by then");
            waited += words.tooltip_refused().unwrap_or_default();
        }
        assert_eq!(waited, Duration::from_secs(126));
        words.offer_waits = false;
        assert!(words.new_tooltip().is_some());
        assert_eq!(words.tooltip_refused(), None, "not for ever");
        assert!(words.new_tooltip().is_some(), "but with the next change");
    }
}
