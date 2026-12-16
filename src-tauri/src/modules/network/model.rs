//! Types of the network module, mirrored in `src/lib/tauri.ts`, and the
//! strict reading of what the user types. Nothing reaches an elevated script
//! that did not come out of a parser here.

use std::net::{Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};

use crate::core::error::{AppError, ErrorCode};
use crate::core::service_status::ServiceStatus;

/// Servers per address family: Windows asks them in order.
pub const MAX_PER_FAMILY: usize = 2;
const MAX_TEMPLATE_CHARS: usize = 255;

/// A DNS profile's identity, stored in `network_settings.profile`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileId {
    Cloudflare,
    CloudflareMalware,
    Quad9,
    Adguard,
    Google,
    /// The user's own servers (NextDNS, a Pi-hole…).
    Custom,
}

/// DNS servers of both address families.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Servers {
    pub ipv4: Vec<Ipv4Addr>,
    pub ipv6: Vec<Ipv6Addr>,
}

/// What can be applied to an adapter. Always checked: presets are constants,
/// custom ones come from [`CustomInput::checked`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsProfile {
    pub id: ProfileId,
    #[serde(flatten)]
    pub servers: Servers,
    /// `None` = plain DNS (a custom profile without an address for DoH).
    pub doh_template: Option<String>,
}

/// The custom profile as typed. Also what is stored, so a stored one goes
/// through the same checks again when it is read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomInput {
    pub ipv4: Vec<String>,
    #[serde(default)]
    pub ipv6: Vec<String>,
    #[serde(default)]
    pub doh_template: Option<String>,
}

impl CustomInput {
    /// At least one IPv4 address; IPv6 and the DoH address may be left out.
    /// Blank fields are ignored, repeated addresses kept once.
    pub fn checked(&self) -> Result<DnsProfile, DnsError> {
        let ipv4 = addresses::<Ipv4Addr>(&self.ipv4, |ip| !ip.is_unspecified() && !ip.is_multicast() && !ip.is_broadcast()).ok_or(DnsError::Ipv4)?;
        let ipv6 = addresses::<Ipv6Addr>(&self.ipv6, |ip| !ip.is_unspecified() && !ip.is_multicast()).ok_or(DnsError::Ipv6)?;
        if ipv4.is_empty() {
            return Err(DnsError::Ipv4);
        }
        let doh_template = match self.doh_template.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(raw) => Some(doh_template(raw).ok_or(DnsError::Template)?),
            None => None,
        };
        Ok(DnsProfile { id: ProfileId::Custom, servers: Servers { ipv4, ipv6 }, doh_template })
    }
}

/// `None` when one of the non-blank texts is not an address `usable` accepts,
/// or there are too many.
fn addresses<T: std::str::FromStr + PartialEq>(raw: &[String], usable: impl Fn(&T) -> bool) -> Option<Vec<T>> {
    let mut found = Vec::new();
    for text in raw.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        let ip = text.parse::<T>().ok().filter(|ip| usable(ip))?;
        if !found.contains(&ip) {
            found.push(ip);
        }
    }
    (found.len() <= MAX_PER_FAMILY).then_some(found)
}

/// A DNS-over-HTTPS address Windows may be given: `https`, a host name, no
/// user info, query or fragment, and only letters, digits and `-._~:/` — so
/// no character means anything to a shell. Checked on the raw text first:
/// `Url` would quietly drop tabs and line breaks or encode the rest.
pub fn doh_template(raw: &str) -> Option<String> {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"-._~:/".contains(&b);
    if raw.len() > MAX_TEMPLATE_CHARS || !raw.bytes().all(allowed) {
        return None;
    }
    let url = reqwest::Url::parse(raw).ok()?;
    let host = url.host_str()?;
    let fine = url.scheme() == "https" && host.contains('.') && url.username().is_empty() && url.password().is_none() && url.path().len() > 1;
    let text = url.as_str();
    (fine && text.bytes().all(allowed)).then(|| text.to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AdapterKind {
    Ethernet,
    Wifi,
}

/// Whether Windows encrypts an adapter's DNS queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DohMode {
    /// Every server only over DoH, never in the clear.
    On,
    /// Windows may encrypt: only some of the servers, or it may fall back to
    /// plain DNS.
    Auto,
    Off,
}

/// One address family of an adapter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FamilyDns {
    /// The servers in use now.
    pub servers: Vec<String>,
    /// From DHCP / the router (no static server is set).
    pub automatic: bool,
}

