//! One consent at Google: from the page that opens in the browser to what its
//! tab says in the end.
//!
//! # Interface
//! - [`Consents`]: at most one consent at a time ([`Consents::begin`]); others
//!   see how far it is ([`ConnectPhase`]), cancel it, or ask for its address to
//!   open the page again. The address stays in Rust.
//! - [`connect`] serves `http://127.0.0.1:<port>` until a request with the
//!   right `state` brings the code, then does the steps of an [`Account`]: what
//!   Google still has to answer (`check` in [`receive`]), then what is written
//!   down here (`keep`). The browser's request stays open meanwhile and is
//!   answered with the outcome ([`Page`]), whatever it is: the tab never says
//!   "connected" before everything is stored.
//!   - The user has [`Limits::consent`] to decide, `check` has [`Limits::check`].
//!     A cancel ends either; `keep` runs to its end, so nothing is half stored.
//!   - Requests with another `state` get a 400, any others (a favicon) a 404,
//!     also during the exchange. The same redirect asked for again (a reload)
//!     waits for the same answer. A tab that was closed changes nothing.
//! - The coded failures of the flow; [`explained`] words what the token server
//!   and the network report.
//!
//! The pages are in the interface language, hold nothing from the request and
//! load nothing.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio::task::JoinSet;

use super::model::ConnectPhase;
use super::oauth::{Callback, Grant, parse_callback};
use crate::core::appearance::Locale;
use crate::core::error::{AppError, AppResult, ErrorCode};

/// A browser sends its headers at once; a connection it only keeps ready is
/// closed after this and opened anew.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the answer may take to leave; the app does not wait for a tab.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REQUEST_BYTES: usize = 16 * 1024;
/// Connections read at once, and tabs that wait for the outcome.
const MAX_CONNECTIONS: usize = 16;

// ── Failures ─────────────────────────────────────────────────────────────

fn remote(message: &str, code: ErrorCode) -> AppError {
    AppError::RemoteCoded { message: message.to_owned(), code }
}

const REFUSED: &str = "cloud.consentRefused";
const DRIVE_NOT_TICKED: &str = "cloud.driveNotTicked";

fn refused() -> AppError {
    remote("Google sayfasında izin verilmedi. Yeniden deneyebilirsin.", ErrorCode::new(REFUSED))
}

fn timed_out(limit: Duration) -> AppError {
    remote("Google sayfasındaki onay zamanında gelmedi. Yeniden dene.", ErrorCode::with("cloud.consentTimeout", "minutes", limit.as_secs() / 60))
}

fn unfinished() -> AppError {
    remote("Google bağlantıyı tamamlamadı. Biraz sonra yeniden dene.", ErrorCode::new("cloud.consentUnfinished"))
}

fn unreachable() -> AppError {
    remote("Google'a ulaşılamadı. İnternet bağlantını denetleyip yeniden dene.", ErrorCode::new("cloud.consentOffline"))
}

/// The user signed in but left the box for Drive empty.
pub fn drive_not_ticked() -> AppError {
    AppError::InvalidCoded {
        message: "Google'ın sayfasında Drive kutusu işaretlenmedi, bu yüzden bağlantı kurulamadı. Yeniden dene ve bu kez kutuyu işaretle.".into(),
        code: ErrorCode::new(DRIVE_NOT_TICKED),
    }
}

pub fn browser_not_opened() -> AppError {
    remote("Tarayıcı açılamadı. Windows'ta bir varsayılan tarayıcı seçili mi, bak ve yeniden dene.", ErrorCode::new("cloud.browserNotOpened"))
}

/// The account could not be written down on this PC.
fn not_stored(err: &AppError) -> AppError {
    tracing::warn!(error = %err, "the Google account could not be stored");
    remote("Bağlantı bu bilgisayara kaydedilemedi. Yeniden dene.", ErrorCode::new("cloud.consentNotStored"))
}

