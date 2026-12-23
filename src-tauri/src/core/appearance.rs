//! Appearance preferences (theme, palette, accent, font, UI scale, interface
//! language): the one source of truth, stored as `$APPDATA/appearance.json`.
//!
//! # Interface
//! - [`create_windows`] — call once from `setup` (windows are `create: false`
//!   in `tauri.conf.json`): builds them already themed, so no wrong-colour
//!   frame is ever painted.
//! - The opening animation's window (`splash`) is built only when it is wanted;
//!   `main` then starts hidden (see `splash`). It is transparent and never
//!   painted with a background colour.
//! - Started with Windows (`--tray`), `main` is not built at all;
//!   [`create_main`] builds it when it is first asked for (see `shell`).
//! - [`create_widget`] — the tray widget's window, built when it is first
//!   asked for (see `tray`), themed the same way.
//! - Commands `get_appearance` / `set_appearance`. A change is applied to the
//!   native windows and the tray menu (language) and broadcast as `vanta://appearance-changed`.
//! - A missing or unreadable file means the defaults; an invalid value is
//!   rejected on save.
//! - Language: `system` (default, also for files from before it existed)
//!   follows Windows' first preferred display language when it is in the
//!   pool ([`Locale`]), English otherwise ([`system_locale`]). The init
//!   script hands the webview that system locale and sets `<html lang>`
//!   before the first paint.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use tauri::utils::config::WindowConfig;
use tauri::webview::PageLoadEvent;
use tauri::window::Color;
use tauri::{App, AppHandle, Emitter, Manager, Theme, State, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent};

use super::error::{AppError, AppResult};
use super::{autostart, away_log};
use super::shell::MAIN_WINDOW;
use super::splash::{self, SPLASH_WINDOW};
use super::timing::Steps;
use super::{tray, tray_menu};

/// Payload: [`Appearance`]. Mirrored in `src/lib/tauri.ts`.
pub const APPEARANCE_CHANGED_EVENT: &str = "vanta://appearance-changed";
const FILE: &str = "appearance.json";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DarkPalette {
    Vanta,
    AbyssalAqua,
    #[default]
    Obsidian,
    TokyoNight,
    CatppuccinMocha,
    #[serde(alias = "nord")]
    NordSlate,
    CarbonAmber,
    EmeraldNight,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LightPalette {
    Daylight,
    GlacierGlass,
    #[default]
    WarmPaper,
    ArcticMist,
    SlateLight,
    CatppuccinLatte,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiFont {
    #[default]
    Geist,
    Inter,
    System,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiScale {
    Compact,
    #[default]
    Default,
    Comfortable,
}

/// The interface language the user picked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    Tr,
    En,
}

/// How the logo and the loader are inked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InkStyle {
    /// The stroke in the text's colour, the dot in the accent.
    #[default]
    Mono,
    /// Both in tones of the accent.
    Tinted,
}

/// What becomes of the drop at the end of the opening animation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplashFinish {
    /// It soaks into the paper and lies flat.
    #[default]
    Absorb,
    /// It stays a wet dome.
    Wet,
}

/// A language the interface is translated into (the pool).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Locale {
    Tr,
    En,
}

impl Locale {
    /// The BCP 47 tag, for `lang` attributes.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Tr => "tr",
            Self::En => "en",
        }
    }

    /// The pool's language for a BCP 47 tag (`tr-TR`, `en_US`, `TR`); `None`
    /// when it is not translated.
    fn from_tag(tag: &str) -> Option<Self> {
        let primary = tag.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
        match primary.as_str() {
            "tr" => Some(Self::Tr),
            "en" => Some(Self::En),
            _ => None,
        }
    }
}

/// Windows' first preferred display language, if it is in the pool;
/// English otherwise (also when it cannot be read).
fn locale_of_first(mut preferred: impl Iterator<Item = String>) -> Locale {
    preferred.next().and_then(|tag| Locale::from_tag(&tag)).unwrap_or(Locale::En)
}

/// The interface language "System" stands for on this PC.
pub fn system_locale() -> Locale {
    locale_of_first(sys_locale::get_locales())
}

