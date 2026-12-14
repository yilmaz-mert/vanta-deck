//! Fetching user-supplied `https` addresses without being turned against the
//! user's own network (SSRF).
//!
//! # Interface
//! - [`client`] — a `reqwest` client that only speaks `https`, only connects
//!   to public addresses (checked on every DNS answer, so redirects and
//!   rebinding are covered) and follows at most [`MAX_REDIRECTS`] redirects.
//! - [`fetch`] — one conditional GET with a hard body-size limit.
//! - [`parse_https_url`] — the address check, usable before any request
//!   (rejects IP literals that are not public).
//!
//! - [`Origin`] + [`origin_client`] + [`fetch_origin`] — the one exception:
//!   a service the user runs themselves (a Torznab indexer, usually on this
//!   computer or the LAN). Only that one origin is reached, redirects are
//!   never followed, and plain `http` is allowed only to local addresses.
//!
//! The system proxy is ignored: a proxy resolves names itself, which would
//! bypass the address check.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;
use reqwest::{StatusCode, Url, header};

use super::error::{AppError, AppResult};

pub const MAX_REDIRECTS: usize = 5;

/// `true` for an address that is reachable from the open internet.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || a == 0
        || (a == 100 && (64..128).contains(&b)) // CGNAT 100.64/10
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
        || (a == 198 && (b == 18 || b == 19)) // benchmarking
        || a >= 240) // reserved
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = embedded_v4(ip) {
        return is_public_v4(v4);
    }
    let first = ip.segments()[0];
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || first & 0xfe00 == 0xfc00 // unique local
        || first & 0xffc0 == 0xfe80 // link local
        || first & 0xffc0 == 0xfec0 // deprecated site local
        || (first == 0x64 && ip.segments()[1] == 0xff9b) // NAT64 can reach IPv4 internals
        || first == 0x100 && ip.segments()[..4] == [0x100, 0, 0, 0] // discard-only 100::/64
        || first == 0x2001 && ip.segments()[1] == 0x0db8) // documentation
}

/// This computer or its local network: loopback, private (RFC 1918),
/// link-local or unique-local.
pub fn is_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_local_ip(IpAddr::V4(v4)),
            None => {
                let first = v6.segments()[0];
                v6.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
            }
        },
    }
}

/// The IPv4 address an IPv6 one carries (mapped `::ffff:a.b.c.d`, compatible
/// `::a.b.c.d`, 6to4 `2002:ab:cd::`, Teredo `2001::/32`), so it gets the same
/// verdict as that IPv4 address.
fn embedded_v4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    let s = ip.segments();
    let v4 = |hi: u16, lo: u16| Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return Some(mapped);
    }
    if s[..6] == [0; 6] && (s[6] != 0 || s[7] > 1) {
        return Some(v4(s[6], s[7])); // ::a.b.c.d (deprecated, still routed by some stacks)
    }
    if s[0] == 0x2002 {
        return Some(v4(s[1], s[2])); // 6to4
    }
    if s[0] == 0x2001 && s[1] == 0 {
        return Some(v4(!s[6], !s[7])); // Teredo stores the client address inverted
    }
    None
}

/// An `https` URL whose host is not a private IP literal.
pub fn parse_https_url(raw: &str) -> AppResult<Url> {
    let url = Url::parse(raw.trim()).map_err(|_| AppError::InvalidInput("Geçerli bir adres girin".into()))?;
    check_url(&url)?;
    Ok(url)
}

fn check_url(url: &Url) -> AppResult<()> {
    if url.scheme() != "https" {
        return Err(AppError::InvalidInput("Yalnızca https:// adresleri kabul edilir".into()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::InvalidInput("Adres kullanıcı bilgisi içeremez".into()));
    }
    let Some(host) = url.host_str() else {
        return Err(AppError::InvalidInput("Adreste sunucu adı yok".into()));
    };
    let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    match host.parse::<IpAddr>() {
        Ok(ip) if !is_public_ip(ip) => Err(not_public()),
        Ok(_) => Ok(()),
        Err(_) if host == "localhost" || host.ends_with(".localhost") => Err(not_public()),
        Err(_) => Ok(()),
    }
}

fn not_public() -> AppError {
    AppError::InvalidInput("Bu adres yerel ağa ya da özel bir adrese çıkıyor; yalnızca herkese açık siteler eklenebilir".into())
}

/// DNS that drops every address that is not public. A name with no public
/// address fails to resolve.
struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let found = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let public: Vec<SocketAddr> = found.filter(|a| is_public_ip(a.ip())).collect();
            if public.is_empty() {
                return Err(Box::<dyn std::error::Error + Send + Sync>::from("no public address"));
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

/// A client for fetching addresses the user typed in.
pub fn client(user_agent: &str) -> AppResult<reqwest::Client> {
    let redirects = Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        match check_url(attempt.url()) {
            Ok(()) => attempt.follow(),
            Err(err) => attempt.error(err.to_string()),
        }
    });
    build_client(user_agent, redirects)
}

