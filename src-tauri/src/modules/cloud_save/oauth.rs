//! Google OAuth 2.0 for an installed app: loopback redirect + PKCE.
//!
//! # Interface
//! - [`Pkce::new`] / [`random_token`]: S256 verifier/challenge and the
//!   `state` value, from the OS CSPRNG.
//! - [`authorization_url`] builds the consent URL (`drive.file` +
//!   `userinfo.email`, `access_type=offline`, `prompt=consent`).
//! - [`wait_for_code`] serves `http://127.0.0.1:<port>` until a request
//!   with the right `state` arrives (wrong-state requests are answered with
//!   400 and ignored), the user denies, the flow is cancelled or it times out.
//! - [`GoogleAuth`] holds the token lifecycle: code exchange, cached access
//!   token with refresh (one refresh at a time), revoke. Tokens live only in
//!   Credential Manager and memory; nothing here logs or formats one, and no
//!   type holding a token implements `Debug`.
//! - A refresh rejected with `invalid_grant` deletes the stored tokens and
//!   returns [`AppError::AuthRequired`]. A build without a client cannot
//!   refresh at all ([`AppError::GoogleClientMissing`]) and deletes nothing:
//!   Credential Manager and the database are shared with the installed app.
//! - [`ClientCredentials::active`]: the user's own client when one is stored,
//!   else the one built into a release (Step 16.26). Only the own client is
//!   written to Credential Manager.

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;

use crate::core::clock::unix_now;
use crate::core::error::{AppError, AppResult};
use crate::core::secrets::{self, SecretKey};

pub const AUTH_HOST: &str = "accounts.google.com";
const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
const USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";
pub const SCOPE_DRIVE_FILE: &str = "https://www.googleapis.com/auth/drive.file";
const SCOPE_EMAIL: &str = "https://www.googleapis.com/auth/userinfo.email";
/// Refresh this long before the access token actually expires.
const EXPIRY_MARGIN_SECS: i64 = 120;
const MAX_REQUEST_BYTES: usize = 8 * 1024;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

