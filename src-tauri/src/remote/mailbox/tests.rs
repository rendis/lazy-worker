use super::*;
use crate::remote::files::CHUNK;
use base64::Engine;
use std::time::Instant;
use crate::remote::{
    testing::scratch,
    transfers::{Link, Transfers},
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    OnceLock,
};

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// Hands each request of A to the mailbox of B, as B's dispatcher would for the peer A.
/// B's mailbox, and whether B refuses A, as B's dispatcher does when the mailbox is off there.
struct ToB(Arc<OnceLock<Arc<Mailbox>>>, Arc<AtomicBool>, Arc<Mutex<Option<&'static str>>>);

impl ToB {
    fn answer(&self, request: &Value) -> Result<Value, &'static str> {
        if self.1.load(Ordering::Relaxed) {
            return Err("notPermitted");
        }
        if let Some(code) = *self.2.lock().unwrap() {
            return Err(code);
        }
        let b = self.0.get().ok_or("remoteFailed")?;
        let args = request.get("args").cloned().unwrap_or(Value::Null);
        let text = |name: &str| args.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let number = |name: &str| args.get(name).and_then(Value::as_u64).unwrap_or_default();
        match request.get("command").and_then(Value::as_str).unwrap_or_default() {
            "mailboxPut" => b.put(A, &text("id"), &text("text")),
            "mailboxPutSecret" => b.put_secret(A, &text("id"), &text("text")),
            "mailboxPollSecrets" => Ok(b.outbox_secrets(A)),
            "mailboxBegin" => b.begin(A, &text("id"), &text("name"), number("size")),
            "mailboxWrite" => b.write(A, &text("uploadId"), number("offset"), &text("data")),
            "mailboxFinish" => b.finish(A, &text("uploadId")),
            "mailboxAbort" => b.abort(A, &text("uploadId")),
            "mailboxPoll" => Ok(b.outbox(A)),
            "mailboxRead" => b.read(A, &text("id"), number("offset")),
            "mailboxAck" => {
                let ids: Vec<String> = serde_json::from_value(args.get("ids").cloned().unwrap_or_default()).map_err(|_| "badRequest")?;
                b.ack(A, &ids)
            }
            _ => Err("badRequest"),
        }
    }
}

impl Link for ToB {
    fn call(&self, _device: &str, request: &Value) -> Result<Value, &'static str> {
        self.answer(request)
    }
}

type Removed = Arc<Mutex<Vec<(Party, Option<String>)>>>;
type Arrived = Arc<Mutex<Vec<Item>>>;
type LinkError = Arc<Mutex<Option<&'static str>>>;

struct TestHost {
    name: &'static str,
    to_b: Option<ToB>,
    transfers: Option<Transfers>,
    allowed: Arc<AtomicBool>,
    arrived: Arc<Mutex<Vec<Item>>>,
    failed: Arc<Mutex<Vec<Item>>>,
    removed: Removed,
}

impl Host for TestHost {
    fn call(&self, _device: &str, request: &Value) -> Result<Value, &'static str> {
        self.to_b.as_ref().ok_or("remoteFailed")?.answer(request)
    }
    fn send_file(&self, device: &str, item: &str, name: &str, local: PathBuf, finish: Finish) -> Option<u64> {
        Some(self.transfers.as_ref()?.queue_mailbox_send(device, item, name, local, finish))
    }
    fn fetch_file(&self, device: &str, item: &str, name: &str, size: u64, part: PathBuf, finish: Finish) -> Option<u64> {
        Some(self.transfers.as_ref()?.queue_mailbox_fetch(device, item, name, size, part, finish))
    }
    fn stop_job(&self, job: u64) {
        if let Some(transfers) = &self.transfers {
            transfers.stop(job);
        }
    }
    fn job(&self, job: u64) -> Option<(u64, u64, JobState)> {
        self.transfers.as_ref()?.progress_of(job)
    }
    fn changed(&self, _party: &Party) {}
    fn arrived(&self, _party: &Party, item: &Item) {
        self.arrived.lock().unwrap().push(item.clone());
    }
    fn name_of(&self, _party: &Party) -> Option<String> {
        Some(self.name.to_owned())
    }
    fn allowed(&self, _party: &Party) -> bool {
        self.allowed.load(Ordering::Relaxed)
    }
    fn failed(&self, _party: &Party, item: &Item) {
        self.failed.lock().unwrap().push(item.clone());
    }
    fn removed(&self, party: &Party, id: Option<&str>) {
        self.removed.lock().unwrap().push((party.clone(), id.map(str::to_owned)));
    }
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) {
        work();
    }
}

