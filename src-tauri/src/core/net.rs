//! Fetching user-supplied `https` addresses without being turned against the
//! user's own network (SSRF).
//!
//! # Interface
//! - [`client`] — a `reqwest` client that only speaks `https`, only connects
//!   to public addresses (checked on every DNS answer, so redirects and
//!   rebinding are covered) and follows at most [`MAX_REDIRECTS`] redirects.
//! - [`pinned_client`] — the same, but one host is reached at given public
//!   addresses only, whatever DNS says (for measuring those very servers).
//! - [`fetch`] — one conditional GET with a hard body-size limit
//!   ([`fetch_within`]: the same with a longer total time for big documents;
//!   [`fetch_typed`]: a short GET that asks for one media type).
//! - [`fetch_packed`] — [`fetch_within`] that lets the server send the
//!   document gzip-compressed. It stays packed in memory ([`PackedBody`]) and
//!   is unpacked only while it is read, with the size limit on what comes out.
//!   Asked per request on purpose: `reqwest`'s own `gzip` feature would turn
//!   it on for every client of the program, also the torrent engine's, which
//!   reads some answers without a size limit.
//! - [`parse_https_url`] — the address check, usable before any request
//!   (rejects IP literals that are not public).
//! - [`NetError`] — failures with a stable code the frontend words itself
//!   (TR/EN); a Cloudflare challenge page is told apart from a plain `403`
//!   ([`is_cloudflare_challenge`]) so a caller can fall back to a browser.
//! - [`check_public_host`] — resolves a host and refuses it unless every
//!   address is public (for a request this module does not make itself).
//!
//! The system proxy is ignored: a proxy resolves names itself, which would
//! bypass the address check.

use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use flate2::read::GzDecoder;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;
use reqwest::{StatusCode, Url, header};

use super::error::{AppError, AppResult, ErrorCode};

pub const MAX_REDIRECTS: usize = 5;

/// How much of a refused answer is read to tell a Cloudflare challenge apart.
const CHALLENGE_SNIFF_BYTES: usize = 64 * 1024;
/// Text only a Cloudflare challenge page carries.
const CHALLENGE_MARKERS: [&str; 3] = ["cdn-cgi/challenge-platform", "Just a moment...", "_cf_chl_opt"];

/// A request that failed. Each has a stable [`ErrorCode`] the frontend
/// translates; the Turkish text is the fallback (and the log line). Never
/// carries the address: it may hold a private token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NetError {
    /// The server answered with this non-success HTTP status.
    #[error("Sunucu {0} yanıtı verdi")]
    Status(u16),
    #[error("Sunucu zamanında yanıt vermedi")]
    Timeout,
    #[error("Yönlendirme reddedildi (yalnızca https ve genel adresler)")]
    Redirect,
    #[error("Sunucuya bağlanılamadı")]
    Connect,
    #[error("Ağ hatası")]
    Other,
    /// The body is larger than this many MB.
    #[error("Yanıt {0} MB sınırını aşıyor")]
    TooLarge(usize),
    /// The server put a Cloudflare "checking your browser" page in front of
    /// the document (`403`/`503`).
    #[error("Kaynak Cloudflare tarayıcı doğrulaması istiyor")]
    CloudflareChallenge,
    /// The user closed the verification window.
    #[error("Kaynak doğrulaması iptal edildi")]
    VerificationCancelled,
    /// The verification window got no document within this many seconds.
    #[error("Kaynak doğrulaması {0} saniyede tamamlanmadı")]
    VerificationTimeout(u64),
}

impl NetError {
    pub fn code(&self) -> ErrorCode {
        match *self {
            Self::Status(status) => ErrorCode::with("net.status", "status", u64::from(status)),
            Self::Timeout => ErrorCode::new("net.timeout"),
            Self::Redirect => ErrorCode::new("net.redirect"),
            Self::Connect => ErrorCode::new("net.connect"),
            Self::Other => ErrorCode::new("net.other"),
            Self::TooLarge(mb) => ErrorCode::with("net.tooLarge", "mb", mb as u64),
            Self::CloudflareChallenge => ErrorCode::new("net.cloudflare"),
            Self::VerificationCancelled => ErrorCode::new("verify.cancelled"),
            Self::VerificationTimeout(secs) => ErrorCode::with("verify.timeout", "secs", secs),
        }
    }
}

