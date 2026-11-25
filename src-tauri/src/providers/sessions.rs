//! Per-launch tokens. A launch gets a fresh token that only the gateway of its provider server
//! accepts. The token ends when its process exits, when its gateway stops, or when the app quits.
//!
//! A copied line holds a token too (`Copied`): no process holds it, so it ends when the person
//! revokes it, when nothing used it for `COPY_IDLE`, when its route ends, or when the app quits.

use rand_core::{OsRng, RngCore};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// A process that never came to take its token gives it up after this long.
pub const CLAIM_TIMEOUT: Duration = Duration::from_secs(120);
/// A copied line that nothing used for this long ends.
pub const COPY_IDLE: Duration = Duration::from_secs(30 * 60);

/// When something last used a copied line. The listener of its route sets it on each connection.
pub type Used = Arc<Mutex<Instant>>;

pub fn touch(used: &Used) {
    if let Ok(mut at) = used.lock() {
        *at = Instant::now();
    }
}

/// What a copied line may still reach: a route of this Mac, of a device this Mac controls, or a
/// service that a hub shares with this device, named as `remote::stream::Service::argument` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    Here,
    Device(String),
    Hub { hub: String, service: String },
}

/// A token that a copied line holds instead of a process.
#[derive(Clone, Debug)]
pub struct Copied {
    /// The client tool it was copied for.
    pub app: String,
    pub scope: Scope,
    pub used: Used,
    /// Seconds since the Unix epoch.
    pub at: u64,
    /// The line with its key masked, as the Client view lists it.
    pub line: String,
}

impl Copied {
    pub fn new(app: &str, scope: Scope) -> Self {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
        Self { app: app.to_owned(), scope, used: Arc::new(Mutex::new(Instant::now())), at, line: String::new() }
    }

    fn idle(&self) -> bool {
        self.used.lock().map_or(true, |at| at.elapsed() > COPY_IDLE)
    }
}

pub fn random_hex(bytes: usize) -> String {
    let mut data = vec![0u8; bytes];
    OsRng.fill_bytes(&mut data);
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `lw_` and 32 random bytes as hexadecimal.
pub fn new_token() -> String {
    format!("lw_{}", random_hex(32))
}

/// Compares in a time that depends on the length only, which is the same for every token.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |difference, (x, y)| difference | (x ^ y)) == 0
}

/// Which gateway a session uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// The gateway of the server, on its saved port.
    Saved,
    /// A gateway that lives only for this launch.
    Own,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub launch: String,
    pub server: String,
    pub token: String,
    pub route: Route,
    /// The Pass-through proxy that the launch chose, as `host:port`.
    pub proxy: Option<String>,
    /// The process that holds the token, once it took it.
    pub pid: Option<i32>,
    pub created: Instant,
    /// A line that the person copied holds the token instead of a process.
    pub copy: Option<Copied>,
}

/// What the gateway needs to know about a request whose token matched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub launch: String,
    pub proxy: Option<String>,
}

#[derive(Default)]
pub struct Sessions(pub(super) Mutex<Vec<Session>>);

impl Sessions {
    pub fn add(&self, session: Session) {
        if let Ok(mut sessions) = self.0.lock() {
            sessions.push(session);
        }
    }

    /// Checks a token against every session of the server. It looks at all of them, so the time
    /// does not say which one came close.
    pub fn check(&self, server: &str, token: &str) -> Option<Grant> {
        let sessions = self.0.lock().ok()?;
        let mut found = None;
        for session in sessions.iter() {
            if same(session.token.as_bytes(), token.as_bytes()) && session.server == server {
                if let Some(copy) = &session.copy {
                    touch(&copy.used);
                }
                found = Some(Grant {
                    launch: session.launch.clone(),
                    proxy: session.proxy.clone(),
                });
            }
        }
        found
    }

    pub fn claim(&self, launch: &str, pid: i32) {
        if let Ok(mut sessions) = self.0.lock() {
            if let Some(session) = sessions.iter_mut().find(|session| session.launch == launch) {
                session.pid = Some(pid);
            }
        }
    }

    /// Ends the sessions that match and answers them.
    pub fn revoke(&self, matches: impl Fn(&Session) -> bool) -> Vec<Session> {
        let Ok(mut sessions) = self.0.lock() else {
            return Vec::new();
        };
        let (gone, kept) = std::mem::take(&mut *sessions).into_iter().partition(|session| matches(session));
        *sessions = kept;
        gone
    }

    /// Ends the sessions whose process exited, those that nobody took in time, and copied lines
    /// that nothing used for `COPY_IDLE`.
    pub fn sweep(&self, alive: impl Fn(i32) -> bool) -> Vec<Session> {
        self.revoke(|session| match (&session.copy, session.pid) {
            (Some(copy), _) => copy.idle(),
            (None, Some(pid)) => !alive(pid),
            (None, None) => session.created.elapsed() > CLAIM_TIMEOUT,
        })
    }

