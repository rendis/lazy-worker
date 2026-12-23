//! The target side of pairing: a short window with a code, and the session that checks it.
//!
//! While a window is open, one extra `authorized_keys` line lets the fixed pairing key run
//! `remote --pair`. That key is public, so the line is the door and the 6-digit code is the lock.
//! The window closes on its first success, when its attempts run out, at its end, or when the user
//! closes it, and the line goes with it. Nothing is saved before the controller proved the code.
//!
//! A device that no other one can dial has no such line. While its window is open it looks for the device
//! where the person typed the code, and connects to it (`super::pair_held`). The code, the attempts, and the
//! end of the window are the same.

use super::{
    advert::{self, Advert, Advertiser, Registration},
    authorized_keys::{self, AuthorizedKeys},
    identity::{parse_public_key, DeviceId},
    log::{Entry, Log},
    known_hosts::HostKey,
    now,
    destination::Destination,
    pair_held::{self, Dial, Waiting},
    pake::{
        self, ConfirmMessage, ControllerInfo, OwnDevice, Reply, ReplyMessage, Side, StartMessage,
        TargetInfo,
    },
    peers::{Peer, PeerPermissions, Peers},
    read_small,
    wire::error_line,
};
use crate::devices::Pairing as State;
use rand_core::{OsRng, RngCore};
use serde::Serialize;
use std::{
    io::{BufRead, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

/// How long a window stays open.
pub const WINDOW: Duration = Duration::from_secs(10 * 60);
/// The wrong codes that one window allows.
pub const ATTEMPTS: u8 = 3;
/// The key that sshd uses for this device. Anyone can read it.
pub const HOST_KEY_FILE: &str = "/etc/ssh/ssh_host_ed25519_key.pub";
/// `expiry-time` of the line is the window end plus this much.
const GRACE: u64 = 60;

/// The account in the announcement of a device that dials: no other device logs in there.
const NO_ACCOUNT: &str = "device";
/// The time between two searches for the controllers that wait for this device.
const SEEK_EVERY: Duration = Duration::from_millis(300);

/// Which side of a pairing opened the connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialed {
    /// The controller dialed this device, which shows the code.
    Here,
    /// The device that shows the code dialed this one, where it was typed.
    There,
}

/// What `open` tells the user to show.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub code: String,
    /// The account that the other device connects as.
    pub account: String,
    /// Unix seconds.
    pub expires: u64,
}

#[derive(Clone)]
struct Window {
    code: String,
    permissions: PeerPermissions,
    host_key: String,
    account: String,
    ends: u64,
    deadline: Instant,
    attempts: u8,
    generation: u64,
}

#[derive(Default)]
struct Inner {
    window: Option<Window>,
    generation: u64,
}

pub struct Pairing {
    peers: Arc<Peers>,
    log: Arc<Log>,
    keys: Result<AuthorizedKeys, &'static str>,
    own: OwnDevice,
    host_key_file: PathBuf,
    account: fn() -> Option<String>,
    length: Duration,
    state: Mutex<Inner>,
    /// Wakes the timer of a window when the window changes.
    changed: Condvar,
    busy: AtomicBool,
    /// Announces the open window on the local network, and only while it is open.
    advertiser: Arc<dyn Advertiser>,
    registration: Mutex<Option<Registration>>,
    /// How this device reaches a controller, on a system where no other one can dial it.
    dial: Option<Arc<dyn Dial>>,
    /// The code of another device that the person typed here, while this one waits for it.
    pub waiting: Waiting,
}

/// Holds the one session slot. Frees it however the session ends.
struct Busy<'a>(&'a AtomicBool);

impl<'a> Busy<'a> {
    fn take(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Self(flag))
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Six digits, each of them equally likely. A value from the top of the range is dropped, so
/// the remainder of the division does not favor the low digits.
fn digits(mut next: impl FnMut() -> Result<u32, &'static str>) -> Result<String, &'static str> {
    const SPACE: u32 = 1_000_000;
    const LIMIT: u32 = u32::MAX - u32::MAX % SPACE;
    loop {
        let value = next()?;
        if value < LIMIT {
            return Ok(format!("{:06}", value % SPACE));
        }
    }
}

fn random_u32() -> Result<u32, &'static str> {
    let mut bytes = [0u8; 4];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| "randomFailed")?;
    Ok(u32::from_be_bytes(bytes))
}