/// `true` when a refused answer (`403`/`503`) is Cloudflare's challenge page
/// rather than a real refusal: Cloudflare's `cf-mitigated: challenge` header,
/// or the page's own markers in the first bytes of `body`.
pub fn is_cloudflare_challenge(status: u16, cf_mitigated: Option<&str>, body: &[u8]) -> bool {
    if status != 403 && status != 503 {
        return false;
    }
    if cf_mitigated.is_some_and(|v| v.trim().eq_ignore_ascii_case("challenge")) {
        return true;
    }
    let text = String::from_utf8_lossy(&body[..body.len().min(CHALLENGE_SNIFF_BYTES)]);
    CHALLENGE_MARKERS.iter().any(|marker| text.contains(marker))
}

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

/// Checks `url` ([`parse_https_url`]'s rules) and resolves its host: every
/// address it answers with must be public. For a page this module does not
/// load itself (a browser window), so its own resolver cannot filter.
pub async fn check_public_host(url: &Url) -> AppResult<()> {
    check_url(url)?;
    let Some(host) = url.host_str() else {
        return Err(AppError::InvalidInput("Adreste sunucu adı yok".into()));
    };
    let host = host.trim_start_matches('[').trim_end_matches(']').to_owned();
    if host.parse::<IpAddr>().is_ok() {
        return Ok(()); // a literal: `check_url` judged it
    }
    let port = url.port_or_known_default().unwrap_or(443);
    let found: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port)).await.map_err(|_| NetError::Connect)?.collect();
    if found.is_empty() || !found.iter().all(|a| is_public_ip(a.ip())) {
        return Err(not_public());
    }
    Ok(())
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
    Ok(builder(user_agent).build()?)
}

/// [`client`] that connects to `host` only at `addresses` (port from the
/// URL). Every one of them must be public: the override skips the resolver
/// that would otherwise drop the others.
pub fn pinned_client(user_agent: &str, host: &str, addresses: &[IpAddr]) -> AppResult<reqwest::Client> {
    if addresses.is_empty() || !addresses.iter().all(|ip| is_public_ip(*ip)) {
        return Err(not_public());
    }
    let at: Vec<SocketAddr> = addresses.iter().map(|ip| SocketAddr::new(*ip, 0)).collect();
    Ok(builder(user_agent).resolve_to_addrs(host, &at).build()?)
}

fn builder(user_agent: &str) -> reqwest::ClientBuilder {
    let redirects = Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        match check_url(attempt.url()) {
            Ok(()) => attempt.follow(),
            Err(err) => attempt.error(err.to_string()),
        }
    });
    reqwest::Client::builder()
        .user_agent(user_agent)
        .https_only(true)
        .no_proxy()
        .dns_resolver(Arc::new(PublicOnly))
        .redirect(redirects)
        // The address before a redirect may hold a private token (a catalog's).
        .referer(false)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(20))
}

/// What a request returned.
#[derive(Debug)]
pub struct Fetched<B = Vec<u8>> {
    /// `None`: the server said "not modified" (a validator was sent).
    pub body: Option<B>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl Fetched<PackedBody> {
    /// The body as it was sent; for a request that did not ask for gzip.
    fn into_sent(self) -> Fetched {
        Fetched { body: self.body.map(|body| body.bytes), etag: self.etag, last_modified: self.last_modified }
    }
}

/// A body that came over the line gzip-compressed, or plain when the server
/// does not compress. [`PackedBody::read`] hands out the document itself.
#[derive(Debug)]
pub struct PackedBody {
    bytes: Vec<u8>,
    gzip: bool,
    max_bytes: usize,
}

impl PackedBody {
    /// `max_bytes` limits the unpacked document.
    pub fn new(bytes: Vec<u8>, gzip: bool, max_bytes: usize) -> Self {
        Self { bytes, gzip, max_bytes }
    }