/// Mirrored by `Appearance` in `src/lib/tauri.ts`.
///
/// [`Appearance::default`] is what a fresh install starts with (no file).
/// A field missing from a saved file means what it meant before those
/// defaults changed (2026-12-18), so a file written before then keeps its
/// look: see the `saved_*` functions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Appearance {
    #[serde(default = "saved_mode")]
    pub mode: ThemeMode,
    #[serde(default = "saved_dark_palette")]
    pub dark_palette: DarkPalette,
    #[serde(default = "saved_light_palette")]
    pub light_palette: LightPalette,
    /// `#rrggbb` for the dark theme; `None` = the palette's own accent.
    pub accent_dark: Option<String>,
    /// The same for the light theme.
    pub accent_light: Option<String>,
    /// Read only: one accent for both themes, from files written before they
    /// were apart. [`Appearance::validated`] hands it to both.
    #[serde(skip_serializing)]
    accent: Option<String>,
    pub font: UiFont,
    pub scale: UiScale,
    pub language: Language,
    /// The opening animation plays when the app starts.
    pub splash: bool,
    pub splash_finish: SplashFinish,
    pub ink: InkStyle,
    /// The light theme's ground shows a paper's relief behind the cards.
    #[serde(default = "saved_paper_texture")]
    pub paper_texture: bool,
}

// What a field missing from a saved file stands for (see [`Appearance`]).
fn saved_mode() -> ThemeMode {
    ThemeMode::Dark
}
fn saved_dark_palette() -> DarkPalette {
    DarkPalette::Vanta
}
fn saved_light_palette() -> LightPalette {
    LightPalette::Daylight
}
fn saved_paper_texture() -> bool {
    false
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            mode: ThemeMode::default(),
            dark_palette: DarkPalette::default(),
            light_palette: LightPalette::default(),
            accent_dark: None,
            accent_light: None,
            accent: None,
            font: UiFont::default(),
            scale: UiScale::default(),
            language: Language::default(),
            splash: true,
            splash_finish: SplashFinish::default(),
            ink: InkStyle::default(),
            paper_texture: true,
        }
    }
}

fn hex_color(value: &str) -> AppResult<String> {
    let color = value.trim().to_ascii_lowercase();
    let is_hex = color.len() == 7 && color.strip_prefix('#').is_some_and(|h| h.chars().all(|c| c.is_ascii_hexdigit()));
    if is_hex { Ok(color) } else { Err(AppError::InvalidInput("Vurgu rengi #rrggbb biçiminde olmalı".into())) }
}

impl Appearance {
    fn validated(mut self) -> AppResult<Self> {
        let shared = self.accent.take();
        for accent in [&mut self.accent_dark, &mut self.accent_light] {
            *accent = accent.take().or_else(|| shared.clone()).as_deref().map(hex_color).transpose()?;
        }
        Ok(self)
    }

    /// The language the interface shows, with `system` resolved.
    pub fn locale(&self, system: Locale) -> Locale {
        match self.language {
            Language::System => system,
            Language::Tr => Locale::Tr,
            Language::En => Locale::En,
        }
    }

    /// Webview zoom of the main window. The tray widget has a fixed size and
    /// stays at 100 %.
    pub fn zoom(&self) -> f64 {
        match self.scale {
            UiScale::Compact => 0.9,
            UiScale::Default => 1.0,
            UiScale::Comfortable => 1.1,
        }
    }

    /// `None` follows Windows.
    fn window_theme(&self) -> Option<Theme> {
        match self.mode {
            ThemeMode::System => None,
            ThemeMode::Dark => Some(Theme::Dark),
            ThemeMode::Light => Some(Theme::Light),
        }
    }

    /// The palette's `--canvas` (keep in step with `src/index.css`).
    fn canvas(&self, system_is_dark: bool) -> (u8, u8, u8) {
        let dark = match self.mode {
            ThemeMode::System => system_is_dark,
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
        };
        if dark {
            match self.dark_palette {
                DarkPalette::Vanta => (0x09, 0x09, 0x0b),
                DarkPalette::AbyssalAqua => (0x06, 0x0b, 0x12),
                DarkPalette::Obsidian => (0x00, 0x00, 0x00),
                DarkPalette::TokyoNight => (0x16, 0x16, 0x1e),
                DarkPalette::CatppuccinMocha => (0x11, 0x11, 0x1b),
                DarkPalette::NordSlate => (0x1d, 0x22, 0x2c),
                DarkPalette::CarbonAmber => (0x12, 0x10, 0x0e),
                DarkPalette::EmeraldNight => (0x09, 0x11, 0x0e),
            }
        } else {
            match self.light_palette {
                LightPalette::Daylight => (0xee, 0xf0, 0xf4),
                LightPalette::GlacierGlass => (0xea, 0xf2, 0xf9),
                LightPalette::WarmPaper => (0xee, 0xe8, 0xdb),
                LightPalette::ArcticMist => (0xe4, 0xec, 0xf3),
                LightPalette::SlateLight => (0xe9, 0xee, 0xf4),
                LightPalette::CatppuccinLatte => (0xdc, 0xe0, 0xe8),
            }
        }
    }