/// The user of this process.
pub fn current_account() -> Option<String> {
    super::access::current_user()
}

/// `expiry-time` wants local time, to the minute.
fn local_expiry(unix: u64) -> Result<String, &'static str> {
    use chrono::TimeZone;
    let moment = i64::try_from(unix)
        .ok()
        .and_then(|seconds| chrono::Local.timestamp_opt(seconds, 0).single())
        .ok_or("expiryInvalid")?;
    Ok(authorized_keys::expiry_time(&moment))
}

impl Pairing {
    pub fn new(
        peers: Arc<Peers>,
        log: Arc<Log>,
        keys: Result<AuthorizedKeys, &'static str>,
        own: OwnDevice,
    ) -> Self {
        Self {
            peers,
            log,
            keys,
            own,
            host_key_file: PathBuf::from(HOST_KEY_FILE),
            account: current_account,
            length: WINDOW,
            state: Mutex::new(Inner::default()),
            changed: Condvar::new(),
            busy: AtomicBool::new(false),
            advertiser: Arc::new(advert::System),
            registration: Mutex::new(None),
            dial: None,
            waiting: Waiting::default(),
        }
    }

    /// The pairing of a device that no other one can dial.
    pub fn dialing(self, dial: Arc<dyn Dial>) -> Self {
        Self { dial: Some(dial), ..self }
    }

    #[cfg(test)]
    pub fn for_test(
        peers: Arc<Peers>,
        log: Arc<Log>,
        keys: Result<AuthorizedKeys, &'static str>,
        own: OwnDevice,
        host_key_file: PathBuf,
        length: Duration,
    ) -> Self {
        Self {
            host_key_file,
            account: || Some("me".to_owned()),
            length,
            // A test announces nothing on the network unless it asks for it.
            advertiser: Arc::new(advert::Silent),
            ..Self::new(peers, log, keys, own)
        }
    }

    #[cfg(test)]
    pub fn with_advertiser(self, advertiser: Arc<dyn Advertiser>) -> Self {
        Self { advertiser, ..self }
    }

    /// Makes the announcement match the window: registered while a window is open, gone otherwise.
    /// Every place that opens or ends a window calls it after the window changed, so the registration
    /// can never outlive the window. The registration lock is taken before the state lock, and no
    /// code takes them the other way round.
    fn sync_advert(&self) {
        let mut registration = self
            .registration
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Ok(window) = self.current() else {
            // Dropping the registration deregisters the service.
            registration.take();
            return;
        };
        if registration.is_some() {
            return;
        }
        if let Ok(own) = (self.own)() {
            *registration = self.advertiser.register(
                &own.name,
                &Advert {
                    account: window.account,
                    id: own.id.as_str().to_owned(),
                    dials: self.dial.is_some(),
                },
            );
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Opens a window, or replaces the open one with a new code and fresh attempts. Reads the
    /// system and files, so call it off the main thread.
    pub fn open(
        self: &Arc<Self>,
        permissions: PeerPermissions,
    ) -> Result<Opened, &'static str> {
        let code = digits(random_u32)?;
        let ends = now() + self.length.as_secs();
        let (account, host_key) = match self.dial {
            Some(_) => (NO_ACCOUNT.to_owned(), String::new()),
            None => {
                let here = self.reached_at()?;
                self.let_in(ends)?;
                here
            }
        };
        let generation = {
            let mut state = self.lock();
            state.generation += 1;
            let generation = state.generation;
            state.window = Some(Window {
                code: code.clone(),
                // The shell is never granted by pairing.
                permissions: PeerPermissions {
                    shell: false,
                    ..permissions
                },
                host_key,
                account: account.clone(),
                ends,
                deadline: Instant::now() + self.length,
                attempts: ATTEMPTS,
                generation,
            });
            self.changed.notify_all();
            generation
        };
        self.sync_advert();
        if let Some(dial) = self.dial.clone() {
            let seeker = Arc::clone(self);
            let spawned = thread::Builder::new().name("remote-pairing-seek".into()).spawn(move || seeker.seek(&*dial, generation));
            if spawned.is_err() {
                let _ = self.close();
                return Err("remoteIo");
            }
        }
        let timer = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("remote-pairing-timer".into())
            .spawn(move || timer.expire(generation));
        if spawned.is_err() {
            let _ = self.close();
            return Err("remoteIo");
        }
        Ok(Opened {
            code,
            account,
            expires: ends,
        })
    }

    /// Closes the window of `generation` when its time is up.
    fn expire(&self, generation: u64) {
        let mut state = self.lock();
        loop {
            let Some(window) = state.window.as_ref().filter(|w| w.generation == generation)
            else {
                return;
            };
            let left = window.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(|error| error.into_inner())
                .0;
        }
        state.window = None;
        state.generation += 1;
        drop(state);
        self.changed.notify_all();
        self.sync_advert();
        let _ = self.remove_line();
    }

    /// The account that another device connects as, and the host key that it meets here.
    fn reached_at(&self) -> Result<(String, String), &'static str> {
        let account = (self.account)().ok_or("accountUnknown")?;
        let host_key = read_small(&self.host_key_file)?
            .ok_or("hostKeyMissing")
            .and_then(|text| parse_public_key(&text).map_err(|_| "hostKeyInvalid"))?;
        Ok((account, host_key))
    }