struct Pair {
    root: PathBuf,
    a: Arc<Mailbox>,
    b: Arc<Mailbox>,
    b_allowed: Arc<AtomicBool>,
    a_arrived: Arc<Mutex<Vec<Item>>>,
    b_arrived: Arc<Mutex<Vec<Item>>>,
    refuse: Arc<AtomicBool>,
    a_failed: Arc<Mutex<Vec<Item>>>,
    link_error: LinkError,
    b_removed: Removed,
}

impl Drop for Pair {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn pair() -> Pair {
    let root = scratch("mailbox");
    let slot: Arc<OnceLock<Arc<Mailbox>>> = Arc::default();
    let b_allowed = Arc::new(AtomicBool::new(true));
    let (a_arrived, b_arrived): (Arrived, Arrived) = Default::default();
    let refuse = Arc::new(AtomicBool::new(false));
    let link_error: LinkError = Arc::default();
    let a_failed: Arc<Mutex<Vec<Item>>> = Arc::default();
    let b_removed: Removed = Arc::default();
    let b = Mailbox::open(
        root.join("b"),
        None,
        Some(root.join("b-downloads")),
        TestHost { name: "Laptop", to_b: None, transfers: None, allowed: b_allowed.clone(), arrived: b_arrived.clone(), failed: Arc::default(), removed: b_removed.clone() },
    )
    .unwrap();
    slot.set(b.clone()).ok().unwrap();
    let a = Mailbox::open(
        root.join("a"),
        None,
        Some(root.join("a-downloads")),
        TestHost {
            name: "Desk",
            to_b: Some(ToB(slot.clone(), refuse.clone(), link_error.clone())),
            transfers: Some(Transfers::new(ToB(slot, refuse.clone(), link_error.clone()))),
            allowed: Arc::new(AtomicBool::new(true)),
            arrived: a_arrived.clone(),
            failed: a_failed.clone(),
            removed: Arc::default(),
        },
    )
    .unwrap();
    Pair { root, a, b, b_allowed, a_arrived, b_arrived, refuse, a_failed, link_error, b_removed }
}

fn wait(what: impl Fn() -> bool) {
    let end = Instant::now() + crate::test_support::WAIT_BOUND;
    while !what() {
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn file(root: &Path, name: &str, size: usize) -> PathBuf {
    let path = root.join(name);
    let data: Vec<u8> = (0..size).map(|n| (n % 251) as u8).collect();
    fs::write(&path, data).unwrap();
    path
}

#[test]
fn texts_and_names_are_checked_and_cleaned() {
    assert_eq!(clean_text(" hi\u{202E}there\n ").unwrap(), "hithere");
    assert_eq!(clean_text("   "), Err("mailboxTextEmpty"));
    assert_eq!(clean_text(&"x".repeat(MAX_TEXT + 1)), Err("mailboxTextTooLong"));
    assert_eq!(clean_file_name("../etc/passwd"), "..-etc-passwd");
    assert_eq!(clean_file_name(".."), "file");
    assert_eq!(clean_file_name("a\u{0}b\u{200B}c.txt"), "abc.txt");
    assert!(clean_file_name(&"é".repeat(300)).len() <= MAX_NAME);
    assert!(is_id(A) && !is_id("ABC") && !is_id(&A.replace('a', "g")));
}

#[test]
fn deleting_a_message_or_a_conversation_tells_the_bell() {
    let pair = pair();
    let peer = Party::Peer(A.into());
    pair.b.put(A, &new_id(), "first").unwrap();
    pair.b.put(A, &new_id(), "second").unwrap();
    let first = pair.b.items(&peer)[0].id.clone();
    pair.b.remove(&peer, &first).unwrap();
    pair.b.clear(&peer);
    assert_eq!(*pair.b_removed.lock().unwrap(), vec![(peer.clone(), Some(first)), (peer.clone(), None)]);
    assert!(pair.b.items(&peer).is_empty());
}

#[test]
fn a_device_brings_at_most_thirty_new_items_a_minute() {
    let pair = pair();
    let peer = Party::Peer(A.into());
    for n in 0..MAX_PER_WINDOW {
        pair.b.put(A, &new_id(), &format!("m{n}")).unwrap();
    }
    assert_eq!(pair.b.put(A, &new_id(), "one more"), Err("mailboxTooMany"));
    assert_eq!(pair.b.begin(A, &new_id(), "x", 1), Err("mailboxTooMany"));
    assert_eq!(pair.b_arrived.lock().unwrap().len(), MAX_PER_WINDOW);
    // The same limit holds for what the controller picks up from an outbox. The rest waits there.
    let waiting: Vec<Item> = (0..MAX_PER_WINDOW + 10)
        .map(|n| {
            let mut item = Item::new(true, Status::Waiting);
            item.text = Some(format!("w{n}"));
            item
        })
        .collect();
    pair.b.set_items(&peer, waiting);
    pair.a.poll(B).unwrap();
    assert_eq!(pair.a.items(&Party::Device(B.into())).len(), MAX_PER_WINDOW);
    let left = pair.b.items(&peer).into_iter().filter(|item| item.status == Status::Waiting).count();
    assert_eq!(left, 10);
}

/// Whether any file under `root` holds `needle`.
fn on_disk(root: &Path, needle: &str) -> bool {
    let Ok(entries) = fs::read_dir(root) else { return false };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            on_disk(&path, needle)
        } else {
            fs::read(&path).is_ok_and(|data| data.windows(needle.len()).any(|window| window == needle.as_bytes()))
        }
    })
}

