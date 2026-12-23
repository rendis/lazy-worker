//! Pairing with a device that no other one can dial, such as one with Windows. It shows the code, as any device
//! that will be controlled, and it is the one that opens the connection.
//!
//! The person reads the code on the target and types it on the controller. The controller then waits
//! (`Waiting`): its pairing line lets the fixed pairing key in, as while it shows a code of its own, and it
//! announces on the local network that it waits for that target. The target looks for that announcement while
//! its window is open (`Dial`), connects, and says `{"op":"pairHeld"}`.
//!
//! The protocol is the one of `pake`, with the same roles: the controller speaks first and proves the code
//! first, so the target counts the wrong codes and saves nothing before that proof. Two things differ, and the
//! version in the hash tells the protocols apart. The host key in the hash is the one of the controller, because
//! that is the machine the target really connected to. The target sends its public key, which the controller
//! lets in from then on. A last message says that the controller saved the target, or the target forgets it.
//!
//! Each typed code is good for one proof: after the controller sent its confirmation the wait is over, whatever
//! the answer. So who connects in the place of the target has one guess in a million, and the target allows
//! three codes for each window.

use super::{
    destination::{valid_user, Destination},
    identity::{parse_public_key, DeviceId},
    known_hosts::HostKey,
    pake::{self, ConfirmMessage, ControllerInfo, Keys, Own, Side},
};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, Write},
    sync::{mpsc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

pub const VERSION: &str = "lw-pair-held-1";
/// How long the controller waits for the target after the person typed the code.
pub const WAIT: Duration = Duration::from_secs(45);

/// A device as the other side learns it: both of them send their public key.
pub type Party = ControllerInfo;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CallMessage {
    call: Call,
}

/// The first message, from the controller.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Call {
    version: String,
    pake: String,
    device: Party,
    /// The controller's own `ssh-ed25519` host key, with no comment.
    host_key: String,
    /// The account on the controller that the target connects as.
    account: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerMessage {
    answer: Answer,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    pake: String,
    device: Party,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedMessage {
    saved: bool,
}

fn hash(call: &Call, controller_pake: &[u8], target_pake: &[u8], target: &Party) -> [u8; 32] {
    let party = |device: &Party| {
        [device.id.clone(), device.name.clone(), pake::kind_word(device.kind).to_owned(), device.public_key.clone()]
    };
    let (controller, target) = (party(&call.device), party(target));
    let mut fields: Vec<&[u8]> = vec![VERSION.as_bytes(), controller_pake, target_pake];
    fields.extend(controller.iter().chain(&target).map(|text| text.as_bytes()));
    fields.extend([call.host_key.as_bytes(), call.account.as_bytes()]);
    pake::digest(&fields)
}

pub fn party(own: &Own) -> Party {
    Party { id: own.id.as_str().to_owned(), name: own.name.clone(), kind: own.kind, public_key: own.public_key.clone() }
}

/// What the controller says of itself to a target that connects.
#[derive(Clone)]
pub struct Me {
    pub device: Party,
    pub host_key: String,
    pub account: String,
}

/// What saves the target on the controller, once it proved the code.
pub type Save = Box<dyn FnOnce(&Party) -> Result<(), &'static str> + Send>;

struct Wait {
    code: String,
    target: DeviceId,
    me: Me,
    save: Save,
    done: mpsc::Sender<Result<Party, &'static str>>,
}

/// The controller side: at most one code that the person typed here, for one target.
#[derive(Default)]
pub struct Waiting {
    /// The number of the last wait, so an old one never ends a new one.
    state: Mutex<(u64, Option<Wait>)>,
}

/// Takes the wait back when the person stops it or its time is over.
pub struct Started<'a> {
    waiting: &'a Waiting,
    number: u64,
    done: mpsc::Receiver<Result<Party, &'static str>>,
}

impl Drop for Started<'_> {
    fn drop(&mut self) {
        let mut state = self.waiting.lock();
        if state.0 == self.number {
            state.1 = None;
        }
    }
}