/// While connecting, what the network or Google's servers report means one of
/// two things to the user; only whoever pasted a client of their `own` can do
/// something about a client that Google rejects. What has a code is worded
/// already. The rest goes to the log; no such error holds a token.
pub fn explained(err: AppError, own: bool) -> AppError {
    if err.code().is_some() {
        return err;
    }
    match err {
        AppError::Cancelled => err,
        AppError::InvalidInput(message) if own => AppError::InvalidCoded { message, code: ErrorCode::new("cloud.clientRejected") },
        AppError::Http(err) => {
            let err = err.without_url();
            tracing::warn!(error = %err, "Google could not be asked while connecting");
            if err.is_timeout() || err.is_connect() || err.is_request() { unreachable() } else { unfinished() }
        }
        other => {
            tracing::warn!(error = %other, "Google did not finish the connection");
            unfinished()
        }
    }
}

// ── The one open consent ─────────────────────────────────────────────────

enum Step {
    /// The browser is being opened.
    Opening,
    /// An answer to Google's page at this address is awaited.
    Waiting(String),
    /// The answer came: Google is asked the rest, then it is stored.
    Finishing,
}

struct Open {
    cancel: Arc<Notify>,
    step: Step,
}

/// Cheap `Clone` handle; all clones share the one place.
#[derive(Clone, Default)]
pub struct Consents(Arc<Mutex<Option<Open>>>);

impl Consents {
    fn lock(&self) -> MutexGuard<'_, Option<Open>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the place until the returned [`Consent`] is dropped.
    pub fn begin(&self) -> AppResult<Consent> {
        let mut place = self.lock();
        if place.is_some() {
            return Err(AppError::ConflictCoded { message: "Google onayı zaten bekleniyor".into(), code: ErrorCode::new("cloud.consentOpen") });
        }
        let cancel = Arc::new(Notify::new());
        *place = Some(Open { cancel: cancel.clone(), step: Step::Opening });
        Ok(Consent { place: self.clone(), cancel })
    }

    /// `None`: no consent is open.
    pub fn phase(&self) -> Option<ConnectPhase> {
        self.lock().as_ref().map(|open| match open.step {
            Step::Opening => ConnectPhase::Opening,
            Step::Waiting(_) => ConnectPhase::Waiting,
            Step::Finishing => ConnectPhase::Finishing,
        })
    }

    /// Nothing when none is open.
    pub fn cancel(&self) {
        if let Some(open) = self.lock().as_ref() {
            open.cancel.notify_one();
        }
    }

    /// Google's page of the consent that waits, for a tab that was closed. Not
    /// once the answer came: the same page could not answer again.
    pub fn address(&self) -> AppResult<String> {
        match self.lock().as_ref() {
            Some(Open { step: Step::Waiting(address), .. }) => Ok(address.clone()),
            _ => Err(AppError::ConflictCoded {
                message: "Şu an beklenen bir Google onayı yok".into(),
                code: ErrorCode::new("cloud.consentNotWaiting"),
            }),
        }
    }
}

/// The open consent; its place is free again when this is dropped.
pub struct Consent {
    place: Consents,
    cancel: Arc<Notify>,
}

impl Consent {
    /// An answer to Google's page at `address` is awaited from here on.
    pub fn waits_at(&self, address: String) {
        self.go_to(Step::Waiting(address));
    }

    fn go_to(&self, step: Step) {
        if let Some(open) = self.place.lock().as_mut() {
            open.step = step;
        }
    }
}

impl Drop for Consent {
    fn drop(&mut self) {
        *self.place.lock() = None;
    }
}

// ── What the tab says ────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Connected,
    DriveNotTicked,
    Refused,
    /// Cancelled in the app, out of time, no answer from Google…
    Unfinished,
}

impl Page {
    fn of<T>(outcome: &AppResult<T>) -> Self {
        let Err(err) = outcome else { return Self::Connected };
        match err.code() {
            Some(coded) if coded.code == DRIVE_NOT_TICKED => Self::DriveNotTicked,
            Some(coded) if coded.code == REFUSED => Self::Refused,
            _ => Self::Unfinished,
        }
    }

