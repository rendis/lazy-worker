//! The Windows adapter of `Discovery`: the DNS-SD functions of `dnsapi` (Windows 10 or later). The DNS client service does
//! the network part, so this app opens no mDNS socket of its own.
//!
//! The system calls back on threads of its own, and may still do it after a search ended: only the cancel of a browse has a
//! last call that its documentation promises. So a callback never gets a pointer. Its context is the number of a search in
//! `RUNNING`, and a number that is not there does nothing. What a request points to lives in that table until its last
//! callback came, so the system never reads freed memory.

use super::registry::wide;
use crate::platform::{Announced, Announcement, Code, Discovery, ServiceKind, DISCOVERY_FAILED, MAX_ANNOUNCED};
use std::{
    collections::HashMap,
    ffi::c_void,
    net::Ipv4Addr,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{channel, Receiver, Sender},
        Arc, Mutex, MutexGuard, PoisonError,
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{DNS_REQUEST_PENDING, ERROR_CANCELLED, ERROR_SUCCESS},
    NetworkManagement::Dns::{
        DnsFree, DnsFreeRecordList, DnsServiceBrowse, DnsServiceBrowseCancel, DnsServiceConstructInstance, DnsServiceDeRegister,
        DnsServiceFreeInstance, DnsServiceRegister, DnsServiceResolve,
        DNS_QUERY_REQUEST_VERSION1, DNS_RECORDW, DNS_SERVICE_BROWSE_REQUEST, DNS_SERVICE_BROWSE_REQUEST_0, DNS_SERVICE_CANCEL,
        DNS_SERVICE_INSTANCE, DNS_SERVICE_REGISTER_REQUEST, DNS_SERVICE_RESOLVE_REQUEST, DNS_TYPE_PTR,
    },
};

/// How long the last call of a canceled browse may take. Without it the entry stays in the table.
const CANCEL_WAIT: Duration = Duration::from_secs(1);

enum Answer {
    /// The full name of an instance, such as `Studio._ssh._tcp.local`.
    Instance(String),
    Resolved(Announced),
    /// The browse was canceled, and its callback does not run again.
    Ended,
}

/// One request that the system may still call back.
struct Pending {
    answers: Sender<Answer>,
    /// The name that the request points to.
    query: Vec<u16>,
    cancel: Box<DNS_SERVICE_CANCEL>,
    done: bool,
}

// SAFETY: `cancel` holds a handle that only the DNS functions read, and they may be called from any thread.
unsafe impl Send for Pending {}

static RUNNING: Mutex<Option<HashMap<usize, Pending>>> = Mutex::new(None);
static NEXT: AtomicUsize = AtomicUsize::new(1);

fn table() -> MutexGuard<'static, Option<HashMap<usize, Pending>>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Puts a request in the table and returns its number and the addresses that the system gets. They stay valid while the
/// entry is there, because both are on the heap.
fn enter(query: &str, answers: &Sender<Answer>) -> (usize, *mut u16, *mut DNS_SERVICE_CANCEL) {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut table = table();
    let entry = table.get_or_insert_default().entry(id).insert_entry(Pending {
        answers: answers.clone(),
        query: wide(query),
        cancel: Box::default(),
        done: false,
    });
    let pending = entry.into_mut();
    (id, pending.query.as_mut_ptr(), &mut *pending.cancel)
}

fn leave(id: usize) {
    if let Some(table) = table().as_mut() {
        table.remove(&id);
    }
}

/// Drops what a finished resolve left. It waits for the next search, because the callback that ends it still runs on the
/// memory of its request.
fn sweep() {
    if let Some(table) = table().as_mut() {
        table.retain(|_, pending| !pending.done);
    }
}

/// Hands an answer to the search of a callback, when it still runs.
fn answer(context: *const c_void, last: bool, answer: Option<Answer>) {
    if let Some(pending) = table().as_mut().and_then(|table| table.get_mut(&(context as usize))) {
        pending.done |= last;
        if let Some(answer) = answer {
            let _ = pending.answers.send(answer);
        }
    }
}

