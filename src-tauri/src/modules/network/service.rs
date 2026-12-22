//! What applying a profile and going back mean: what is remembered first,
//! which script runs, and what Windows says afterwards. Blocking; the system
//! is behind [`Windows`], so all of it is tested without touching one.

use std::net::IpAddr;
use std::time::Duration;

use super::dns::{self, DohBefore, EXIT_ADAPTER_GONE, ReadDns, Target, Windows};
use super::model::{Adapter, DnsChange, DnsError, DnsProfile, DnsState, Servers};
use super::repo::{self, Backup};
use super::doh_presets;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};

/// Windows may take a moment to report a change it has made.
const READ_BACK_TRIES: usize = 4;
const READ_BACK_PAUSE: Duration = Duration::from_millis(400);

/// What was read, with the profiles recognised and the backups added.
fn describe(db: &Db, read: &ReadDns) -> AppResult<DnsState> {
    let (selected, custom) = db.run_blocking(|c| repo::settings(c))?;
    let backups = db.run_blocking(|c| repo::backups(c))?;
    let presets = doh_presets::all();
    let mut known = presets.clone();
    known.extend(custom.clone());
    let mut adapters = read.adapters(&known);
    for adapter in &mut adapters {
        adapter.previous = find(&backups, &adapter.interface_guid).map(|b| b.previous.clone()).filter(|p| !p.ipv4.is_empty());
    }
    Ok(DnsState { adapters, doh_supported: read.doh_supported, presets, custom, selected })
}

fn find<'a>(backups: &'a [Backup], guid: &str) -> Option<&'a Backup> {
    backups.iter().find(|b| b.guid.eq_ignore_ascii_case(guid))
}

pub fn state(db: &Db, windows: &impl Windows) -> AppResult<DnsState> {
    describe(db, &windows.read()?)
}

fn adapter(read: &ReadDns, index: u32) -> Result<Adapter, DnsError> {
    read.adapters(&[]).into_iter().find(|a| a.interface_index == index).ok_or(DnsError::AdapterGone)
}

/// What to remember about `adapter` before `profile` goes on it. Servers
/// Vanta Deck itself set are never taken for the user's own; what the DoH
/// list said is kept from the first change on, also when another adapter
/// made it. Until Windows says that `profile` is on, the adapter may still
/// have Vanta Deck's earlier servers, or some of either: `applied` names both.
fn backup_for(read: &ReadDns, adapter: &Adapter, profile: &DnsProfile, saved: &[Backup], now: i64) -> Backup {
    let own = read.own_servers(&adapter.interface_guid);
    let earlier = find(saved, &adapter.interface_guid);
    let mut applied = profile.servers.clone();
    let previous = match earlier {
        Some(b) if !own.ipv4.is_empty() && own.ipv4.iter().all(|ip| b.applied.ipv4.contains(ip)) => {
            applied.ipv4.extend(b.applied.ipv4.iter().filter(|ip| !profile.servers.ipv4.contains(ip)));
            applied.ipv6.extend(b.applied.ipv6.iter().filter(|ip| !profile.servers.ipv6.contains(ip)));
            b.previous.clone()
        }
        _ => own,
    };
    let mut doh_before = earlier.map(|b| b.doh_before.clone()).unwrap_or_default();
    if profile.doh_template.is_some() && read.doh_supported {
        for server in addresses(&profile.servers) {
            if doh_before.iter().any(|d| d.server == server) {
                continue;
            }
            let first = saved.iter().flat_map(|b| &b.doh_before).find(|d| d.server == server).cloned();
            doh_before.push(first.unwrap_or_else(|| DohBefore { server, known: read.known(server).cloned() }));
        }
    }
    Backup { guid: adapter.interface_guid.clone(), previous, applied, doh_before, saved_at: now }
}