#[test]
fn a_secret_goes_both_ways_in_memory_only_and_is_copied_only_here() {
    let pair = pair();
    let (device, peer) = (Party::Device(B.into()), Party::Peer(A.into()));
    pair.a.send_secret(&device, "sk-from-a-123").unwrap();
    // The sender keeps nothing of it once it is delivered.
    let sent = &pair.a.items(&device)[0];
    assert!(sent.secret && sent.text.is_none() && sent.status == Status::Delivered);
    assert!(pair.a.lock().secrets.is_empty());
    let got = pair.b.items(&peer)[0].clone();
    assert!(got.secret && got.text.is_none() && got.status == Status::Received);
    // What the bell hears of it holds no text.
    let arrived = pair.b_arrived.lock().unwrap()[0].clone();
    assert!(arrived.secret && arrived.text.is_none());
    // The webview gets no text, only when it expires.
    let view = pair.b.conversation(&peer);
    assert!(view.items[0].secret && view.items[0].text.is_none() && view.items[0].expires_at.is_some());
    assert_eq!(pair.b.copy_secret(&peer, &got.id).unwrap().as_str(), "sk-from-a-123");

    // Back through the outbox: a plain poll, which an older version sends, never carries it.
    pair.b.send_secret(&peer, "sk-from-b-456").unwrap();
    assert!(!pair.b.outbox(A).to_string().contains("sk-from-b-456"));
    assert!(pair.b.outbox_secrets(A).to_string().contains("sk-from-b-456"));
    pair.a.poll(B).unwrap();
    let back = pair.a.items(&device).into_iter().find(|item| !item.mine).unwrap();
    assert!(back.secret && back.text.is_none());
    assert_eq!(pair.a.copy_secret(&device, &back.id).unwrap().as_str(), "sk-from-b-456");
    assert!(pair.b.items(&peer).iter().filter(|item| item.mine).all(|item| item.status == Status::Delivered));
    assert_eq!(pair.b.lock().secrets.len(), 1);
    // A secret that this device sent is never copied back, and a plain text is no secret.
    let mine = pair.b.items(&peer).into_iter().find(|item| item.mine).unwrap();
    assert_eq!(pair.b.copy_secret(&peer, &mine.id).err(), Some("mailboxSecretGone"));

    // Nothing of either secret was ever written.
    assert!(!on_disk(&pair.root, "sk-from-a-123"));
    assert!(!on_disk(&pair.root, "sk-from-b-456"));
}