    /// Hands the preferences (and the system's language) to the webview
    /// before any of its scripts run. Only our own page gets them: WebView2 runs
    /// the script in every frame, a video's player page too.
    /// `held_back`: the window keeps its content hidden until the splash is over.
    /// `woke`: handed to the page as `window.__VANTA_WOKE__`, as JSON (no other text goes in).
    fn init_script(&self, system: Locale, held_back: bool, woke: Option<&serde_json::Value>) -> AppResult<String> {
        let json = serde_json::to_string(self).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        let woke = match woke {
            Some(left) => {
                let left = serde_json::to_string(left).map_err(|e| AppError::InvalidInput(e.to_string()))?;
                format!("\n  window.__VANTA_WOKE__ = {left};")
            }
            None => String::new(),
        };
        let system_tag = system.tag();
        let lang = self.locale(system).tag();
        let arriving = if held_back { r#"root.dataset.arriving = "wait";"# } else { "" };
        // The attributes `src/index.css` themes by must be on <html> before the
        // first paint, i.e. before the app's own module scripts run.
        Ok(format!(
            r#"(() => {{
  if (window.top !== window) return;
  const a = (window.__VANTA_APPEARANCE__ = {json});
  window.__VANTA_SYSTEM_LOCALE__ = "{system_tag}";{woke}
  const apply = () => {{
    document.documentElement.lang = "{lang}";
    const dark = a.mode === "dark" || (a.mode === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
    const root = document.documentElement;
    root.dataset.palette = dark ? a.darkPalette : a.lightPalette;
    root.dataset.font = a.font;
    root.dataset.ink = a.ink;
    root.toggleAttribute("data-paper", a.paperTexture && !dark);
    {arriving}
  }};
  if (document.documentElement) return apply();
  new MutationObserver((_, o) => {{
    if (document.documentElement) {{ o.disconnect(); apply(); }}
  }}).observe(document, {{ childList: true }});
}})();"#
        ))
    }
}

pub struct AppearanceStore {
    path: PathBuf,
    current: Mutex<Appearance>,
}

impl AppearanceStore {
    pub fn open(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE);
        let current = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Appearance>(&bytes).ok())
            .and_then(|a| a.validated().ok())
            .unwrap_or_default();
        Self { path, current: Mutex::new(current) }
    }

    pub fn get(&self) -> Appearance {
        self.current.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Validates, writes atomically and returns what was stored.
    pub fn save(&self, next: Appearance) -> AppResult<Appearance> {
        let next = next.validated()?;
        let json = serde_json::to_vec_pretty(&next).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &self.path)?;
        *current = next.clone();
        Ok(next)
    }
}

/// In "system" mode, keeps the native background in step with Windows.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() == SPLASH_WINDOW {
        return;
    }
    if let WindowEvent::ThemeChanged(theme) = event {
        let appearance = window.state::<AppearanceStore>().get();
        let (r, g, b) = appearance.canvas(*theme != Theme::Light);
        if let Err(err) = window.set_background_color(Some(Color(r, g, b, 255))) {
            tracing::warn!(error = %err, "could not repaint after a Windows theme change");
        }
    }
}

fn paint(window: &WebviewWindow, appearance: &Appearance) -> tauri::Result<()> {
    window.set_theme(appearance.window_theme())?;
    if window.label() == SPLASH_WINDOW {
        return Ok(());
    }
    let system_is_dark = window.theme().map_or(true, |t| t != Theme::Light);
    let (r, g, b) = appearance.canvas(system_is_dark);
    window.set_background_color(Some(Color(r, g, b, 255)))?;
    if window.label() == MAIN_WINDOW {
        window.set_zoom(appearance.zoom())?;
    }
    Ok(())
}