/// `bytes` random bytes from the OS, base64url without padding.
pub fn random_token(bytes: usize) -> AppResult<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| AppError::Remote(format!("Rastgele sayı üretilemedi: {e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

pub fn challenge_for(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn new() -> AppResult<Self> {
        // 64 bytes → 86 characters (RFC 7636: 43–128).
        let verifier = random_token(64)?;
        Ok(Self { challenge: challenge_for(&verifier), verifier })
    }
}

/// Step 16.26: the release build's "Desktop app" client, from the
/// repository's Actions secrets at build time (`release.yml`); absent in dev
/// builds and forks. Google treats an installed app as a public client whose
/// secret cannot stay secret: PKCE and the loopback `state` protect the
/// grant, and `drive.file` reaches only files the app created. The values
/// are never logged and never reach the frontend.
const BUILT_IN_ID: Option<&str> = option_env!("VANTA_GOOGLE_CLIENT_ID");
const BUILT_IN_SECRET: Option<&str> = option_env!("VANTA_GOOGLE_CLIENT_SECRET");

/// A Google Cloud "Desktop app" client: the user's own or the built-in one.
#[derive(Clone)]
pub struct ClientCredentials {
    pub id: String,
    pub secret: String,
    /// The user's own client (kept in Credential Manager); false = built in.
    pub own: bool,
}

impl ClientCredentials {
    /// Trims and sanity-checks what the user pasted.
    pub fn parse(id: &str, secret: &str) -> AppResult<Self> {
        let id = id.trim();
        let secret = secret.trim();
        let id_ok = id.ends_with(".apps.googleusercontent.com")
            && id.len() <= 200
            && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'));
        if !id_ok {
            return Err(AppError::InvalidInput("Client ID '….apps.googleusercontent.com' ile bitmeli".into()));
        }
        if secret.is_empty() || secret.len() > 200 || secret.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(AppError::InvalidInput("Client Secret biçimi geçersiz".into()));
        }
        Ok(Self { id: id.to_owned(), secret: secret.to_owned(), own: true })
    }

    /// The user's own stored client.
    pub fn load() -> AppResult<Option<Self>> {
        match (secrets::get(SecretKey::GoogleClientId)?, secrets::get(SecretKey::GoogleClientSecret)?) {
            (Some(id), Some(secret)) => Ok(Some(Self { id, secret, own: true })),
            _ => Ok(None),
        }
    }

    /// The client built into this program, if any (a malformed one counts as none).
    pub fn built_in() -> Option<Self> {
        Self::from_build(BUILT_IN_ID, BUILT_IN_SECRET)
    }

    fn from_build(id: Option<&str>, secret: Option<&str>) -> Option<Self> {
        let (Some(id), Some(secret)) = (id, secret) else { return None };
        Self::parse(id, secret).ok().map(|client| Self { own: false, ..client })
    }

    /// The client to sign in and refresh with: the user's own first, so an
    /// existing connection keeps working, else the built-in one.
    pub fn active() -> AppResult<Option<Self>> {
        Ok(Self::load()?.or_else(Self::built_in))
    }

    /// Keeps the user's own client; the built-in one already lives in the program.
    pub fn store(&self) -> AppResult<()> {
        if !self.own {
            return Ok(());
        }
        secrets::set(SecretKey::GoogleClientId, &self.id)?;
        secrets::set(SecretKey::GoogleClientSecret, &self.secret)
    }
}

pub fn authorization_url(client_id: &str, redirect_uri: &str, challenge: &str, state: &str) -> AppResult<String> {
    let mut url = reqwest::Url::parse(AUTH_URL).map_err(|e| AppError::InvalidInput(e.to_string()))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", &format!("{SCOPE_DRIVE_FILE} {SCOPE_EMAIL}"))
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent");
    Ok(url.into())
}

/// What one loopback request meant.
#[derive(Debug, PartialEq, Eq)]
pub enum Callback {
    /// Not the redirect (favicon, probes…).
    Other,
    /// A redirect whose `state` is not ours: possible CSRF, ignored.
    WrongState,
    Code(String),
    Denied(String),
}

fn equal_constant_time(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Interprets the request line `GET /?code=…&state=… HTTP/1.1`.
pub fn parse_callback(request_line: &str, expected_state: &str) -> Callback {
    let mut parts = request_line.split(' ');
    let (Some("GET"), Some(target)) = (parts.next(), parts.next()) else { return Callback::Other };
    let Ok(url) = reqwest::Url::parse(&format!("http://127.0.0.1{target}")) else { return Callback::Other };
    if url.path() != "/" {
        return Callback::Other;
    }
    let mut code = None;
    let mut state = None;
    let mut error = None;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "code" => code = Some(value.into_owned()),
            "state" => state = Some(value.into_owned()),
            "error" => error = Some(value.into_owned()),
            _ => {}
        }
    }
    if code.is_none() && error.is_none() {
        return Callback::Other;
    }
    if !state.is_some_and(|s| equal_constant_time(&s, expected_state)) {
        return Callback::WrongState;
    }
    match (code, error) {
        (_, Some(error)) => Callback::Denied(error),
        (Some(code), None) if !code.is_empty() && code.len() <= 2048 => Callback::Code(code),
        _ => Callback::WrongState,
    }
}

const PAGE_DONE: &str = "<!doctype html><meta charset=utf-8><title>Vanta Deck</title><body style=\"font:15px system-ui;background:#09090b;color:#fafafa;display:grid;place-items:center;height:90vh\"><div><h1 style=\"font-size:20px\">Google Drive bağlandı</h1><p style=\"color:#a1a1aa\">Bu sekmeyi kapatıp Vanta Deck'e dönebilirsin.</p></div>";
const PAGE_DENIED: &str = "<!doctype html><meta charset=utf-8><title>Vanta Deck</title><body style=\"font:15px system-ui;background:#09090b;color:#fafafa;display:grid;place-items:center;height:90vh\"><div><h1 style=\"font-size:20px\">Bağlantı tamamlanmadı</h1><p style=\"color:#a1a1aa\">Vanta Deck'e dönüp yeniden deneyebilirsin.</p></div>";

