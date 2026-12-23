//! The Linux adapter of `Discovery`: Avahi, the mDNS service that a desktop comes with, over the bus of the system. This
//! app opens no mDNS socket of its own.

use super::bus::{self, Object};
use crate::platform::{discovery::SSH_PORT, Announced, Announcement, Code, Discovery, ServiceKind, DISCOVERY_FAILED, MAX_ANNOUNCED};
use gtk::{
    gio::{prelude::*, Cancellable, DBusCallFlags, DBusConnection, DBusSignalFlags},
    glib::{Error, MainContext, Variant},
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const AVAHI: &str = "org.freedesktop.Avahi";
const SERVER: Object = Object { service: AVAHI, path: "/", interface: "org.freedesktop.Avahi.Server2" };
/// Every network of the device, both versions of IP, and nothing special asked, in the terms of Avahi.
const ANY: i32 = -1;
const IPV4: i32 = 0;
const NO_FLAGS: u32 = 0;
/// How often a wait looks at the clock.
const TICK: Duration = Duration::from_millis(20);

pub fn adapter() -> Arc<dyn Discovery> {
    Arc::new(Avahi)
}

struct Avahi;

/// The entries of a raw TXT record, each after its length.
fn entries(mut txt: &[u8]) -> Vec<Vec<u8>> {
    let mut entries = Vec::new();
    while let Some((length, rest)) = txt.split_first() {
        let (entry, rest) = rest.split_at(usize::from(*length).min(rest.len()));
        entries.push(entry.to_vec());
        txt = rest;
    }
    entries
}

/// The raw record of its entries. The record cannot hold one of more than 255 bytes.
fn record(entries: &[Vec<u8>]) -> Vec<u8> {
    entries.iter().filter_map(|entry| Some([&[u8::try_from(entry.len()).ok()?], entry.as_slice()].concat())).flatten().collect()
}

type Resolved = (i32, i32, String, String, String, String, i32, String, u16, Vec<Vec<u8>>, u32);

fn announced((_, _, name, _, _, host, _, address, port, txt, _): Resolved) -> Announced {
    Announced { name, host, port, address: address.parse().ok(), txt: record(&txt) }
}

/// Asks for the host of each instance that a browser finds, and keeps the answers.
fn follow(bus: &DBusConnection, found: &Rc<RefCell<Vec<Announced>>>, asked: &RefCell<usize>, item: &Variant) {
    let Some((interface, protocol, name, kind, domain, _)) = item.get::<(i32, i32, String, String, String, u32)>() else { return };
    if *asked.borrow() >= MAX_ANNOUNCED {
        return;
    }
    *asked.borrow_mut() += 1;
    let question = (interface, protocol, name, kind, domain, IPV4, NO_FLAGS).to_variant();
    let found = found.clone();
    let wait = i32::try_from(bus::SOON.as_millis()).unwrap_or(i32::MAX);
    bus.call(Some(AVAHI), SERVER.path, SERVER.interface, "ResolveService", Some(&question), None, DBusCallFlags::NONE, wait, Cancellable::NONE, move |answer| {
        if let Some(resolved) = answer.ok().and_then(|answer| answer.get::<Resolved>()) {
            found.borrow_mut().push(announced(resolved));
        }
    });
}

fn search(bus: &DBusConnection, kind: ServiceKind, wait: Duration, context: &MainContext) -> Result<Vec<Announced>, Error> {
    let question = (ANY, IPV4, kind.dns_type(), "local", NO_FLAGS).to_variant();
    let path = SERVER.call(bus, "ServiceBrowserPrepare", Some(&question), "(o)")?.child_value(0).str().unwrap_or_default().to_owned();
    let browser = Object { service: AVAHI, path: &path, interface: "org.freedesktop.Avahi.ServiceBrowser" };
    let found = Rc::new(RefCell::new(Vec::new()));
    let (kept, asked) = (found.clone(), RefCell::new(0));
    let heard = bus.signal_subscribe(
        Some(AVAHI),
        Some(browser.interface),
        None,
        Some(&path),
        None,
        DBusSignalFlags::NONE,
        move |bus, _, _, _, signal, item| match signal {
            "ItemNew" => follow(bus, &kept, &asked, item),
            // It said goodbye while the search went on.
            "ItemRemove" => kept.borrow_mut().retain(|found: &Announced| item.child_value(2).str() != Some(found.name.as_str())),
            _ => {}
        },
    );
    // Its signals start now, so none came before somebody listened.
    let started = browser.call(bus, "Start", None, "()");
    let until = Instant::now() + wait;
    while started.is_ok() && Instant::now() < until {
        if !context.iteration(false) {
            thread::sleep(TICK);
        }
    }
    bus.signal_unsubscribe(heard);
    let _ = browser.call(bus, "Free", None, "()");
    started?;
    let found = found.take();
    Ok(found)
}

/// The group that holds an announcement.
struct Group {
    bus: DBusConnection,
    path: String,
}

impl Group {
    fn call(&self, method: &str, arguments: Option<&Variant>) -> Result<Variant, Error> {
        Object { service: AVAHI, path: &self.path, interface: "org.freedesktop.Avahi.EntryGroup" }.call(&self.bus, method, arguments, "()")
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let _ = self.call("Free", None);
    }
}

fn announce(kind: ServiceKind, name: &str, txt: &[u8]) -> Result<Group, Error> {
    let bus = bus::system()?;
    let path = SERVER.call(&bus, "EntryGroupNew", None, "(o)")?.child_value(0).str().unwrap_or_default().to_owned();
    let group = Group { bus, path };
    let add = |name: &str| {
        let service = (ANY, ANY, NO_FLAGS, name, kind.dns_type(), "", "", SSH_PORT, entries(txt)).to_variant();
        group.call("AddService", Some(&service))
    };
    // The name may be taken by another program of this device.
    if add(name).is_err() {
        let other = SERVER.call(&group.bus, "GetAlternativeServiceName", Some(&(name,).to_variant()), "(s)")?;
        add(other.child_value(0).str().unwrap_or_default())?;
    }
    group.call("Commit", None)?;
    Ok(group)
}

impl Discovery for Avahi {
    fn browse(&self, kind: ServiceKind, wait: Duration) -> Result<Vec<Announced>, Code> {
        let bus = bus::system().map_err(|_| DISCOVERY_FAILED)?;
        // The signals and the answers come to a context of this thread alone.
        let context = MainContext::new();
        context.with_thread_default(|| search(&bus, kind, wait, &context)).map_err(|_| DISCOVERY_FAILED)?.map_err(|_| DISCOVERY_FAILED)
    }

    fn announce(&self, kind: ServiceKind, name: &str, txt: &[u8]) -> Option<Announcement> {
        announce(kind, name, txt).map(|group| Box::new(group) as Announcement).inspect_err(|error| eprintln!("Avahi announced nothing: {error}")).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_is_taken_apart_and_put_back() {
        let txt = b"\x03v=1\x04flag";
        assert_eq!(entries(txt), [b"v=1".to_vec(), b"flag".to_vec()]);
        assert_eq!(record(&entries(txt)), txt);
        // The network may say more bytes than it sends.
        assert_eq!(entries(b"\x09v=1"), [b"v=1".to_vec()]);
        assert_eq!(record(&[vec![b'x'; 300]]), b"");
    }

    /// Needs Avahi and a network.
    #[test]
    #[ignore]
    fn an_announcement_is_found_until_it_ends() {
        let avahi = adapter();
        let name = format!("lw-test-{}", std::process::id());
        let find = || avahi.browse(ServiceKind::Pairing, Duration::from_secs(3)).unwrap().into_iter().find(|found| found.name == name);
        let announcement = avahi.announce(ServiceKind::Pairing, &name, b"\x03v=1").unwrap();
        let found = find().unwrap();
        assert_eq!((found.port, found.txt.as_slice()), (SSH_PORT, b"\x03v=1".as_slice()));
        assert!(found.address.is_some() && found.host.ends_with(".local"), "{found:?}");
        drop(announcement);
        // Its goodbye leaves the caches after a second.
        thread::sleep(Duration::from_secs(2));
        assert_eq!(find(), None);
    }
}
