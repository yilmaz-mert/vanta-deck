//! A last resort for a catalog behind Cloudflare's browser check: the
//! address is opened in an isolated WebView2 window, the user (or Cloudflare
//! silently) passes the check, and the page's JSON comes back as a download.
//!
//! # Interface
//! - [`BrowserFetcher::new`] makes the folders and clears leftovers of an
//!   earlier run; [`BrowserFetcher::fetch`] returns the catalog's bytes.
//!
//! # Security boundary
//! - The window's label (`catalog-verify-<id>`) matches no capability file:
//!   the remote page can call no Tauri command (a test pins that).
//! - Its own WebView2 profile (`$APPLOCALDATA/catalog-webview/`): no cookie
//!   or storage of the app's windows is visible to it. Cloudflare's
//!   `cf_clearance` cookie stays there for the next refresh (hidden window).
//! - Navigation: only the catalog's own origin and `challenges.cloudflare.com`
//!   over `https` ([`navigation_allowed`]); pop-ups are denied.
//! - Location, camera and microphone are refused without asking the user
//!   ([`permission_answer`]).
//! - Data: an initialization script, active only on the catalog's exact
//!   origin and path, turns a document that parses as a catalog into one
//!   `blob:` download. Only a `blob:` of that origin is accepted
//!   ([`download_allowed`]), once, into `$APPLOCALDATA/catalog-tmp/<uuid>.json`;
//!   anything else the site tries to download is cancelled. The file is
//!   size-checked ([`size_ok`]), read and always deleted.
//! - One window at a time; hidden for [`REVEAL_AFTER`] (a silent check
//!   needs none), then shown for an interactive one — earlier when
//!   Cloudflare's widget says it waits for the user ([`WAITS_FOR_USER`]);
//!   gone after [`GIVE_UP_AFTER`]. Closing it cancels cleanly.
//!
//! Built only from async code: creating a webview on the thread that runs
//! the event loop deadlocks WebView2.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use reqwest::Url;
use tauri::webview::{DownloadEvent, NewWindowResponse, PermissionKind, PermissionResponse};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tokio::sync::{Notify, oneshot};

use crate::core::appearance::{AppearanceStore, Locale, system_locale};
use crate::core::error::{AppError, AppResult};
use crate::core::net::{self, NetError};

/// The largest catalog accepted (the same as a direct download).
pub const MAX_CATALOG_BYTES: u64 = 32 * 1024 * 1024;
/// A silent check (4–6 s) is done by then; afterwards the window is shown.
const REVEAL_AFTER: Duration = Duration::from_secs(9);
/// The document title the script sets when the check waits for a click. The
/// page has no other way to reach the app; one that sets it itself only gets
/// its own window shown sooner.
const WAITS_FOR_USER: &str = "vanta-deck:waits-for-user";
/// The whole verification, shown or not.
const GIVE_UP_AFTER: Duration = Duration::from_secs(90);
/// Labels of verification windows. No capability file may name it.
pub const LABEL_PREFIX: &str = "catalog-verify-";
const CHALLENGE_HOST: &str = "challenges.cloudflare.com";
/// `$APPLOCALDATA/<…>` — the window's own WebView2 profile.
const PROFILE_DIR: &str = "catalog-webview";
/// `$APPLOCALDATA/<…>` — where the one accepted download lands.
const TMP_DIR: &str = "catalog-tmp";
const WIDTH: f64 = 500.0;
const HEIGHT: f64 = 600.0;

type Outcome = AppResult<Vec<u8>>;

pub struct BrowserFetcher {
    app: AppHandle,
    profile_dir: PathBuf,
    tmp_dir: PathBuf,
    /// One verification window at a time; others wait their turn.
    one_at_a_time: tokio::sync::Mutex<()>,
}