    /// The copied lines that hold a token now, oldest first.
    pub fn copies(&self) -> Vec<(String, Copied)> {
        let Ok(sessions) = self.0.lock() else { return Vec::new() };
        sessions.iter().filter_map(|session| Some((session.launch.clone(), session.copy.clone()?))).collect()
    }

    pub fn count(&self, server: &str) -> usize {
        self.0
            .lock()
            .map(|sessions| sessions.iter().filter(|session| session.server == server).count())
            .unwrap_or(0)
    }
}

/// True while a process with this id exists. `EPERM` still means it exists.
pub fn process_alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 only checks that the process exists. It sends nothing.
    let result = unsafe { libc::kill(pid, 0) };
    result == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn session(launch: &str, server: &str) -> Session {
        Session {
            launch: launch.into(),
            server: server.into(),
            token: new_token(),
            route: Route::Saved,
            proxy: None,
            pid: None,
            created: Instant::now(),
            copy: None,
        }
    }

    #[test]
    fn tokens_are_long_random_and_compared_exactly() {
        let (a, b) = (new_token(), new_token());
        assert_ne!(a, b);
        assert!(a.starts_with("lw_") && a.len() == 3 + 64);
        assert!(same(a.as_bytes(), a.clone().as_bytes()));
        assert!(!same(a.as_bytes(), b.as_bytes()));
        assert!(!same(a.as_bytes(), &a.as_bytes()[..10]));
        let mut near = a.clone().into_bytes();
        *near.last_mut().unwrap() ^= 1;
        assert!(!same(a.as_bytes(), &near));
    }

    #[test]
    fn a_token_works_only_for_its_server_and_until_revoked() {
        let sessions = Sessions::default();
        let one = session("l1", "p-a");
        let token = one.token.clone();
        sessions.add(one);
        assert_eq!(sessions.check("p-a", &token).map(|grant| grant.launch), Some("l1".into()));
        assert_eq!(sessions.check("p-b", &token), None);
        assert_eq!(sessions.check("p-a", "lw_wrong"), None);
        assert_eq!(sessions.revoke(|session| session.launch == "l1").len(), 1);
        assert_eq!(sessions.check("p-a", &token), None);
    }

    #[test]
    fn a_token_ends_when_its_process_exits() {
        let sessions = Sessions::default();
        let mut child = Command::new("/bin/sleep").arg("0.3").spawn().unwrap();
        let pid = child.id() as i32;
        let one = session("l1", "p-a");
        let token = one.token.clone();
        sessions.add(one);
        sessions.claim("l1", pid);
        assert!(sessions.sweep(process_alive).is_empty());
        assert!(sessions.check("p-a", &token).is_some());
        child.wait().unwrap();
        let gone = sessions.sweep(process_alive);
        assert_eq!(gone.len(), 1);
        assert_eq!(sessions.check("p-a", &token), None);
    }

    #[test]
    fn a_copied_token_waits_for_no_process_and_ends_when_idle() {
        let sessions = Sessions::default();
        let mut copied = session("c1", "p-a");
        copied.created = Instant::now() - CLAIM_TIMEOUT - Duration::from_secs(1);
        let copy = Copied::new("claude", Scope::Here);
        copied.copy = Some(copy.clone());
        let token = copied.token.clone();
        sessions.add(copied);
        // No process takes it, and it stays past the claim timeout while it is used.
        assert!(sessions.sweep(|_| false).is_empty());
        *copy.used.lock().unwrap() = Instant::now() - COPY_IDLE - Duration::from_secs(1);
        // A request with its token counts as a use.
        assert!(sessions.check("p-a", &token).is_some());
        assert!(sessions.sweep(|_| false).is_empty());
        *copy.used.lock().unwrap() = Instant::now() - COPY_IDLE - Duration::from_secs(1);
        assert_eq!(sessions.sweep(|_| true).len(), 1);
        assert_eq!(sessions.check("p-a", &token), None);
    }

    #[test]
    fn a_token_nobody_takes_ends_after_the_claim_timeout() {
        let sessions = Sessions::default();
        let mut old = session("l1", "p-a");
        old.created = Instant::now() - CLAIM_TIMEOUT - Duration::from_secs(1);
        sessions.add(old);
        sessions.add(session("l2", "p-a"));
        let gone = sessions.sweep(|_| true);
        assert_eq!(gone.iter().map(|s| s.launch.as_str()).collect::<Vec<_>>(), ["l1"]);
        assert_eq!(sessions.count("p-a"), 1);
    }
}