#[test]
fn a_secret_expires_is_wiped_on_removal_and_is_gone_after_a_restart() {
    let pair = pair();
    let peer = Party::Peer(A.into());
    pair.b.put_secret(A, &new_id(), "sk-1").unwrap();
    pair.b.put_secret(A, &new_id(), "sk-2").unwrap();
    let ids: Vec<String> = pair.b.items(&peer).iter().map(|item| item.id.clone()).collect();
    pair.b.remove(&peer, &ids[1]).unwrap();
    assert_eq!(pair.b.lock().secrets.len(), 1);
    pair.b.expire_secrets(now() + SECRET_SECONDS + 1);
    assert!(pair.b.lock().secrets.is_empty());
    assert_eq!(pair.b.items(&peer)[0].status, Status::Expired);
    assert_eq!(pair.b.copy_secret(&peer, &ids[0]).err(), Some("mailboxSecretGone"));

    // A secret that was here when the app quit is gone at the next start.
    pair.b.put_secret(A, &new_id(), "sk-3").unwrap();
    let again = Mailbox::open(
        pair.root.join("b"),
        None,
        None,
        TestHost { name: "Laptop", to_b: None, transfers: None, allowed: Arc::default(), arrived: Arc::default(), failed: Arc::default(), removed: Arc::default() },
    )
    .unwrap();
    assert!(again.items(&peer).iter().all(|item| item.status == Status::Expired && item.text.is_none()));
}

#[test]
fn an_older_device_never_gets_a_secret() {
    let pair = pair();
    let device = Party::Device(B.into());
    // An older version does not know `mailboxPutSecret`.
    *pair.link_error.lock().unwrap() = Some("badRequest");
    pair.a.send_secret(&device, "sk-old").unwrap();
    let item = &pair.a.items(&device)[0];
    assert_eq!(item.status, Status::Failed);
    assert_eq!(item.error.as_deref(), Some("mailboxSecretUnsupported"));
    assert!(pair.b.items(&Party::Peer(A.into())).is_empty());
}