impl BrowserFetcher {
    /// `local_dir` = `$APPLOCALDATA`. Clears what a crash left in the temp folder.
    pub fn new(app: AppHandle, local_dir: &Path) -> AppResult<Self> {
        let profile_dir = local_dir.join(PROFILE_DIR);
        let tmp_dir = local_dir.join(TMP_DIR);
        std::fs::create_dir_all(&profile_dir)?;
        std::fs::create_dir_all(&tmp_dir)?;
        clear_leftovers(&tmp_dir);
        Ok(Self { app, profile_dir, tmp_dir, one_at_a_time: tokio::sync::Mutex::new(()) })
    }

    /// The catalog at `url`, read through a verification window.
    pub async fn fetch(&self, url: &str) -> AppResult<Vec<u8>> {
        let target = net::parse_https_url(url)?;
        net::check_public_host(&target).await?;
        let _one = self.one_at_a_time.lock().await;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let file = self.tmp_dir.join(format!("{id}.json"));
        let (tx, mut rx) = oneshot::channel();
        let reply = Reply::new(tx);
        let waits_for_user = Arc::new(Notify::new());
        let window = self.open(&format!("{LABEL_PREFIX}{id}"), &target, &file, &reply, waits_for_user.clone())?;
        tracing::info!(host = target.host_str().unwrap_or_default(), "verifying a catalog source in a browser window");

        let deadline = tokio::time::Instant::now() + GIVE_UP_AFTER;
        let silent = tokio::select! {
            biased;
            got = &mut rx => Some(got),
            () = waits_for_user.notified() => None,
            () = tokio::time::sleep(REVEAL_AFTER) => None,
        };
        let outcome = match silent {
            Some(got) => got,
            None => {
                reveal(&window);
                match tokio::time::timeout_at(deadline, &mut rx).await {
                    Ok(got) => got,
                    Err(_) => Ok(Err(NetError::VerificationTimeout(GIVE_UP_AFTER.as_secs()).into())),
                }
            }
        };
        // Every handler that could answer lives in the window: gone with it.
        let outcome = outcome.unwrap_or_else(|_| Err(NetError::VerificationCancelled.into()));
        if let Err(err) = window.destroy() {
            tracing::debug!(error = %err, "verification window was already gone");
        }
        remove_quietly(file).await;
        outcome
    }

    fn open(&self, label: &str, target: &Url, file: &Path, reply: &Reply, waits_for_user: Arc<Notify>) -> AppResult<WebviewWindow> {
        let accepted: Arc<Mutex<Option<Url>>> = Arc::new(Mutex::new(None));
        let navigation_target = target.clone();
        let download_target = target.clone();
        let download_file = file.to_path_buf();
        let download_reply = reply.clone();
        let window = WebviewWindowBuilder::new(&self.app, label, WebviewUrl::External(target.clone()))
            .title(self.title())
            .inner_size(WIDTH, HEIGHT)
            .center()
            .visible(false)
            .focused(false)
            .data_directory(self.profile_dir.clone())
            .initialization_script(init_script(target)?)
            .on_navigation(move |url| {
                let allowed = navigation_allowed(url, &navigation_target);
                if !allowed {
                    tracing::info!(scheme = url.scheme(), host = url.host_str().unwrap_or_default(), "verification window: navigation refused");
                }
                allowed
            })
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .on_permission_request(|_, kind| permission_answer(kind))
            .on_document_title_changed(move |_, title| {
                if title == WAITS_FOR_USER {
                    waits_for_user.notify_one();
                }
            })
            .on_download(move |_, event| match event {
                DownloadEvent::Requested { url, destination } => {
                    let mut taken = accepted.lock().unwrap_or_else(PoisonError::into_inner);
                    if taken.is_some() || !download_allowed(&url, &download_target) {
                        tracing::info!(scheme = url.scheme(), "verification window: download refused");
                        return false;
                    }
                    *destination = download_file.clone();
                    *taken = Some(url);
                    true
                }
                DownloadEvent::Finished { url, success, .. } => {
                    // Refused downloads end here too (cancelled): only ours counts.
                    if accepted.lock().unwrap_or_else(PoisonError::into_inner).as_ref() != Some(&url) {
                        return true;
                    }
                    let file = download_file.clone();
                    let reply = download_reply.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        let outcome = if success { read_catalog(&file) } else { Err(NetError::Other.into()) };
                        if let Err(err) = std::fs::remove_file(&file)
                            && err.kind() != std::io::ErrorKind::NotFound
                        {
                            tracing::warn!(error = %err, "could not delete the verification download");
                        }
                        reply.send(outcome);
                    });
                    true
                }
                _ => false,
            })
            .build()?;
        let closed = reply.clone();
        window.on_window_event(move |event| {
            if matches!(event, WindowEvent::Destroyed) {
                closed.send(Err(NetError::VerificationCancelled.into()));
            }
        });
        Ok(window)
    }

    fn title(&self) -> &'static str {
        let locale = self.app.try_state::<AppearanceStore>().map_or(Locale::En, |store| store.get().locale(system_locale()));
        match locale {
            Locale::Tr => "Kaynak Doğrulaması — Vanta Deck",
            Locale::En => "Source Verification — Vanta Deck",
        }
    }
}