async fn respond(stream: &mut tokio::net::TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn read_request_line(stream: &mut tokio::net::TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while !buf.windows(2).any(|w| w == b"\r\n") && buf.len() < MAX_REQUEST_BYTES {
        let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk)).await.ok()?.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8_lossy(&buf);
    text.split("\r\n").next().map(str::to_owned)
}

/// Serves the loopback redirect until the authorization code arrives.
pub async fn wait_for_code(listener: TcpListener, state: &str, cancel: &Notify, timeout: Duration) -> AppResult<String> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            () = cancel.notified() => return Err(AppError::Conflict("Bağlantı iptal edildi".into())),
            () = tokio::time::sleep_until(deadline) => {
                return Err(AppError::Remote("Google onayı zaman aşımına uğradı; yeniden dene".into()))
            }
        };
        let Ok((mut stream, _)) = accepted else { continue };
        let Some(line) = read_request_line(&mut stream).await else { continue };
        match parse_callback(&line, state) {
            Callback::Code(code) => {
                respond(&mut stream, "200 OK", PAGE_DONE).await;
                return Ok(code);
            }
            Callback::Denied(error) => {
                respond(&mut stream, "200 OK", PAGE_DENIED).await;
                let message = if error == "access_denied" { "Google erişimi reddedildi".to_owned() } else { format!("Google yetkilendirme hatası: {}", error.chars().take(60).collect::<String>()) };
                return Err(AppError::Remote(message));
            }
            Callback::WrongState => {
                tracing::warn!("ignored an OAuth redirect with an unexpected state");
                respond(&mut stream, "400 Bad Request", PAGE_DENIED).await;
            }
            Callback::Other => respond(&mut stream, "404 Not Found", "").await,
        }
    }
}

// ── Tokens ────────────────────────────────────────────────────────────────

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccessToken {
    token: String,
    expires_at: i64,
}

impl AccessToken {
    fn fresh(&self, now: i64) -> bool {
        self.expires_at - EXPIRY_MARGIN_SECS > now
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: i64,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    scope: String,
}

#[derive(Deserialize)]
struct TokenError {
    #[serde(default)]
    error: String,
}

/// What a successful code exchange produced (kept in memory only until stored).
pub struct Grant {
    access: AccessToken,
    refresh: String,
    pub scopes: Vec<String>,
}

impl Grant {
    pub fn access_token(&self) -> &str {
        &self.access.token
    }
}

/// Why the token server gave no token. One that is only busy (408, 429, 5xx)
/// is passing trouble, the same as no answer: `Http`, which `drive` retries.
pub(super) async fn token_error(response: reqwest::Response) -> AppError {
    let status = response.status();
    if (status.is_server_error() || matches!(status.as_u16(), 408 | 429))
        && let Err(busy) = response.error_for_status_ref()
    {
        return AppError::Http(busy.without_url());
    }
    let error: TokenError = response.json().await.unwrap_or(TokenError { error: String::new() });
    match error.error.as_str() {
        "invalid_grant" => AppError::AuthRequired,
        "invalid_client" | "unauthorized_client" => AppError::InvalidInput("Google bu Client ID / Secret çiftini kabul etmedi".into()),
        other => AppError::Remote(format!("Google token hatası ({status}) {}", other.chars().take(60).collect::<String>())),
    }
}

/// Cheap `Clone` handle; all clones share the cache.
#[derive(Clone)]
pub struct GoogleAuth {
    http: reqwest::Client,
    cached: std::sync::Arc<tokio::sync::Mutex<Option<AccessToken>>>,
}

impl GoogleAuth {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http, cached: std::sync::Arc::new(tokio::sync::Mutex::new(None)) }
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> AppResult<TokenResponse> {
        let response = self.http.post(TOKEN_URL).form(form).timeout(Duration::from_secs(30)).send().await?;
        if response.status().is_success() {
            return Ok(response.json().await?);
        }
        Err(token_error(response).await)
    }

