//! What the tray icon says: its tooltip and its context menu.
//!
//! # Interface
//! - [`TrayWords`] — managed once (`lib.rs`), before the modules start: they
//!   may speak before the icon is there.
//! - [`build`] — the menu, for the icon (`tray::init`).
//! - [`work`] — what the tooltip says while a download or an install runs.
//! - [`relabel`] — everything in another interface language.
//!
//! Windows is told only what changed, from the main thread, and nobody waits
//! for it: a caller may hold a lock the main thread wants.

use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, Manager, Wry};

use super::appearance::Locale;

pub const TRAY_ID: &str = "vanta-tray";
pub const MENU_OPEN_MAIN: &str = "open-main";
pub const MENU_TOGGLE_WIDGET: &str = "toggle-widget";
pub const MENU_QUIT: &str = "quit";

const APP: &str = "Vanta Deck";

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
    told_tooltip: Option<String>,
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
}

#[derive(Default)]
pub struct TrayWords(Mutex<Words>);

impl TrayWords {
    fn lock(&self) -> MutexGuard<'_, Words> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The items [`relabel`] changes.
struct Items {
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
    app.manage(Items { open, widget, quit });
    Ok(menu)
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

/// Tells Windows what is new, on the main thread. Does not wait for it.
fn tell(app: &AppHandle) {
    let handle = app.clone();
    let asked = app.run_on_main_thread(move || {
        // Read here, so that the last change wins; not held while Windows is told.
        let tooltip = handle.state::<TrayWords>().lock().new_tooltip();
        if let (Some(text), Some(icon)) = (tooltip, handle.tray_by_id(TRAY_ID))
            && let Err(err) = icon.set_tooltip(Some(text))
        {
            tracing::warn!(error = %err, "could not set the tray icon's tooltip");
            // The next change, however small, tries again.
            handle.state::<TrayWords>().lock().told_tooltip = None;
        }
    });
    if let Err(err) = asked {
        tracing::warn!(error = %err, "could not reach the tray icon");
    }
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
}