/// Like [`client`], but a redirect may only stay on `host`: a search address
/// the user tied to one site cannot hand the request to another.
pub fn host_client(user_agent: &str, host: &str) -> AppResult<reqwest::Client> {
    let host = host.to_ascii_lowercase();
    let redirects = Policy::custom(move |attempt| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        if same_host_redirect(attempt.url(), &host) {
            attempt.follow()
        } else {
            attempt.error("redirect leaves the configured host")
        }
    });
    build_client(user_agent, redirects)
}

/// A redirect target that is public `https` and on exactly `host`.
fn same_host_redirect(url: &Url, host: &str) -> bool {
    check_url(url).is_ok() && url.host_str().is_some_and(|h| h.eq_ignore_ascii_case(host))
}

fn build_client(user_agent: &str, redirects: Policy) -> AppResult<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(user_agent)
        .https_only(true)
        .no_proxy()
        .dns_resolver(Arc::new(PublicOnly))
        .redirect(redirects)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(20))
        .build()?)
}

/// What a request returned.
#[derive(Debug)]
pub struct Fetched {
    /// `None`: the server said "not modified" (a validator was sent).
    pub body: Option<Vec<u8>>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// Cache validators of an earlier answer.
#[derive(Debug, Default, Clone)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// GET `url`; the body is read in chunks and refused past `max_bytes`.
pub async fn fetch(client: &reqwest::Client, url: &str, max_bytes: usize, validators: &Validators) -> AppResult<Fetched> {
    let url = parse_https_url(url)?;
    let mut request = client.get(url);
    if let Some(etag) = &validators.etag {
        request = request.header(header::IF_NONE_MATCH, etag);
    }
    if let Some(modified) = &validators.last_modified {
        request = request.header(header::IF_MODIFIED_SINCE, modified);
    }
    let mut response = request.send().await.map_err(network_error)?;
    let header_of = |name| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let etag = header_of(header::ETAG);
    let last_modified = header_of(header::LAST_MODIFIED);
    if response.status() == StatusCode::NOT_MODIFIED {
        return Ok(Fetched { body: None, etag, last_modified });
    }
    if !response.status().is_success() {
        return Err(AppError::Remote(format!("Sunucu {} yanıtı verdi", response.status().as_u16())));
    }
    let body = read_body(&mut response, max_bytes).await?;
    Ok(Fetched { body: Some(body), etag, last_modified })
}

/// The body in chunks, refused past `max_bytes`.
async fn read_body(response: &mut reqwest::Response, max_bytes: usize) -> AppResult<Vec<u8>> {
    if response.content_length().is_some_and(|len| len > max_bytes as u64) {
        return Err(too_big(max_bytes));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if body.len() + chunk.len() > max_bytes {
            return Err(too_big(max_bytes));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

// ── The user's own service ──────────────────────────────────────────────

/// One `scheme://host:port` the user configured for a service of their own.
/// `https` may point anywhere; plain `http` only to this computer or the
/// local network, so a key never crosses the internet in clear text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    https: bool,
    host: String,
    port: u16,
}

impl Origin {
    pub fn of(url: &Url) -> AppResult<Self> {
        let https = match url.scheme() {
            "https" => true,
            "http" => false,
            _ => return Err(AppError::InvalidInput("Adres http:// ya da https:// ile başlamalı".into())),
        };
        if !url.username().is_empty() || url.password().is_some() {
            return Err(AppError::InvalidInput("Adres kullanıcı bilgisi içeremez".into()));
        }
        let Some(host) = url.host_str() else {
            return Err(AppError::InvalidInput("Adreste sunucu adı yok".into()));
        };
        let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
        if !https && host.parse::<IpAddr>().is_ok_and(|ip| !is_local_ip(ip)) {
            return Err(not_local());
        }
        let port = url.port_or_known_default().ok_or_else(|| AppError::InvalidInput("Adreste port yok".into()))?;
        Ok(Self { https, host, port })
    }

    /// `url` points at this origin (same scheme, host and port).
    pub fn contains(&self, url: &Url) -> bool {
        Self::of(url).is_ok_and(|other| other == *self)
    }
}

fn not_local() -> AppError {
    AppError::InvalidInput(
        "http:// yalnızca bu bilgisayardaki ya da yerel ağdaki bir adres için kullanılabilir; internetteki bir sunucu için https:// kullanın"
            .into(),
    )
}

/// DNS for a plain-`http` origin: only local addresses are kept.
struct LocalOnly;

impl Resolve for LocalOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let found = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let local: Vec<SocketAddr> = found.filter(|a| is_local_ip(a.ip())).collect();
            if local.is_empty() {
                return Err(Box::<dyn std::error::Error + Send + Sync>::from("no local address"));
            }
            Ok(Box::new(local.into_iter()) as Addrs)
        })
    }
}