fn addresses(servers: &Servers) -> Vec<IpAddr> {
    servers.ipv4.iter().map(|v| IpAddr::V4(*v)).chain(servers.ipv6.iter().map(|v| IpAddr::V6(*v))).collect()
}

/// Reads until the adapter's servers are as `done` wants them; the last
/// answer either way.
fn read_back(windows: &impl Windows, done: impl Fn(&ReadDns) -> bool) -> AppResult<(ReadDns, bool)> {
    let mut read = windows.read()?;
    for _ in 1..READ_BACK_TRIES {
        if done(&read) {
            return Ok((read, true));
        }
        std::thread::sleep(READ_BACK_PAUSE);
        read = windows.read()?;
    }
    let ok = done(&read);
    Ok((read, ok))
}

/// Puts `profile` on the adapter: remember → one UAC prompt → read back.
/// An adapter with IPv6 turned off gets the IPv4 servers only, which is all
/// it can use. `resolves` is left `true` for the caller to find out.
pub fn apply(db: &Db, windows: &impl Windows, index: u32, profile: &DnsProfile, now: i64) -> AppResult<DnsChange> {
    let read = windows.read()?;
    let adapter = adapter(&read, index)?;
    let guid = adapter.interface_guid.as_str();
    let mut usable = profile.clone();
    if !read.has_ipv6(guid) {
        usable.servers.ipv6.clear();
    }
    let script = dns::apply_script(Target { index, guid }, &usable, read.doh_supported)?;
    let saved = db.run_blocking(|c| repo::backups(c))?;
    let backup = backup_for(&read, &adapter, &usable, &saved, now);
    // On the disk before anything changes.
    db.run_blocking(|c| crate::core::db::durably(c, |c| repo::put_backup(c, &backup)))?;
    let unchanged = || {
        db.run_blocking(|c| match find(&saved, guid) {
            Some(earlier) => repo::put_backup(c, earlier),
            None => repo::remove_backup(c, guid),
        })
    };
    match windows.run_elevated(&script) {
        Ok(0) => {}
        Ok(EXIT_ADAPTER_GONE) => {
            unchanged()?;
            return Err(DnsError::AdapterGone.into());
        }
        Ok(step) => {
            tracing::warn!(step, "the DNS script did not finish");
            return Err(DnsError::Failed(step).into());
        }
        Err(err) => {
            // Any other error may come after the script ran, or while it still does.
            if matches!(err, AppError::ElevationCancelled) {
                unchanged()?;
            }
            return Err(err);
        }
    }
    let wanted = &usable.servers;
    let ipv6_done = |r: &ReadDns| wanted.ipv6.is_empty() || r.servers_in_use(guid).ipv6 == wanted.ipv6;
    let (read, _) = read_back(windows, |r| r.servers_in_use(guid).ipv4 == wanted.ipv4 && ipv6_done(r))?;
    if read.servers_in_use(guid).ipv4 != wanted.ipv4 {
        tracing::warn!("Windows does not use the DNS servers it was given");
        return Err(DnsError::NotApplied.into());
    }
    let backup = Backup { applied: usable.servers.clone(), ..backup };
    db.run_blocking(|c| {
        repo::put_backup(c, &backup)?;
        repo::save_profile(c, profile)
    })?;
    tracing::info!(profile = ?profile.id, "DNS servers changed");
    let ipv6_applied = ipv6_done(&read);
    if !ipv6_applied {
        tracing::warn!("the adapter did not take the IPv6 DNS servers");
    }
    Ok(DnsChange { state: describe(db, &read)?, ipv6_applied, restored_static: false, resolves: true })
}