/// A connected Ethernet or Wi-Fi adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Adapter {
    pub name: String,
    pub description: String,
    pub kind: AdapterKind,
    pub interface_index: u32,
    pub interface_guid: String,
    /// Its IPv4 address comes from DHCP, so automatic DNS exists.
    pub dhcp: bool,
    pub ipv4: FamilyDns,
    pub ipv6: FamilyDns,
    pub doh: DohMode,
    /// The known profile whose servers it uses.
    pub profile: Option<ProfileId>,
    /// Static servers it had before Vanta Deck changed them.
    pub previous: Option<Servers>,
}

/// `network_get_dns_state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsState {
    pub adapters: Vec<Adapter>,
    /// This Windows can encrypt DNS itself (Windows 11).
    pub doh_supported: bool,
    /// The ready-made profiles, in display order.
    pub presets: Vec<DnsProfile>,
    /// The user's own servers, once applied.
    pub custom: Option<DnsProfile>,
    /// The profile applied last.
    pub selected: ProfileId,
}

/// `network_apply_dns` / `network_reset_dns`: how it went, read back from Windows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsChange {
    pub state: DnsState,
    /// `false`: IPv6 is on, but the adapter did not take the IPv6 servers. An
    /// adapter without IPv6 gets none, which is no failure (`true`).
    pub ipv6_applied: bool,
    /// The adapter has a fixed IP address, so its earlier static servers came
    /// back instead of automatic ones (reset only).
    pub restored_static: bool,
    /// A name could be looked up afterwards. `false`: the network may block
    /// these servers; going back to automatic helps.
    pub resolves: bool,
}

/// One provider's answer time. Exactly one of the two is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeResult {
    pub profile: ProfileId,
    pub latency_ms: Option<u32>,
    pub error: Option<ErrorCode>,
}

/// `network_probe_dns`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeReport {
    pub results: Vec<ProbeResult>,
    pub fastest: Option<ProfileId>,
}

/// `network_service_status`: the Phase 3 components of this page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkServices {
    /// DPI bypass engine (Step 8.2). The fan service answers for itself
    /// (`hardware_get_state`).
    pub dpi: ServiceStatus,
}

/// Why a DNS action was refused or failed. Coded (`dns.*`), so the frontend
/// words it; the Turkish text is the fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DnsError {
    #[error("DNS ayarları zaten değiştiriliyor; bitmesini bekleyin")]
    Busy,
    #[error("Bu ağ bağdaştırıcısı artık bağlı değil; listeyi yenileyin")]
    AdapterGone,
    #[error("Geçerli bir IPv4 DNS adresi girin (en fazla iki)")]
    Ipv4,
    #[error("IPv6 DNS adresi geçerli değil (en fazla iki)")]
    Ipv6,
    #[error("DoH adresi https:// ile başlayan düz bir adres olmalı (soru işareti, boşluk ve özel karakter olmadan)")]
    Template,
    #[error("Windows'un ağ ayarları okunamadı")]
    Read,
    /// The elevated script ended with this exit code.
    #[error("DNS ayarları değiştirilemedi (adım {0})")]
    Failed(i32),
    #[error("Windows yeni DNS sunucularını kullanmıyor; bu ağ için Windows Ayarları'nda ayrıca DNS tanımlı olabilir")]
    NotApplied,
    #[error("Bu bağdaştırıcının IP adresi elle girilmiş; otomatik DNS'e dönerse hiç DNS sunucusu kalmaz")]
    NoAutomatic,
}

impl DnsError {
    pub fn code(self) -> ErrorCode {
        match self {
            Self::Busy => ErrorCode::new("dns.busy"),
            Self::AdapterGone => ErrorCode::new("dns.adapterGone"),
            Self::Ipv4 => ErrorCode::new("dns.ipv4"),
            Self::Ipv6 => ErrorCode::new("dns.ipv6"),
            Self::Template => ErrorCode::new("dns.template"),
            Self::Read => ErrorCode::new("dns.read"),
            Self::Failed(step) => ErrorCode::with("dns.failed", "step", u64::from(step.unsigned_abs())),
            Self::NotApplied => ErrorCode::new("dns.notApplied"),
            Self::NoAutomatic => ErrorCode::new("dns.noAutomatic"),
        }
    }
}