    /// How many bytes were received.
    pub fn received(&self) -> usize {
        self.bytes.len()
    }

    /// Gives `take` the document piece by piece (blocking). A document larger
    /// than the limit, and a packed one that is cut off or damaged, is an
    /// error whatever `take` made of it.
    pub fn read<T>(&self, take: impl FnOnce(&mut dyn Read) -> AppResult<T>) -> AppResult<T> {
        let document: Box<dyn Read + '_> = if self.gzip { Box::new(GzDecoder::new(&self.bytes[..])) } else { Box::new(&self.bytes[..]) };
        let mut document = Limited { document, left: self.max_bytes, exceeded: false };
        let taken = take(&mut document);
        // To the end, also past what `take` needed: gzip's checksum comes last.
        let ended = taken.and_then(|value| io::copy(&mut document, &mut io::sink()).map(|_| value).map_err(AppError::from));
        if document.exceeded { Err(too_big(self.max_bytes)) } else { ended }
    }
}

/// Fails once more than `left` bytes come out of `document`.
struct Limited<R> {
    document: R,
    left: usize,
    exceeded: bool,
}

impl<R: Read> Read for Limited<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.document.read(buf)?;
        match self.left.checked_sub(read) {
            Some(left) => {
                self.left = left;
                Ok(read)
            }
            None => {
                self.exceeded = true;
                Err(io::Error::other("the document is too large"))
            }
        }
    }
}

/// Cache validators of an earlier answer.
#[derive(Debug, Default, Clone)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// GET `url`; the body is read in chunks and refused past `max_bytes`.
pub async fn fetch(client: &reqwest::Client, url: &str, max_bytes: usize, validators: &Validators) -> AppResult<Fetched> {
    Ok(get(client, url, max_bytes, validators, None, None).await?.into_sent())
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
    Ok(get(client, url, max_bytes, validators, Some(timeout), None).await?.into_sent())
}

/// [`fetch_within`] that takes the document gzip-compressed when the server
/// can. `max_bytes` limits the unpacked document. An `ETag` belongs to the
/// form that was sent: one from a plain answer gets no `304` here.
pub async fn fetch_packed(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
    validators: &Validators,
    timeout: Duration,
) -> AppResult<Fetched<PackedBody>> {
    get(client, url, max_bytes, validators, Some(timeout), Some((header::ACCEPT_ENCODING, "gzip"))).await
}

/// GET `url` asking for the media type `accept`; the body only.
pub async fn fetch_typed(client: &reqwest::Client, url: &str, accept: &'static str, max_bytes: usize, timeout: Duration) -> AppResult<Vec<u8>> {
    let fetched = get(client, url, max_bytes, &Validators::default(), Some(timeout), Some((header::ACCEPT, accept))).await?;
    Ok(fetched.into_sent().body.unwrap_or_default())
}