    /// Exchanges the loopback code for tokens.
    pub async fn exchange(&self, client: &ClientCredentials, code: &str, verifier: &str, redirect_uri: &str) -> AppResult<Grant> {
        let response = self
            .token_request(&[
                ("code", code),
                ("client_id", &client.id),
                ("client_secret", &client.secret),
                ("redirect_uri", redirect_uri),
                ("grant_type", "authorization_code"),
                ("code_verifier", verifier),
            ])
            .await?;
        let refresh = response
            .refresh_token
            .ok_or_else(|| AppError::Remote("Google yenileme anahtarı vermedi; bağlantıyı yeniden dene".into()))?;
        Ok(Grant {
            access: AccessToken { token: response.access_token, expires_at: unix_now() + response.expires_in },
            refresh,
            scopes: response.scope.split(' ').map(str::to_owned).collect(),
        })
    }

    /// Persists a grant (Credential Manager) and caches its access token.
    pub async fn store(&self, client: ClientCredentials, grant: Grant) -> AppResult<()> {
        let access_json = serde_json::to_string(&grant.access).map_err(|e| AppError::Remote(e.to_string()))?;
        let Grant { access, refresh, .. } = grant;
        blocking(move || {
            client.store()?;
            secrets::set(SecretKey::GoogleRefreshToken, &refresh)?;
            secrets::set(SecretKey::GoogleAccessToken, &access_json)
        })
        .await?;
        *self.cached.lock().await = Some(access);
        Ok(())
    }

    /// A valid access token, refreshing it when needed. Concurrent callers
    /// wait for one refresh.
    pub async fn access_token(&self) -> AppResult<String> {
        let mut cached = self.cached.lock().await;
        let now = unix_now();
        if let Some(token) = cached.as_ref().filter(|t| t.fresh(now)) {
            return Ok(token.token.clone());
        }
        if cached.is_none() {
            let stored = blocking(|| secrets::get(SecretKey::GoogleAccessToken)).await?;
            if let Some(token) = stored.and_then(|json| serde_json::from_str::<AccessToken>(&json).ok()).filter(|t| t.fresh(now)) {
                let value = token.token.clone();
                *cached = Some(token);
                return Ok(value);
            }
        }
        let (client, refresh) = blocking(|| Ok((ClientCredentials::active()?, secrets::get(SecretKey::GoogleRefreshToken)?))).await?;
        let (client, refresh) = renewable(client, refresh)?;
        let response = self
            .token_request(&[
                ("client_id", &client.id),
                ("client_secret", &client.secret),
                ("refresh_token", &refresh),
                ("grant_type", "refresh_token"),
            ])
            .await;
        let response = match response {
            Ok(r) => r,
            Err(AppError::AuthRequired) => {
                *cached = None;
                blocking(forget_tokens).await?;
                return Err(AppError::AuthRequired);
            }
            Err(err) => return Err(err),
        };
        let token = AccessToken { token: response.access_token, expires_at: unix_now() + response.expires_in };
        let json = serde_json::to_string(&token).map_err(|e| AppError::Remote(e.to_string()))?;
        let rotated = response.refresh_token;
        blocking(move || {
            secrets::set(SecretKey::GoogleAccessToken, &json)?;
            if let Some(rotated) = rotated {
                secrets::set(SecretKey::GoogleRefreshToken, &rotated)?;
            }
            Ok(())
        })
        .await?;
        let value = token.token.clone();
        *cached = Some(token);
        Ok(value)
    }

    /// Drops the cached access token if it is `rejected` (the API said 401).
    pub async fn invalidate(&self, rejected: &str) {
        let mut cached = self.cached.lock().await;
        if cached.as_ref().is_some_and(|t| t.token == rejected) {
            *cached = None;
        }
        drop(cached);
        let _ = blocking(|| secrets::delete(SecretKey::GoogleAccessToken)).await;
    }

    pub async fn email(&self, access_token: &str) -> AppResult<String> {
        #[derive(Deserialize)]
        struct UserInfo {
            email: Option<String>,
        }
        let response = self.http.get(USERINFO_URL).bearer_auth(access_token).timeout(Duration::from_secs(20)).send().await?;
        if !response.status().is_success() {
            return Err(AppError::Remote(format!("Google hesap bilgisi alınamadı ({})", response.status())));
        }
        let info: UserInfo = response.json().await?;
        info.email.ok_or_else(|| AppError::Remote("Google e-posta adresini paylaşmadı".into()))
    }