    fn text(self, locale: Locale) -> (&'static str, &'static str) {
        match (self, locale) {
            (Self::Connected, Locale::Tr) => ("Google Drive bağlandı", "Bu sekmeyi kapatıp Vanta Deck'e dönebilirsin."),
            (Self::Connected, Locale::En) => ("Google Drive is connected", "You can close this tab and go back to Vanta Deck."),
            (Self::DriveNotTicked, Locale::Tr) => (
                "Drive kutusu işaretlenmedi",
                "Bu izin olmadan kayıtların Drive'ına kopyalanamaz. Bu sekmeyi kapatıp Vanta Deck'e dön, yeniden dene ve bu kez kutuyu işaretle.",
            ),
            (Self::DriveNotTicked, Locale::En) => (
                "The Drive box was not ticked",
                "Without it your saves can't be copied to your Drive. Close this tab, go back to Vanta Deck, try again and tick the box this time.",
            ),
            (Self::Refused, Locale::Tr) => ("İzin verilmedi", "Bağlantı kurulmadı. Bu sekmeyi kapatabilirsin; istersen Vanta Deck'te yeniden dene."),
            (Self::Refused, Locale::En) => ("Permission was not given", "Nothing was connected. You can close this tab and, if you like, try again in Vanta Deck."),
            (Self::Unfinished, Locale::Tr) => ("Bağlantı tamamlanmadı", "Bu sekmeyi kapatabilirsin; istersen Vanta Deck'te yeniden dene."),
            (Self::Unfinished, Locale::En) => ("The connection was not finished", "You can close this tab and, if you like, try again in Vanta Deck."),
        }
    }

    fn html(self, locale: Locale) -> String {
        let (title, text) = self.text(locale);
        let lang = locale.tag();
        format!(
            "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
             <title>Vanta Deck</title><link rel=\"icon\" href=\"data:,\"><style>\
             :root{{color-scheme:light dark}}\
             body{{margin:0;min-height:100vh;display:grid;place-items:center;font:15px/1.6 system-ui,sans-serif;background:#fafafa;color:#18181b}}\
             main{{max-width:28rem;padding:1.5rem}}h1{{margin:0;font-size:20px}}p{{margin:.5rem 0 0;color:#52525b}}\
             @media (prefers-color-scheme:dark){{body{{background:#09090b;color:#fafafa}}p{{color:#a1a1aa}}}}\
             </style></head><body><main><h1>{title}</h1><p>{text}</p></main></body></html>"
        )
    }
}

async fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src data:\r\nReferrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let send = async {
        // A tab that is gone is no failure.
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
    };
    let _ = tokio::time::timeout(ANSWER_TIMEOUT, send).await;
}

/// The request line of what comes through `stream`. The headers are read to
/// their end: closing a connection with some of them unread resets it, and the
/// browser would show an error page in place of the answer.
async fn read_request(mut stream: TcpStream) -> Option<(TcpStream, String)> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    let reading = async {
        while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < MAX_REQUEST_BYTES {
            let n = stream.read(&mut chunk).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        Some(())
    };
    tokio::time::timeout(REQUEST_TIMEOUT, reading).await.ok()??;
    let text = String::from_utf8_lossy(&buf);
    let line = text.split_once("\r\n")?.0.to_owned();
    Some((stream, line))
}

// ── The loopback server ──────────────────────────────────────────────────

pub struct Limits {
    /// From the page that opened to the user's answer.
    pub consent: Duration,
    /// For everything Google is asked after it.
    pub check: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { consent: Duration::from_secs(5 * 60), check: Duration::from_secs(60) }
    }
}

struct Loopback<'a, L> {
    listener: TcpListener,
    state: &'a str,
    locale: &'a L,
    reading: JoinSet<Option<(TcpStream, String)>>,
    /// The tab with Google's answer, and its reloads: they wait for the outcome.
    tabs: Vec<TcpStream>,
}