#[test]
fn a_free_name_gets_a_number() {
    let root = scratch("mailbox-free");
    fs::write(root.join("report.pdf"), b"x").unwrap();
    assert_eq!(free_name(&root, "report.pdf"), root.join("report 2.pdf"));
    assert_eq!(free_name(&root, "new.pdf"), root.join("new.pdf"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_text_goes_from_the_controller_at_once_and_back_through_the_outbox() {
    let pair = pair();
    pair.a.send_text(&Party::Device(B.into()), "hello B").unwrap();
    let sent = pair.a.items(&Party::Device(B.into()));
    assert_eq!(sent[0].status, Status::Delivered);
    let got = pair.b.items(&Party::Peer(A.into()));
    assert_eq!((got[0].text.as_deref(), got[0].status, got[0].read), (Some("hello B"), Status::Received, false));
    assert_eq!(pair.b_arrived.lock().unwrap().len(), 1);
    // The same text again is a duplicate, and the sender takes it as delivered.
    assert_eq!(pair.b.put(A, got[0].remote.as_deref().unwrap(), "hello B"), Err("mailboxDuplicate"));

    pair.b.send_text(&Party::Peer(A.into()), "hello A").unwrap();
    assert_eq!(pair.b.items(&Party::Peer(A.into()))[1].status, Status::Waiting);
    pair.a.poll(B).unwrap();
    let got = pair.a.items(&Party::Device(B.into()));
    assert_eq!(got[1].text.as_deref(), Some("hello A"));
    assert_eq!(pair.b.items(&Party::Peer(A.into()))[1].status, Status::Delivered);
    // A second poll brings nothing new.
    pair.a.poll(B).unwrap();
    assert_eq!(pair.a.items(&Party::Device(B.into())).len(), 2);
    assert_eq!(pair.a_arrived.lock().unwrap().len(), 1);
    assert_eq!(pair.a.conversation(&Party::Device(B.into())).granted, Some(true));
}

#[test]
fn a_file_goes_both_ways_and_the_outbox_copy_goes_after() {
    let pair = pair();
    let source = file(&pair.root, "clip.bin", CHUNK * 2 + 77);
    pair.a.send_paths(&Party::Device(B.into()), &[source.to_string_lossy().into()]).unwrap();
    wait(|| pair.a.items(&Party::Device(B.into()))[0].status == Status::Delivered);
    let got = &pair.b.items(&Party::Peer(A.into()))[0];
    assert_eq!(got.status, Status::Saved);
    let saved = got.path.clone().unwrap();
    assert_eq!(saved, pair.root.join("b-downloads/Lazy Worker/Laptop/clip.bin"));
    assert_eq!(fs::read(&saved).unwrap(), fs::read(&source).unwrap());
    // The app keeps no copy: the incoming folder is empty.
    assert_eq!(fs::read_dir(pair.root.join("b/incoming")).unwrap().count(), 0);

    // The same name again gets a number.
    pair.a.send_paths(&Party::Device(B.into()), &[source.to_string_lossy().into()]).unwrap();
    wait(|| pair.b.items(&Party::Peer(A.into())).len() == 2 && pair.b.items(&Party::Peer(A.into()))[1].status == Status::Saved);
    assert!(pair.root.join("b-downloads/Lazy Worker/Laptop/clip 2.bin").exists());

    let back = file(&pair.root, "photo.png", 1000);
    pair.b.send_paths(&Party::Peer(A.into()), &[back.to_string_lossy().into()]).unwrap();
    let waiting = pair.b.items(&Party::Peer(A.into()))[2].clone();
    assert_eq!(waiting.status, Status::Waiting);
    let copy = waiting.path.clone().unwrap();
    assert!(copy.starts_with(pair.root.join("b/outbox").join(A)));
    // The outbox holds a snapshot: a change to the original after the send does not reach it.
    fs::write(&back, b"changed").unwrap();
    pair.a.poll(B).unwrap();
    wait(|| pair.a.items(&Party::Device(B.into())).last().is_some_and(|item| item.status == Status::Saved));
    let arrived = pair.a.items(&Party::Device(B.into())).last().cloned().unwrap();
    assert_eq!(fs::read(arrived.path.unwrap()).unwrap().len(), 1000);
    wait(|| pair.b.items(&Party::Peer(A.into()))[2].status == Status::Delivered);
    assert!(!copy.exists());
}

#[test]
fn a_pasted_picture_is_named_by_the_time() {
    let at = chrono::NaiveDate::from_ymd_opt(2026, 11, 29).unwrap().and_hms_opt(18, 40, 2).unwrap();
    assert_eq!(picture_name(at), "Image 2026-11-29 18.40.02.png");
    assert_eq!(clean_file_name(&picture_name(at)), picture_name(at));
}

#[test]
fn a_paste_sends_files_first_then_a_picture_and_its_file_goes_after() {
    let pair = pair();
    let party = Party::Device(B.into());
    let at = chrono::NaiveDate::from_ymd_opt(2026, 11, 29).unwrap().and_hms_opt(18, 40, 2).unwrap();
    let clipboard = crate::platform::fake::Clipboard::default();
    assert_eq!(pair.a.paste(&party, &clipboard, at).unwrap(), json!({ "sent": "none", "count": 0 }));

    let source = file(&pair.root, "copied.txt", 10);
    *clipboard.files.lock().unwrap() = vec![source];
    *clipboard.image.lock().unwrap() = Some(b"\x89PNG picture".to_vec());
    assert_eq!(pair.a.paste(&party, &clipboard, at).unwrap(), json!({ "sent": "files", "count": 1 }));
    wait(|| pair.a.items(&party).first().is_some_and(|item| item.status == Status::Delivered));

    clipboard.files.lock().unwrap().clear();
    assert_eq!(pair.a.paste(&party, &clipboard, at).unwrap(), json!({ "sent": "image", "count": 1 }));
    wait(|| pair.a.items(&party).get(1).is_some_and(|item| item.status == Status::Delivered));
    let got = pair.b.items(&Party::Peer(A.into()))[1].clone();
    assert_eq!(got.name.as_deref(), Some("Image 2026-11-29 18.40.02.png"));
    assert_eq!(fs::read(got.path.unwrap()).unwrap(), b"\x89PNG picture");
    // The picture's own file is gone once it went.
    assert_eq!(fs::read_dir(pair.root.join("a/zips")).map(Iterator::count).unwrap_or(0), 0);
    assert_eq!(pair.a.items(&party)[1].path, None);

    // A picture to a peer waits in the outbox, and its file moved there.
    assert_eq!(pair.b.paste(&Party::Peer(A.into()), &clipboard, at).unwrap()["sent"], "image");
    let waiting = pair.b.items(&Party::Peer(A.into())).last().cloned().unwrap();
    assert_eq!(waiting.status, Status::Waiting);
    assert!(waiting.path.unwrap().starts_with(pair.root.join("b/outbox").join(A)));
    assert_eq!(fs::read_dir(pair.root.join("b/zips")).map(Iterator::count).unwrap_or(0), 0);

    pair.b_allowed.store(false, Ordering::Relaxed);
    assert_eq!(pair.b.paste(&Party::Peer(A.into()), &clipboard, at), Err("notPermitted"));
}

#[cfg(unix)]
#[test]
fn a_folder_is_compressed_before_it_goes() {
    let pair = pair();
    let folder = pair.root.join("Clips");
    fs::create_dir_all(&folder).unwrap();
    file(&folder, "one.txt", 10);
    pair.a.send_paths(&Party::Device(B.into()), &[folder.to_string_lossy().into()]).unwrap();
    wait(|| pair.a.items(&Party::Device(B.into()))[0].status == Status::Delivered);
    let got = &pair.b.items(&Party::Peer(A.into()))[0];
    assert_eq!(got.name.as_deref(), Some("Clips.zip"));
    assert!(got.path.as_ref().unwrap().exists());
    // The zip that was made for the send is gone.
    assert_eq!(fs::read_dir(pair.root.join("a/zips")).map(Iterator::count).unwrap_or(0), 0);
}

#[test]
fn the_outbox_expires_and_a_revoked_peer_loses_it() {
    let pair = pair();
    let back = file(&pair.root, "note.txt", 10);
    pair.b.send_paths(&Party::Peer(A.into()), &[back.to_string_lossy().into()]).unwrap();
    let copy = pair.b.items(&Party::Peer(A.into()))[0].path.clone().unwrap();
    pair.b.expire(now() + OUTBOX_SECONDS + 10);
    let item = &pair.b.items(&Party::Peer(A.into()))[0];
    assert_eq!(item.status, Status::Expired);
    assert!(!copy.exists());

    pair.b.send_paths(&Party::Peer(A.into()), &[back.to_string_lossy().into()]).unwrap();
    pair.b.send_text(&Party::Peer(A.into()), "later").unwrap();
    pair.b_allowed.store(false, Ordering::Relaxed);
    pair.b.revoke_peer(A);
    assert!(pair.b.items(&Party::Peer(A.into())).iter().all(|item| item.status == Status::Expired));
    assert!(!pair.root.join("b/outbox").join(A).exists());
    assert_eq!(pair.b.send_text(&Party::Peer(A.into()), "x"), Err("notPermitted"));
}

#[test]
fn the_outbox_holds_twenty_and_reads_only_its_own_copies() {
    let pair = pair();
    for n in 0..MAX_PENDING {
        pair.b.send_text(&Party::Peer(A.into()), &format!("m{n}")).unwrap();
    }
    assert_eq!(pair.b.send_text(&Party::Peer(A.into()), "one more"), Err("mailboxFull"));
    // An item whose path lies outside the outbox is never read.
    let mut item = Item::new(true, Status::Waiting);
    item.path = Some(PathBuf::from("/etc/hosts"));
    item.owned = true;
    item.name = Some("hosts".into());
    let id = item.id.clone();
    pair.b.set_items(&Party::Peer(A.into()), vec![item]);
    assert_eq!(pair.b.read(A, &id, 0), Err("mailboxUnknown"));
    assert_eq!(pair.b.read(B, &id, 0), Err("mailboxUnknown"));
}

#[test]
fn incoming_files_are_bounded_and_confined() {
    let pair = pair();
    assert_eq!(pair.b.begin(A, "not-an-id", "x", 1), Err("badRequest"));
    assert_eq!(pair.b.begin(A, &new_id(), "x", MAX_FILE_SIZE + 1), Err("filesTooLarge"));
    let begun = pair.b.begin(A, &new_id(), "../../escape.txt", 4).unwrap();
    let upload = begun["uploadId"].as_str().unwrap().to_owned();
    let data = base64::engine::general_purpose::STANDARD.encode(b"abcd");
    // Another device cannot write to it, and an offset must follow what was written.
    assert_eq!(pair.b.write(B, &upload, 0, &data), Err("mailboxUnknown"));
    assert_eq!(pair.b.write(A, &upload, 1, &data), Err("badRequest"));
    pair.b.write(A, &upload, 0, &data).unwrap();
    pair.b.finish(A, &upload).unwrap();
    let saved = pair.b.items(&Party::Peer(A.into()))[0].path.clone().unwrap();
    assert_eq!(saved, pair.root.join("b-downloads/Lazy Worker/Laptop/_.-..-escape.txt"));
    // A name from there is never hidden here.
    let begun = pair.b.begin(A, &new_id(), ".zprofile", 1).unwrap();
    let upload = begun["uploadId"].as_str().unwrap().to_owned();
    pair.b.write(A, &upload, 0, &base64::engine::general_purpose::STANDARD.encode(b"x")).unwrap();
    pair.b.finish(A, &upload).unwrap();
    assert!(pair.root.join("b-downloads/Lazy Worker/Laptop/_zprofile").is_file());
    for _ in 0..MAX_INCOMING_PER_PEER {
        pair.b.begin(A, &new_id(), "x", 1).unwrap();
    }
    assert_eq!(pair.b.begin(A, &new_id(), "x", 1), Err("mailboxBusy"));
}

#[test]
fn history_keeps_two_hundred_items_of_thirty_days() {
    let pair = pair();
    let party = Party::Peer(A.into());
    let at = now();
    let mut items: Vec<Item> = (0..KEEP_ITEMS + 10)
        .map(|n| {
            let mut item = Item::new(false, Status::Received);
            item.text = Some(format!("{n}"));
            item.at = at - 10;
            item
        })
        .collect();
    items[0].at = at - KEEP_SECONDS - 10;
    pair.b.set_items(&party, items);
    pair.b.trim_all(at);
    let kept = pair.b.items(&party);
    assert_eq!(kept.len(), KEEP_ITEMS);
    assert_eq!(kept[0].text.as_deref(), Some("10"));
    // It is read back the same after a restart.
    drop(pair.b.clone());
    let reopened: Vec<Item> = serde_json::from_slice(&fs::read(pair.root.join("b").join(party.file_name())).unwrap()).unwrap();
    assert_eq!(reopened, kept);
}

#[test]
fn a_refused_send_fails_with_a_reason_and_marks_the_mailbox_off() {
    let pair = pair();
    let party = Party::Device(B.into());
    pair.refuse.store(true, Ordering::Relaxed);
    pair.a.send_text(&party, "hello").unwrap();
    let item = pair.a.items(&party)[0].clone();
    assert_eq!((item.status, item.error.as_deref()), (Status::Failed, Some("mailboxOffThere")));
    assert_eq!(pair.a.conversation(&party).granted, Some(false));
    assert_eq!(pair.a_failed.lock().unwrap().len(), 1);

    // While it is known to be off, a file fails at once and nothing reaches the queue.
    let source = file(&pair.root, "a.txt", 10);
    pair.a.send_paths(&party, &[source.to_string_lossy().into()]).unwrap();
    let item = pair.a.items(&party)[1].clone();
    assert_eq!((item.status, item.error.as_deref()), (Status::Failed, Some("mailboxOffThere")));
    assert_eq!(pair.a_failed.lock().unwrap().len(), 2);

    // Once B allows it again, Try again sends both, and the mailbox counts as on.
    pair.refuse.store(false, Ordering::Relaxed);
    let ids: Vec<String> = pair.a.items(&party).iter().map(|item| item.id.clone()).collect();
    for id in &ids {
        pair.a.retry(&party, id).unwrap();
    }
    wait(|| pair.a.items(&party).iter().all(|item| item.status == Status::Delivered));
    assert_eq!(pair.a.conversation(&party).granted, Some(true));
    assert_eq!(pair.b.items(&Party::Peer(A.into())).len(), 2);
}

#[test]
fn a_refused_file_in_flight_fails_and_marks_the_mailbox_off() {
    let pair = pair();
    let party = Party::Device(B.into());
    pair.a.poll(B).unwrap();
    assert_eq!(pair.a.conversation(&party).granted, Some(true));
    pair.refuse.store(true, Ordering::Relaxed);
    let source = file(&pair.root, "b.txt", 10);
    pair.a.send_paths(&party, &[source.to_string_lossy().into()]).unwrap();
    wait(|| pair.a.items(&party)[0].status == Status::Failed);
    assert_eq!(pair.a.items(&party)[0].error.as_deref(), Some("mailboxOffThere"));
    assert_eq!(pair.a.conversation(&party).granted, Some(false));
    assert_eq!(failure_reason("sshTimeout"), "mailboxOffline");
    assert_eq!(failure_reason("filesChanged"), "filesChanged");
}

#[test]
fn only_a_refusal_turns_the_mailbox_off_and_every_check_is_kept() {
    let pair = pair();
    let party = Party::Device(B.into());
    pair.a.poll(B).unwrap();
    let check = pair.a.conversation(&party).check.unwrap();
    assert_eq!((check.outcome, check.reason), (Outcome::Allowed, None));

    // A device that is not reached, or that does not understand, keeps what it said last.
    for code in ["sshTimeout", "busy", "badRequest"] {
        *pair.link_error.lock().unwrap() = Some(code);
        assert_eq!(pair.a.poll(B), Err(code));
        let conversation = pair.a.conversation(&party);
        assert_eq!(conversation.granted, Some(true), "{code}");
        assert_eq!(conversation.check.map(|check| (check.outcome, check.reason)), Some((Outcome::Unreachable, Some(code))));
    }
    *pair.link_error.lock().unwrap() = None;

    pair.refuse.store(true, Ordering::Relaxed);
    assert_eq!(pair.a.poll(B), Err("notPermitted"));
    assert_eq!(pair.a.conversation(&party).granted, Some(false));
    assert_eq!(pair.a.conversation(&party).check.unwrap().outcome, Outcome::Off);
    // A failed check after it does not hide that the device said off; the next clear answer clears it.
    pair.refuse.store(false, Ordering::Relaxed);
    *pair.link_error.lock().unwrap() = Some("sshTimeout");
    let _ = pair.a.poll(B);
    assert_eq!(pair.a.conversation(&party).granted, Some(false));
    *pair.link_error.lock().unwrap() = None;
    pair.a.poll(B).unwrap();
    assert_eq!(pair.a.conversation(&party).granted, Some(true));
    let summary = pair.a.summary();
    let entry = summary.iter().find(|entry| entry.party == party).unwrap();
    assert_eq!((entry.granted, entry.check.map(|check| check.outcome)), (Some(true), Some(Outcome::Allowed)));
}