/// `true` = a quiet start ([`autostart::launched_quietly`]): no window was built.
pub fn create_windows(app: &App, data_dir: &Path, steps: &mut Steps) -> AppResult<bool> {
    let store = AppearanceStore::open(data_dir);
    let appearance = store.get();
    app.manage(store);
    // Started by Windows at sign-in or for a game: nothing plays, and `main` is built only
    // when somebody opens it (its WebView2 would sit in memory unseen).
    let quiet = autostart::launched_quietly(data_dir);
    if quiet {
        tracing::info!("a quiet start: staying in the tray without the main window");
        // What its page would say until then is kept for it, as while it sleeps.
        away_log::open(app.handle());
    }
    let splash = appearance.splash && !quiet;
    if splash {
        splash::begin(app.handle());
    }
    // The splash first (it stands first in the config): it has to be drawn soonest.
    for config in &app.config().app.windows {
        let wanted = match config.label.as_str() {
            SPLASH_WINDOW => splash,
            MAIN_WINDOW => !quiet,
            // Built when somebody opens it.
            tray::WIDGET_WINDOW => false,
            _ => true,
        };
        if wanted {
            let main = config.label == MAIN_WINDOW;
            build(app.handle(), config, &appearance, splash && main, false, None)?;
            steps.done(if main { "main_window" } else { "splash_window" });
        }
    }
    Ok(quiet)
}

/// Builds the tray widget's window, hidden. Never call it on the main thread:
/// that thread creates the webview, so it must not be the one waiting.
pub fn create_widget(app: &AppHandle) -> AppResult<WebviewWindow> {
    let config = app.config().app.windows.iter().find(|w| w.label == tray::WIDGET_WINDOW);
    let config = config.ok_or_else(|| AppError::NotFound("Tepsi paneli".into()))?;
    build(app, config, &app.state::<AppearanceStore>().get(), false, false, None)
}

/// Builds `main` out of sight, its page awake so that it draws; `shell` shows
/// it then. `woke`: what the page of a `main` that slept left for this one
/// (`window.__VANTA_WOKE__`). Never call it on the main thread (see [`create_widget`]).
pub fn create_main(app: &AppHandle, woke: Option<&serde_json::Value>) -> AppResult<WebviewWindow> {
    let config = app.config().app.windows.iter().find(|w| w.label == MAIN_WINDOW);
    let config = config.ok_or_else(|| AppError::NotFound("Ana pencere".into()))?;
    build(app, config, &app.state::<AppearanceStore>().get(), false, true, woke)
}

/// The browser under our windows keeps its own keys (F5, Ctrl+R, Ctrl+F, Ctrl+P,
/// F12) and form suggestions only while developing. In the installed app a stray
/// F5 would throw away open dialogs and typed text, and what is typed would also
/// be kept in the browser's own file. Copy, paste, undo and the keys the pages
/// listen for go on working. Its right-click menu is closed by the page
/// (`src/lib/browser-menu.ts`): Tauri has no option for it.
const BROWSER_EXTRAS: bool = cfg!(debug_assertions);

/// `held_back`: shown by the splash once it ends. `unseen`: shown by whoever
/// built it, once its page has drawn.
fn build(
    app: &AppHandle,
    config: &WindowConfig,
    appearance: &Appearance,
    held_back: bool,
    unseen: bool,
    woke: Option<&serde_json::Value>,
) -> AppResult<WebviewWindow> {
    let window = WebviewWindowBuilder::from_config(app, config)?
        .initialization_script(appearance.init_script(system_locale(), held_back, woke)?)
        .visible(config.visible && !held_back && !unseen)
        .theme(appearance.window_theme())
        .browser_accelerator_keys(BROWSER_EXTRAS)
        .general_autofill_enabled(BROWSER_EXTRAS)
        // Zoom set before the first navigation is dropped by WebView2:
        // apply it again whenever a page finishes loading.
        .on_page_load(|window, payload| {
            if payload.event() == PageLoadEvent::Finished
                && window.label() == MAIN_WINDOW
                && let Err(err) = window.set_zoom(window.state::<AppearanceStore>().get().zoom())
            {
                tracing::warn!(error = %err, "could not apply the interface scale");
            }
        })
        .build()?;
    paint(&window, appearance)?;
    Ok(window)
}

#[tauri::command]
pub fn get_appearance(store: State<'_, AppearanceStore>) -> AppResult<Appearance> {
    Ok(store.get())
}

