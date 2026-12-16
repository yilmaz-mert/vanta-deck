//! Windows' DNS settings: reading them (as the user) and the elevated scripts
//! that change them. Judging what was read and building a script are pure.
//!
//! # Interface
//! - [`Windows`]: the two things this module needs from the system — read the
//!   settings, run one elevated script. [`System`] is the real one.
//! - [`ReadDns`]: the raw answer; [`ReadDns::adapters`] makes [`Adapter`]s of it.
//! - [`apply_script`] / [`reset_script`]: one PowerShell line each. Fixed text
//!   plus an interface index (`u32`), a GUID (shape-checked), IP addresses
//!   (typed) and DoH addresses (`model::doh_template`) — nothing else.
//!
//! # How encryption is turned on
//! Windows 11 keeps a list of DoH servers (`Get-DnsClientDohServerAddress`).
//! A server listed with `AutoUpgrade` is only ever asked over HTTPS once an
//! adapter uses it, and without `AllowFallbackToUdp` never in the clear: what
//! Microsoft documents as `netsh dns add encryption … autoupgrade=yes
//! udpfallback=no`. The computer-wide `EnableAutoDoh` value is not touched.
//! The list is written before the servers change, so no query goes out plain.

use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use super::model::{Adapter, AdapterKind, DnsError, DnsProfile, DohMode, FamilyDns, ProfileId, Servers, doh_template};
use crate::core::elevate;
use crate::core::error::AppResult;
use crate::core::power::is_guid;

/// The script's exit codes besides 0; also the `step` of `dns.failed`.
pub const EXIT_ADAPTER_GONE: i32 = 10;
const EXIT_DOH: i32 = 11;
const EXIT_SERVERS: i32 = 12;

/// `DohFlags` of one adapter's server (`windns.h`, `DNS_DOH_SERVER_SETTINGS_*`),
/// as Windows' own Settings page writes them.
const DOH_AUTO: u64 = 0x1;
const DOH_ENABLE: u64 = 0x2;
const DOH_FALLBACK: u64 = 0x4;
const DOH_DDR: u64 = 0x10;

