//! Finds the devices on the local network that announce an SSH server over Bonjour.
//!
//! We ask the resolver of the system (`platform::Discovery`). We never open our own multicast
//! socket, because that would compete with the system one, and we announce nothing here: the only service this device announces is the one of an open
//! pairing window, which `advert.rs` registers. We also read that service on other devices, for the
//! account name. What a device announces is text from the network, so
//! every name and host is checked before it leaves this module.

use super::{
    advert::{decode_txt, Advert},
    destination::Destination,
    peers::clean_name,
};
use crate::platform::{self, Announced, ServiceKind};
use serde::Serialize;
use std::time::Duration;

/// How long one search runs. Devices answer within a fraction of a second on a quiet network.
pub const TIMEOUT: Duration = Duration::from_secs(2);

/// A device that announced an SSH server. `host` has passed the rules of `Destination`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    pub name: String,
    pub host: String,
    pub port: u16,
    /// What the pairing window of that device announces, when it has one open. It is a hint
    /// from the network: the code is still needed to pair.
    pub pairing: Option<Pairing>,
}

/// The account and the id that an open pairing window announced.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Pairing {
    pub account: String,
    pub id: String,
}

/// Builds one entry from text that the network sent, or nothing when any part is not valid.
fn found_from(name: &str, host: &str, port: u16) -> Option<Found> {
    let host = host.strip_suffix('.').unwrap_or(host);
    let destination = Destination::new("x", host, Some(port)).ok()?;
    let host = destination.host().to_owned();
    let name = clean_name(name);
    Some(Found {
        name: if name.is_empty() { host.clone() } else { name },
        host,
        port,
        pairing: None,
    })
}

/// Puts each valid pairing announcement on the device of the same host. An announcement of a host
/// that announces no SSH server is a device of its own, at the host and port it resolved to: macOS
/// does not always announce the SSH server of a Mac whose Remote Login is on, and the pairing
/// window is what the person looks for. A second announcement for a host is dropped.
fn attach(mut found: Vec<Found>, adverts: Vec<Announced>) -> Vec<Found> {
    for raw in adverts {
        let Some(own) = found_from(&raw.name, &raw.host, raw.port.max(1)) else { continue };
        let Some(Advert { account, id }) = decode_txt(&raw.txt) else { continue };
        let pairing = Pairing { account, id };
        if found.iter().any(|item| item.host == own.host) {
            for item in found.iter_mut().filter(|item| item.host == own.host && item.pairing.is_none()) {
                item.pairing = Some(pairing.clone());
            }
        } else {
            found.push(Found { pairing: Some(pairing), ..own });
        }
    }
    found
}

/// Drops this device and repeats, then sorts by name. One device answers once for each network
/// interface, so the host and port are the identity.
fn finish(found: Vec<Found>, own_host: Option<&str>) -> Vec<Found> {
    let own = own_host.map(|host| host.trim_end_matches('.').to_ascii_lowercase());
    let mut kept: Vec<Found> = Vec::new();
    for item in found {
        if own.as_deref() == Some(item.host.as_str()) {
            continue;
        }
        if kept.iter().any(|other| other.host == item.host && other.port == item.port) {
            continue;
        }
        kept.push(item);
    }
    kept.sort_by_cached_key(|item| (item.name.to_lowercase(), item.host.clone(), item.port));
    kept
}

/// Searches for `TIMEOUT`. It blocks, so call it off the main thread.
pub fn discover() -> Result<Vec<Found>, &'static str> {
    let own = crate::proxy::network().hostname;
    // Both searches run at the same time, so the wait stays one `TIMEOUT`. A failed search for
    // pairing windows only means that no account is filled in.
    let pairing = std::thread::spawn(|| platform::discovery().browse(ServiceKind::Pairing, TIMEOUT));
    let servers: Vec<Found> = platform::discovery().browse(ServiceKind::SshServers, TIMEOUT)?
        .into_iter()
        .filter_map(|raw| found_from(&raw.name, &raw.host, raw.port))
        .collect();
    let adverts = pairing.join().ok().and_then(Result::ok).unwrap_or_default();
    // This device's own window is dropped with the rest of this device.
    Ok(finish(attach(servers, adverts), own.as_deref()))
}

/// The SSH servers that Bonjour announces now, as host and port, without this device. A paired
/// device that moved is looked for among them. It blocks for `TIMEOUT`.
pub fn ssh_servers() -> Result<Vec<(String, u16)>, &'static str> {
    let own = crate::proxy::network().hostname;
    let servers: Vec<Found> = platform::discovery().browse(ServiceKind::SshServers, TIMEOUT)?
        .into_iter()
        .filter_map(|raw| found_from(&raw.name, &raw.host, raw.port))
        .collect();
    Ok(hosts(finish(servers, own.as_deref())))
}