impl From<DnsError> for AppError {
    fn from(err: DnsError) -> Self {
        Self::InvalidCoded { message: err.to_string(), code: err.code() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(ipv4: &[&str], ipv6: &[&str], doh: Option<&str>) -> Result<DnsProfile, DnsError> {
        let own = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect();
        CustomInput { ipv4: own(ipv4), ipv6: own(ipv6), doh_template: doh.map(str::to_owned) }.checked()
    }

    #[test]
    fn a_custom_profile_needs_ipv4_and_may_leave_the_rest_out() -> Result<(), DnsError> {
        let plain = custom(&[" 45.90.28.10 ", ""], &["", " "], Some("  "))?;
        assert_eq!(plain.servers.ipv4, [Ipv4Addr::new(45, 90, 28, 10)]);
        assert_eq!((plain.servers.ipv6.len(), plain.doh_template), (0, None));
        let full = custom(&["45.90.28.10", "45.90.30.10"], &["2A07:A8C0::AB:1234"], Some("https://dns.nextdns.io/ab1234/Vanta-PC"))?;
        assert_eq!(full.servers.ipv6.first().map(ToString::to_string).as_deref(), Some("2a07:a8c0::ab:1234"), "written one way only");
        assert_eq!(full.doh_template.as_deref(), Some("https://dns.nextdns.io/ab1234/Vanta-PC"));
        assert!(custom(&["192.168.1.2"], &[], None).is_ok() && custom(&["127.0.0.1"], &["::1"], None).is_ok(), "a resolver at home or on this PC");
        assert_eq!(custom(&["1.1.1.1", "1.1.1.1"], &[], None)?.servers.ipv4.len(), 1);
        Ok(())
    }

    #[test]
    fn addresses_that_are_not_exactly_an_address_are_refused() {
        for bad in ["", "1.1.1", "1.1.1.256", "01.1.1.1", "1.1.1.1:53", "1.1.1.1; calc", "1.1.1.1' -Force", "0.0.0.0", "224.0.0.1", "255.255.255.255", "dns.google", "::1", "１.1.1.1"] {
            assert_eq!(custom(&[bad], &[], None), Err(DnsError::Ipv4), "{bad}");
        }
        assert_eq!(custom(&["1.1.1.1", "1.0.0.1", "8.8.8.8"], &[], None), Err(DnsError::Ipv4), "at most two");
        for bad in ["1.1.1.1", "2606:4700", "fe80::1%20", "2606:4700:4700::1111/64", "::", "ff02::1", "[::1]", "::1\"&calc"] {
            assert_eq!(custom(&["1.1.1.1"], &[bad], None), Err(DnsError::Ipv6), "{bad}");
        }
    }

    #[test]
    fn a_doh_address_cannot_carry_anything_a_shell_would_read() {
        for good in ["https://dns.nextdns.io/ab1234", "https://dns.quad9.net/dns-query", "https://dns.example.com:8443/dns-query", "https://1.1.1.1/dns-query", "https://a.test/~me/q_1"] {
            assert_eq!(doh_template(good).as_deref(), Some(good));
        }
        for bad in [
            "http://dns.google/dns-query",
            "file:///c:/x",
            "dns.google/dns-query",
            "https://dns.google",
            "https://dns.google/",
            "https://localhost/dns-query",
            "https://user:pw@dns.google/q",
            "https://user@dns.google/q",
            "https://dns.google/q?x=1",
            "https://dns.google/q{?dns}",
            "https://dns.google/q#x",
            "https://dns.google/q';calc;'",
            "https://dns.google/q\"&calc",
            "https://dns.google/$(calc)",
            "https://dns.google/`calc`",
            "https://dns.google/a|b",
            "https://dns.google/a;b",
            "https://dns.google/a b",
            "https://dns.google/a\nb",
            "https://dns.google/a\tb",
            "https://dns.google/%27",
            "https://dns.google\\q",
            "https://dns.göogle/q",
            "https://dns.google/\u{2019}",
            "https://[::1]/dns-query",
        ] {
            assert_eq!(doh_template(bad), None, "{bad}");
        }
        assert_eq!(doh_template(&format!("https://dns.google/{}", "a".repeat(300))), None, "too long");
        assert_eq!(custom(&["1.1.1.1"], &[], Some("http://x.test/q")), Err(DnsError::Template));
    }

    #[test]
    fn profiles_cross_the_seam_with_stable_names() -> Result<(), serde_json::Error> {
        assert_eq!(serde_json::to_value(ProfileId::CloudflareMalware)?, "cloudflare_malware");
        assert_eq!(serde_json::from_str::<ProfileId>("\"quad9\"")?, ProfileId::Quad9);
        assert_eq!(serde_json::from_str::<ProfileId>("\"adguard\"")?, ProfileId::Adguard);
        let profile = DnsProfile {
            id: ProfileId::Google,
            servers: Servers { ipv4: vec![Ipv4Addr::new(8, 8, 8, 8)], ipv6: vec![] },
            doh_template: None,
        };
        assert_eq!(serde_json::to_value(profile)?, serde_json::json!({ "id": "google", "ipv4": ["8.8.8.8"], "ipv6": [], "dohTemplate": null }));
        let failed = serde_json::to_value(AppError::from(DnsError::Failed(12)))?;
        assert_eq!((&failed["code"], &failed["params"]["step"]), (&"dns.failed".into(), &12.into()));
        Ok(())
    }
}
