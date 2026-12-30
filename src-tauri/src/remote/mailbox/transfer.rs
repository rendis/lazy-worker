//! Peer-to-peer mailbox delivery, chunked transfers, outbox polling, secrets, and expiry.

use super::{
    clean_file_name, clean_text, create_private_file, create_receive_dir, free_name, is_id, move_file, new_id,
    visible_name, wipe, Incoming, Inner, Item, Mailbox, Outcome, Party, Status, INCOMING_IDLE,
    MAX_INCOMING_PER_PEER, MAX_NAME, MAX_PER_WINDOW, MAX_POLL, OUTBOX_SECONDS, RATE_WINDOW,
};
use crate::remote::{
    ensure_private_dir,
    files::{CHUNK, MAX_FILE_SIZE},
    now,
    transfers::Finish,
};
use base64::Engine;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use zeroize::Zeroizing;

impl Mailbox {
    /// Counts a new item from a party, or refuses it when the party brought `MAX_PER_WINDOW` in the last `RATE_WINDOW`.
    fn admit(&self, party: &Party) -> Result<(), &'static str> {
        let mut inner = self.lock();
        let at = Instant::now();
        let times = inner.arrivals.entry(party.clone()).or_default();
        while times.front().is_some_and(|first| at.duration_since(*first) >= RATE_WINDOW) {
            times.pop_front();
        }
        if times.len() >= MAX_PER_WINDOW {
            return Err("mailboxTooMany");
        }
        times.push_back(at);
        Ok(())
    }

    // ----- What a device that controls this one asks -----

    /// A text from a peer.
    pub fn put(&self, peer: &str, id: &str, text: &str) -> Result<Value, &'static str> {
        self.put_item(peer, id, text, false)
    }

    /// A secret from a peer. It stays in memory only.
    pub fn put_secret(&self, peer: &str, id: &str, text: &str) -> Result<Value, &'static str> {
        self.put_item(peer, id, text, true)
    }

    fn put_item(&self, peer: &str, id: &str, text: &str, secret: bool) -> Result<Value, &'static str> {
        if !is_id(id) {
            return Err("badRequest");
        }
        let text = clean_text(text)?;
        let party = Party::Peer(peer.to_owned());
        if self.known(&party, id) {
            return Err("mailboxDuplicate");
        }
        self.admit(&party)?;
        let mut item = Item::new(false, Status::Received);
        item.remote = Some(id.to_owned());
        self.hold(&mut item, text, secret);
        self.add(&party, item.clone());
        self.host.arrived(&party, &item);
        Ok(Value::Null)
    }

    /// True when an item from the other side with this id is here already.
    fn known(&self, party: &Party, remote: &str) -> bool {
        self.lock().conversations.get(party).is_some_and(|items| {
            items.iter().any(|item| item.remote.as_deref() == Some(remote) && matches!(item.status, Status::Saved | Status::Received))
        })
    }

    /// A peer begins to send a file.
    pub fn begin(&self, peer: &str, id: &str, name: &str, size: u64) -> Result<Value, &'static str> {
        if !is_id(id) || name.len() > 4 * MAX_NAME {
            return Err("badRequest");
        }
        if size > MAX_FILE_SIZE {
            return Err("filesTooLarge");
        }
        let party = Party::Peer(peer.to_owned());
        if self.known(&party, id) {
            return Err("mailboxDuplicate");
        }
        let incoming = self.dir.join("incoming");
        ensure_private_dir(&incoming)?;
        let upload = new_id();
        let part = incoming.join(format!("{upload}.part"));
        {
            let inner = self.lock();
            if inner.incoming.values().filter(|up| up.peer == peer).count() >= MAX_INCOMING_PER_PEER {
                return Err("mailboxBusy");
            }
        }
        self.admit(&party)?;
        let file = create_private_file(&part)?;
        // A send that broke and begins again replaces its old partial file.
        let stale: Vec<Incoming> = {
            let mut inner = self.lock();
            let items = inner.conversations.get(&party).map(|items| items.iter().filter(|item| item.remote.as_deref() == Some(id)).map(|item| item.id.clone()).collect::<Vec<_>>()).unwrap_or_default();
            let keys: Vec<String> = inner.incoming.iter().filter(|(_, up)| up.peer == peer && items.contains(&up.item)).map(|(key, _)| key.clone()).collect();
            keys.iter().filter_map(|key| inner.incoming.remove(key)).collect()
        };
        for upload in stale {
            let _ = fs::remove_file(&upload.part);
        }
        // An item that failed before comes back as the same item.
        let existing = self.lock().conversations.get(&party).and_then(|items| items.iter().find(|item| item.remote.as_deref() == Some(id)).map(|item| item.id.clone()));
        let item_id = match existing {
            Some(item_id) => {
                self.change(&party, &item_id, |item| {
                    item.status = Status::Arriving;
                    item.error = None;
                    item.size = size;
                });
                item_id
            }
            None => {
                let mut item = Item::new(false, Status::Arriving);
                item.remote = Some(id.to_owned());
                item.name = Some(clean_file_name(name));
                item.size = size;
                let item_id = item.id.clone();
                self.add(&party, item);
                item_id
            }
        };
        let mut inner = self.lock();
        inner.done.insert(item_id.clone(), 0);
        inner.incoming.insert(upload.clone(), Incoming { peer: peer.to_owned(), item: item_id, part, file, size, written: 0, last: Instant::now() });
        Ok(json!({ "uploadId": upload }))
    }

    pub fn write(&self, peer: &str, upload: &str, offset: u64, data: &str) -> Result<Value, &'static str> {
        if data.len() > 4 * CHUNK / 3 + 8 {
            return Err("badRequest");
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "badRequest")?;
        let mut inner = self.lock();
        let incoming = inner.incoming.get_mut(upload).filter(|up| up.peer == peer).ok_or("mailboxUnknown")?;
        if offset != incoming.written || bytes.len() > CHUNK || incoming.written + bytes.len() as u64 > incoming.size {
            return Err("badRequest");
        }
        incoming.file.write_all(&bytes).map_err(|_| "filesDiskFull")?;
        incoming.written += bytes.len() as u64;
        incoming.last = Instant::now();
        let (item, written) = (incoming.item.clone(), incoming.written);
        inner.done.insert(item, written);
        Ok(Value::Null)
    }

    pub fn finish(&self, peer: &str, upload: &str) -> Result<Value, &'static str> {
        let incoming = {
            let mut inner = self.lock();
            match inner.incoming.get(upload) {
                Some(up) if up.peer == peer => inner.incoming.remove(upload),
                _ => None,
            }
        }
        .ok_or("mailboxUnknown")?;
        let party = Party::Peer(peer.to_owned());
        if incoming.written != incoming.size {
            let _ = fs::remove_file(&incoming.part);
            self.change(&party, &incoming.item, |item| {
                item.status = Status::Failed;
                item.error = Some("filesChanged".into());
            });
            return Err("badRequest");
        }
        let _ = incoming.file.sync_all();
        self.store_arrived(&party, &incoming.item, &incoming.part)?;
        Ok(Value::Null)
    }

    /// Moves a whole file into the receive folder and says that it arrived.
    fn store_arrived(&self, party: &Party, id: &str, part: &Path) -> Result<(), &'static str> {
        let (folder, name) = {
            let inner = self.lock();
            let name = inner.conversations.get(party).and_then(|items| items.iter().find(|item| item.id == id)).and_then(|item| item.name.clone()).unwrap_or_else(|| "file".into());
            (self.receive_folder(&inner, party), name)
        };
        let outcome = (|| -> Result<PathBuf, &'static str> {
            let folder = folder.ok_or("filesDenied")?;
            create_receive_dir(&folder)?;
            let target = free_name(&folder, &visible_name(&name));
            move_file(part, &target)?;
            crate::platform::documents().mark_from_elsewhere(&target);
            Ok(target)
        })();
        self.lock().done.remove(id);
        match outcome {
            Ok(target) => {
                if let Some(item) = self.change(party, id, |item| {
                    item.status = Status::Saved;
                    item.error = None;
                    item.read = false;
                    item.path = Some(target);
                    item.at = now();
                }) {
                    self.host.arrived(party, &item);
                }
                Ok(())
            }
            Err(code) => {
                let _ = fs::remove_file(part);
                self.change(party, id, |item| {
                    item.status = Status::Failed;
                    item.error = Some(code.to_owned());
                });
                Err(code)
            }
        }
    }

    pub fn abort(&self, peer: &str, upload: &str) -> Result<Value, &'static str> {
        let incoming = {
            let mut inner = self.lock();
            match inner.incoming.get(upload) {
                Some(up) if up.peer == peer => inner.incoming.remove(upload),
                _ => None,
            }
        };
        if let Some(incoming) = incoming {
            let _ = fs::remove_file(&incoming.part);
            self.lock().done.remove(&incoming.item);
            self.change(&Party::Peer(peer.to_owned()), &incoming.item, |item| item.status = Status::Stopped);
        }
        Ok(Value::Null)
    }

    /// What waits in the outbox for a peer.
    pub fn outbox(&self, peer: &str) -> Value {
        self.expire(now());
        let inner = self.lock();
        let items = inner.conversations.get(&Party::Peer(peer.to_owned())).map(Vec::as_slice).unwrap_or_default();
        let list: Vec<Value> = items
            .iter()
            .filter(|item| item.mine && !item.secret && matches!(item.status, Status::Waiting | Status::PickingUp))
            .take(MAX_POLL)
            .map(|item| match &item.text {
                Some(text) => json!({ "id": item.id, "at": item.at, "text": text }),
                None => json!({ "id": item.id, "at": item.at, "name": item.name, "size": item.size, "folder": item.folder }),
            })
            .collect();
        Value::Array(list)
    }

    /// The secrets that wait in the outbox for a peer, with their text. Only that peer asks for them.
    pub fn outbox_secrets(&self, peer: &str) -> Value {
        self.expire_secrets(now());
        let inner = self.lock();
        let items = inner.conversations.get(&Party::Peer(peer.to_owned())).map(Vec::as_slice).unwrap_or_default();
        let list: Vec<Value> = items
            .iter()
            .filter(|item| item.mine && item.secret && item.status == Status::Waiting)
            .filter_map(|item| inner.secrets.get(&item.id).map(|secret| json!({ "id": item.id, "at": item.at, "text": secret.text.as_str() })))
            .take(MAX_POLL)
            .collect();
        Value::Array(list)
    }

    /// A chunk of a file of the outbox.
    pub fn read(&self, peer: &str, id: &str, offset: u64) -> Result<Value, &'static str> {
        if !is_id(id) {
            return Err("badRequest");
        }
        let party = Party::Peer(peer.to_owned());
        let (path, status) = {
            let inner = self.lock();
            let item = inner.conversations.get(&party).and_then(|items| items.iter().find(|item| item.id == id && item.mine)).ok_or("mailboxUnknown")?;
            (item.path.clone().filter(|_| item.owned).ok_or("mailboxUnknown")?, item.status)
        };
        if !matches!(status, Status::Waiting | Status::PickingUp) {
            return Err("mailboxUnknown");
        }
        // Only a copy that this app made in the outbox of this peer is read.
        if !path.starts_with(self.dir.join("outbox").join(peer)) {
            return Err("mailboxUnknown");
        }
        let mut file = File::open(&path).map_err(|_| "mailboxMissing")?;
        let size = file.metadata().map_err(crate::journal::because_io("filesIo"))?.len();
        if offset > size {
            return Err("badRequest");
        }
        file.seek(SeekFrom::Start(offset)).map_err(crate::journal::because_io("filesIo"))?;
        let want = usize::try_from((size - offset).min(CHUNK as u64)).unwrap_or(CHUNK);
        let mut buffer = vec![0u8; want];
        file.read_exact(&mut buffer).map_err(|_| "filesChanged")?;
        let end = offset + want as u64;
        self.lock().done.insert(id.to_owned(), end);
        if status == Status::Waiting {
            self.change(&party, id, |item| item.status = Status::PickingUp);
        }
        Ok(json!({ "data": base64::engine::general_purpose::STANDARD.encode(&buffer), "size": size, "eof": end >= size }))
    }

    /// The peer has these items now: they are delivered, and their copies go.
    pub fn ack(&self, peer: &str, ids: &[String]) -> Result<Value, &'static str> {
        if ids.len() > MAX_POLL || ids.iter().any(|id| !is_id(id)) {
            return Err("badRequest");
        }
        let party = Party::Peer(peer.to_owned());
        for id in ids {
            self.lock().done.remove(id);
            let waiting = self
                .lock()
                .conversations
                .get(&party)
                .and_then(|items| items.iter().find(|item| item.id == *id))
                .filter(|item| item.mine && matches!(item.status, Status::Waiting | Status::PickingUp))
                .cloned();
            let Some(item) = waiting else { continue };
            // The copy goes before the item says delivered.
            Self::drop_owned(&item);
            self.change(&party, id, |item| {
                item.status = Status::Delivered;
                item.path = None;
                item.owned = false;
            });
            self.lock().secrets.remove(id);
        }
        Ok(Value::Null)
    }

    // ----- What this device does on its own -----

    /// Asks a device that this one controls for its outbox, and takes what waits there.
    pub fn poll(self: &Arc<Self>, device: &str) -> Result<(), &'static str> {
        let party = Party::Device(device.to_owned());
        let answer = match self.host.call(device, &json!({ "command": "mailboxPoll" })) {
            Ok(answer) => answer,
            Err(code) => {
                // Only a refusal says that the mailbox is off there. Any other error says nothing about it:
                // the device was not reached, or it did not understand, so it keeps what it said last.
                if code == "notPermitted" {
                    self.set_granted(device, false);
                } else {
                    self.note_check(device, Outcome::Unreachable, Some(code));
                }
                return Err(code);
            }
        };
        self.set_granted(device, true);
        let list = answer.as_array().ok_or("remoteFailed")?;
        let mut acks = Vec::new();
        for entry in list.iter().take(MAX_POLL) {
            let Some(remote) = entry.get("id").and_then(Value::as_str).filter(|id| is_id(id)) else { continue };
            // What is past the limit stays in that outbox, unacknowledged, for a later poll.
            let new = !self.lock().conversations.get(&party).is_some_and(|items| items.iter().any(|item| item.remote.as_deref() == Some(remote)));
            if new && self.admit(&party).is_err() {
                break;
            }
            if let Some(text) = entry.get("text").and_then(Value::as_str) {
                if !self.known(&party, remote) {
                    let Ok(text) = clean_text(text) else { continue };
                    let mut item = Item::new(false, Status::Received);
                    item.remote = Some(remote.to_owned());
                    item.text = Some(text);
                    self.add(&party, item.clone());
                    self.host.arrived(&party, &item);
                }
                acks.push(remote.to_owned());
                continue;
            }
            let Some(size) = entry.get("size").and_then(Value::as_u64).filter(|size| *size <= MAX_FILE_SIZE) else { continue };
            let name = clean_file_name(entry.get("name").and_then(Value::as_str).unwrap_or("file"));
            let folder = entry.get("folder").and_then(Value::as_bool).unwrap_or(false);
            // An item that is here already is fetched again only when it failed on its own.
            let existing = self.lock().conversations.get(&party).and_then(|items| items.iter().find(|item| item.remote.as_deref() == Some(remote)).cloned());
            match existing {
                Some(item) if item.status == Status::Failed => {
                    let _ = self.fetch(device, &item.id, remote, &name, size);
                }
                Some(item) if item.status == Status::Saved => acks.push(remote.to_owned()),
                Some(_) => {}
                None => {
                    let mut item = Item::new(false, Status::Arriving);
                    item.remote = Some(remote.to_owned());
                    item.name = Some(name.clone());
                    item.size = size;
                    item.folder = folder;
                    let id = item.id.clone();
                    self.add(&party, item);
                    let _ = self.fetch(device, &id, remote, &name, size);
                }
            }
        }
        self.poll_secrets(device, &mut acks);
        if !acks.is_empty() {
            let _ = self.host.call(device, &json!({ "command": "mailboxAck", "args": { "ids": acks } }));
        }
        Ok(())
    }

    /// Takes the secrets that wait for this device. A device of an older version has none to give.
    fn poll_secrets(&self, device: &str, acks: &mut Vec<String>) {
        let party = Party::Device(device.to_owned());
        let Ok(mut answer) = self.host.call(device, &json!({ "command": "mailboxPollSecrets" })) else { return };
        self.take_secrets(&party, &answer, acks);
        wipe(&mut answer);
    }

    fn take_secrets(&self, party: &Party, answer: &Value, acks: &mut Vec<String>) {
        let Some(list) = answer.as_array() else { return };
        for entry in list.iter().take(MAX_POLL) {
            let Some(remote) = entry.get("id").and_then(Value::as_str).filter(|id| is_id(id)) else { continue };
            let Some(text) = entry.get("text").and_then(Value::as_str) else { continue };
            if !self.known(party, remote) {
                if self.admit(party).is_err() {
                    break;
                }
                let Ok(text) = clean_text(text) else { continue };
                let mut item = Item::new(false, Status::Received);
                item.remote = Some(remote.to_owned());
                self.hold(&mut item, text, true);
                self.add(party, item.clone());
                self.host.arrived(party, &item);
            }
            acks.push(remote.to_owned());
        }
    }

    /// The text of a secret that arrived here, while it lives. Only the person here asks for it.
    pub fn copy_secret(&self, party: &Party, id: &str) -> Result<Zeroizing<String>, &'static str> {
        self.expire_secrets(now());
        let inner = self.lock();
        let item = inner.conversations.get(party).and_then(|items| items.iter().find(|item| item.id == id)).ok_or("mailboxUnknown")?;
        if !item.secret || item.mine || item.status != Status::Received {
            return Err("mailboxSecretGone");
        }
        inner.secrets.get(id).map(|secret| secret.text.clone()).ok_or("mailboxSecretGone")
    }

    /// Drops the secrets of items that are gone.
    pub(super) fn collect_secrets(inner: &mut Inner) {
        let ids: HashSet<String> = inner.conversations.values().flatten().filter(|item| item.secret).map(|item| item.id.clone()).collect();
        inner.secrets.retain(|id, _| ids.contains(id));
    }

    /// Wipes the secrets that are `SECRET_SECONDS` old, and ends every secret item whose text is gone.
    pub fn expire_secrets(&self, at: u64) {
        let (mut changed, mut ended) = (Vec::new(), Vec::new());
        {
            let mut inner = self.lock();
            inner.secrets.retain(|_, secret| secret.until > at);
            Self::collect_secrets(&mut inner);
            let parties: Vec<Party> = inner.conversations.keys().cloned().collect();
            for party in parties {
                let Inner { conversations, secrets, .. } = &mut *inner;
                let Some(items) = conversations.get_mut(&party) else { continue };
                let mut touched = false;
                for item in items.iter_mut().filter(|item| item.secret && !secrets.contains_key(&item.id)) {
                    if matches!(item.status, Status::Received | Status::Waiting | Status::PickingUp | Status::Sending | Status::Queued | Status::Failed) {
                        item.status = Status::Expired;
                        item.error = None;
                        ended.push((party.clone(), item.id.clone()));
                        touched = true;
                    }
                }
                if touched {
                    self.save(&inner, &party);
                    changed.push(party);
                }
            }
        }
        // The bell no longer says that a secret waits.
        for (party, id) in &ended {
            self.host.removed(party, Some(id));
        }
        for party in &changed {
            self.host.changed(party);
        }
    }

    /// Queues the fetch of a file of a device's outbox.
    pub(super) fn fetch(self: &Arc<Self>, device: &str, id: &str, remote: &str, name: &str, size: u64) -> Result<(), &'static str> {
        let incoming = self.dir.join("incoming");
        ensure_private_dir(&incoming)?;
        let part = incoming.join(format!("{}.part", new_id()));
        let party = Party::Device(device.to_owned());
        self.change(&party, id, |item| {
            item.status = Status::Arriving;
            item.error = None;
        });
        let this = self.clone();
        let (finish_device, finish_id, finish_remote, finish_part) = (device.to_owned(), id.to_owned(), remote.to_owned(), part.clone());
        let finish: Finish = Box::new(move |outcome| this.fetched(&finish_device, &finish_id, &finish_remote, &finish_part, outcome));
        let Some(job) = self.host.fetch_file(device, remote, name, size, part, finish) else {
            self.change(&party, id, |item| {
                item.status = Status::Failed;
                item.error = Some("workerUnavailable".into());
            });
            return Err("workerUnavailable");
        };
        let mut inner = self.lock();
        let moving = inner.conversations.get(&party).and_then(|items| items.iter().find(|item| item.id == id)).is_some_and(|item| item.status == Status::Arriving);
        if moving {
            inner.jobs.insert(id.to_owned(), job);
        }
        Ok(())
    }

    fn fetched(self: &Arc<Self>, device: &str, id: &str, remote: &str, part: &Path, outcome: Result<(), &'static str>) {
        self.lock().jobs.remove(id);
        let party = Party::Device(device.to_owned());
        match outcome {
            Ok(()) => {
                if self.store_arrived(&party, id, part).is_ok() {
                    let _ = self.host.call(device, &json!({ "command": "mailboxAck", "args": { "ids": [remote] } }));
                }
            }
            Err(code) => {
                let _ = fs::remove_file(part);
                self.change(&party, id, |item| {
                    item.status = if code == "stopped" { Status::Stopped } else { Status::Failed };
                    item.error = (code != "stopped").then(|| code.to_owned());
                });
            }
        }
    }

    /// Ends outbox items that waited too long, secrets that lived too long, and incoming files that stopped moving.
    pub fn expire(&self, at: u64) {
        self.expire_secrets(at);
        let mut changed = Vec::new();
        {
            let mut inner = self.lock();
            let parties: Vec<Party> = inner.conversations.keys().filter(|party| matches!(party, Party::Peer(_))).cloned().collect();
            for party in parties {
                let Some(items) = inner.conversations.get_mut(&party) else { continue };
                let mut touched = false;
                for item in items.iter_mut().filter(|item| item.mine && item.status == Status::Waiting && at.saturating_sub(item.at) > OUTBOX_SECONDS) {
                    Self::drop_owned(item);
                    item.status = Status::Expired;
                    item.path = None;
                    item.owned = false;
                    touched = true;
                }
                if touched {
                    self.save(&inner, &party);
                    changed.push(party);
                }
            }
        }
        let idle: Vec<Incoming> = {
            let mut inner = self.lock();
            let ids: Vec<String> = inner.incoming.iter().filter(|(_, up)| up.last.elapsed() >= INCOMING_IDLE).map(|(key, _)| key.clone()).collect();
            ids.iter().filter_map(|key| inner.incoming.remove(key)).collect()
        };
        for upload in idle {
            let _ = fs::remove_file(&upload.part);
            self.change(&Party::Peer(upload.peer.clone()), &upload.item, |item| {
                item.status = Status::Failed;
                item.error = Some("remoteTimeout".into());
            });
        }
        for party in &changed {
            self.host.changed(party);
        }
    }

    /// Trims every conversation to its limits.
    pub fn trim_all(&self, at: u64) {
        let mut inner = self.lock();
        let parties: Vec<Party> = inner.conversations.keys().cloned().collect();
        for party in parties {
            if let Some(items) = inner.conversations.get_mut(&party) {
                let before = items.len();
                Self::trim(items, at);
                if items.len() != before {
                    self.save(&inner, &party);
                }
                Self::collect_secrets(&mut inner);
            }
        }
    }

}