/// The one answer of a verification, whoever gives it first.
#[derive(Clone)]
struct Reply(Arc<Mutex<Option<oneshot::Sender<Outcome>>>>);

impl Reply {
    fn new(tx: oneshot::Sender<Outcome>) -> Self {
        Self(Arc::new(Mutex::new(Some(tx))))
    }

    fn send(&self, outcome: Outcome) {
        if let Some(tx) = self.0.lock().unwrap_or_else(PoisonError::into_inner).take() {
            // The receiver is gone only after a timeout: nothing to tell.
            let _ignored = tx.send(outcome);
        }
    }
}

fn reveal(window: &WebviewWindow) {
    let shown = window.center().and_then(|()| window.show()).and_then(|()| window.set_focus());
    if let Err(err) = shown {
        tracing::warn!(error = %err, "could not show the verification window");
    }
}

/// `true` for a top-level navigation the verification window may make: the
/// catalog's own origin, or Cloudflare's challenge host, over `https`.
pub fn navigation_allowed(url: &Url, target: &Url) -> bool {
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if url.origin() == target.origin() {
        return true;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    url.port().is_none() && (host == CHALLENGE_HOST || host.ends_with(&format!(".{CHALLENGE_HOST}")))
}

/// A catalog's site has no use for where the user is or what the PC sees and
/// hears; the rest stays as WebView2 has it.
fn permission_answer(kind: PermissionKind) -> PermissionResponse {
    match kind {
        PermissionKind::Geolocation | PermissionKind::Camera | PermissionKind::Microphone => PermissionResponse::Deny,
        _ => PermissionResponse::Default,
    }
}

/// `true` only for a `blob:` URL the catalog's own origin created (the
/// initialization script's hand-off).
pub fn download_allowed(url: &Url, target: &Url) -> bool {
    url.scheme() == "blob" && url.origin() == target.origin()
}

/// `true` for a downloaded catalog that is not too large.
pub fn size_ok(bytes: u64) -> bool {
    bytes <= MAX_CATALOG_BYTES
}

/// The downloaded file, if it is a regular file within the size limit.
fn read_catalog(file: &Path) -> Outcome {
    let meta = std::fs::symlink_metadata(file)?;
    if !meta.is_file() {
        return Err(AppError::Integrity("İndirilen katalog bir dosya değil".into()));
    }
    let too_large = || AppError::from(NetError::TooLarge((MAX_CATALOG_BYTES / 1_048_576) as usize));
    if !size_ok(meta.len()) {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    std::fs::File::open(file)?.take(MAX_CATALOG_BYTES + 1).read_to_end(&mut bytes)?;
    if !size_ok(bytes.len() as u64) {
        return Err(too_large());
    }
    Ok(bytes)
}

/// Deletes the regular files a crashed run left behind (links are not followed).
fn clear_leftovers(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let is_file = entry.file_type().is_ok_and(|t| t.is_file());
        if is_file && let Err(err) = std::fs::remove_file(entry.path()) {
            tracing::warn!(error = %err, "could not delete a leftover verification download");
        }
    }
}

async fn remove_quietly(file: PathBuf) {
    let removed = tauri::async_runtime::spawn_blocking(move || match std::fs::remove_file(&file) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    })
    .await;
    if let Ok(Err(err)) = removed {
        tracing::warn!(error = %err, "could not delete the verification download");
    }
}