/// The text at a pointer of the system, or nothing when it is null or not valid UTF-16.
///
/// # Safety
/// `text` is null or points to a text that ends with zero.
unsafe fn read(text: *const u16) -> Option<String> {
    if text.is_null() {
        return None;
    }
    let length = (0..).take_while(|&index| *text.add(index) != 0).count();
    String::from_utf16(std::slice::from_raw_parts(text, length)).ok()
}

unsafe extern "system" fn on_browse(status: u32, context: *const c_void, records: *const DNS_RECORDW) {
    if status == ERROR_SUCCESS {
        let mut next = records;
        // SAFETY: the system gives a list that ends with null, and each record holds the data of its type.
        while let Some(record) = next.as_ref() {
            if record.wType == DNS_TYPE_PTR {
                if let Some(name) = read(record.Data.PTR.pNameHost) {
                    answer(context, false, Some(Answer::Instance(name)));
                }
            }
            next = record.pNext;
        }
    }
    if !records.is_null() {
        // SAFETY: this callback owns the list and frees it once.
        DnsFree(records.cast(), DnsFreeRecordList);
    }
    if status == ERROR_CANCELLED {
        answer(context, true, Some(Answer::Ended));
    }
}

unsafe extern "system" fn on_resolve(status: u32, context: *const c_void, instance: *const DNS_SERVICE_INSTANCE) {
    // SAFETY: the system gives null or one instance that this callback owns.
    let found = instance.as_ref().filter(|_| status == ERROR_SUCCESS).and_then(|found| {
        Some(Announced {
            name: instance_name(&read(found.pszInstanceName)?).to_owned(),
            host: read(found.pszHostName)?,
            port: found.wPort,
            // The address is in network order, as in every structure of the sockets.
            address: found.ip4Address.as_ref().map(|address| Ipv4Addr::from(address.to_ne_bytes())),
            txt: record(found),
        })
    });
    if !instance.is_null() {
        // SAFETY: as above, and it is freed once.
        DnsServiceFreeInstance(instance);
    }
    answer(context, true, found.map(Answer::Resolved));
}

/// The TXT record as the network sent it: the system splits it in keys and values.
///
/// # Safety
/// `found` is an instance that the system filled in.
unsafe fn record(found: &DNS_SERVICE_INSTANCE) -> Vec<u8> {
    let mut txt = Vec::new();
    if found.keys.is_null() {
        return txt;
    }
    for index in 0..found.dwPropertyCount as usize {
        let Some(key) = read(*found.keys.add(index)) else { continue };
        let value = if found.values.is_null() { None } else { read(*found.values.add(index)) };
        push_entry(&mut txt, &key, value.as_deref());
    }
    txt
}

/// Adds one string of a TXT record. One that is too long for its length byte did not come from a record.
fn push_entry(txt: &mut Vec<u8>, key: &str, value: Option<&str>) {
    let entry = value.map_or_else(|| key.to_owned(), |value| format!("{key}={value}"));
    if let Ok(length) = u8::try_from(entry.len()) {
        txt.push(length);
        txt.extend_from_slice(entry.as_bytes());
    }
}

/// The name of an instance without its type and domain.
fn instance_name(full: &str) -> &str {
    [ServiceKind::Pairing, ServiceKind::Waiting, ServiceKind::SshServers]
        .iter()
        .find_map(|kind| full.trim_end_matches('.').strip_suffix(".local")?.strip_suffix(kind.dns_type())?.strip_suffix('.'))
        .unwrap_or(full)
}