/// Back to automatic (DHCP) DNS for both families. An adapter with a fixed IP
/// address has no automatic DNS: it gets the static servers back it had
/// before, and without any the reset is refused rather than leaving it
/// with no DNS at all.
pub fn reset(db: &Db, windows: &impl Windows, index: u32) -> AppResult<DnsChange> {
    let read = windows.read()?;
    let adapter = adapter(&read, index)?;
    let guid = adapter.interface_guid.as_str();
    let saved = db.run_blocking(|c| repo::backups(c))?;
    let backup = find(&saved, guid);
    let servers = if adapter.dhcp {
        Servers::default()
    } else {
        backup.map(|b| b.previous.clone()).filter(|p| !p.ipv4.is_empty()).ok_or(DnsError::NoAutomatic)?
    };
    // Another adapter may still use a server this one shares with it.
    let in_use_elsewhere: Vec<IpAddr> = saved.iter().filter(|b| !b.guid.eq_ignore_ascii_case(guid)).flat_map(|b| addresses(&b.applied)).collect();
    let undo: Vec<DohBefore> = backup.map(|b| b.doh_before.iter().filter(|d| !in_use_elsewhere.contains(&d.server)).cloned().collect()).unwrap_or_default();
    let script = dns::reset_script(Target { index, guid }, &servers, &undo)?;
    match windows.run_elevated(&script)? {
        0 => {}
        EXIT_ADAPTER_GONE => return Err(DnsError::AdapterGone.into()),
        step => {
            tracing::warn!(step, "the DNS reset script did not finish");
            return Err(DnsError::Failed(step).into());
        }
    }
    let (read, done) = read_back(windows, |r| r.own_servers(guid).ipv4 == servers.ipv4)?;
    if !done {
        return Err(DnsError::NotApplied.into());
    }
    db.run_blocking(|c| repo::remove_backup(c, guid))?;
    tracing::info!("DNS servers back to what they were");
    Ok(DnsChange { state: describe(db, &read)?, ipv6_applied: true, restored_static: !servers.ipv4.is_empty(), resolves: true })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::net::Ipv4Addr;

    use super::*;
    use crate::modules::network::dns::tests::{WIFI, read, read_json};
    use crate::modules::network::model::{CustomInput, DohMode, ProfileId};

    const ETHERNET: &str = "{CA19C4D8-450E-4AAE-8E94-5638CBFF3BCC}";

    /// Answers like Windows: a script that succeeds changes what is read next.
    struct Fake {
        json: RefCell<serde_json::Value>,
        answer: fn() -> AppResult<i32>,
        /// Whether a successful script takes effect.
        obeys: bool,
        takes_ipv6: bool,
        scripts: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new(answer: fn() -> AppResult<i32>) -> Self {
            Self { json: RefCell::new(read_json()), answer, obeys: true, takes_ipv6: true, scripts: RefCell::default() }
        }

        /// The servers a script sets for a family, as Windows would store them.
        fn set_by(script: &str, family: &str) -> Vec<String> {
            script
                .split("& $ns interface ")
                .filter(|part| part.starts_with(family))
                .filter_map(|part| part.split("address=").nth(1)?.split([' ', '|']).next().map(str::to_owned))
                .collect()
        }
    }

    impl Windows for Fake {
        fn read(&self) -> AppResult<ReadDns> {
            Ok(read(&self.json.borrow())?)
        }

        fn run_elevated(&self, script: &str) -> AppResult<i32> {
            let code = (self.answer)()?;
            self.scripts.borrow_mut().push(script.to_owned());
            if code == 0 && self.obeys {
                let mut json = self.json.borrow_mut();
                let adapters = json["adapters"].as_array_mut().into_iter().flatten();
                for adapter in adapters.filter(|a| a["guid"].as_str().is_some_and(|g| script.contains(g))) {
                    let (v4, v6) = (Self::set_by(script, "ipv4"), if self.takes_ipv6 { Self::set_by(script, "ipv6") } else { Vec::new() });
                    adapter["static4"] = v4.join(",").into();
                    adapter["static6"] = v6.join(",").into();
                    let used: Vec<String> = if v4.is_empty() { vec!["192.168.1.1".into()] } else { v4.into_iter().chain(v6).collect() };
                    adapter["servers"] = used.into();
                }
                if let Some(servers) = script.split("foreach($s in ").nth(1).and_then(|s| s.split(')').next()).filter(|_| script.contains("-AutoUpgrade $true")) {
                    let template = "https://dns.google/dns-query";
                    let known = servers.split(',').map(|s| serde_json::json!({ "server": s.trim_matches('\''), "template": template, "autoUpgrade": true, "fallback": false }));
                    json["known"] = known.collect::<Vec<_>>().into();
                }
            }
            Ok(code)
        }
    }

    fn preset(id: ProfileId) -> AppResult<DnsProfile> {
        doh_presets::find(id).ok_or_else(|| AppError::NotFound("profil".into()))
    }

    fn backups(db: &Db) -> AppResult<Vec<Backup>> {
        db.run_blocking(|c| repo::backups(c))
    }

    fn code<T: std::fmt::Debug>(result: AppResult<T>) -> Option<String> {
        result.err().and_then(|e| e.code()).map(|c| c.code)
    }

    #[test]
    fn a_profile_goes_on_and_automatic_comes_back() -> AppResult<()> {
        let (db, windows) = (Db::open_in_memory()?, Fake::new(|| Ok(0)));
        let change = apply(&db, &windows, 20, &preset(ProfileId::Quad9)?, 7)?;
        let wifi = change.state.adapters.iter().find(|a| a.interface_index == 20).ok_or(DnsError::Read)?;
        assert_eq!((wifi.profile, wifi.doh, wifi.ipv4.automatic), (Some(ProfileId::Quad9), DohMode::On, false));
        assert_eq!((change.ipv6_applied, change.state.selected, &wifi.previous), (true, ProfileId::Quad9, &None));
        let saved = backups(&db)?;
        assert_eq!(saved.first().map(|b| (b.previous.clone(), b.doh_before.len(), b.saved_at)), Some((Servers::default(), 4, 7)), "it was automatic before");

        let change = reset(&db, &windows, 20)?;
        let wifi = change.state.adapters.iter().find(|a| a.interface_index == 20).ok_or(DnsError::Read)?;
        assert!(wifi.ipv4.automatic && wifi.ipv6.automatic && !change.restored_static);
        assert_eq!(change.state.selected, ProfileId::Quad9, "the choice itself is remembered");
        assert!(backups(&db)?.is_empty());
        let scripts = windows.scripts.borrow();
        assert!(scripts.last().is_some_and(|s| s.contains("Remove-DnsClientDohServerAddress") && s.contains("source=dhcp")), "Quad9 was not in the list before");
        Ok(())
    }

    #[test]
    fn an_adapter_without_ipv6_gets_ipv4_only_and_nothing_is_amiss() -> AppResult<()> {
        let (db, windows) = (Db::open_in_memory()?, Fake::new(|| Ok(0)));
        windows.json.borrow_mut()["adapters"][1]["ipv6"] = false.into();
        let change = apply(&db, &windows, 20, &preset(ProfileId::Cloudflare)?, 1)?;
        assert!(change.ipv6_applied, "not a failure: there is no IPv6 to set");
        let wifi = change.state.adapters.iter().find(|a| a.interface_index == 20).ok_or(DnsError::Read)?;
        assert_eq!((wifi.profile, wifi.doh), (Some(ProfileId::Cloudflare), DohMode::On));
        assert!(windows.scripts.borrow().iter().all(|s| !s.contains("2606:")), "no IPv6 address is even tried");
        assert_eq!(backups(&db)?.first().map(|b| (b.applied.ipv6.len(), b.doh_before.len())), Some((0, 2)));
        Ok(())
    }

    #[test]
    fn ipv6_servers_the_adapter_refuses_are_reported() -> AppResult<()> {
        let (db, mut windows) = (Db::open_in_memory()?, Fake::new(|| Ok(0)));
        windows.takes_ipv6 = false;
        assert!(!apply(&db, &windows, 20, &preset(ProfileId::Cloudflare)?, 1)?.ipv6_applied, "IPv6 is on: queries still go elsewhere");
        Ok(())
    }

    #[test]
    fn a_declined_prompt_changes_and_remembers_nothing() -> AppResult<()> {
        let (db, windows) = (Db::open_in_memory()?, Fake::new(|| Err(AppError::ElevationCancelled)));
        assert!(matches!(apply(&db, &windows, 20, &preset(ProfileId::Google)?, 1), Err(AppError::ElevationCancelled)));
        assert!(backups(&db)?.is_empty());
        assert_eq!(state(&db, &windows)?.selected, ProfileId::Cloudflare);

        // With an earlier change in place, that one's backup stays as it was.
        apply(&db, &Fake::new(|| Ok(0)), 20, &preset(ProfileId::Quad9)?, 1)?;
        let before = backups(&db)?;
        assert!(apply(&db, &windows, 20, &preset(ProfileId::Google)?, 2).is_err());
        assert!(matches!(reset(&db, &windows, 20), Err(AppError::ElevationCancelled)));
        assert_eq!(backups(&db)?, before);
        Ok(())
    }

    #[test]
    fn a_change_whose_result_is_not_known_keeps_what_was_before() -> AppResult<()> {
        let (db, mut windows) = (Db::open_in_memory()?, Fake::new(|| Err(AppError::Remote("x".into()))));
        assert!(apply(&db, &windows, 20, &preset(ProfileId::Google)?, 1).is_err());
        assert_eq!(backups(&db)?.first().map(|b| b.guid.as_str()), Some(WIFI), "the script may have run");
        // The Ethernet adapter has a fixed IP and a static server of its own.
        windows.json.borrow_mut()["adapters"][2]["static4"] = "10.0.0.2".into();
        let plain = CustomInput { ipv4: vec!["45.90.28.10".into()], ipv6: vec![], doh_template: None }.checked()?;
        for (first, answer) in [(preset(ProfileId::Quad9)?, (|| Err(AppError::Remote("x".into()))) as fn() -> AppResult<i32>), (plain, || Ok(11))] {
            windows.answer = || Ok(0);
            apply(&db, &windows, 18, &first, 2)?;
            assert_eq!(find(&backups(&db)?, ETHERNET).map(|b| &b.applied.ipv4), Some(&first.servers.ipv4));
            windows.answer = answer;
            assert!(apply(&db, &windows, 18, &preset(ProfileId::Google)?, 3).is_err());
            windows.answer = || Ok(0);
            apply(&db, &windows, 18, &preset(ProfileId::Cloudflare)?, 4)?;
            assert_eq!(find(&backups(&db)?, ETHERNET).map(|b| b.previous.ipv4.clone()), Some(vec![Ipv4Addr::new(10, 0, 0, 2)]), "not the servers Vanta Deck had set");
        }
        Ok(())
    }

    #[test]
    fn switching_profiles_keeps_the_first_state_as_the_one_to_go_back_to() -> AppResult<()> {
        let (db, windows) = (Db::open_in_memory()?, Fake::new(|| Ok(0)));
        // The Ethernet adapter has a fixed IP and static servers of its own.
        windows.json.borrow_mut()["adapters"][2]["static4"] = "10.0.0.2".into();
        windows.json.borrow_mut()["adapters"][2]["servers"] = serde_json::json!(["10.0.0.2"]);
        apply(&db, &windows, 18, &preset(ProfileId::Cloudflare)?, 1)?;
        let change = apply(&db, &windows, 18, &preset(ProfileId::Google)?, 2)?;
        let own = Servers { ipv4: vec![Ipv4Addr::new(10, 0, 0, 2)], ipv6: vec![] };
        assert_eq!(change.state.adapters.first().and_then(|a| a.previous.clone()), Some(own.clone()));
        let saved = backups(&db)?;
        let [backup] = saved.as_slice() else { return Err(DnsError::Read.into()) };
        assert_eq!((&backup.previous, backup.doh_before.len()), (&own, 8), "both profiles' servers");
        let listed = backup.doh_before.iter().find(|d| d.server == IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))).and_then(|d| d.known.as_ref());
        assert_eq!(listed.map(|k| k.auto_upgrade), Some(false), "as Windows had it before the first change");

        let change = reset(&db, &windows, 18)?;
        assert!(change.restored_static, "no DHCP: its own servers, not none");
        assert_eq!(change.state.adapters.first().map(|a| a.ipv4.servers.clone()), Some(vec!["10.0.0.2".to_owned()]));
        Ok(())
    }

    #[test]
    fn a_fixed_ip_without_earlier_servers_is_not_left_without_dns() -> AppResult<()> {
        let (db, windows) = (Db::open_in_memory()?, Fake::new(|| Ok(0)));
        assert_eq!(code(reset(&db, &windows, 18)).as_deref(), Some("dns.noAutomatic"));
        assert!(windows.scripts.borrow().is_empty(), "no UAC prompt either");
        Ok(())
    }

    #[test]
    fn servers_the_user_changed_meanwhile_are_the_new_state_to_go_back_to() -> AppResult<()> {
        let (db, windows) = (Db::open_in_memory()?, Fake::new(|| Ok(0)));
        apply(&db, &windows, 20, &preset(ProfileId::Quad9)?, 1)?;
        windows.json.borrow_mut()["adapters"][1]["static4"] = "192.168.1.53".into();
        apply(&db, &windows, 20, &preset(ProfileId::Google)?, 2)?;
        assert_eq!(backups(&db)?.first().map(|b| b.previous.ipv4.clone()), Some(vec![Ipv4Addr::new(192, 168, 1, 53)]));
        Ok(())
    }

    #[test]
    fn a_server_another_adapter_uses_stays_encrypted() -> AppResult<()> {
        let (db, windows) = (Db::open_in_memory()?, Fake::new(|| Ok(0)));
        apply(&db, &windows, 20, &preset(ProfileId::Google)?, 1)?;
        apply(&db, &windows, 18, &preset(ProfileId::Google)?, 2)?;
        let saved = backups(&db)?;
        assert!(saved.iter().all(|b| b.doh_before.iter().all(|d| d.known.is_none())), "the second adapter does not take our entry for Windows' own");
        reset(&db, &windows, 20)?;
        assert!(windows.scripts.borrow().last().is_some_and(|s| !s.contains("Doh")), "the other adapter still needs them");
        assert_eq!(backups(&db)?.first().map(|b| b.guid.as_str()), Some(ETHERNET));
        Ok(())
    }

    #[test]
    fn failures_say_what_happened() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        let google = preset(ProfileId::Google)?;
        assert_eq!(code(apply(&db, &Fake::new(|| Ok(0)), 45, &google, 1)).as_deref(), Some("dns.adapterGone"), "a switch without a gateway");
        assert_eq!(code(apply(&db, &Fake::new(|| Ok(EXIT_ADAPTER_GONE)), 20, &google, 1)).as_deref(), Some("dns.adapterGone"));
        assert!(backups(&db)?.is_empty());
        assert_eq!(code(apply(&db, &Fake::new(|| Ok(12)), 20, &google, 1)).as_deref(), Some("dns.failed"));
        assert_eq!(backups(&db)?.first().map(|b| b.guid.as_str()), Some(WIFI), "something may have changed: keep what it was");

        let mut deaf = Fake::new(|| Ok(0));
        deaf.obeys = false;
        assert_eq!(code(apply(&db, &deaf, 20, &google, 1)).as_deref(), Some("dns.notApplied"));
        assert_eq!(state(&db, &deaf)?.selected, ProfileId::Cloudflare, "not the applied one");
        Ok(())
    }
}