/// The host and port of each server, in the order of the list.
fn hosts(found: Vec<Found>) -> Vec<(String, u16)> {
    found.into_iter().map(|item| (item.host, item.port)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str, host: &str, port: u16) -> Found {
        Found { name: name.into(), host: host.into(), port, pairing: None }
    }

    const ID: &str = "0123456789abcdef0123456789abcdef";

    fn raw(host: &str, txt: Vec<u8>) -> Announced {
        Announced { name: "Studio".into(), host: host.into(), port: 22, txt }
    }

    fn txt(account: &str) -> Vec<u8> {
        crate::remote::advert::encode_txt(&Advert { account: account.into(), id: ID.into() }).unwrap()
    }

    #[test]
    fn an_announcement_is_matched_to_the_device_of_the_same_host() {
        let list = vec![found("A", "a.local", 22), found("B", "b.local", 22)];
        let out = attach(list, vec![raw("B.local.", txt("rey")), raw("c.local", txt("zed"))]);
        assert_eq!(out[0].pairing, None);
        assert_eq!(out[1].pairing, Some(Pairing { account: "rey".into(), id: ID.into() }));
        // A pairing window of a Mac that announces no SSH server is found all the same, at its own host.
        assert_eq!(out[2], Found { name: "Studio".into(), host: "c.local".into(), port: 22, pairing: Some(Pairing { account: "zed".into(), id: ID.into() }) });
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn this_devices_own_window_is_not_found() {
        let out = finish(attach(Vec::new(), vec![raw("me.local.", txt("rey"))]), Some("Me.local."));
        assert!(out.is_empty());
    }

    #[test]
    fn a_bad_record_or_host_attaches_nothing_and_the_first_good_record_wins() {
        let list = vec![found("A", "a.local", 22)];
        let bad = vec![
            raw("a.local", b"junk".to_vec()),
            raw("a.local", txt("rey")[..5].to_vec()),
            raw("-oProxyCommand=x", txt("rey")),
            raw("", txt("rey")),
        ];
        let attached = attach(list.clone(), bad);
        assert_eq!(attached[0].pairing, None);
        assert_eq!(attached.len(), 1, "a bad record makes no device");
        let two = attach(list, vec![raw("a.local", txt("first")), raw("a.local", txt("second"))]);
        assert_eq!(two[0].pairing.as_ref().unwrap().account, "first");
    }

    #[test]
    fn a_host_from_the_network_is_checked_and_lowercased() {
        assert_eq!(found_from("Studio", "Studio-Mac.local.", 22), Some(found("Studio", "studio-mac.local", 22)));
        assert_eq!(found_from("x", "-oProxyCommand=x", 22), None);
        assert_eq!(found_from("x", "a b.local", 22), None);
        assert_eq!(found_from("x", "host.local", 0), None);
        assert_eq!(found_from("x", "", 22), None);
    }

    #[test]
    fn a_name_is_cleaned_and_falls_back_to_the_host() {
        assert_eq!(found_from("  Of\u{7}fice \n", "office.local", 22).unwrap().name, "Office");
        assert_eq!(found_from("\u{7}", "office.local", 22).unwrap().name, "office.local");
        assert!(found_from(&"n".repeat(500), "office.local", 22).unwrap().name.chars().count() <= super::super::peers::MAX_NAME);
    }

    #[test]
    fn this_device_and_repeats_are_dropped_and_the_rest_is_sorted() {
        let list = vec![
            found("zeta", "zeta.local", 22),
            found("Me", "me.local", 22),
            found("alpha", "alpha.local", 22),
            found("alpha", "alpha.local", 22),
            found("Alpha again", "alpha.local", 2222),
        ];
        let names: Vec<_> = finish(list, Some("Me.local.")).into_iter().map(|item| (item.name, item.port)).collect();
        assert_eq!(
            names,
            vec![("alpha".to_owned(), 22), ("Alpha again".to_owned(), 2222), ("zeta".to_owned(), 22)]
        );
    }

    /// A manual check on the real network: `cargo test discovery_manual -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn discovery_manual() {
        let started = std::time::Instant::now();
        let found = discover();
        println!("found {:?} devices in {:?}", found.as_ref().map(Vec::len), started.elapsed());
        assert!(found.is_ok());
    }

    #[test]
    fn the_servers_to_search_are_checked_hosts_without_this_device_or_repeats() {
        let raw = [("Studio", "Studio-2.local.", 22), ("Me", "me.local.", 22), ("x", "-oProxyCommand=x", 22), ("Studio", "studio-2.local", 22)];
        let found: Vec<Found> = raw.iter().filter_map(|(name, host, port)| found_from(name, host, *port)).collect();
        assert_eq!(hosts(finish(found, Some("me.local"))), [("studio-2.local".to_owned(), 22)]);
    }

    #[test]
    fn nothing_is_dropped_when_this_device_has_no_host() {
        assert_eq!(finish(vec![found("a", "a.local", 22)], None).len(), 1);
    }
}