/// Reads connected Ethernet / Wi-Fi adapters and the DoH list. No admin
/// rights, no parameter, changes nothing. .NET names the adapters (the CIM
/// cmdlets take seconds); the registry says what is static.
const READ_SCRIPT: &str = r"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
$services = 'HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Services\'
function Read-Value($key, $name) { [string][Microsoft.Win32.Registry]::GetValue($services + $key, $name, '') }
function Read-Static($key) { $own = Read-Value $key 'NameServer'; if ($own) { $own } else { Read-Value $key 'ProfileNameServer' } }
$kinds = 'Ethernet', 'GigabitEthernet', 'FastEthernetT', 'FastEthernetFx', 'Wireless80211'
$adapters = @([Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() |
  Where-Object { $_.OperationalStatus -eq 'Up' -and $kinds -contains $_.NetworkInterfaceType } |
  ForEach-Object {
    $n = $_; $p = $n.GetIPProperties(); $index = 0
    try { $index = $p.GetIPv4Properties().Index } catch { try { $index = $p.GetIPv6Properties().Index } catch { } }
    $own = 'Registry::' + $services + 'Dnscache\InterfaceSpecificParameters\' + $n.Id
    @{
      name = $n.Name; description = $n.Description; guid = $n.Id; index = $index
      wifi = ($n.NetworkInterfaceType -eq 'Wireless80211')
      ipv6 = $n.Supports('IPv6')
      gateway = ($p.GatewayAddresses.Count -gt 0)
      dhcp = ((Read-Value ('Tcpip\Parameters\Interfaces\' + $n.Id) 'EnableDHCP') -eq '1')
      servers = @($p.DnsAddresses | ForEach-Object { $_.ToString() })
      static4 = [string](Read-Static ('Tcpip\Parameters\Interfaces\' + $n.Id))
      static6 = [string](Read-Static ('Tcpip6\Parameters\Interfaces\' + $n.Id))
      doh = @(Get-ChildItem -LiteralPath $own -Recurse -ErrorAction SilentlyContinue |
        Where-Object { $_.GetValueNames() -contains 'DohFlags' } |
        ForEach-Object { @{ server = $_.PSChildName; flags = [uint64]$_.GetValue('DohFlags') } })
    }
  })
$supported = [bool](Get-Command Set-DnsClientDohServerAddress -ErrorAction SilentlyContinue)
$known = @()
if ($supported) {
  $known = @(Get-DnsClientDohServerAddress | ForEach-Object {
    @{ server = [string]$_.ServerAddress; template = [string]$_.DohTemplate; autoUpgrade = [bool]$_.AutoUpgrade; fallback = [bool]$_.AllowFallbackToUdp }
  })
}
$auto = Read-Value 'Dnscache\Parameters' 'EnableAutoDoh'
[Console]::Out.Write((ConvertTo-Json -Compress -Depth 6 @{ adapters = $adapters; known = $known; dohSupported = $supported; allKnownAuto = ($auto -eq '2') }))";

/// What Windows' DoH list says about one server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownDoh {
    pub template: String,
    pub auto_upgrade: bool,
    pub fallback: bool,
}

/// A server's place in that list before Vanta Deck changed it; `None` = it
/// was not listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DohBefore {
    pub server: IpAddr,
    pub known: Option<KnownDoh>,
}

#[derive(Debug, Clone, Deserialize)]
struct KnownServer {
    server: String,
    #[serde(flatten)]
    doh: KnownDoh,
}

#[derive(Debug, Clone, Deserialize)]
struct AdapterDoh {
    server: String,
    flags: u64,
}

#[derive(Debug, Clone, Deserialize)]
struct ReadAdapter {
    name: String,
    description: String,
    guid: String,
    index: u32,
    wifi: bool,
    /// IPv6 is turned on for the adapter.
    ipv6: bool,
    gateway: bool,
    dhcp: bool,
    servers: Vec<String>,
    static4: String,
    static6: String,
    doh: Vec<AdapterDoh>,
}

/// Windows' answer to [`READ_SCRIPT`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadDns {
    adapters: Vec<ReadAdapter>,
    known: Vec<KnownServer>,
    pub doh_supported: bool,
    /// `EnableAutoDoh = 2`: every listed server is asked over DoH.
    all_known_auto: bool,
}

/// An address as Windows writes it: an IPv6 one may end in `%<zone>`.
fn ip(text: &str) -> Option<IpAddr> {
    text.split('%').next()?.trim().parse().ok()
}

/// `NameServer` values: separated by commas or spaces.
fn static_list<T: std::str::FromStr>(text: &str) -> Vec<T> {
    text.split([',', ' ']).filter_map(|t| t.split('%').next()?.trim().parse().ok()).collect()
}

/// `fec0::/10`: what Windows lists for IPv6 when it has no server at all.
fn is_placeholder(ip: Ipv6Addr) -> bool {
    ip.segments()[0] & 0xffc0 == 0xfec0
}

impl ReadAdapter {
    fn in_use(&self) -> Servers {
        let mut found = Servers::default();
        for address in self.servers.iter().filter_map(|s| ip(s)) {
            match address {
                IpAddr::V4(v4) => found.ipv4.push(v4),
                IpAddr::V6(v6) if !is_placeholder(v6) => found.ipv6.push(v6),
                IpAddr::V6(_) => {}
            }
        }
        found
    }

    fn own(&self) -> Servers {
        Servers { ipv4: static_list::<Ipv4Addr>(&self.static4), ipv6: static_list::<Ipv6Addr>(&self.static6) }
    }
}

impl ReadDns {
    pub fn parse(bytes: &[u8]) -> Result<Self, DnsError> {
        serde_json::from_slice(bytes).map_err(|err| {
            tracing::warn!(error = %err, "Windows' DNS settings could not be read");
            DnsError::Read
        })
    }

    /// The connected adapters that lead somewhere: one without a gateway (a
    /// Hyper-V or WSL switch, a host-only network) asks no DNS server.
    /// Ethernet first, as Windows itself prefers it. Profiles are recognised
    /// among `profiles`.
    pub fn adapters(&self, profiles: &[DnsProfile]) -> Vec<Adapter> {
        let mut found: Vec<Adapter> = self
            .adapters
            .iter()
            .filter(|a| a.gateway && a.index != 0 && is_bare_guid(&a.guid))
            .map(|a| {
                let used = a.in_use();
                let own = a.own();
                Adapter {
                    name: a.name.clone(),
                    description: a.description.clone(),
                    kind: if a.wifi { AdapterKind::Wifi } else { AdapterKind::Ethernet },
                    interface_index: a.index,
                    interface_guid: a.guid.clone(),
                    dhcp: a.dhcp,
                    doh: self.doh_mode(a, &used),
                    profile: if own.ipv4.is_empty() { None } else { matching(&used, profiles) },
                    ipv4: FamilyDns { servers: used.ipv4.iter().map(ToString::to_string).collect(), automatic: own.ipv4.is_empty() },
                    ipv6: FamilyDns { servers: used.ipv6.iter().map(ToString::to_string).collect(), automatic: own.ipv6.is_empty() },
                    previous: None,
                }
            })
            .collect();
        found.sort_by(|a, b| (a.kind == AdapterKind::Wifi, &a.name).cmp(&(b.kind == AdapterKind::Wifi, &b.name)));
        found
    }

    fn find(&self, guid: &str) -> Option<&ReadAdapter> {
        self.adapters.iter().find(|a| a.guid.eq_ignore_ascii_case(guid))
    }

    /// The adapter's own static servers (empty = automatic).
    pub fn own_servers(&self, guid: &str) -> Servers {
        self.find(guid).map(ReadAdapter::own).unwrap_or_default()
    }

    /// The servers the adapter really uses now.
    pub fn servers_in_use(&self, guid: &str) -> Servers {
        self.find(guid).map(ReadAdapter::in_use).unwrap_or_default()
    }

    /// Whether the adapter has IPv6 at all: without it there is nothing to
    /// set, and nothing it could ask over it.
    pub fn has_ipv6(&self, guid: &str) -> bool {
        self.find(guid).is_some_and(|a| a.ipv6)
    }

    /// `server`'s entry in Windows' DoH list.
    pub fn known(&self, server: IpAddr) -> Option<&KnownDoh> {
        self.known.iter().find(|k| ip(&k.server) == Some(server)).map(|k| &k.doh)
    }

    fn doh_mode(&self, adapter: &ReadAdapter, used: &Servers) -> DohMode {
        let servers: Vec<IpAddr> = every(used).collect();
        let modes: Vec<DohMode> = servers.iter().map(|s| self.server_mode(adapter, *s)).collect();
        if !self.doh_supported || modes.iter().all(|m| *m == DohMode::Off) {
            DohMode::Off
        } else if modes.iter().all(|m| *m == DohMode::On) {
            DohMode::On
        } else {
            DohMode::Auto
        }
    }

    fn server_mode(&self, adapter: &ReadAdapter, server: IpAddr) -> DohMode {
        let flags = adapter.doh.iter().filter(|d| ip(&d.server) == Some(server)).fold(0, |all, d| all | d.flags);
        let known = self.known(server);
        let by_adapter = flags & (DOH_AUTO | DOH_ENABLE) != 0;
        let by_list = known.is_some_and(|k| k.auto_upgrade);
        if (by_adapter && flags & DOH_FALLBACK == 0) || known.is_some_and(|k| k.auto_upgrade && !k.fallback) {
            DohMode::On
        } else if by_adapter || by_list || flags & DOH_DDR != 0 || (self.all_known_auto && known.is_some()) {
            DohMode::Auto
        } else {
            DohMode::Off
        }
    }
}

fn every(servers: &Servers) -> impl Iterator<Item = IpAddr> + '_ {
    servers.ipv4.iter().map(|v| IpAddr::V4(*v)).chain(servers.ipv6.iter().map(|v| IpAddr::V6(*v)))
}

/// The profile with exactly these IPv4 servers, in any order.
fn matching(used: &Servers, profiles: &[DnsProfile]) -> Option<ProfileId> {
    let same = |p: &DnsProfile| p.servers.ipv4.len() == used.ipv4.len() && p.servers.ipv4.iter().all(|ip| used.ipv4.contains(ip));
    profiles.iter().find(|p| same(p)).map(|p| p.id)
}

/// `{xxxxxxxx-xxxx-…}`, as Windows writes an adapter's GUID.
fn is_bare_guid(text: &str) -> bool {
    text.strip_prefix('{').and_then(|t| t.strip_suffix('}')).is_some_and(is_guid)
}

// ── The elevated scripts ─────────────────────────────────────────────────

/// Which adapter a script changes. The GUID is checked again inside the
/// script: a UAC prompt can stay open while adapters come and go, and an
/// index may then belong to another one.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub index: u32,
    pub guid: &'a str,
}

/// Only System32's modules and tools, whatever the user's own environment
/// says: an administrator's shell must not load a module the user's account
/// could have put in front.
fn prelude(target: Target<'_>) -> Result<String, DnsError> {
    if !is_bare_guid(target.guid) {
        return Err(DnsError::AdapterGone);
    }
    Ok(format!(
        "$ErrorActionPreference='Stop';$env:PSModulePath=$PSHOME+'\\Modules';$ns=[Environment]::SystemDirectory+'\\netsh.exe';\
         try{{$g=[string](Get-NetAdapter -InterfaceIndex {}).InterfaceGuid}}catch{{exit {EXIT_ADAPTER_GONE}}};if($g -ne '{}'){{exit {EXIT_ADAPTER_GONE}}};",
        target.index, target.guid
    ))
}

/// Sets one family's static servers, or back to automatic when there are
/// none. `netsh` because it changes one family at a time. IPv4 must work;
/// whether IPv6 did is read back afterwards.
fn set_family(script: &mut String, family: &str, index: u32, servers: &[String]) {
    let check = if family == "ipv4" { format!("|Out-Null;if($LASTEXITCODE -ne 0){{exit {EXIT_SERVERS}}};") } else { "|Out-Null;".to_owned() };
    let mut line = |rest: String| {
        // Writing to a String cannot fail.
        let _ = write!(script, "& $ns interface {family} {rest}{check}");
    };
    let Some((first, others)) = servers.split_first() else {
        line(format!("set dnsservers name={index} source=dhcp"));
        return;
    };
    line(format!("set dnsservers name={index} source=static address={first} register=primary validate=no"));
    for (at, server) in others.iter().enumerate() {
        line(format!("add dnsservers name={index} address={server} index={} validate=no", at + 2));
    }
}

fn set_servers(script: &mut String, index: u32, servers: &Servers) {
    set_family(script, "ipv4", index, &servers.ipv4.iter().map(ToString::to_string).collect::<Vec<_>>());
    set_family(script, "ipv6", index, &servers.ipv6.iter().map(ToString::to_string).collect::<Vec<_>>());
}

const FINISH: &str = "try{Clear-DnsClientCache}catch{};exit 0";

fn quoted(servers: impl Iterator<Item = IpAddr>) -> String {
    servers.map(|s| format!("'{s}'")).collect::<Vec<_>>().join(",")
}

/// Puts `servers` into Windows' DoH list, or changes their entries.
fn list_doh(servers: &str, template: &str, fallback: bool, auto_upgrade: bool) -> String {
    let flag = |on: bool| if on { "$true" } else { "$false" };
    let entry = format!("-ServerAddress $s -DohTemplate '{template}' -AllowFallbackToUdp {} -AutoUpgrade {}", flag(fallback), flag(auto_upgrade));
    format!(
        "foreach($s in {servers}){{if(Get-DnsClientDohServerAddress|Where-Object{{$_.ServerAddress -eq $s}})\
         {{Set-DnsClientDohServerAddress {entry}}}else{{Add-DnsClientDohServerAddress {entry}}}}}"
    )
}

/// Applies `profile` to the adapter; `doh` = this Windows can encrypt DNS.
pub fn apply_script(target: Target<'_>, profile: &DnsProfile, doh: bool) -> Result<String, DnsError> {
    let mut script = prelude(target)?;
    if let Some(template) = profile.doh_template.as_deref().filter(|_| doh) {
        let template = doh_template(template).ok_or(DnsError::Template)?;
        let list = list_doh(&quoted(every(&profile.servers)), &template, false, true);
        let _ = write!(script, "try{{{list}}}catch{{exit {EXIT_DOH}}};");
    }
    set_servers(&mut script, target.index, &profile.servers);
    script.push_str(FINISH);
    Ok(script)
}

/// Gives the adapter `servers` back (none = automatic) and puts the DoH list
/// back as `undo` remembers it. A list entry that resists is left as it is:
/// it does nothing while no adapter uses that server.
pub fn reset_script(target: Target<'_>, servers: &Servers, undo: &[DohBefore]) -> Result<String, DnsError> {
    let mut script = prelude(target)?;
    set_servers(&mut script, target.index, servers);
    let unlisted = quoted(undo.iter().filter(|d| d.known.is_none()).map(|d| d.server));
    if !unlisted.is_empty() {
        let _ = write!(script, "foreach($s in {unlisted}){{try{{Remove-DnsClientDohServerAddress -ServerAddress $s}}catch{{}}}};");
    }
    let mut kept: Vec<(KnownDoh, Vec<IpAddr>)> = Vec::new();
    for before in undo {
        // Windows' own text, but it goes through the same check as the user's.
        let Some(known) = before.known.as_ref().filter(|k| doh_template(&k.template).as_deref() == Some(k.template.as_str())) else { continue };
        match kept.iter_mut().find(|(k, _)| k == known) {
            Some((_, servers)) => servers.push(before.server),
            None => kept.push((known.clone(), vec![before.server])),
        }
    }
    for (known, servers) in kept {
        let list = list_doh(&quoted(servers.into_iter()), &known.template, known.fallback, known.auto_upgrade);
        let _ = write!(script, "try{{{list}}}catch{{}};");
    }
    script.push_str(FINISH);
    Ok(script)
}

// ── The system itself ────────────────────────────────────────────────────

/// What this module needs from Windows. Both calls block.
pub trait Windows {
    fn read(&self) -> AppResult<ReadDns>;
    /// Runs an elevated script behind one UAC prompt; its exit code.
    fn run_elevated(&self, script: &str) -> AppResult<i32>;
}

pub struct System;

impl Windows for System {
    fn read(&self) -> AppResult<ReadDns> {
        use std::os::windows::process::CommandExt;
        let output = Command::new(elevate::powershell())
            .args(["-NoProfile", "-NonInteractive", "-Command", READ_SCRIPT])
            .creation_flags(elevate::CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .output()?;
        if !output.status.success() {
            tracing::warn!(code = ?output.status.code(), error = %String::from_utf8_lossy(&output.stderr), "the DNS settings script failed");
            return Err(DnsError::Read.into());
        }
        Ok(ReadDns::parse(&output.stdout)?)
    }

    fn run_elevated(&self, script: &str) -> AppResult<i32> {
        elevate::run_elevated_script(script)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::modules::network::doh_presets;
    use crate::modules::network::model::CustomInput;

    pub const WIFI: &str = "{DAE7D8B8-61E3-4510-B93D-B9DB6885DDCE}";
    const TARGET: Target<'static> = Target { index: 20, guid: WIFI };

    /// As the script prints it on a PC with Wi-Fi and a Hyper-V switch.
    pub fn read_json() -> serde_json::Value {
        serde_json::json!({
            "adapters": [
                { "name": "vEthernet (WSL)", "description": "Hyper-V Virtual Ethernet Adapter", "guid": "{92F88F32-3DCB-4EDC-B973-F86BF813ECAD}", "index": 45,
                  "wifi": false, "ipv6": true, "gateway": false, "dhcp": false, "servers": ["fec0:0:0:ffff::1%1"], "static4": "", "static6": "", "doh": [] },
                { "name": "Wi-Fi", "description": "Realtek", "guid": WIFI, "index": 20, "wifi": true, "ipv6": true, "gateway": true, "dhcp": true,
                  "servers": ["fe80::1%20", "192.168.1.1"], "static4": "", "static6": "", "doh": [] },
                { "name": "Ağ Bağlantısı", "description": "Intel", "guid": "{CA19C4D8-450E-4AAE-8E94-5638CBFF3BCC}", "index": 18, "wifi": false, "ipv6": true, "gateway": true,
                  "dhcp": false, "servers": ["1.1.1.1", "1.0.0.1", "fec0:0:0:ffff::1%1"], "static4": "1.1.1.1,1.0.0.1", "static6": "", "doh": [] }
            ],
            "known": [
                { "server": "1.1.1.1", "template": "https://cloudflare-dns.com/dns-query", "autoUpgrade": false, "fallback": false },
                { "server": "1.0.0.1", "template": "https://cloudflare-dns.com/dns-query", "autoUpgrade": false, "fallback": false }
            ],
            "dohSupported": true,
            "allKnownAuto": false
        })
    }

    pub fn read(json: &serde_json::Value) -> Result<ReadDns, DnsError> {
        ReadDns::parse(json.to_string().as_bytes())
    }

    #[test]
    fn connected_adapters_are_listed_with_their_servers() -> Result<(), DnsError> {
        let found = read(&read_json())?.adapters(&doh_presets::all());
        let names: Vec<&str> = found.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Ağ Bağlantısı", "Wi-Fi"], "Ethernet first; the switch without a gateway is not listed");
        let [ethernet, wifi] = found.as_slice() else { return Err(DnsError::Read) };
        assert_eq!((wifi.interface_index, wifi.dhcp, wifi.profile), (20, true, None));
        assert_eq!(wifi.ipv4, FamilyDns { servers: vec!["192.168.1.1".into()], automatic: true });
        assert_eq!(wifi.ipv6, FamilyDns { servers: vec!["fe80::1".into()], automatic: true }, "without its zone");
        assert_eq!((ethernet.ipv4.automatic, ethernet.profile), (false, Some(ProfileId::Cloudflare)));
        assert!(ethernet.ipv6.servers.is_empty(), "Windows' fec0:: placeholders are no servers");
        Ok(())
    }

    #[test]
    fn an_answer_that_is_not_ours_is_an_error() {
        for bad in ["", "null", "{}", "Access denied", r#"{"adapters":[{}],"known":[],"dohSupported":true,"allKnownAuto":false}"#] {
            assert_eq!(ReadDns::parse(bad.as_bytes()).map(|_| ()), Err(DnsError::Read), "{bad}");
        }
    }

    #[test]
    fn encryption_is_on_only_when_no_server_can_be_asked_in_the_clear() -> Result<(), DnsError> {
        let mode = |change: &dyn Fn(&mut serde_json::Value)| -> Result<Option<DohMode>, DnsError> {
            let mut json = read_json();
            change(&mut json);
            Ok(read(&json)?.adapters(&[]).first().map(|a| a.doh))
        };
        assert_eq!(mode(&|_| {})?, Some(DohMode::Off), "a listed server is still asked in the clear");
        assert_eq!(mode(&|j| j["known"][0]["autoUpgrade"] = true.into())?, Some(DohMode::Auto), "only one of two");
        let both = |j: &mut serde_json::Value| {
            j["known"][0]["autoUpgrade"] = true.into();
            j["known"][1]["autoUpgrade"] = true.into();
        };
        assert_eq!(mode(&both)?, Some(DohMode::On));
        assert_eq!(
            mode(&|j| {
                both(j);
                j["known"][1]["fallback"] = true.into();
            })?,
            Some(DohMode::Auto),
            "may fall back to plain DNS"
        );
        assert_eq!(mode(&|j| j["allKnownAuto"] = true.into())?, Some(DohMode::Auto));
        // Turned on in Windows' own Settings page.
        let flags = |a: u64, b: u64| move |j: &mut serde_json::Value| j["adapters"][2]["doh"] = serde_json::json!([{ "server": "1.1.1.1", "flags": a }, { "server": "1.0.0.1", "flags": b }]);
        assert_eq!(mode(&flags(1, 2))?, Some(DohMode::On));
        assert_eq!(mode(&flags(1, 5))?, Some(DohMode::Auto));
        assert_eq!(
            mode(&|j| {
                both(j);
                j["dohSupported"] = false.into();
            })?,
            Some(DohMode::Off)
        );
        Ok(())
    }

    /// Everything a script is made of besides its fixed words.
    fn is_inert(script: &str) -> bool {
        // Single-quoted parts hold data: an address, a GUID, a template, a fixed path.
        let parts: Vec<&str> = script.split('\'').collect();
        parts.len() % 2 == 1
            && parts.iter().skip(1).step_by(2).all(|data| data.bytes().all(|b| b.is_ascii_alphanumeric() || b"{}-._~:/\\".contains(&b)))
            && script.bytes().all(|b| (b' '..=b'~').contains(&b) && b != b'"' && b != b'`')
    }

    #[test]
    fn applying_is_one_fixed_script_for_both_families() -> Result<(), DnsError> {
        let quad9 = doh_presets::find(ProfileId::Quad9).ok_or(DnsError::Read)?;
        let script = apply_script(TARGET, &quad9, true)?;
        assert_eq!(
            script,
            "$ErrorActionPreference='Stop';$env:PSModulePath=$PSHOME+'\\Modules';$ns=[Environment]::SystemDirectory+'\\netsh.exe';\
             try{$g=[string](Get-NetAdapter -InterfaceIndex 20).InterfaceGuid}catch{exit 10};if($g -ne '{DAE7D8B8-61E3-4510-B93D-B9DB6885DDCE}'){exit 10};\
             try{foreach($s in '9.9.9.9','149.112.112.112','2620:fe::fe','2620:fe::9'){if(Get-DnsClientDohServerAddress|Where-Object{$_.ServerAddress -eq $s})\
             {Set-DnsClientDohServerAddress -ServerAddress $s -DohTemplate 'https://dns.quad9.net/dns-query' -AllowFallbackToUdp $false -AutoUpgrade $true}\
             else{Add-DnsClientDohServerAddress -ServerAddress $s -DohTemplate 'https://dns.quad9.net/dns-query' -AllowFallbackToUdp $false -AutoUpgrade $true}}}catch{exit 11};\
             & $ns interface ipv4 set dnsservers name=20 source=static address=9.9.9.9 register=primary validate=no|Out-Null;if($LASTEXITCODE -ne 0){exit 12};\
             & $ns interface ipv4 add dnsservers name=20 address=149.112.112.112 index=2 validate=no|Out-Null;if($LASTEXITCODE -ne 0){exit 12};\
             & $ns interface ipv6 set dnsservers name=20 source=static address=2620:fe::fe register=primary validate=no|Out-Null;\
             & $ns interface ipv6 add dnsservers name=20 address=2620:fe::9 index=2 validate=no|Out-Null;\
             try{Clear-DnsClientCache}catch{};exit 0"
        );
        for profile in doh_presets::all() {
            let script = apply_script(TARGET, &profile, true)?;
            assert!(is_inert(&script) && script.len() < 2500, "{script}");
            assert!(script.find("DohTemplate") < script.find("set dnsservers"), "encrypted before the first query");
        }
        assert!(!script.contains("EnableAutoDoh"), "nothing computer-wide");
        Ok(())
    }

    #[test]
    fn a_plain_profile_or_an_older_windows_gets_no_doh_lines() -> Result<(), DnsError> {
        let custom = CustomInput { ipv4: vec!["192.168.1.2".into()], ipv6: vec![], doh_template: None }.checked()?;
        let script = apply_script(TARGET, &custom, true)?;
        assert!(!script.contains("Doh"));
        assert!(script.contains("interface ipv6 set dnsservers name=20 source=dhcp"), "an earlier profile's IPv6 servers do not stay");
        assert!(!apply_script(TARGET, &doh_presets::find(ProfileId::Google).ok_or(DnsError::Read)?, false)?.contains("Doh"), "Windows 10");
        Ok(())
    }

    #[test]
    fn nothing_unchecked_gets_into_a_script() -> Result<(), DnsError> {
        let mut forged = doh_presets::find(ProfileId::Google).ok_or(DnsError::Read)?;
        forged.doh_template = Some("https://dns.google/q';Start-Process calc;'".into());
        assert_eq!(apply_script(TARGET, &forged, true), Err(DnsError::Template));
        for guid in ["", "DAE7D8B8-61E3-4510-B93D-B9DB6885DDCE", "{DAE7D8B8-61E3-4510-B93D-B9DB6885DDC'}", "{x}';calc;'{"] {
            let target = Target { index: 1, guid };
            assert_eq!(reset_script(target, &Servers::default(), &[]), Err(DnsError::AdapterGone), "{guid}");
        }
        // A template Windows' own list holds is not trusted either.
        let odd = DohBefore { server: IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), known: Some(KnownDoh { template: "https://x.test/q'&calc".into(), auto_upgrade: false, fallback: false }) };
        let script = reset_script(TARGET, &Servers::default(), &[odd])?;
        assert!(!script.contains("calc") && is_inert(&script));
        Ok(())
    }

    #[test]
    fn going_back_undoes_the_doh_list_too() -> Result<(), DnsError> {
        let listed = |a: u8| DohBefore {
            server: IpAddr::V4(Ipv4Addr::new(1, a, a, 1)),
            known: Some(KnownDoh { template: "https://cloudflare-dns.com/dns-query".into(), auto_upgrade: false, fallback: false }),
        };
        let added = DohBefore { server: IpAddr::V4(Ipv4Addr::new(94, 140, 14, 14)), known: None };
        let script = reset_script(TARGET, &Servers::default(), &[listed(1), added, listed(0)])?;
        assert!(script.contains("interface ipv4 set dnsservers name=20 source=dhcp|Out-Null;if($LASTEXITCODE -ne 0){exit 12};"), "{script}");
        assert!(script.contains("interface ipv6 set dnsservers name=20 source=dhcp|Out-Null;"), "{script}");
        assert!(script.contains("foreach($s in '94.140.14.14'){try{Remove-DnsClientDohServerAddress -ServerAddress $s}catch{}};"), "{script}");
        assert!(script.contains("foreach($s in '1.1.1.1','1.0.0.1'){") && script.contains("-AutoUpgrade $false"), "{script}");
        assert!(is_inert(&script) && script.ends_with("exit 0"));

        let own = Servers { ipv4: vec![Ipv4Addr::new(10, 0, 0, 2)], ipv6: vec![] };
        let script = reset_script(TARGET, &own, &[])?;
        assert!(script.contains("ipv4 set dnsservers name=20 source=static address=10.0.0.2"), "a fixed IP gets its own servers back");
        assert!(!script.contains("Doh"));
        Ok(())
    }

    /// Windows PowerShell itself finds no syntax error in what it would run
    /// elevated (parsed, never run).
    #[test]
    fn powershell_parses_every_script() -> AppResult<()> {
        let mut scripts = vec![READ_SCRIPT.to_owned()];
        for profile in doh_presets::all() {
            scripts.push(apply_script(TARGET, &profile, true)?);
            let undo: Vec<DohBefore> = every(&profile.servers)
                .enumerate()
                .map(|(i, server)| DohBefore {
                    server,
                    known: (i % 2 == 0).then(|| KnownDoh { template: "https://dns.google/dns-query".into(), auto_upgrade: false, fallback: true }),
                })
                .collect();
            scripts.push(reset_script(TARGET, &profile.servers, &undo)?);
        }
        for script in scripts {
            let output = Command::new(elevate::powershell())
                .args(["-NoProfile", "-NonInteractive", "-Command", "$e = $null; [void][Management.Automation.Language.Parser]::ParseInput($env:VANTA_TEST, [ref]$null, [ref]$e); $e.Count; $e"])
                .env("VANTA_TEST", &script)
                .output()?;
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "0", "{script}");
        }
        Ok(())
    }

    /// Read-only, no admin rights: works on whatever PC runs the tests.
    #[test]
    fn this_computers_settings_can_be_read() -> AppResult<()> {
        let found = System.read()?;
        for adapter in found.adapters(&doh_presets::all()) {
            assert!(adapter.interface_index > 0 && is_bare_guid(&adapter.interface_guid) && !adapter.name.is_empty());
        }
        Ok(())
    }
}