impl<L: Fn() -> Locale> Loopback<'_, L> {
    /// The next answer from Google: the code, or why there is none. Its tab is
    /// kept waiting; whatever else asks is answered here.
    async fn next(&mut self) -> Result<String, String> {
        loop {
            let read = tokio::select! {
                accepted = self.listener.accept(), if self.reading.len() < MAX_CONNECTIONS => {
                    match accepted {
                        Ok((stream, _)) => { self.reading.spawn(read_request(stream)); }
                        Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                    }
                    continue;
                }
                Some(read) = self.reading.join_next() => read,
            };
            let Ok(Some((mut stream, line))) = read else { continue };
            let answer = match parse_callback(&line, self.state) {
                Callback::Code(code) => Ok(code),
                Callback::Denied(error) => Err(error),
                Callback::WrongState => {
                    tracing::warn!("ignored an OAuth redirect with an unexpected state");
                    respond(&mut stream, "400 Bad Request", &Page::Unfinished.html((self.locale)())).await;
                    continue;
                }
                Callback::Other => {
                    respond(&mut stream, "404 Not Found", "").await;
                    continue;
                }
            };
            if self.tabs.len() == MAX_CONNECTIONS {
                self.tabs.remove(0);
            }
            self.tabs.push(stream);
            return answer;
        }
    }

    async fn code(&mut self, cancel: &Notify, limit: Duration) -> AppResult<String> {
        tokio::select! {
            biased;
            () = cancel.notified() => Err(AppError::Cancelled),
            () = tokio::time::sleep(limit) => Err(timed_out(limit)),
            answer = self.next() => answer.map_err(|error| {
                let error: String = error.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(60).collect();
                tracing::warn!(%error, "Google gave no authorization code");
                if error == "access_denied" { refused() } else { unfinished() }
            }),
        }
    }

    /// Does `work` while the browser's other requests are still served.
    async fn during<T>(&mut self, work: impl Future<Output = T>) -> T {
        tokio::pin!(work);
        loop {
            tokio::select! {
                biased;
                done = &mut work => return done,
                // The code is known; a reload only waits for the same outcome.
                _ = self.next() => {}
            }
        }
    }

    async fn answer(mut self, page: Page) {
        let body = page.html((self.locale)());
        for tab in &mut self.tabs {
            respond(tab, "200 OK", &body).await;
        }
    }
}

/// What a connection asks of Google and writes down here (the real one is in
/// `service`, the tests have their own).
pub trait Account {
    /// The user's own client: they can do something when Google rejects it.
    fn own_client(&self) -> bool;
    fn exchange(&self, code: &str) -> impl Future<Output = AppResult<Grant>> + Send;
    fn email(&self, access_token: &str) -> impl Future<Output = AppResult<String>> + Send;
    fn store(&self, grant: Grant, email: String) -> impl Future<Output = AppResult<()>> + Send;
}

/// See the module's interface. The tab hears the outcome of all of this: a
/// step that is done after it could fail behind a tab that says "connected".
pub async fn connect(
    listener: TcpListener,
    state: &str,
    consent: &Consent,
    limits: Limits,
    locale: impl Fn() -> Locale,
    account: &impl Account,
) -> AppResult<()> {
    let own = account.own_client();
    let check = |code: String| async move {
        let grant = account.exchange(&code).await.map_err(|err| explained(err, own))?;
        grant.require_drive()?;
        let email = account.email(grant.access_token()).await.map_err(|err| explained(err, own))?;
        Ok((grant, email))
    };
    let keep = |(grant, email): (Grant, String)| async move { account.store(grant, email).await.map_err(|err| not_stored(&err)) };
    receive(listener, state, consent, limits, locale, check, keep).await
}