impl Started<'_> {
    /// The target, when it came and proved the code.
    pub fn wait(self, time: Duration) -> Result<Party, &'static str> {
        self.done.recv_timeout(time).unwrap_or(Err("pairingTimeout"))
    }
}

impl Waiting {
    fn lock(&self) -> MutexGuard<'_, (u64, Option<Wait>)> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for `target` with the code that the person typed. It takes the place of an earlier wait.
    pub fn start(&self, target: &DeviceId, code: &str, me: Me, save: Save) -> Result<Started<'_>, &'static str> {
        if !pake::valid_code(code) {
            return Err("pairingCodeInvalid");
        }
        if me.device.id == target.as_str() {
            return Err("pairingSelf");
        }
        let (done, receiver) = mpsc::channel();
        let mut state = self.lock();
        state.0 += 1;
        state.1 = Some(Wait { code: code.to_owned(), target: target.clone(), me, save, done });
        Ok(Started { waiting: self, number: state.0, done: receiver })
    }

    /// Serves one connection of a device that says it is the target.
    pub fn serve(&self, reader: &mut impl BufRead, writer: &mut impl Write) -> Result<(), &'static str> {
        let (code, target, me) = match &self.lock().1 {
            Some(wait) => (wait.code.clone(), wait.target.clone(), wait.me.clone()),
            None => return Err("pairingClosed"),
        };
        let (spake, controller_pake) = pake::start_controller(&code);
        let call = Call {
            version: VERSION.to_owned(),
            pake: pake::encode(&controller_pake),
            device: me.device,
            host_key: me.host_key,
            account: me.account,
        };
        pake::send(writer, &CallMessage { call: call.clone() })?;
        let AnswerMessage { answer } = pake::receive(reader)?;
        answer.device.validate()?;
        let target_pake = pake::decode_pake(&answer.pake)?;
        // Another device never gets a proof to test codes with, and the wait goes on.
        if answer.device.id != target.as_str() {
            return Err("pairingClosed");
        }
        // This code is used from here on, whatever comes back.
        let wait = {
            let mut state = self.lock();
            match &state.1 {
                Some(wait) if wait.code == code && wait.target == target => state.1.take().ok_or("pairingClosed")?,
                _ => return Err("pairingClosed"),
            }
        };
        let proved = || -> Result<Party, &'static str> {
            let keys = pake::derive(&spake.finish(&target_pake).map_err(|_| "badMessage")?);
            let hash = hash(&call, &controller_pake, &target_pake, &answer.device);
            pake::send(writer, &ConfirmMessage { confirm: pake::encode(&keys.confirm(Side::Controller, &hash)) })?;
            let ConfirmMessage { confirm } = pake::receive(reader)?;
            if !keys.verify(Side::Target, &hash, &pake::decode_mac(&confirm)?) {
                return Err("pairingFailed");
            }
            (wait.save)(&answer.device)?;
            let _ = pake::send(writer, &SavedMessage { saved: true });
            Ok(answer.device)
        };
        let result = proved();
        let code = result.as_ref().err().copied();
        let _ = wait.done.send(result);
        code.map_or(Ok(()), Err)
    }
}

/// How the target reaches the controllers that wait for it.
pub trait Dial: Send + Sync {
    /// The controllers that wait for `me` now. It looks for a moment.
    fn waiting(&self, me: &DeviceId) -> Vec<Destination>;
    /// Connects to one and runs `session` there, with the host key that it has.
    fn dial(&self, to: &Destination, session: &mut Session) -> Result<(), &'static str>;
    /// Saves where a controller is and the key of that host, so that this device can keep its link.
    fn keep(&self, controller: &Party, at: &Destination, key: &HostKey) -> Result<(), &'static str>;
    fn forget(&self, controller: &str);
}

pub type Session<'a> = dyn FnMut(&mut dyn BufRead, &mut dyn Write, &HostKey) -> Result<(), &'static str> + 'a;