    /// Revokes the grant at Google (best effort) and deletes the tokens.
    /// With `forget_client`, the client id/secret go too.
    pub async fn disconnect(&self, forget_client: bool) -> AppResult<()> {
        *self.cached.lock().await = None;
        let refresh = blocking(|| secrets::get(SecretKey::GoogleRefreshToken)).await?;
        if let Some(token) = refresh {
            let revoked = self.http.post(REVOKE_URL).form(&[("token", token.as_str())]).timeout(Duration::from_secs(15)).send().await;
            match revoked {
                Ok(r) if r.status().is_success() => tracing::info!("Google grant revoked"),
                Ok(r) => tracing::warn!(status = %r.status(), "Google revoke was not accepted"),
                Err(err) => tracing::warn!(error = %err.without_url(), "Google revoke failed"),
            }
        }
        blocking(move || {
            forget_tokens()?;
            if forget_client {
                secrets::delete(SecretKey::GoogleClientId)?;
                secrets::delete(SecretKey::GoogleClientSecret)?;
            }
            Ok(())
        })
        .await
    }
}

/// What a refresh needs. No client says something about this build and
/// nothing about the user's connection; no refresh token means it is gone.
fn renewable(client: Option<ClientCredentials>, refresh: Option<String>) -> AppResult<(ClientCredentials, String)> {
    let client = client.ok_or(AppError::GoogleClientMissing)?;
    Ok((client, refresh.ok_or(AppError::AuthRequired)?))
}

