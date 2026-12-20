//! Asks WebView2 to keep less memory while its window is away (0.2.3,
//! `docs/ARCHITECTURE.md` §3.3). Tauri 2 does not pass wry's
//! `set_memory_usage_level` on; reaching it from the controller Tauri hands
//! over takes two `unsafe` COM calls, and `vanta-deck` forbids `unsafe`. So
//! they live here, in one function, and nowhere else in the app.
//!
//! # Interface
//! - [`set_low`]: `true` once the window is hidden or minimized, `false`
//!   before it shows again. Best effort: WebView2 may drop caches or page
//!   memory out; scripts keep running. A runtime too old for the setting
//!   answers with an error, and the window works as before.

use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, ICoreWebView2_19, ICoreWebView2Controller,
};
use windows_core::Interface;

pub use windows_core::Error;

/// Call it on WebView2's own thread (Tauri's `with_webview` does).
#[allow(unsafe_code)]
pub fn set_low(controller: &ICoreWebView2Controller, low: bool) -> Result<(), Error> {
    // SAFETY: `controller` is a live COM interface: the caller holds a counted
    // reference to it for the length of this call. `CoreWebView2` only reads it
    // and hands back a new counted reference; it is called on WebView2's thread.
    let webview = unsafe { controller.CoreWebView2() }?;
    // Runtimes older than the setting do not have this interface: an error, nothing else.
    let webview = webview.cast::<ICoreWebView2_19>()?;
    let level = if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
    // SAFETY: `webview` is the live interface obtained above and kept until the
    // call returns; the call takes a plain enum value, on WebView2's thread.
    unsafe { webview.SetMemoryUsageTargetLevel(level) }
}