/// Runs in the page before its own scripts, top frame only. Does nothing
/// unless the page is the catalog's exact origin and path; there, once the
/// document parses as a catalog (`downloads` list — never Cloudflare's HTML),
/// hands its text over as one `blob:` download. Until then it listens for the
/// Turnstile widget's own "the user has to act now" message and passes it on
/// as a document title ([`WAITS_FOR_USER`]).
const SCRIPT: &str = r#"(function () {
  "use strict";
  var ORIGIN = __ORIGIN__;
  var PATH = __PATH__;
  if (window.top !== window.self) return;
  if (window.location.origin !== ORIGIN || window.location.pathname !== PATH) return;
  var sent = false;
  window.addEventListener("message", function (event) {
    var data = event.data;
    if (event.origin !== "https://challenges.cloudflare.com" || !data || typeof data !== "object") return;
    if (data.source === "cloudflare-challenge" && data.event === "interactiveBegin") document.title = __WAITS__;
  });
  function catalogText() {
    if (!document.body) return null;
    var text = (document.body.textContent || "").trim();
    var json = /json/i.test(document.contentType || "");
    if (!json && text.charAt(0) !== "{") return null;
    try {
      var parsed = JSON.parse(text);
      return parsed && typeof parsed === "object" && Array.isArray(parsed.downloads) ? text : null;
    } catch (e) {
      return null;
    }
  }
  function check() {
    if (sent) return;
    var text = catalogText();
    if (text === null) return;
    sent = true;
    var href = URL.createObjectURL(new Blob([text], { type: "application/json" }));
    var link = document.createElement("a");
    link.href = href;
    link.download = "catalog.json";
    link.style.display = "none";
    (document.body || document.documentElement).appendChild(link);
    link.click();
    link.remove();
    setTimeout(function () { URL.revokeObjectURL(href); }, 60000);
  }
  document.addEventListener("DOMContentLoaded", check);
  window.addEventListener("load", function () {
    check();
    setTimeout(check, 250);
    setTimeout(check, 1000);
  });
})();"#;