/// What a request asks for besides the document itself.
type Asking = Option<(header::HeaderName, &'static str)>;

fn request(client: &reqwest::Client, url: Url, validators: &Validators, timeout: Option<Duration>, asking: Asking) -> reqwest::RequestBuilder {
    let mut request = client.get(url);
    if let Some((name, value)) = asking {
        request = request.header(name, value);
    }
    if let Some(timeout) = timeout {
        request = request.timeout(timeout);
    }
    if let Some(etag) = &validators.etag {
        request = request.header(header::IF_NONE_MATCH, etag);
    }
    if let Some(modified) = &validators.last_modified {
        request = request.header(header::IF_MODIFIED_SINCE, modified);
    }
    request
}

async fn get(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
    validators: &Validators,
    timeout: Option<Duration>,
    asking: Asking,
) -> AppResult<Fetched<PackedBody>> {
    let url = parse_https_url(url)?;
    let mut response = request(client, url, validators, timeout, asking).send().await.map_err(network_error)?;
    let header_of = |name| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let etag = header_of(header::ETAG);
    let last_modified = header_of(header::LAST_MODIFIED);
    let gzip = header_of(header::CONTENT_ENCODING).is_some_and(|v| v.trim().eq_ignore_ascii_case("gzip"));
    let cf_mitigated = header_of(header::HeaderName::from_static("cf-mitigated"));
    let status = response.status();
    if status == StatusCode::NOT_MODIFIED {
        return Ok(Fetched { body: None, etag, last_modified });
    }
    if !status.is_success() {
        let status = status.as_u16();
        let sniffed = if cf_mitigated.is_none() && (status == 403 || status == 503) {
            read_prefix(&mut response, CHALLENGE_SNIFF_BYTES).await
        } else {
            Vec::new()
        };
        if is_cloudflare_challenge(status, cf_mitigated.as_deref(), &sniffed) {
            return Err(NetError::CloudflareChallenge.into());
        }
        return Err(NetError::Status(status).into());
    }
    let body = read_body(&mut response, max_bytes).await?;
    Ok(Fetched { body: Some(PackedBody::new(body, gzip, max_bytes)), etag, last_modified })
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

/// The first `limit` bytes of a body (less when it is shorter or breaks off).
async fn read_prefix(response: &mut reqwest::Response, limit: usize) -> Vec<u8> {
    let mut body = Vec::new();
    while body.len() < limit {
        match response.chunk().await {
            Ok(Some(chunk)) => body.extend_from_slice(&chunk[..chunk.len().min(limit - body.len())]),
            Ok(None) | Err(_) => break,
        }
    }
    body
}

/// A short message without the address: the underlying error would print the
/// full URL (query string included), which may hold a private token.
fn network_error(err: reqwest::Error) -> AppError {
    let kind = if err.is_timeout() {
        NetError::Timeout
    } else if err.is_redirect() {
        NetError::Redirect
    } else if err.is_connect() {
        NetError::Connect
    } else {
        NetError::Other
    };
    kind.into()
}

fn too_big(max_bytes: usize) -> AppError {
    NetError::TooLarge(max_bytes / 1_048_576).into()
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

    #[test]
    fn a_host_is_pinned_to_public_addresses_only() {
        assert!(pinned_client("t", "dns.test", &[ip("1.1.1.1"), ip("2606:4700:4700::1111")]).is_ok());
        for bad in [vec![], vec![ip("192.168.1.2")], vec![ip("1.1.1.1"), ip("127.0.0.1")], vec![ip("fd00::1")]] {
            assert!(matches!(pinned_client("t", "dns.test", &bad), Err(AppError::InvalidInput(_))), "{bad:?}");
        }
    }

    /// The first address may hold a key; the next host must not read it in `Referer`.
    #[test]
    fn a_redirect_does_not_tell_the_next_host_where_it_came_from() -> AppResult<()> {
        assert!(!format!("{:?}", client("t")?).contains("referer: true"));
        Ok(())
    }

    fn gzip(document: &[u8]) -> AppResult<Vec<u8>> {
        let mut packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        std::io::Write::write_all(&mut packer, document)?;
        Ok(packer.finish()?)
    }

    fn whole(body: &PackedBody) -> AppResult<Vec<u8>> {
        body.read(|document| {
            let mut all = Vec::new();
            document.read_to_end(&mut all)?;
            Ok(all)
        })
    }

    #[test]
    fn a_packed_document_reads_like_the_plain_one() -> AppResult<()> {
        let document = b"Hades: {}\n".repeat(1_000);
        let packed = PackedBody::new(gzip(&document)?, true, document.len());
        assert!(packed.received() < document.len() / 10);
        assert_eq!(whole(&packed)?, document, "exactly at the limit");
        assert_eq!(whole(&PackedBody::new(document.clone(), false, document.len()))?, document);
        Ok(())
    }

    /// 64 MB of nothing take 64 KB on the line.
    #[test]
    fn the_size_limit_is_on_what_comes_out() -> AppResult<()> {
        const MB: usize = 1_048_576;
        let bomb = PackedBody::new(gzip(&vec![0; 64 * MB])?, true, 2 * MB);
        assert!(bomb.received() < MB / 10);
        let mut seen = 0;
        let refused = bomb.read(|document| {
            let mut piece = [0; 8 * 1024];
            while let Ok(read @ 1..) = document.read(&mut piece) {
                seen += read;
            }
            Ok(())
        });
        assert!(matches!(refused, Err(AppError::Net(NetError::TooLarge(2)))), "also when the reader took it for the end");
        assert!(seen <= 2 * MB, "{seen}");
        assert!(matches!(bomb.read(|_| Ok(())), Err(AppError::Net(NetError::TooLarge(2)))), "also when nobody read it");
        assert!(matches!(whole(&PackedBody::new(vec![0; 3 * MB], false, 2 * MB)), Err(AppError::Net(NetError::TooLarge(2)))));
        Ok(())
    }

    #[test]
    fn a_packed_document_that_is_cut_off_or_damaged_is_refused() -> AppResult<()> {
        let mut packed = gzip(&b"Hades: {}\n".repeat(1_000))?;
        let half = packed[..packed.len() / 2].to_vec();
        assert!(whole(&PackedBody::new(half, true, 1_048_576)).is_err());
        // The checksum at the end, which a reader that has all it needs never sees.
        if let Some(byte) = packed.iter_mut().rev().nth(5) {
            *byte ^= 1;
        }
        assert!(PackedBody::new(packed, true, 1_048_576).read(|_| Ok(())).is_err());
        Ok(())
    }

    #[test]
    fn only_a_request_that_wants_it_asks_for_gzip() -> AppResult<()> {
        let client = client("t")?;
        let headers = |asking: Asking| -> AppResult<header::HeaderMap> {
            let url = parse_https_url("https://example.com/list")?;
            Ok(request(&client, url, &Validators::default(), None, asking).build()?.headers().clone())
        };
        assert!(headers(None)?.get(header::ACCEPT_ENCODING).is_none());
        let asked = headers(Some((header::ACCEPT_ENCODING, "gzip")))?;
        assert_eq!(asked.get(header::ACCEPT_ENCODING).map(header::HeaderValue::as_bytes), Some(&b"gzip"[..]));
        Ok(())
    }

    const CHALLENGE_PAGE: &str = r#"<!DOCTYPE html><html><head><title>Just a moment...</title></head>
        <body><script src="/cdn-cgi/challenge-platform/h/g/orchestrate/chl_page/v1"></script></body></html>"#;

    #[test]
    fn a_cloudflare_challenge_is_told_apart_from_a_plain_refusal() {
        assert!(is_cloudflare_challenge(403, Some("challenge"), b""), "the header alone is enough");
        assert!(is_cloudflare_challenge(503, Some(" Challenge "), b""));
        assert!(is_cloudflare_challenge(403, None, CHALLENGE_PAGE.as_bytes()), "the page's markers");
        assert!(is_cloudflare_challenge(503, None, b"<script>window._cf_chl_opt={}</script>"));
        assert!(!is_cloudflare_challenge(403, None, b"<h1>403 Forbidden</h1>"), "a plain 403");
        assert!(!is_cloudflare_challenge(403, Some("block"), b"Access denied"), "a block is no challenge");
        assert!(!is_cloudflare_challenge(404, Some("challenge"), CHALLENGE_PAGE.as_bytes()), "only 403/503");
        assert!(!is_cloudflare_challenge(200, None, CHALLENGE_PAGE.as_bytes()));
    }

    #[test]
    fn failures_carry_stable_codes() {
        let status = NetError::Status(403).code();
        assert_eq!((status.code.as_str(), status.params.get("status")), ("net.status", Some(&403)));
        assert_eq!(NetError::Status(404).to_string(), "Sunucu 404 yanıtı verdi");
        assert_eq!(NetError::Connect.code().code, "net.connect");
        assert_eq!(NetError::CloudflareChallenge.code().code, "net.cloudflare");
        assert_eq!(NetError::VerificationCancelled.code().code, "verify.cancelled");
        let timeout = NetError::VerificationTimeout(90).code();
        assert_eq!((timeout.code.as_str(), timeout.params.get("secs")), ("verify.timeout", Some(&90)));
        assert_eq!(NetError::TooLarge(32).code().params.get("mb"), Some(&32));
    }
}