/// Asks for the host, the port and the record of an instance. The answer comes to `answers`.
fn resolve(instance: &str, answers: &Sender<Answer>) {
    let (id, query, cancel) = enter(instance, answers);
    let request = DNS_SERVICE_RESOLVE_REQUEST {
        Version: DNS_QUERY_REQUEST_VERSION1,
        InterfaceIndex: 0,
        QueryName: query,
        pResolveCompletionCallback: Some(on_resolve),
        pQueryContext: id as *mut c_void,
    };
    // SAFETY: the name and the cancel handle live in the table until the callback came, and the context is only a number.
    if unsafe { DnsServiceResolve(&request, cancel) } != DNS_REQUEST_PENDING {
        leave(id);
    }
}

fn collect(answers: &Sender<Answer>, incoming: &Receiver<Answer>, wait: Duration) -> Vec<Announced> {
    let deadline = Instant::now() + wait;
    let mut asked: Vec<String> = Vec::new();
    let mut found = Vec::new();
    while let Ok(answer) = incoming.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        match answer {
            Answer::Instance(name) if asked.len() < MAX_ANNOUNCED && !asked.contains(&name) => {
                resolve(&name, answers);
                asked.push(name);
            }
            Answer::Resolved(service) if found.len() < MAX_ANNOUNCED => found.push(service),
            Answer::Instance(_) | Answer::Resolved(_) => {}
            Answer::Ended => break,
        }
    }
    found
}

/// The port in an announcement. No other device connects here, but a record needs one.
const SSH_PORT: u16 = 22;

/// The keys and values of a TXT record.
fn entries(txt: &[u8]) -> Vec<(Vec<u16>, Vec<u16>)> {
    let mut list = Vec::new();
    let mut rest = txt;
    while let Some((&length, tail)) = rest.split_first() {
        let Some(entry) = tail.get(..usize::from(length)) else { break };
        rest = &tail[usize::from(length)..];
        if let Some((key, value)) = std::str::from_utf8(entry).ok().and_then(|entry| entry.split_once('=')) {
            list.push((wide(key), wide(value)));
        }
    }
    list
}

/// A service that this device announces until it drops. The system wants the request of the registration back to end it,
/// so both live here. The end of the process ends it too.
struct Registered {
    request: Box<DNS_SERVICE_REGISTER_REQUEST>,
}

// SAFETY: the request is only given to the two calls, one at a time, and they may come from any thread.
unsafe impl Send for Registered {}

unsafe extern "system" fn on_register(_: u32, _: *const c_void, instance: *const DNS_SERVICE_INSTANCE) {
    if !instance.is_null() {
        // SAFETY: the callback owns this copy and frees it once.
        DnsServiceFreeInstance(instance);
    }
}

impl Registered {
    fn new(kind: ServiceKind, name: &str, txt: &[u8]) -> Option<Self> {
        let host = crate::platform::device().local_hostname()?;
        let full = wide(&format!("{name}.{}.local", kind.dns_type()));
        let host = wide(&format!("{}.local", host.trim_end_matches(".local")));
        let entries = entries(txt);
        let keys: Vec<*const u16> = entries.iter().map(|(key, _)| key.as_ptr()).collect();
        let values: Vec<*const u16> = entries.iter().map(|(_, value)| value.as_ptr()).collect();
        // SAFETY: every text ends with zero and lives through the call, which copies them. The lists have `entries.len()`
        // items. No address is given: the system answers with the ones it has.
        let instance = unsafe {
            DnsServiceConstructInstance(
                full.as_ptr(),
                host.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SSH_PORT,
                0,
                0,
                entries.len() as u32,
                keys.as_ptr(),
                values.as_ptr(),
            )
        };
        if instance.is_null() {
            return None;
        }
        let request = Box::new(DNS_SERVICE_REGISTER_REQUEST {
            Version: DNS_QUERY_REQUEST_VERSION1,
            pServiceInstance: instance,
            pRegisterCompletionCallback: Some(on_register),
            // `unicastEnabled` stays off: this is mDNS, on the local network only.
            ..Default::default()
        });
        // SAFETY: the request and its instance live until the registration ends, in `drop`.
        if unsafe { DnsServiceRegister(&*request, std::ptr::null_mut()) } != DNS_REQUEST_PENDING as u32 {
            // SAFETY: nothing was registered, and the instance is freed once.
            unsafe { DnsServiceFreeInstance(instance) };
            return None;
        }
        Some(Self { request })
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        // The documentation does not say when the system stops reading the request of this call, so it is never freed: a few
        // hundred bytes for each window that the person opens.
        let request = Box::leak(std::mem::take(&mut self.request));
        // SAFETY: the request is the one of the registration, it stays valid for good, and the registration ends once.
        unsafe { DnsServiceDeRegister(request, std::ptr::null_mut()) };
    }
}