/// [`SCRIPT`] bound to `target`'s origin and path (JSON string literals).
fn init_script(target: &Url) -> AppResult<String> {
    let literal = |s: &str| serde_json::to_string(s).map_err(|e| AppError::InvalidInput(e.to_string()));
    let origin = literal(&target.origin().ascii_serialization())?;
    let path = literal(target.path())?;
    Ok(SCRIPT.replace("__WAITS__", &literal(WAITS_FOR_USER)?).replace("__ORIGIN__", &origin).replace("__PATH__", &path))
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn url(s: &str) -> Result<Url, Box<dyn std::error::Error>> {
        Ok(Url::parse(s)?)
    }

    #[test]
    fn navigation_stays_on_the_catalog_and_cloudflare() -> TestResult {
        let target = url("https://hydralinks.example.com/catalogs/games.json")?;
        for ok in [
            "https://hydralinks.example.com/catalogs/games.json",
            "https://hydralinks.example.com/catalogs/games.json?__cf_chl_tk=abc",
            "https://HYDRALINKS.example.com/cdn-cgi/challenge-platform/h/g/flow",
            "https://challenges.cloudflare.com/cdn-cgi/challenge-platform/turnstile",
            "https://a.challenges.cloudflare.com/x",
        ] {
            assert!(navigation_allowed(&url(ok)?, &target), "{ok}");
        }
        for bad in [
            "http://hydralinks.example.com/catalogs/games.json",
            "https://evil.example.com/",
            "https://example.com/",
            "https://hydralinks.example.com:8443/",
            "https://user:pw@hydralinks.example.com/",
            "https://challenges.cloudflare.com.evil.com/",
            "https://evilchallenges.cloudflare.com/",
            "https://challenges.cloudflare.com:444/",
            "https://cloudflare.com/",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "data:text/html,hi",
            "about:blank",
            "blob:https://hydralinks.example.com/0b1c",
        ] {
            assert!(!navigation_allowed(&url(bad)?, &target), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn only_a_blob_of_the_catalogs_own_origin_may_download() -> TestResult {
        let target = url("https://hydralinks.example.com/games.json")?;
        assert!(download_allowed(&url("blob:https://hydralinks.example.com/2f6e-41aa")?, &target));
        for bad in [
            "https://hydralinks.example.com/games.json",
            "https://hydralinks.example.com/setup.exe",
            "blob:https://evil.example.com/2f6e",
            "blob:null/2f6e",
            "data:application/json,{}",
            "http://hydralinks.example.com/a.json",
        ] {
            assert!(!download_allowed(&url(bad)?, &target), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn location_camera_and_microphone_are_refused() {
        for kind in [PermissionKind::Geolocation, PermissionKind::Camera, PermissionKind::Microphone] {
            assert_eq!(permission_answer(kind), PermissionResponse::Deny, "{kind}");
        }
        // The catalog itself arrives as a download.
        assert_eq!(permission_answer(PermissionKind::AutomaticDownloads), PermissionResponse::Default);
    }

    #[test]
    fn the_size_limit_is_32_mib() {
        assert!(size_ok(0));
        assert!(size_ok(32 * 1024 * 1024));
        assert!(!size_ok(32 * 1024 * 1024 + 1));
    }

    #[test]
    fn the_script_is_bound_to_the_exact_origin_and_path() -> TestResult {
        let script = init_script(&url("https://hydralinks.example.com:443/a%22b/games.json?x=1")?)?;
        assert!(script.contains(r#"var ORIGIN = "https://hydralinks.example.com";"#));
        assert!(script.contains(r#"var PATH = "/a%22b/games.json";"#), "path only, quotes stay encoded");
        assert!(script.contains(r#"document.title = "vanta-deck:waits-for-user";"#));
        assert!(!script.contains("__"), "every placeholder is filled in");
        Ok(())
    }

    #[test]
    fn a_downloaded_catalog_is_read_only_within_the_limit() -> AppResult<()> {
        let dir = std::env::temp_dir().join(format!("vanta-browser-fetch-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("a.json");
        std::fs::write(&file, br#"{"downloads":[]}"#)?;
        assert_eq!(read_catalog(&file)?, br#"{"downloads":[]}"#);
        assert!(read_catalog(&dir).is_err(), "a folder is not a catalog");
        std::fs::write(dir.join("left.json"), b"x")?;
        clear_leftovers(&dir);
        let left = std::fs::read_dir(&dir)?.count();
        std::fs::remove_dir_all(&dir)?;
        assert_eq!(left, 0, "leftover files are cleared");
        Ok(())
    }

    /// The remote page must not reach a single command: no capability may
    /// name the verification windows or match every window.
    #[test]
    fn no_capability_reaches_the_verification_window() -> TestResult {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        let mut checked = 0;
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            let text = std::fs::read_to_string(&path)?;
            assert!(!text.contains("catalog-verify"), "{} names the verification window", path.display());
            let capability: serde_json::Value = serde_json::from_str(&text)?;
            assert!(capability.get("remote").is_none(), "{} grants a remote origin", path.display());
            for key in ["windows", "webviews"] {
                for label in capability.get(key).and_then(|v| v.as_array()).into_iter().flatten() {
                    let label = label.as_str().unwrap_or_default();
                    assert!(!label.contains('*') && !label.starts_with(LABEL_PREFIX), "{}: `{label}`", path.display());
                }
            }
            checked += 1;
        }
        assert!(checked >= 2, "main.json and tray-widget.json were read");
        Ok(())
    }
}
