//! Fetching user-supplied `https` addresses without being turned against the
//! user's own network (SSRF).
//!
//! # Interface
//! - [`client`] — a `reqwest` client that only speaks `https`, only connects
//!   to public addresses (checked on every DNS answer, so redirects and
//!   rebinding are covered) and follows at most [`MAX_REDIRECTS`] redirects.
//! - [`fetch`] — one conditional GET with a hard body-size limit
//!   ([`fetch_within`]: the same with a longer total time for big documents).
//! - [`parse_https_url`] — the address check, usable before any request
//!   (rejects IP literals that are not public).
//! - [`host_client`] — the same, but a redirect may only stay on one host
//!   (a search address tied to its source's site).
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
    fetch_accepting(client, url, max_bytes, validators, None).await
}

/// [`fetch`] that also says what it wants back (`Accept`), as a browser would.
pub async fn fetch_accepting(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
    validators: &Validators,
    accept: Option<&str>,
) -> AppResult<Fetched> {
    get(client, url, max_bytes, validators, accept, None).await
}

/// [`fetch`] for a large document (a game catalog of many MB): the whole
/// request may take up to `timeout` instead of the client's 20 s.
pub async fn fetch_within(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
    validators: &Validators,
    timeout: Duration,
) -> AppResult<Fetched> {
    get(client, url, max_bytes, validators, None, Some(timeout)).await
}

async fn get(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
    validators: &Validators,
    accept: Option<&str>,
    timeout: Option<Duration>,
) -> AppResult<Fetched> {
    let url = parse_https_url(url)?;
    let mut request = client.get(url);
    if let Some(timeout) = timeout {
        request = request.timeout(timeout);
    }
    if let Some(accept) = accept {
        request = request.header(header::ACCEPT, accept);
    }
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
}