/// A client for one origin: never follows a redirect (the caller sees it).
pub fn origin_client(origin: &Origin, user_agent: &str, timeout: Duration) -> AppResult<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent(user_agent)
        .https_only(origin.https)
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(timeout);
    if !origin.https {
        builder = builder.dns_resolver(Arc::new(LocalOnly));
    }
    Ok(builder.build()?)
}

/// What the user's service answered.
#[derive(Debug, PartialEq, Eq)]
pub enum OriginAnswer {
    Body(Vec<u8>),
    /// A redirect, not followed: the raw `Location` (it may be a `magnet:`).
    Redirect(String),
}

/// GET `url`, which must be on `origin`. The address (it may carry a key)
/// never appears in an error.
pub async fn fetch_origin(client: &reqwest::Client, origin: &Origin, url: Url, max_bytes: usize) -> AppResult<OriginAnswer> {
    if !origin.contains(&url) {
        return Err(AppError::InvalidInput("Adres yapılandırılan sunucunun dışına çıkıyor".into()));
    }
    let mut response = client.get(url).send().await.map_err(network_error)?;
    let status = response.status();
    if status.is_redirection() {
        let location = response.headers().get(header::LOCATION).and_then(|v| v.to_str().ok());
        return location
            .map(|l| OriginAnswer::Redirect(l.to_owned()))
            .ok_or_else(|| AppError::Remote("Sunucu adressiz bir yönlendirme yaptı".into()));
    }
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return Err(AppError::Remote("Sunucu API anahtarını reddetti".into()));
    }
    if !status.is_success() {
        return Err(AppError::Remote(format!("Sunucu {} yanıtı verdi", status.as_u16())));
    }
    Ok(OriginAnswer::Body(read_body(&mut response, max_bytes).await?))
}

/// A short message without the address: the underlying error would print the
/// full URL (query string included), which may hold a private token.
fn network_error(err: reqwest::Error) -> AppError {
    let message = if err.is_timeout() {
        "Sunucu zamanında yanıt vermedi"
    } else if err.is_redirect() {
        "Yönlendirme reddedildi (yalnızca https ve genel adresler)"
    } else if err.is_connect() {
        "Sunucuya bağlanılamadı"
    } else {
        "Ağ hatası"
    };
    AppError::Remote(message.into())
}