fn forget_tokens() -> AppResult<()> {
    secrets::delete(SecretKey::GoogleRefreshToken)?;
    secrets::delete(SecretKey::GoogleAccessToken)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s256_challenge_is_base64url_sha256_without_padding() {
        // Reference computed independently: base64.urlsafe_b64encode(sha256(v)).rstrip("=") in Python.
        assert_eq!(challenge_for("dBjftJeZ4CVP-mA2-JWNE0jXo2c1V8bOT2mIiPSOFUE"), "vzZBpdf-fwDhEX2wc6UzNqsFpyEXFn7BZqPYP-5QQo4");
    }

    #[test]
    fn verifiers_are_long_random_and_url_safe() -> AppResult<()> {
        let a = Pkce::new()?;
        let b = Pkce::new()?;
        assert_ne!(a.verifier, b.verifier);
        assert!((43..=128).contains(&a.verifier.len()));
        assert!(a.verifier.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_eq!(a.challenge, challenge_for(&a.verifier));
        Ok(())
    }

    #[test]
    fn the_consent_url_carries_pkce_state_and_offline_access() -> AppResult<()> {
        let url = authorization_url("abc.apps.googleusercontent.com", "http://127.0.0.1:5555", "CH", "ST")?;
        let parsed = reqwest::Url::parse(&url).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        assert_eq!(parsed.host_str(), Some(AUTH_HOST));
        let q: std::collections::HashMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["code_challenge"], "CH");
        assert_eq!(q["state"], "ST");
        assert_eq!(q["access_type"], "offline");
        assert_eq!(q["prompt"], "consent");
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:5555");
        assert_eq!(q["scope"], format!("{SCOPE_DRIVE_FILE} {SCOPE_EMAIL}"));
        Ok(())
    }

    #[test]
    fn callbacks_are_accepted_only_with_our_state() {
        assert_eq!(parse_callback("GET /?state=s1&code=4%2Fabc HTTP/1.1", "s1"), Callback::Code("4/abc".into()));
        assert_eq!(parse_callback("GET /?state=evil&code=abc HTTP/1.1", "s1"), Callback::WrongState);
        assert_eq!(parse_callback("GET /?code=abc HTTP/1.1", "s1"), Callback::WrongState);
        assert_eq!(parse_callback("GET /?state=s1&error=access_denied HTTP/1.1", "s1"), Callback::Denied("access_denied".into()));
        assert_eq!(parse_callback("GET /favicon.ico HTTP/1.1", "s1"), Callback::Other);
        assert_eq!(parse_callback("POST /?state=s1&code=abc HTTP/1.1", "s1"), Callback::Other);
        assert_eq!(parse_callback("garbage", "s1"), Callback::Other);
    }

    #[test]
    fn client_credentials_are_validated() {
        assert!(ClientCredentials::parse(" 123-abc.apps.googleusercontent.com ", " GOCSPX-secret ").is_ok());
        assert!(ClientCredentials::parse("123-abc.example.com", "s").is_err());
        assert!(ClientCredentials::parse("x y.apps.googleusercontent.com", "s").is_err());
        assert!(ClientCredentials::parse("123.apps.googleusercontent.com", "").is_err());
        assert!(ClientCredentials::parse("123.apps.googleusercontent.com", "has space").is_err());
    }

    #[test]
    fn the_built_in_client_is_used_only_when_whole_and_well_formed() {
        let id = Some("123-abc.apps.googleusercontent.com");
        let built = ClientCredentials::from_build(id, Some("GOCSPX-x"));
        assert!(built.as_ref().is_some_and(|c| !c.own && c.id == "123-abc.apps.googleusercontent.com"));
        // An unset or empty Actions secret builds a program without one.
        assert!(ClientCredentials::from_build(id, None).is_none());
        assert!(ClientCredentials::from_build(id, Some("")).is_none());
        assert!(ClientCredentials::from_build(Some(""), Some("GOCSPX-x")).is_none());
        assert!(ClientCredentials::from_build(Some("not-a-client"), Some("GOCSPX-x")).is_none());
        // What the user pastes is their own.
        assert!(ClientCredentials::parse("123.apps.googleusercontent.com", "s").is_ok_and(|c| c.own));
    }

    /// A local build without one took this for a lost sign-in and deleted the
    /// connection it shares with the installed app.
    #[test]
    fn a_build_without_a_client_does_not_call_the_connection_lost() -> AppResult<()> {
        let client = ClientCredentials::parse("123.apps.googleusercontent.com", "s")?;
        assert!(matches!(renewable(None, Some("r".into())), Err(AppError::GoogleClientMissing)));
        assert!(matches!(renewable(None, None), Err(AppError::GoogleClientMissing)));
        assert!(matches!(renewable(Some(client.clone()), None), Err(AppError::AuthRequired)));
        assert!(renewable(Some(client), Some("r".into())).is_ok_and(|(_, refresh)| refresh == "r"));
        Ok(())
    }

    async fn send(port: u16, request: &str) -> AppResult<String> {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
        stream.write_all(request.as_bytes()).await?;
        let mut reply = String::new();
        stream.read_to_string(&mut reply).await?;
        Ok(reply)
    }

    #[tokio::test]
    async fn the_loopback_server_ignores_forged_redirects_until_the_real_one() -> AppResult<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let cancel = Notify::new();
        let server = wait_for_code(listener, "good-state", &cancel, Duration::from_secs(10));
        let client = async {
            let forged = send(port, "GET /?state=bad&code=evil HTTP/1.1\r\nHost: x\r\n\r\n").await?;
            assert!(forged.starts_with("HTTP/1.1 400"));
            let favicon = send(port, "GET /favicon.ico HTTP/1.1\r\n\r\n").await?;
            assert!(favicon.starts_with("HTTP/1.1 404"));
            let real = send(port, "GET /?state=good-state&code=real HTTP/1.1\r\n\r\n").await?;
            assert!(real.starts_with("HTTP/1.1 200"));
            AppResult::Ok(())
        };
        let (code, sent) = tokio::join!(server, client);
        sent?;
        assert_eq!(code?, "real");
        Ok(())
    }

    #[tokio::test]
    async fn the_loopback_server_stops_on_cancel_and_timeout() -> AppResult<()> {
        let cancel = Notify::new();
        cancel.notify_one();
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        assert!(matches!(wait_for_code(listener, "s", &cancel, Duration::from_secs(10)).await, Err(AppError::Conflict(_))));
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let never = Notify::new();
        assert!(matches!(wait_for_code(listener, "s", &never, Duration::from_millis(50)).await, Err(AppError::Remote(_))));
        Ok(())
    }
}
