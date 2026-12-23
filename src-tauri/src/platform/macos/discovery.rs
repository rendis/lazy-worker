//! The macOS adapter of `Discovery`: the system `dns_sd` API. The functions are declared by hand, because the surface is
//! small. `mDNSResponder` does the network part, so this app opens no mDNS socket of its own.
//!
//! Soundness rules of this module:
//! - Every callback runs on this thread, inside `DNSServiceProcessResult`. A context pointer is a
//!   shared reference to a `RefCell` that outlives the reference it was given to, and no borrow of
//!   that cell is held while `DNSServiceProcessResult` runs.
//! - Every `DNSServiceRef` lives in a `Service`, whose `Drop` deallocates it exactly once. A
//!   `Service` is dropped before the cell its callback points to, so no callback runs on freed memory.
//! - A callback only copies text out. A string that is not UTF-8 is skipped.

use crate::platform::{Announced, Announcement, Code, Discovery, ServiceKind, DISCOVERY_FAILED, MAX_ANNOUNCED};
use std::{
    cell::RefCell,
    ffi::{c_char, c_int, c_uint, c_void, CStr, CString},
    ptr,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

type Ref = *mut c_void;
type Flags = u32;
type ErrorCode = i32;

const FLAGS_ADD: Flags = 0x2;
const INTERFACE_ANY: u32 = 0;
const NO_ERROR: ErrorCode = 0;
const POLL_IN: i16 = 0x1;

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

type BrowseReply = extern "C" fn(Ref, Flags, u32, ErrorCode, *const c_char, *const c_char, *const c_char, *mut c_void);
type ResolveReply =
    extern "C" fn(Ref, Flags, u32, ErrorCode, *const c_char, *const c_char, u16, u16, *const u8, *mut c_void);

type RegisterReply = extern "C" fn(Ref, Flags, ErrorCode, *const c_char, *const c_char, *const c_char, *mut c_void);

extern "C" {
    fn DNSServiceBrowse(
        sd_ref: *mut Ref,
        flags: Flags,
        interface: u32,
        regtype: *const c_char,
        domain: *const c_char,
        callback: BrowseReply,
        context: *mut c_void,
    ) -> ErrorCode;
    fn DNSServiceResolve(
        sd_ref: *mut Ref,
        flags: Flags,
        interface: u32,
        name: *const c_char,
        regtype: *const c_char,
        domain: *const c_char,
        callback: ResolveReply,
        context: *mut c_void,
    ) -> ErrorCode;
    fn DNSServiceRegister(
        sd_ref: *mut Ref,
        flags: Flags,
        interface: u32,
        name: *const c_char,
        regtype: *const c_char,
        domain: *const c_char,
        host: *const c_char,
        port: u16,
        txt_len: u16,
        txt: *const c_void,
        callback: Option<RegisterReply>,
        context: *mut c_void,
    ) -> ErrorCode;
    fn DNSServiceRefSockFD(sd_ref: Ref) -> c_int;
    fn DNSServiceProcessResult(sd_ref: Ref) -> ErrorCode;
    fn DNSServiceRefDeallocate(sd_ref: Ref);
    fn poll(fds: *mut PollFd, count: c_uint, timeout_ms: c_int) -> c_int;
}

/// One live `DNSServiceRef`, deallocated when it drops.
struct Service(Ref);

impl Service {
    fn fd(&self) -> c_int {
        // SAFETY: `self.0` is a live ref, because it is deallocated only in `drop`.
        unsafe { DNSServiceRefSockFD(self.0) }
    }

    /// Reads the answers that wait on the socket. They run the callback of this ref.
    fn process(&self) -> bool {
        // SAFETY: as above. The callback only borrows the cell behind its context.
        unsafe { DNSServiceProcessResult(self.0) == NO_ERROR }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: the ref came from a call that succeeded and is deallocated once.
        unsafe { DNSServiceRefDeallocate(self.0) };
    }
}

/// A service instance that the browse reported.
struct Instance {
    name: CString,
    domain: CString,
    interface: u32,
}

/// An answer to a resolve: the host, the port in host byte order, and the TXT record.
type Resolved = (String, u16, Vec<u8>);

struct Resolving {
    service: Option<Service>,
    /// The callback context. It sits on the heap, so its address does not change when the entry moves.
    answer: Rc<RefCell<Option<Resolved>>>,
    name: String,
}

fn text<'a>(pointer: *const c_char) -> Option<&'a str> {
    if pointer.is_null() {
        return None;
    }
    // SAFETY: the system passes a NUL-terminated string that lives during the callback.
    unsafe { CStr::from_ptr(pointer) }.to_str().ok()
}

extern "C" fn on_browse(
    _: Ref, flags: Flags, interface: u32, error: ErrorCode,
    name: *const c_char, _regtype: *const c_char, domain: *const c_char, context: *mut c_void,
) {
    if error != NO_ERROR || flags & FLAGS_ADD == 0 {
        return;
    }
    let (Some(name), Some(domain)) = (text(name), text(domain)) else { return };
    let (Ok(name), Ok(domain)) = (CString::new(name), CString::new(domain)) else { return };
    // SAFETY: `context` is the `RefCell` that `browse` passed, which outlives the browse ref.
    let instances = unsafe { &*(context as *const RefCell<Vec<Instance>>) };
    instances.borrow_mut().push(Instance { name, domain, interface });
}

extern "C" fn on_resolve(
    _: Ref, _flags: Flags, _interface: u32, error: ErrorCode, _full: *const c_char,
    host: *const c_char, port: u16, txt_len: u16, txt: *const u8, context: *mut c_void,
) {
    if error != NO_ERROR {
        return;
    }
    let Some(host) = text(host) else { return };
    // SAFETY: `context` is the `RefCell` inside the `Rc` of a `Resolving`, which outlives its ref.
    let answer = unsafe { &*(context as *const RefCell<Option<Resolved>>) };
    let txt = if txt.is_null() {
        Vec::new()
    } else {
        // SAFETY: the system passes `txt_len` bytes that live during the callback.
        unsafe { std::slice::from_raw_parts(txt, usize::from(txt_len)) }.to_vec()
    };
    // The port arrives in network byte order.
    *answer.borrow_mut() = Some((host.to_owned(), u16::from_be(port), txt));
}

/// Browses `regtype` in `local.` and resolves each result until the deadline.
fn browse(regtype: &str, timeout: Duration) -> Result<Vec<Announced>, Code> {
    let deadline = Instant::now() + timeout;
    let instances: RefCell<Vec<Instance>> = RefCell::new(Vec::new());
    let regtype = CString::new(regtype).map_err(|_| DISCOVERY_FAILED)?;
    let domain = CString::new("local.").map_err(|_| DISCOVERY_FAILED)?;
    let mut reference: Ref = ptr::null_mut();
    // SAFETY: both strings live through the call, and the context is `instances`, which
    // outlives `browser` because it is declared first and so dropped last.
    let code = unsafe {
        DNSServiceBrowse(
            &mut reference, 0, INTERFACE_ANY, regtype.as_ptr(), domain.as_ptr(), on_browse,
            &instances as *const _ as *mut c_void,
        )
    };
    if code != NO_ERROR || reference.is_null() {
        return Err(DISCOVERY_FAILED);
    }
    let browser = Service(reference);
    let mut resolving: Vec<Resolving> = Vec::new();
    let mut done: Vec<Announced> = Vec::new();
    let mut started = 0;

    loop {
        // Start a resolve for each instance that the browse reported since the last turn.
        let fresh: Vec<Instance> = instances.borrow_mut().drain(..).collect();
        for instance in fresh {
            if started >= MAX_ANNOUNCED {
                break;
            }
            started += 1;
            let mut entry = Resolving {
                service: None,
                answer: Rc::new(RefCell::new(None)),
                name: instance.name.to_string_lossy().into_owned(),
            };
            let mut reference: Ref = ptr::null_mut();
            // SAFETY: the strings live through the call. The context is the cell inside the
            // `Rc`, which `entry` keeps until after its service dropped.
            let code = unsafe {
                DNSServiceResolve(
                    &mut reference, 0, instance.interface, instance.name.as_ptr(), regtype.as_ptr(),
                    instance.domain.as_ptr(), on_resolve, Rc::as_ptr(&entry.answer) as *mut c_void,
                )
            };
            if code == NO_ERROR && !reference.is_null() {
                entry.service = Some(Service(reference));
                resolving.push(entry);
            }
        }

        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        // The first entry is the browse. The others follow `resolving` that still has a service.
        let mut owners: Vec<Option<usize>> = vec![None];
        let mut fds = vec![PollFd { fd: browser.fd(), events: POLL_IN, revents: 0 }];
        for (index, entry) in resolving.iter().enumerate() {
            if let Some(service) = &entry.service {
                owners.push(Some(index));
                fds.push(PollFd { fd: service.fd(), events: POLL_IN, revents: 0 });
            }
        }
        let millis = c_int::try_from(left.as_millis().min(1000)).unwrap_or(1000);
        // SAFETY: `fds` is a live array of `fds.len()` entries.
        let ready = unsafe { poll(fds.as_mut_ptr(), fds.len() as c_uint, millis) };
        if ready < 0 {
            // A signal interrupted the wait. Any other failure ends the search with what it has.
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        for (owner, fd) in owners.iter().zip(&fds) {
            if fd.revents == 0 {
                continue;
            }
            let Some(index) = owner else {
                if !browser.process() {
                    return Ok(done);
                }
                continue;
            };
            let entry = &resolving[*index];
            let alive = entry.service.as_ref().is_some_and(Service::process);
            let answer = entry.answer.borrow_mut().take();
            if let Some((host, port, txt)) = &answer {
                done.push(Announced { name: entry.name.clone(), host: host.clone(), port: *port, address: None, txt: txt.clone() });
            }
            // One answer is enough. Dropping the service deallocates its ref.
            if answer.is_some() || !alive {
                resolving[*index].service = None;
            }
        }
    }
    Ok(done)
}

const SSH_PORT: u16 = 22;

/// A registration that lives until it drops.
struct Registered(Service);

// SAFETY: the ref has no callback and nobody reads its socket. The only call that uses it again is the deallocation in
// `drop`, which runs on one thread at a time.
unsafe impl Send for Registered {}

fn register(kind: ServiceKind, name: &str, txt: &[u8]) -> Option<Registered> {
    let regtype = CString::new(kind.dns_type()).ok()?;
    // A name that cannot be a C string falls back to the computer name, which the system picks.
    let name = CString::new(name).ok().filter(|name| !name.as_bytes().is_empty());
    let mut reference: Ref = ptr::null_mut();
    // SAFETY: every pointer is valid for the call, and the system copies the strings and the record. There is no callback,
    // so there is no context. The port is in network byte order.
    let code = unsafe {
        DNSServiceRegister(
            &mut reference,
            0,
            INTERFACE_ANY,
            name.as_ref().map_or(ptr::null(), |name| name.as_ptr()),
            regtype.as_ptr(),
            ptr::null(),
            ptr::null(),
            SSH_PORT.to_be(),
            u16::try_from(txt.len()).ok()?,
            txt.as_ptr().cast(),
            None,
            ptr::null_mut(),
        )
    };
    (code == NO_ERROR && !reference.is_null()).then(|| Registered(Service(reference)))
}

struct DnsSd;

impl Discovery for DnsSd {
    fn browse(&self, kind: ServiceKind, wait: Duration) -> Result<Vec<Announced>, Code> {
        browse(kind.dns_type(), wait)
    }

    fn announce(&self, kind: ServiceKind, name: &str, txt: &[u8]) -> Option<Announcement> {
        register(kind, name, txt).map(|registered| Box::new(registered) as Announcement)
    }
}

pub fn adapter() -> Arc<dyn Discovery> {
    Arc::new(DnsSd)
}