struct DnsSd;

impl Discovery for DnsSd {
    fn browse(&self, kind: ServiceKind, wait: Duration) -> Result<Vec<Announced>, Code> {
        sweep();
        let (answers, incoming) = channel();
        let (id, query, cancel) = enter(&format!("{}.local", kind.dns_type()), &answers);
        let request = DNS_SERVICE_BROWSE_REQUEST {
            Version: DNS_QUERY_REQUEST_VERSION1,
            InterfaceIndex: 0,
            QueryName: query,
            Anonymous: DNS_SERVICE_BROWSE_REQUEST_0 { pBrowseCallback: Some(on_browse) },
            pQueryContext: id as *mut c_void,
        };
        // SAFETY: the name and the cancel handle live in the table until the last callback came, and the context is only a
        // number.
        if unsafe { DnsServiceBrowse(&request, cancel) } != DNS_REQUEST_PENDING {
            leave(id);
            return Err(DISCOVERY_FAILED);
        }
        let found = collect(&answers, &incoming, wait);
        // SAFETY: the handle is the one of the call above, and it is canceled once.
        if unsafe { DnsServiceBrowseCancel(cancel) } == ERROR_SUCCESS as i32 {
            let deadline = Instant::now() + CANCEL_WAIT;
            while let Ok(answer) = incoming.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                if matches!(answer, Answer::Ended) {
                    break;
                }
            }
        }
        Ok(found)
    }

    fn announce(&self, kind: ServiceKind, name: &str, txt: &[u8]) -> Option<Announcement> {
        Registered::new(kind, name, txt).map(|registered| Box::new(registered) as Announcement)
    }
}

pub fn adapter() -> Arc<dyn Discovery> {
    Arc::new(DnsSd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_an_instance_loses_its_type_and_domain() {
        assert_eq!(instance_name("Mac mini 2.5._ssh._tcp.local"), "Mac mini 2.5");
        assert_eq!(instance_name("Studio._lazyworker-pair._tcp.local."), "Studio");
        assert_eq!(instance_name("other"), "other");
    }

    #[test]
    fn a_record_is_put_back_as_the_network_sent_it() {
        let mut txt = Vec::new();
        push_entry(&mut txt, "v", Some("1"));
        push_entry(&mut txt, "flag", None);
        push_entry(&mut txt, "long", Some(&"x".repeat(300)));
        assert_eq!(txt, b"\x03v=1\x04flag");
    }

    #[test]
    fn a_late_callback_of_a_search_that_ended_does_nothing() {
        // SAFETY: no list and no instance, and a number that no search has.
        unsafe {
            on_browse(ERROR_CANCELLED, usize::MAX as *const c_void, std::ptr::null());
            on_resolve(ERROR_SUCCESS, usize::MAX as *const c_void, std::ptr::null());
        }
    }

    #[test]
    fn a_search_ends_in_its_time() {
        let started = Instant::now();
        // A machine without a network refuses it, which is an answer too.
        let _ = adapter().browse(ServiceKind::Pairing, Duration::from_millis(200));
        assert!(started.elapsed() < Duration::from_millis(200) + CANCEL_WAIT + Duration::from_secs(1));
    }
}