/// The controller as the target heard it, before it proved the code.
pub struct Claim {
    pub controller: Party,
    pub account: String,
    keys: Keys,
    hash: [u8; 32],
    proof: Vec<u8>,
}

impl Claim {
    /// Whether the controller knows the code.
    pub fn proved(&self) -> bool {
        self.keys.verify(Side::Controller, &self.hash, &self.proof)
    }

    /// Answers the proof, and waits until the controller saved this device.
    pub fn confirm(&self, reader: &mut impl BufRead, writer: &mut impl Write) -> Result<(), &'static str> {
        pake::send(writer, &ConfirmMessage { confirm: pake::encode(&self.keys.confirm(Side::Target, &self.hash)) })?;
        let SavedMessage { saved } = pake::receive(reader)?;
        saved.then_some(()).ok_or("pairingSaveFailed")
    }
}

/// The target side up to the proof of the controller. `connected` is the host key of the machine that this
/// device is really connected to. Nothing is saved here.
pub fn hear(reader: &mut impl BufRead, writer: &mut impl Write, code: &str, me: &Own, connected: &HostKey) -> Result<Claim, &'static str> {
    let CallMessage { call } = pake::receive(reader)?;
    if call.version != VERSION {
        return Err("badMessage");
    }
    call.device.validate()?;
    if parse_public_key(&call.host_key).as_deref() != Ok(call.host_key.as_str()) || !valid_user(&call.account) {
        return Err("badMessage");
    }
    if call.host_key != format!("{} {}", connected.kind, connected.key) {
        return Err("pairingHostMismatch");
    }
    if call.device.id == me.id.as_str() {
        return Err("pairingSelf");
    }
    let controller_pake = pake::decode_pake(&call.pake)?;
    let (spake, target_pake) = pake::start_target(code);
    let own = party(me);
    pake::send(writer, &AnswerMessage { answer: Answer { pake: pake::encode(&target_pake), device: own.clone() } })?;
    let keys = pake::derive(&spake.finish(&controller_pake).map_err(|_| "badMessage")?);
    let hash = hash(&call, &controller_pake, &target_pake, &own);
    let ConfirmMessage { confirm } = pake::receive(reader)?;
    Ok(Claim { controller: call.device, account: call.account, keys, hash, proof: pake::decode_mac(&confirm)? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        devices::Kind,
        platform::LocalStream,
        remote::{
            log::Log,
            pairing::Pairing,
            pake::testing::{HOST_KEY, OTHER_HOST_KEY},
            peers::{testing::ID_A, testing::ID_B, testing::KEY, PeerPermissions, Peers},
            testing::scratch,
        },
    };
    use std::{
        io::BufReader,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        },
        thread,
        time::Instant,
    };

    const TARGET_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAID8ZXmiaFqom1COnlczolZXMUWPTJ9+G8VXLl67Q9FJ9";

    fn own(id: &str, name: &str, key: &str) -> Own {
        Own { id: DeviceId::parse(id).unwrap(), name: name.into(), kind: Kind::Desktop, public_key: key.into() }
    }

    fn host_key(line: &str) -> HostKey {
        let (kind, key) = line.split_once(' ').unwrap();
        HostKey::new(kind, key).unwrap()
    }

    /// The controller, which the target reaches in this process as over ssh.
    struct Near {
        controller: Arc<Waiting>,
        /// The host key of the machine that the target connected to.
        connected: HostKey,
        dials: AtomicUsize,
        kept: Mutex<Vec<(String, String)>>,
        refuse_to_keep: bool,
    }

    impl Dial for Near {
        fn waiting(&self, _: &DeviceId) -> Vec<Destination> {
            match self.controller.lock().1 {
                Some(_) => vec![Destination::new("me", "studio.local", None).unwrap()],
                None => Vec::new(),
            }
        }

        fn dial(&self, _: &Destination, session: &mut Session) -> Result<(), &'static str> {
            self.dials.fetch_add(1, Ordering::SeqCst);
            let (mine, theirs) = LocalStream::pair().unwrap();
            let controller = self.controller.clone();
            let served = thread::spawn(move || {
                let mut writer = theirs.try_clone().unwrap();
                if let Err(code) = controller.serve(&mut BufReader::new(theirs), &mut writer) {
                    let _ = writer.write_all(crate::remote::wire::error_line(code).as_bytes());
                }
            });
            let mut writer = mine.try_clone().unwrap();
            let result = session(&mut BufReader::new(mine), &mut writer, &self.connected);
            crate::platform::end_local(&writer);
            served.join().unwrap();
            result
        }

        fn keep(&self, controller: &Party, at: &Destination, _: &HostKey) -> Result<(), &'static str> {
            if self.refuse_to_keep {
                return Err("remoteIo");
            }
            self.kept.lock().unwrap().push((controller.id.clone(), format!("{}@{}", at.user(), at.host())));
            Ok(())
        }

        fn forget(&self, controller: &str) {
            self.kept.lock().unwrap().retain(|(id, _)| id != controller);
        }
    }

    struct Rig {
        near: Arc<Near>,
        target: Arc<Pairing>,
        peers: Arc<Peers>,
        saved: Arc<Mutex<Vec<Party>>>,
    }

    fn rig(label: &str, change: impl FnOnce(&mut Near)) -> Rig {
        let dir = scratch(label);
        let mut near = Near {
            controller: Arc::default(),
            connected: host_key(HOST_KEY),
            dials: AtomicUsize::new(0),
            kept: Mutex::default(),
            refuse_to_keep: false,
        };
        change(&mut near);
        let near = Arc::new(near);
        let peers = Arc::new(Peers::open(dir.join("peers.json")).unwrap());
        let log = Arc::new(Log::open(dir.join("log.jsonl")).unwrap());
        let target = Pairing::for_test(
            peers.clone(),
            log,
            Err("helperPathInvalid"),
            Arc::new(|| Ok(own(ID_B, "PC", TARGET_KEY))),
            dir.join("no-host-key"),
            Duration::from_secs(600),
        );
        Rig { target: Arc::new(target.dialing(near.clone())), near, peers, saved: Arc::default() }
    }

    impl Rig {
        fn type_code(&self, target: &str, code: &str, saves: Result<(), &'static str>) -> Result<Party, &'static str> {
            let me = Me { device: party(&own(ID_A, "Studio", KEY)), host_key: HOST_KEY.into(), account: "ana".into() };
            let saved = self.saved.clone();
            let save: Save = Box::new(move |target| saves.map(|()| saved.lock().unwrap().push(target.clone())));
            self.near.controller.start(&DeviceId::parse(target).unwrap(), code, me, save)?.wait(Duration::from_secs(3))
        }

        fn open(&self) -> String {
            let opened = self.target.open(PeerPermissions::new(crate::capabilities::Level::from_legacy(true, false, true, false))).unwrap();
            assert_eq!(opened.code.len(), pake::CODE_LENGTH);
            opened.code
        }
    }

    fn until(what: &str, check: impl Fn() -> bool) {
        let bound = Instant::now() + crate::test_support::WAIT_BOUND;
        while !check() {
            assert!(Instant::now() < bound, "timed out: {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn other(code: &str) -> String {
        format!("{:06}", (code.parse::<u32>().unwrap() + 1) % 1_000_000)
    }

    #[test]
    fn the_code_of_a_device_that_dials_pairs_both_sides() {
        let rig = rig("held-pairs", |_| {});
        let code = rig.open();
        let paired = rig.type_code(ID_B, &code, Ok(())).unwrap();
        assert_eq!((paired.id.as_str(), paired.name.as_str(), paired.public_key.as_str()), (ID_B, "PC", TARGET_KEY));
        assert_eq!(*rig.saved.lock().unwrap(), [paired]);
        until("the window is closed", || !rig.target.state().open);
        // The target lets the controller in with what the person chose there, and knows where to keep its link.
        let peer = rig.peers.get(ID_A).unwrap();
        assert_eq!((peer.name.as_str(), peer.public_key.as_str()), ("Studio", KEY));
        assert_eq!(peer.permissions, PeerPermissions::new(crate::capabilities::Level::from_legacy(true, false, true, false)));
        assert_eq!(*rig.near.kept.lock().unwrap(), [(ID_A.to_owned(), "ana@studio.local".to_owned())]);
    }

    #[test]
    fn a_wrong_code_is_good_for_one_proof_and_the_target_allows_three() {
        let rig = rig("held-wrong", |_| {});
        let code = rig.open();
        for left in [2, 1] {
            assert_eq!(rig.type_code(ID_B, &other(&code), Ok(())), Err("wrongCode"));
            assert!(rig.near.controller.lock().1.is_none(), "the wait is over after one proof");
            assert_eq!(rig.target.state().attempts_left, left);
        }
        assert_eq!(rig.type_code(ID_B, &other(&code), Ok(())), Err("wrongCode"));
        assert!(!rig.target.state().open);
        assert!(rig.peers.get(ID_A).is_none() && rig.saved.lock().unwrap().is_empty());
        // The right code is late: the target looks for nobody any more.
        assert_eq!(rig.type_code(ID_B, &code, Ok(())), Err("pairingTimeout"));
    }

    #[test]
    fn another_device_gets_no_proof_and_the_wait_goes_on() {
        let rig = rig("held-other", |_| {});
        let code = rig.open();
        // The code was typed for another device, and `ID_B` came.
        assert_eq!(rig.type_code("00000000000000000000000000000001", &code, Ok(())), Err("pairingTimeout"));
        assert!(rig.near.dials.load(Ordering::SeqCst) > 1, "it was let in only to be refused");
        assert_eq!(rig.target.state().attempts_left, crate::remote::pairing::ATTEMPTS);
    }

    #[test]
    fn a_machine_between_the_two_with_a_host_key_of_its_own_is_refused() {
        let rig = rig("held-between", |near| near.connected = host_key(OTHER_HOST_KEY));
        let code = rig.open();
        assert_eq!(rig.type_code(ID_B, &code, Ok(())), Err("pairingTimeout"));
        assert!(rig.peers.get(ID_A).is_none());
    }

    #[test]
    fn a_side_that_cannot_save_leaves_nothing_on_the_other() {
        let rig_controller = rig("held-save", |_| {});
        let code = rig_controller.open();
        assert_eq!(rig_controller.type_code(ID_B, &code, Err("remoteIo")), Err("remoteIo"));
        until("the target forgot it", || rig_controller.peers.get(ID_A).is_none() && rig_controller.near.kept.lock().unwrap().is_empty());

        let rig_target = rig("held-keep", |near| near.refuse_to_keep = true);
        let code = rig_target.open();
        assert!(rig_target.type_code(ID_B, &code, Ok(())).is_err());
        assert!(rig_target.saved.lock().unwrap().is_empty());
        until("the target forgot it", || rig_target.peers.get(ID_A).is_none());
    }

    #[test]
    fn nobody_waits_without_a_code() {
        let waiting = Waiting::default();
        let (mut out, mut nothing) = (Vec::new(), std::io::Cursor::new(Vec::new()));
        assert_eq!(waiting.serve(&mut nothing, &mut out), Err("pairingClosed"));
        assert!(out.is_empty());
        let me = Me { device: party(&own(ID_A, "Studio", KEY)), host_key: HOST_KEY.into(), account: "ana".into() };
        let start = |target: &str, code: &str| {
            waiting.start(&DeviceId::parse(target).unwrap(), code, me.clone(), Box::new(|_| Ok(()))).err()
        };
        assert_eq!(start(ID_B, "12345"), Some("pairingCodeInvalid"));
        assert_eq!(start(ID_A, "123456"), Some("pairingSelf"));
    }
}