    /// Lets the fixed pairing key in until `ends`, or until the window that is open ends, when that is later.
    fn let_in(&self, ends: u64) -> Result<(), &'static str> {
        let keys = self.keys.as_ref().map_err(|code| *code)?;
        let ends = self.current().map_or(ends, |window| window.ends.max(ends));
        keys.install_pairing(&self.peers.networks(), &local_expiry(ends + GRACE)?)
    }

    fn remove_line(&self) -> Result<(), &'static str> {
        match &self.keys {
            Ok(keys) => keys.remove_pairing(),
            Err(_) => Ok(()),
        }
    }

    /// Waits until the device `target`, whose code the person typed here, comes and proves that it shows that
    /// code. `save` saves it, once it did. It blocks for up to `time`.
    pub fn wait_for(&self, target: &DeviceId, code: &str, time: Duration, save: pair_held::Save) -> Result<pair_held::Party, &'static str> {
        let (account, host_key) = self.reached_at()?;
        let own = (self.own)()?;
        let me = pair_held::Me { device: pair_held::party(&own), host_key, account: account.clone() };
        let started = self.waiting.start(target, code, me, save)?;
        self.let_in(now() + time.as_secs())?;
        let announced = advert::wait_for(&own.name, &account, target);
        let result = started.wait(time);
        drop(announced);
        // The line stays only for a window that is still open here.
        if self.current().is_err() {
            let _ = self.remove_line();
        }
        result
    }

    /// Looks for the controllers that wait for this device, and connects to each one, while the window of
    /// `generation` is open.
    fn seek(&self, dial: &dyn Dial, generation: u64) {
        let open = || self.lock().window.as_ref().is_some_and(|window| window.generation == generation);
        let Ok(own) = (self.own)() else { return };
        while open() {
            for controller in dial.waiting(&own.id) {
                if !open() {
                    return;
                }
                // Whatever fails here says itself on the other device, where the person waits.
                let _ = dial.dial(&controller, &mut |reader, writer, key| self.answer(dial, &own, &controller, reader, writer, key));
            }
            thread::sleep(SEEK_EVERY);
        }
    }

    /// One session with a controller that this device dialed. A failure is sent as one error line.
    fn answer(
        &self,
        dial: &dyn Dial,
        own: &pake::Own,
        at: &Destination,
        reader: &mut dyn BufRead,
        writer: &mut dyn Write,
        key: &HostKey,
    ) -> Result<(), &'static str> {
        let (mut reader, mut writer) = (reader, writer);
        let result = self.answer_session(dial, own, at, &mut reader, &mut writer, key);
        if let Err(code) = result {
            let _ = writer.write_all(error_line(code).as_bytes()).and_then(|()| writer.flush());
        }
        result
    }

    fn answer_session(
        &self,
        dial: &dyn Dial,
        own: &pake::Own,
        at: &Destination,
        reader: &mut impl BufRead,
        writer: &mut impl Write,
        key: &HostKey,
    ) -> Result<(), &'static str> {
        let window = self.current()?;
        let _slot = Busy::take(&self.busy).ok_or("pairingBusy")?;
        let claim = pair_held::hear(reader, writer, &window.code, own, key)?;
        if !claim.proved() {
            return Err(self.wrong_code(&window, &claim.controller));
        }
        // The window is single use, so it is taken before anything is saved.
        let permissions = self.take(window.generation)?;
        let controller = &claim.controller;
        let previous = self.peers.get(&controller.id);
        let saved = self
            .save_peer(controller, permissions)
            .and_then(|_| {
                let at = Destination::new(&claim.account, at.host(), Some(at.port()))?;
                dial.keep(controller, &at, key)
            })
            .and_then(|()| claim.confirm(reader, writer));
        if saved.is_err() {
            // The other device does not know this one, so this one keeps nothing of it.
            dial.forget(&controller.id);
            self.put_back(&controller.id, previous);
        }
        let _ = self.log.append(&Entry::new(Some(&controller.id), Some(&controller.name), "paired", saved.err().unwrap_or("ok")));
        saved
    }

    /// Closes the window, if one is open, and removes its line. The line goes in any case, so a
    /// stale one is cleaned up too.
    pub fn close(&self) -> Result<(), &'static str> {
        {
            let mut state = self.lock();
            state.window = None;
            state.generation += 1;
        }
        self.changed.notify_all();
        self.sync_advert();
        self.remove_line()
    }

    /// Changes what the device that pairs next may do, while the window is open. The code, the
    /// time, and the attempts stay. A session that is checking its code saves what is chosen
    /// when it saves, so the last choice of the person here holds.
    pub fn set_permissions(&self, permissions: PeerPermissions) -> Result<(), &'static str> {
        let mut state = self.lock();
        match state.window.as_mut() {
            Some(window) if Instant::now() < window.deadline => {
                // The shell is never granted by pairing.
                window.permissions = PeerPermissions {
                    shell: false,
                    ..permissions
                };
                Ok(())
            }
            _ => Err("pairingClosed"),
        }
    }

    pub fn state(&self) -> State {
        match &self.lock().window {
            Some(window) if Instant::now() < window.deadline => State {
                open: true,
                expires: Some(window.ends),
                attempts_left: window.attempts,
            },
            _ => State::closed(),
        }
    }

    /// The window as a session sees it, or the reason that there is none.
    fn current(&self) -> Result<Window, &'static str> {
        match &self.lock().window {
            Some(window) if Instant::now() < window.deadline => Ok(window.clone()),
            _ => Err("pairingClosed"),
        }
    }

    /// Serves one pairing session on a connection. A failure is sent as one error line.
    pub fn serve(&self, reader: &mut impl BufRead, writer: &mut impl Write, dialed: Dialed) {
        let result = match dialed {
            Dialed::Here => self.session(reader, writer),
            Dialed::There => self.waiting.serve(reader, writer),
        };
        if let Err(code) = result {
            let _ = writer
                .write_all(error_line(code).as_bytes())
                .and_then(|()| writer.flush());
        }
    }

    fn session(
        &self,
        reader: &mut impl BufRead,
        writer: &mut impl Write,
    ) -> Result<(), &'static str> {
        let window = self.current()?;
        let _slot = Busy::take(&self.busy).ok_or("pairingBusy")?;

        let StartMessage { start } = pake::receive(reader)?;
        if start.version != pake::VERSION {
            return Err("badMessage");
        }
        start.device.validate()?;
        let controller_pake = pake::decode_pake(&start.pake)?;
        let own = (self.own)()?;
        if start.device.id == own.id.as_str() {
            return Err("pairingSelf");
        }
        let target = TargetInfo {
            id: own.id.as_str().to_owned(),
            name: own.name,
            kind: own.kind,
        };
        let (spake, target_pake) = pake::start_target(&window.code);
        pake::send(
            writer,
            &ReplyMessage {
                reply: Reply {
                    pake: pake::encode(&target_pake),
                    device: target.clone(),
                    host_key: window.host_key.clone(),
                    account: window.account.clone(),
                },
            },
        )?;

        let shared = spake.finish(&controller_pake).map_err(|_| "badMessage")?;
        let keys = pake::derive(&shared);
        let hash = pake::transcript(
            &controller_pake,
            &target_pake,
            &start.device,
            &target,
            &window.host_key,
            &window.account,
        );
        let ConfirmMessage { confirm } = pake::receive(reader)?;
        let proof = pake::decode_mac(&confirm)?;
        if !keys.verify(Side::Controller, &hash, &proof) {
            return Err(self.wrong_code(&window, &start.device));
        }
        // The controller knows the code. Only now is anything saved. The window is single use,
        // so it is taken first, and a second session with the same code finds it closed.
        let permissions = self.take(window.generation)?;
        let saved = self.save(&start.device, permissions);
        let outcome = saved.err().unwrap_or("ok");
        let _ = self.log.append(&Entry::new(
            Some(&start.device.id),
            Some(&start.device.name),
            "paired",
            outcome,
        ));
        saved.map_err(|_| "pairingSaveFailed")?;
        pake::send(
            writer,
            &ConfirmMessage {
                confirm: pake::encode(&keys.confirm(Side::Target, &hash)),
            },
        )
    }

    /// Counts a wrong code, and closes the window when the attempts are used. The window is
    /// closed and its line gone before the answer goes out.
    fn wrong_code(&self, window: &Window, controller: &ControllerInfo) -> &'static str {
        let exhausted = {
            let mut state = self.lock();
            match state.window.as_mut().filter(|w| w.generation == window.generation) {
                Some(current) => {
                    current.attempts = current.attempts.saturating_sub(1);
                    let exhausted = current.attempts == 0;
                    if exhausted {
                        state.window = None;
                        state.generation += 1;
                    }
                    exhausted
                }
                None => return "pairingClosed",
            }
        };
        if exhausted {
            self.changed.notify_all();
            self.sync_advert();
            let _ = self.remove_line();
        }
        // The name is only a claim until the code is proved, so the log keeps the id alone.
        let _ = self.log.append(&Entry::new(
            Some(&controller.id),
            None,
            "pair",
            "wrongCode",
        ));
        "wrongCode"
    }

    /// Closes the window of `generation` and removes its line, if it is still the open one. It
    /// answers the permissions that the window holds now, the last choice of the person here.
    fn take(&self, generation: u64) -> Result<PeerPermissions, &'static str> {
        let permissions = {
            let mut state = self.lock();
            let open = state
                .window
                .as_ref()
                .is_some_and(|w| w.generation == generation && Instant::now() < w.deadline);
            if !open {
                return Err("pairingClosed");
            }
            state.generation += 1;
            state.window.take().map(|window| window.permissions).ok_or("pairingClosed")?
        };
        self.changed.notify_all();
        self.sync_advert();
        // A line that stays is harmless: it expires, and the next start removes it.
        let _ = self.remove_line();
        Ok(permissions)
    }

    /// Saves the controller as a peer with the permissions chosen here, and its line. A failure
    /// puts the peer list back as it was.
    fn save(
        &self,
        device: &ControllerInfo,
        permissions: PeerPermissions,
    ) -> Result<(), &'static str> {
        let keys = self.keys.as_ref().map_err(|code| *code)?;
        let previous = self.peers.get(&device.id);
        let peer = self.save_peer(device, permissions)?;
        if let Err(code) = keys.install(&peer, &self.peers.networks()) {
            self.put_back(&device.id, previous);
            return Err(code);
        }
        Ok(())
    }

    fn save_peer(&self, device: &ControllerInfo, permissions: PeerPermissions) -> Result<Peer, &'static str> {
        let id = DeviceId::parse(&device.id)?;
        let mut peer = Peer::new(&id, &device.name, device.kind, &device.public_key, now())?;
        peer.permissions = permissions;
        self.peers.insert(peer.clone())?;
        Ok(peer)
    }

    /// Puts the entry of a peer back as it was before a pairing that failed.
    fn put_back(&self, id: &str, previous: Option<Peer>) {
        let _ = match previous {
            Some(previous) => self.peers.insert(previous),
            None => self.peers.remove(id).map(|_| ()),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_are_six_long_and_a_value_from_the_top_of_the_range_is_dropped() {
        assert_eq!(digits(|| Ok(0)).unwrap(), "000000");
        assert_eq!(digits(|| Ok(123_456)).unwrap(), "123456");
        assert_eq!(digits(|| Ok(1_000_007)).unwrap(), "000007");
        let mut values = vec![u32::MAX, 4_294_000_000, 4_293_999_999].into_iter();
        // The two that are at or over the limit are dropped. The last one is used.
        assert_eq!(digits(|| Ok(values.next().unwrap())).unwrap(), "999999");
        assert_eq!(digits(|| Err("randomFailed")), Err("randomFailed"));
        let code = digits(random_u32).unwrap();
        assert!(pake::valid_code(&code));
    }

    #[test]
    fn the_local_expiry_has_twelve_digits() {
        let text = local_expiry(1_800_000_000).unwrap();
        assert_eq!(text.len(), 12);
        assert!(text.bytes().all(|byte| byte.is_ascii_digit()));
    }
}