/// Waits for the code, does `check` and `keep`, then answers the tab.
async fn receive<G, T, C, K>(
    listener: TcpListener,
    state: &str,
    consent: &Consent,
    limits: Limits,
    locale: impl Fn() -> Locale,
    check: impl FnOnce(String) -> C,
    keep: impl FnOnce(G) -> K,
) -> AppResult<T>
where
    C: Future<Output = AppResult<G>>,
    K: Future<Output = AppResult<T>>,
{
    let mut loopback = Loopback { listener, state, locale: &locale, reading: JoinSet::new(), tabs: Vec::new() };
    let outcome = async {
        let code = loopback.code(&consent.cancel, limits.consent).await?;
        consent.go_to(Step::Finishing);
        let checking = async {
            tokio::select! {
                biased;
                () = consent.cancel.notified() => Err(AppError::Cancelled),
                checked = tokio::time::timeout(limits.check, check(code)) => checked.unwrap_or_else(|_| Err(unfinished())),
            }
        };
        let checked = loopback.during(checking).await?;
        loopback.during(keep(checked)).await
    }
    .await;
    loopback.answer(Page::of(&outcome)).await;
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::oneshot;

    const LIMITS: Limits = Limits { consent: Duration::from_secs(10), check: Duration::from_secs(10) };
    const REAL: &str = "GET /?state=good-state&code=real HTTP/1.1\r\nHost: x\r\n\r\n";

    async fn open(port: u16, request: &str) -> AppResult<TcpStream> {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;
        stream.write_all(request.as_bytes()).await?;
        Ok(stream)
    }

    async fn reply(mut stream: TcpStream) -> AppResult<String> {
        let mut reply = String::new();
        stream.read_to_string(&mut reply).await?;
        Ok(reply)
    }

    async fn send(port: u16, request: &str) -> AppResult<String> {
        reply(open(port, request).await?).await
    }

    async fn listen() -> AppResult<(TcpListener, u16)> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        Ok((listener, port))
    }

    /// An account at a Google that grants `scope`, or cannot be stored.
    struct Fake {
        own: bool,
        scope: &'static str,
        rejects: bool,
        full_disk: bool,
        stored: Mutex<Option<String>>,
    }

    const EMAIL_ONLY: &str = "openid https://www.googleapis.com/auth/userinfo.email";
    const WITH_DRIVE: &str = "openid https://www.googleapis.com/auth/userinfo.email https://www.googleapis.com/auth/drive.file";

    impl Default for Fake {
        fn default() -> Self {
            Self { own: false, scope: WITH_DRIVE, rejects: false, full_disk: false, stored: Mutex::new(None) }
        }
    }

    impl Account for Fake {
        fn own_client(&self) -> bool {
            self.own
        }
        async fn exchange(&self, _code: &str) -> AppResult<Grant> {
            if self.rejects { Err(AppError::InvalidInput("Client ID / Secret".into())) } else { Ok(Grant::of_scope(self.scope)) }
        }
        async fn email(&self, _access_token: &str) -> AppResult<String> {
            Ok("oyuncu@example.com".into())
        }
        async fn store(&self, _grant: Grant, email: String) -> AppResult<()> {
            if self.full_disk {
                return Err(AppError::NotFound("disk".into()));
            }
            *self.stored.lock().unwrap_or_else(PoisonError::into_inner) = Some(email);
            Ok(())
        }
    }

    /// What the app and the tab get for `account`.
    async fn connected(account: &Fake) -> AppResult<(AppResult<()>, String)> {
        let (listener, port) = listen().await?;
        let consent = Consents::default().begin()?;
        let server = connect(listener, "good-state", &consent, LIMITS, || Locale::Tr, account);
        let (outcome, page) = tokio::join!(server, send(port, REAL));
        Ok((outcome, page?))
    }

    #[tokio::test]
    async fn the_tab_hears_the_outcome_of_the_drive_check_and_the_storing() -> AppResult<()> {
        let stored = |account: &Fake| account.stored.lock().unwrap_or_else(PoisonError::into_inner).clone();

        let account = Fake::default();
        let (outcome, page) = connected(&account).await?;
        outcome?;
        assert!(page.contains("Google Drive bağlandı"), "{page}");
        assert_eq!(stored(&account).as_deref(), Some("oyuncu@example.com"));

        let account = Fake { scope: EMAIL_ONLY, ..Fake::default() };
        let (outcome, page) = connected(&account).await?;
        assert!(is_code(&outcome, "cloud.driveNotTicked"));
        assert!(page.contains("Drive kutusu işaretlenmedi") && !page.contains("bağlandı"), "{page}");
        assert_eq!(stored(&account), None);

        let account = Fake { full_disk: true, ..Fake::default() };
        let (outcome, page) = connected(&account).await?;
        assert!(is_code(&outcome, "cloud.consentNotStored"));
        assert!(page.contains("Bağlantı tamamlanmadı"), "{page}");
        Ok(())
    }

    #[tokio::test]
    async fn only_the_owner_of_a_client_hears_that_google_rejected_it() -> AppResult<()> {
        for (own, code) in [(false, "cloud.consentUnfinished"), (true, "cloud.clientRejected")] {
            let (outcome, page) = connected(&Fake { own, rejects: true, ..Fake::default() }).await?;
            assert!(is_code(&outcome, code), "{own}");
            assert!(page.contains("Bağlantı tamamlanmadı") && !page.contains("Client"), "{page}");
        }
        Ok(())
    }

    async fn kept(code: String) -> AppResult<String> {
        Ok(code)
    }

    fn is_code<T>(outcome: &AppResult<T>, code: &str) -> bool {
        outcome.as_ref().err().and_then(AppError::code).is_some_and(|c| c.code == code)
    }

    #[tokio::test]
    async fn the_tab_says_connected_only_when_everything_is_stored() -> AppResult<()> {
        let (listener, port) = listen().await?;
        let consent = Consents::default().begin()?;
        let (stored, storing) = oneshot::channel::<()>();
        let keep = |code: String| async move {
            let _ = storing.await;
            Ok(code)
        };
        let server = receive(listener, "good-state", &consent, LIMITS, || Locale::En, kept, keep);
        let browser = async {
            let forged = send(port, "GET /?state=bad&code=evil HTTP/1.1\r\nHost: x\r\n\r\n").await?;
            assert!(forged.starts_with("HTTP/1.1 400") && !forged.contains("evil"), "{forged}");
            assert!(send(port, "GET /favicon.ico HTTP/1.1\r\n\r\n").await?.starts_with("HTTP/1.1 404"));
            let mut tab = open(port, REAL).await?;
            let mut byte = [0u8; 1];
            let early = tokio::time::timeout(Duration::from_millis(150), tab.read(&mut byte)).await;
            assert!(early.is_err(), "nothing is said before it is stored");
            let _ = stored.send(());
            let page = reply(tab).await?;
            assert!(page.starts_with("HTTP/1.1 200") && page.contains("lang=\"en\"") && page.contains("Google Drive is connected"), "{page}");
            AppResult::Ok(())
        };
        let (code, browsed) = tokio::join!(server, browser);
        browsed?;
        assert_eq!(code?, "real");
        Ok(())
    }

    #[tokio::test]
    async fn an_unticked_drive_box_is_said_in_the_tab_and_nothing_is_stored() -> AppResult<()> {
        let (listener, port) = listen().await?;
        let consent = Consents::default().begin()?;
        let check = |_: String| async { Err::<(), _>(drive_not_ticked()) };
        let keep = |()| async { Err::<(), _>(AppError::NotFound("must not be stored".into())) };
        let server = receive(listener, "good-state", &consent, LIMITS, || Locale::Tr, check, keep);
        let (outcome, page) = tokio::join!(server, send(port, REAL));
        let page = page?;
        assert!(is_code(&outcome, "cloud.driveNotTicked"));
        assert!(page.contains("lang=\"tr\"") && page.contains("Drive kutusu işaretlenmedi") && !page.contains("bağlandı"), "{page}");
        Ok(())
    }

    #[tokio::test]
    async fn a_refusal_and_another_error_of_google_get_their_own_page() -> AppResult<()> {
        for (error, code, title) in [("access_denied", "cloud.consentRefused", "İzin verilmedi"), ("server_error", "cloud.consentUnfinished", "Bağlantı tamamlanmadı")] {
            let (listener, port) = listen().await?;
            let consent = Consents::default().begin()?;
            let server = receive(listener, "good-state", &consent, LIMITS, || Locale::Tr, kept, kept);
            let request = format!("GET /?state=good-state&error={error} HTTP/1.1\r\n\r\n");
            let (outcome, page) = tokio::join!(server, send(port, &request));
            let page = page?;
            assert!(is_code(&outcome, code), "{error}");
            assert!(page.contains(title) && !page.contains(error), "{page}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_closed_tab_does_not_stop_the_connection() -> AppResult<()> {
        let (listener, port) = listen().await?;
        let consent = Consents::default().begin()?;
        let (closed, gone) = oneshot::channel::<()>();
        let check = |code: String| async move {
            let _ = gone.await;
            Ok(code)
        };
        let server = receive(listener, "good-state", &consent, LIMITS, || Locale::En, check, kept);
        let browser = async {
            drop(open(port, REAL).await?);
            tokio::time::sleep(Duration::from_millis(50)).await;
            let _ = closed.send(());
            AppResult::Ok(())
        };
        let (code, browsed) = tokio::join!(server, browser);
        browsed?;
        assert_eq!(code?, "real");
        Ok(())
    }

    #[tokio::test]
    async fn a_cancel_during_the_exchange_ends_it_and_still_answers_the_tab() -> AppResult<()> {
        let (listener, port) = listen().await?;
        let consents = Consents::default();
        let consent = consents.begin()?;
        let check = |_: String| {
            consents.cancel();
            std::future::pending::<AppResult<()>>()
        };
        let server = receive(listener, "good-state", &consent, LIMITS, || Locale::En, check, |()| async { Ok(()) });
        let (outcome, page) = tokio::join!(server, send(port, REAL));
        assert!(matches!(outcome, Err(AppError::Cancelled)));
        assert!(page?.contains("The connection was not finished"));
        Ok(())
    }

    #[tokio::test]
    async fn a_favicon_a_silent_connection_and_a_reload_do_not_disturb_the_exchange() -> AppResult<()> {
        let (listener, port) = listen().await?;
        let consent = Consents::default().begin()?;
        let (answered, google) = oneshot::channel::<()>();
        let check = |code: String| async move {
            let _ = google.await;
            Ok(code)
        };
        let server = receive(listener, "good-state", &consent, LIMITS, || Locale::En, check, kept);
        let browser = async {
            // What a browser opens ahead of need.
            let silent = TcpStream::connect(("127.0.0.1", port)).await?;
            let tab = open(port, REAL).await?;
            assert!(send(port, "GET /favicon.ico HTTP/1.1\r\n\r\n").await?.starts_with("HTTP/1.1 404"));
            let reload = open(port, REAL).await?;
            assert!(send(port, "GET /?state=bad&code=evil HTTP/1.1\r\n\r\n").await?.starts_with("HTTP/1.1 400"));
            tokio::time::sleep(Duration::from_millis(50)).await;
            let _ = answered.send(());
            let (tab, reload) = (reply(tab).await?, reply(reload).await?);
            assert!(tab.contains("Google Drive is connected") && tab == reload, "{tab}\n{reload}");
            drop(silent);
            AppResult::Ok(())
        };
        let (code, browsed) = tokio::join!(server, browser);
        browsed?;
        assert_eq!(code?, "real");
        Ok(())
    }

    #[tokio::test]
    async fn waiting_ends_with_a_cancel_or_when_the_time_is_up() -> AppResult<()> {
        let (listener, _) = listen().await?;
        let consents = Consents::default();
        let consent = consents.begin()?;
        consents.cancel();
        let outcome = receive(listener, "s", &consent, LIMITS, || Locale::En, kept, kept).await;
        assert!(matches!(outcome, Err(AppError::Cancelled)), "no failure to tell");
        drop(consent);

        let (listener, _) = listen().await?;
        let consent = consents.begin()?;
        let short = Limits { consent: Duration::from_millis(50), ..LIMITS };
        let outcome = receive(listener, "s", &consent, short, || Locale::En, kept, kept).await;
        assert!(is_code(&outcome, "cloud.consentTimeout"));
        assert_eq!(Limits::default().consent, Duration::from_secs(300));
        Ok(())
    }

    #[tokio::test]
    async fn an_exchange_without_an_end_is_given_up_and_the_tab_hears_of_it() -> AppResult<()> {
        let (listener, port) = listen().await?;
        let consent = Consents::default().begin()?;
        let short = Limits { check: Duration::from_millis(50), ..LIMITS };
        let check = |_: String| std::future::pending::<AppResult<()>>();
        let server = receive(listener, "good-state", &consent, short, || Locale::En, check, |()| async { Ok(()) });
        let (outcome, page) = tokio::join!(server, send(port, REAL));
        assert!(is_code(&outcome, "cloud.consentUnfinished"));
        assert!(page?.contains("The connection was not finished"));
        Ok(())
    }

    #[tokio::test]
    async fn the_page_opens_again_only_while_its_answer_is_awaited() -> AppResult<()> {
        let consents = Consents::default();
        assert!(is_code(&consents.address(), "cloud.consentNotWaiting") && consents.phase().is_none());
        let consent = consents.begin()?;
        assert!(is_code(&consents.address(), "cloud.consentNotWaiting"), "the page is not open yet");
        assert_eq!(consents.phase(), Some(ConnectPhase::Opening));
        assert!(is_code(&consents.begin().map(|_| ()), "cloud.consentOpen"));
        consent.waits_at("https://accounts.google.com/x".into());
        assert_eq!(consents.address()?, "https://accounts.google.com/x");
        assert_eq!(consents.address()?, "https://accounts.google.com/x", "as often as it is asked for");
        assert_eq!(consents.phase(), Some(ConnectPhase::Waiting));

        let (listener, port) = listen().await?;
        let check = |code: String| {
            let (address, phase) = (consents.address(), consents.phase());
            async move {
                assert!(address.is_err() && phase == Some(ConnectPhase::Finishing), "the answer came");
                Ok(code)
            }
        };
        let server = receive(listener, "good-state", &consent, LIMITS, || Locale::En, check, kept);
        let (outcome, page) = tokio::join!(server, send(port, REAL));
        page?;
        outcome?;
        drop(consent);
        assert_eq!(consents.phase(), None);
        assert!(is_code(&consents.address(), "cloud.consentNotWaiting"));
        assert!(consents.begin().is_ok(), "the next one may begin");
        Ok(())
    }

    #[test]
    fn every_page_is_whole_in_both_languages_and_loads_nothing() {
        for page in [Page::Connected, Page::DriveNotTicked, Page::Refused, Page::Unfinished] {
            for (locale, lang) in [(Locale::Tr, "<html lang=\"tr\">"), (Locale::En, "<html lang=\"en\">")] {
                let html = page.html(locale);
                assert!(html.contains(lang) && html.contains("prefers-color-scheme:dark"), "{html}");
                assert!(!html.contains("http") && !html.contains("<script"), "{html}");
            }
            assert_ne!(page.text(Locale::Tr), page.text(Locale::En));
        }
    }

    #[test]
    fn what_google_reports_is_told_in_plain_words() {
        for err in [AppError::Remote("Google token hatası (400) x".into()), AppError::AuthRequired, AppError::NotFound("x".into())] {
            assert!(is_code(&Err::<(), _>(explained(err, false)), "cloud.consentUnfinished"));
        }
        assert!(is_code(&Err::<(), _>(explained(drive_not_ticked(), false)), DRIVE_NOT_TICKED), "already said");
        assert!(matches!(explained(AppError::Cancelled, false), AppError::Cancelled));
    }
}