#[tauri::command]
pub async fn set_appearance(app: AppHandle, appearance: Appearance) -> AppResult<Appearance> {
    let handle = app.clone();
    let saved =
        tauri::async_runtime::spawn_blocking(move || handle.state::<AppearanceStore>().save(appearance)).await??;
    for window in app.webview_windows().values() {
        if let Err(err) = paint(window, &saved) {
            tracing::warn!(error = %err, "could not repaint a window");
        }
    }
    tray_menu::relabel(&app, saved.locale(system_locale()));
    app.emit(APPEARANCE_CHANGED_EVENT, saved.clone())?;
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> AppResult<PathBuf> {
        let dir = std::env::temp_dir().join(format!("vanta-look-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    #[test]
    fn a_saved_choice_survives_a_restart() -> AppResult<()> {
        let dir = temp_dir()?;
        let chosen = Appearance {
            mode: ThemeMode::Light,
            light_palette: LightPalette::WarmPaper,
            accent_light: Some("#FF8800".into()),
            scale: UiScale::Compact,
            paper_texture: true,
            ..Appearance::default()
        };
        AppearanceStore::open(&dir).save(chosen)?;
        let reopened = AppearanceStore::open(&dir).get();
        assert_eq!(reopened.mode, ThemeMode::Light);
        assert_eq!(reopened.light_palette, LightPalette::WarmPaper);
        assert_eq!(reopened.accent_light.as_deref(), Some("#ff8800"));
        assert_eq!(reopened.accent_dark, None, "the other theme keeps its own");
        assert_eq!(reopened.scale, UiScale::Compact);
        assert!(reopened.paper_texture);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn the_language_follows_windows_only_when_it_is_translated() {
        let first = |tags: &[&str]| locale_of_first(tags.iter().map(|t| (*t).to_owned()));
        assert_eq!(first(&["tr-TR", "en-US"]), Locale::Tr);
        assert_eq!(first(&["TR"]), Locale::Tr);
        assert_eq!(first(&["en_GB"]), Locale::En);
        assert_eq!(first(&["de-DE", "tr-TR"]), Locale::En, "only the first preference counts");
        assert_eq!(first(&[]), Locale::En, "unreadable means English");
        let system = Appearance::default();
        assert_eq!(system.language, Language::System);
        assert_eq!(system.locale(Locale::Tr), Locale::Tr);
        let english = Appearance { language: Language::En, ..Appearance::default() };
        assert_eq!(english.locale(Locale::Tr), Locale::En);
    }

    /// WebView2 runs the script in embedded pages (a game's video) as well.
    #[test]
    fn what_the_last_window_left_is_given_to_our_own_page_only() -> AppResult<()> {
        let left = serde_json::json!({ "history": [{ "title": "Hades II" }] });
        let script = Appearance::default().init_script(Locale::Tr, false, Some(&left))?;
        let guard = script.find("if (window.top !== window) return;");
        let first = script.find("window.__VANTA_");
        assert!(guard.is_some() && guard < first, "{script}");
        Ok(())
    }

    #[test]
    fn a_file_from_before_languages_follows_the_system() -> AppResult<()> {
        let dir = temp_dir()?;
        std::fs::write(dir.join(FILE), br##"{"mode":"light","darkPalette":"vanta","lightPalette":"daylight","accent":"#F43F5E","font":"inter","scale":"default"}"##)?;
        let got = AppearanceStore::open(&dir).get();
        assert_eq!((got.accent_dark.as_deref(), got.accent_light.as_deref()), (Some("#f43f5e"), Some("#f43f5e")), "one accent starts both themes");
        assert_eq!((got.mode, got.font, got.language), (ThemeMode::Light, UiFont::Inter, Language::System));
        assert_eq!((got.splash, got.splash_finish, got.ink), (true, SplashFinish::Absorb, InkStyle::Mono), "the opening animation is on until it is turned off");
        assert!(!got.paper_texture, "the paper texture is asked for");
        AppearanceStore::open(&dir).save(Appearance { language: Language::En, accent_light: None, ..got })?;
        let saved = AppearanceStore::open(&dir).get();
        assert_eq!((saved.language, saved.accent_light), (Language::En, None), "the old accent does not come back");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_fresh_install_follows_windows_on_obsidian_and_warm_paper() -> AppResult<()> {
        let dir = temp_dir()?;
        let fresh = AppearanceStore::open(&dir).get();
        assert_eq!(fresh, Appearance::default());
        assert_eq!(
            (fresh.mode, fresh.dark_palette, fresh.light_palette),
            (ThemeMode::System, DarkPalette::Obsidian, LightPalette::WarmPaper)
        );
        assert!(fresh.paper_texture, "warm paper comes with its texture");
        std::fs::write(dir.join(FILE), b"{ not json")?;
        assert_eq!(AppearanceStore::open(&dir).get(), Appearance::default(), "a broken file starts afresh");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_saved_file_keeps_its_look_when_the_defaults_change() -> AppResult<()> {
        let dir = temp_dir()?;
        // Fields a file may lack: what they meant before 2026-12-18, not the fresh install's.
        std::fs::write(dir.join(FILE), br#"{"font":"inter"}"#)?;
        let got = AppearanceStore::open(&dir).get();
        assert_eq!(
            (got.mode, got.dark_palette, got.light_palette, got.font),
            (ThemeMode::Dark, DarkPalette::Vanta, LightPalette::Daylight, UiFont::Inter)
        );
        assert!(!got.paper_texture);
        // A file as the app has written it since the texture existed: every field is kept.
        let mine = Appearance { mode: ThemeMode::Light, dark_palette: DarkPalette::TokyoNight, paper_texture: false, ..Appearance::default() };
        AppearanceStore::open(&dir).save(mine.clone())?;
        assert_eq!(AppearanceStore::open(&dir).get(), mine);
        // The pastel switch is gone (the light palettes are pastel): a file that has it still loads.
        std::fs::write(dir.join(FILE), br#"{"font":"inter","pastelAccents":true,"paperTexture":true}"#)?;
        assert!(AppearanceStore::open(&dir).get().paper_texture, "the rest of the file is kept");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_bad_accent_is_rejected_and_nothing_changes() -> AppResult<()> {
        let dir = temp_dir()?;
        let store = AppearanceStore::open(&dir);
        for bad in ["red", "#12345", "#12345g", "#1234567", "url(x)"] {
            let next = Appearance { accent_dark: Some(bad.into()), ..Appearance::default() };
            assert!(matches!(store.save(next), Err(AppError::InvalidInput(_))), "{bad}");
        }
        assert_eq!(store.get(), Appearance::default());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn the_window_colour_follows_the_mode_and_palette() {
        let system = Appearance {
            mode: ThemeMode::System,
            dark_palette: DarkPalette::Vanta,
            light_palette: LightPalette::Daylight,
            ..Appearance::default()
        };
        assert_eq!(system.canvas(true), (0x09, 0x09, 0x0b));
        assert_eq!(system.canvas(false), (0xee, 0xf0, 0xf4));
        let light = Appearance { mode: ThemeMode::Light, ..system.clone() };
        assert_eq!(light.canvas(true), (0xee, 0xf0, 0xf4));
        let fresh = Appearance::default();
        assert_eq!((fresh.canvas(true), fresh.canvas(false)), ((0x00, 0x00, 0x00), (0xee, 0xe8, 0xdb)), "Obsidian, Warm Paper");
        let oled = Appearance { mode: ThemeMode::Dark, dark_palette: DarkPalette::Obsidian, ..system.clone() };
        assert_eq!(oled.canvas(false), (0x00, 0x00, 0x00));
        let abyssal = Appearance { dark_palette: DarkPalette::AbyssalAqua, ..Appearance::default() };
        assert_eq!(abyssal.canvas(true), (0x06, 0x0b, 0x12));
        let glacier = Appearance {
            mode: ThemeMode::Light,
            light_palette: LightPalette::GlacierGlass,
            ..Appearance::default()
        };
        assert_eq!(glacier.canvas(false), (0xea, 0xf2, 0xf9));
    }

    #[test]
    fn signature_palettes_round_trip_in_kebab_case() -> AppResult<()> {
        let dir = temp_dir()?;
        let chosen = Appearance {
            mode: ThemeMode::Dark,
            dark_palette: DarkPalette::AbyssalAqua,
            light_palette: LightPalette::GlacierGlass,
            ..Appearance::default()
        };
        let json = serde_json::to_string(&chosen).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        assert!(json.contains("\"abyssal-aqua\""));
        assert!(json.contains("\"glacier-glass\""));
        AppearanceStore::open(&dir).save(chosen)?;
        let reopened = AppearanceStore::open(&dir).get();
        assert_eq!(reopened.dark_palette, DarkPalette::AbyssalAqua);
        assert_eq!(reopened.light_palette, LightPalette::GlacierGlass);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
