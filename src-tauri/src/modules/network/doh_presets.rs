//! The ready-made encrypted DNS profiles: each with IPv4 and IPv6 servers and
//! the DNS-over-HTTPS address that belongs to them. The only place these
//! addresses are written; the frontend gets them with the state.

use std::net::{Ipv4Addr, Ipv6Addr};

use super::model::{DnsProfile, ProfileId, Servers};

struct Preset {
    id: ProfileId,
    ipv4: [Ipv4Addr; 2],
    ipv6: [Ipv6Addr; 2],
    doh: &'static str,
}

const fn v4(a: u8, b: u8, c: u8, d: u8) -> Ipv4Addr {
    Ipv4Addr::new(a, b, c, d)
}

/// An address whose middle is zeros: `a:b:c::y:z`.
const fn v6(a: u16, b: u16, c: u16, y: u16, z: u16) -> Ipv6Addr {
    Ipv6Addr::new(a, b, c, 0, 0, 0, y, z)
}

const PRESETS: [Preset; 5] = [
    Preset {
        id: ProfileId::Cloudflare,
        ipv4: [v4(1, 1, 1, 1), v4(1, 0, 0, 1)],
        ipv6: [v6(0x2606, 0x4700, 0x4700, 0, 0x1111), v6(0x2606, 0x4700, 0x4700, 0, 0x1001)],
        doh: "https://cloudflare-dns.com/dns-query",
    },
    Preset {
        id: ProfileId::CloudflareMalware,
        ipv4: [v4(1, 1, 1, 2), v4(1, 0, 0, 2)],
        ipv6: [v6(0x2606, 0x4700, 0x4700, 0, 0x1112), v6(0x2606, 0x4700, 0x4700, 0, 0x1002)],
        doh: "https://security.cloudflare-dns.com/dns-query",
    },
    Preset {
        id: ProfileId::Quad9,
        ipv4: [v4(9, 9, 9, 9), v4(149, 112, 112, 112)],
        ipv6: [v6(0x2620, 0xfe, 0, 0, 0xfe), v6(0x2620, 0xfe, 0, 0, 0x9)],
        doh: "https://dns.quad9.net/dns-query",
    },
    Preset {
        id: ProfileId::Adguard,
        ipv4: [v4(94, 140, 14, 14), v4(94, 140, 15, 15)],
        ipv6: [v6(0x2a10, 0x50c0, 0, 0xad1, 0xff), v6(0x2a10, 0x50c0, 0, 0xad2, 0xff)],
        doh: "https://dns.adguard-dns.com/dns-query",
    },
    Preset {
        id: ProfileId::Google,
        ipv4: [v4(8, 8, 8, 8), v4(8, 8, 4, 4)],
        ipv6: [v6(0x2001, 0x4860, 0x4860, 0, 0x8888), v6(0x2001, 0x4860, 0x4860, 0, 0x8844)],
        doh: "https://dns.google/dns-query",
    },
];

impl Preset {
    fn profile(&self) -> DnsProfile {
        DnsProfile {
            id: self.id,
            servers: Servers { ipv4: self.ipv4.to_vec(), ipv6: self.ipv6.to_vec() },
            doh_template: Some(self.doh.to_owned()),
        }
    }
}

/// Every ready-made profile, in display order.
pub fn all() -> Vec<DnsProfile> {
    PRESETS.iter().map(Preset::profile).collect()
}

/// `None` for [`ProfileId::Custom`], which the user fills in.
pub fn find(id: ProfileId) -> Option<DnsProfile> {
    PRESETS.iter().find(|p| p.id == id).map(Preset::profile)
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::*;
    use crate::core::net::is_public_ip;
    use crate::modules::network::model::doh_template;

    #[test]
    fn the_addresses_are_the_providers_published_ones() {
        let written: Vec<(ProfileId, String, String)> = all()
            .iter()
            .map(|p| {
                let join = |list: Vec<String>| list.join(" ");
                (p.id, join(p.servers.ipv4.iter().map(ToString::to_string).collect()), join(p.servers.ipv6.iter().map(ToString::to_string).collect()))
            })
            .collect();
        let expected = [
            (ProfileId::Cloudflare, "1.1.1.1 1.0.0.1", "2606:4700:4700::1111 2606:4700:4700::1001"),
            (ProfileId::CloudflareMalware, "1.1.1.2 1.0.0.2", "2606:4700:4700::1112 2606:4700:4700::1002"),
            (ProfileId::Quad9, "9.9.9.9 149.112.112.112", "2620:fe::fe 2620:fe::9"),
            (ProfileId::Adguard, "94.140.14.14 94.140.15.15", "2a10:50c0::ad1:ff 2a10:50c0::ad2:ff"),
            (ProfileId::Google, "8.8.8.8 8.8.4.4", "2001:4860:4860::8888 2001:4860:4860::8844"),
        ];
        assert_eq!(written, expected.map(|(id, a, b)| (id, a.to_owned(), b.to_owned())));
    }

    #[test]
    fn every_preset_is_public_and_passes_the_checks_custom_ones_do() {
        for p in all() {
            assert!(p.servers.ipv4.iter().all(|ip| is_public_ip(IpAddr::V4(*ip))), "{:?}", p.id);
            assert!(p.servers.ipv6.iter().all(|ip| is_public_ip(IpAddr::V6(*ip))), "{:?}", p.id);
            assert_eq!(p.doh_template.as_deref().and_then(doh_template), p.doh_template, "{:?}", p.id);
            assert_eq!(find(p.id), Some(p));
        }
        assert_eq!(find(ProfileId::Custom), None);
    }
}