fn too_big(max_bytes: usize) -> AppError {
    AppError::Remote(format!("Yanıt {} MB sınırını aşıyor", max_bytes / 1_048_576))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
    }

    #[test]
    fn plain_http_reaches_only_this_computer_or_the_lan() -> AppResult<()> {
        let url = |s: &str| Url::parse(s).map_err(|e| AppError::InvalidInput(e.to_string()));
        for local in ["http://localhost:9696/1/api", "http://127.0.0.1:9117/x", "http://192.168.1.20/api", "http://[::1]:9696/", "http://nas.local:9696/"] {
            assert!(Origin::of(&url(local)?).is_ok(), "{local}");
        }
        for remote in ["http://8.8.8.8/api", "http://[2606:4700::1]/", "ftp://127.0.0.1/", "http://user:pw@127.0.0.1/"] {
            assert!(Origin::of(&url(remote)?).is_err(), "{remote}");
        }
        assert!(Origin::of(&url("https://indexer.example.com/api")?).is_ok(), "https may go anywhere");
        Ok(())
    }

    #[test]
    fn an_origin_contains_only_its_own_scheme_host_and_port() -> AppResult<()> {
        let url = |s: &str| Url::parse(s).map_err(|e| AppError::InvalidInput(e.to_string()));
        let origin = Origin::of(&url("http://LocalHost:9696/1/api")?)?;
        assert!(origin.contains(&url("http://localhost:9696/1/download?id=5")?));
        for other in ["http://localhost:9117/api", "https://localhost:9696/api", "http://127.0.0.1:9696/api", "http://evil.test:9696/"] {
            assert!(!origin.contains(&url(other)?), "{other}");
        }
        let https = Origin::of(&url("https://idx.example.com/api")?)?;
        assert!(https.contains(&url("https://idx.example.com:443/dl")?), "the default port is the same port");
        Ok(())
    }

    #[test]
    fn private_and_special_addresses_are_not_public() {
        for s in [
            "127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0",
            "224.0.0.1", "255.255.255.255", "192.0.2.1", "198.18.0.1", "240.0.0.1",
            "::1", "::", "fe80::1", "fc00::1", "fd12:3456::1", "ff02::1", "::ffff:127.0.0.1", "::ffff:10.0.0.1",
            "64:ff9b::7f00:1", "2001:db8::1", "::7f00:1", "::a00:1", "2002:7f00:1::", "2002:a00:1::",
            "2001:0:4136:e378:8000:63bf:80ff:fffe", "100::1", "64:ff9b:1::1",
        ] {
            assert!(!is_public_ip(ip(s)), "{s}");
        }
        for s in ["1.1.1.1", "93.184.216.34", "2606:4700:4700::1111", "::ffff:8.8.8.8", "100.63.0.1", "2002:0808:0808::1"] {
            assert!(is_public_ip(ip(s)), "{s}");
        }
    }

    #[test]
    fn only_https_addresses_to_public_hosts_pass() -> AppResult<()> {
        parse_https_url("https://example.com/feed.xml")?;
        parse_https_url("https://1.1.1.1/feed")?;
        for bad in [
            "http://example.com/feed", "ftp://example.com/x", "file:///c:/x", "https://127.0.0.1/", "https://[::1]/",
            "https://10.0.0.5/feed", "https://localhost/feed", "https://app.localhost/x", "https://user:pw@example.com/",
            "not a url", "https://169.254.169.254/latest/meta-data",
        ] {
            assert!(parse_https_url(bad).is_err(), "{bad}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn fetching_outside_the_configured_origin_is_refused_before_any_request() -> AppResult<()> {
        let origin = Origin::of(&Url::parse("http://127.0.0.1:9696/1/api").map_err(|e| AppError::InvalidInput(e.to_string()))?)?;
        let client = origin_client(&origin, "test", Duration::from_secs(1))?;
        for other in [
            "http://127.0.0.1:9697/x?apikey=SECRETKEY",
            "http://169.254.169.254/latest/meta-data/?apikey=SECRETKEY",
            "http://192.168.1.2:9696/x?apikey=SECRETKEY",
            "https://127.0.0.1:9696/x?apikey=SECRETKEY",
        ] {
            let url = Url::parse(other).map_err(|e| AppError::InvalidInput(e.to_string()))?;
            let err = fetch_origin(&client, &origin, url, 1024).await.err().map(|e| e.to_string());
            let err = err.ok_or_else(|| AppError::InvalidInput(format!("{other} was not refused")))?;
            assert!(!err.contains("SECRETKEY") && !err.contains("169.254"), "{err}");
        }
        Ok(())
    }

    #[test]
    fn a_host_client_follows_a_redirect_only_within_its_host() -> AppResult<()> {
        let url = |raw: &str| Url::parse(raw).map_err(|e| AppError::InvalidInput(e.to_string()));
        assert!(same_host_redirect(&url("https://News.Example.com/feed?s=x")?, "news.example.com"));
        assert!(!same_host_redirect(&url("https://other.example.com/feed")?, "news.example.com"));
        assert!(!same_host_redirect(&url("https://news.example.com.evil.test/")?, "news.example.com"));
        assert!(!same_host_redirect(&url("http://news.example.com/feed")?, "news.example.com"), "https only");
        assert!(!same_host_redirect(&url("https://127.0.0.1/feed")?, "127.0.0.1"), "never a private address");
        Ok(())
    }
}
