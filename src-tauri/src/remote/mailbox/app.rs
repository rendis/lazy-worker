//! Tauri app wiring for the mailbox: request runner, AppHost, notifications, and background poller.

use super::{Host, Item, Mailbox, Party, POLL_EVERY};
use crate::remote::{now, service, transfers::{self, Finish, State as JobState}};
use serde_json::Value;
use std::{path::PathBuf, sync::Arc};
use zeroize::Zeroizing;

/// The mailbox of the app, which it manages.
pub type Shared = Arc<Mailbox>;

fn party_of(party: crate::dispatch::MailboxParty) -> Result<Party, &'static str> {
    let party = match party {
        crate::dispatch::MailboxParty::Device(id) => Party::Device(id),
        crate::dispatch::MailboxParty::Peer(id) => Party::Peer(id),
    };
    if party.valid() { Ok(party) } else { Err("badRequest") }
}

/// Runs one mailbox request. It can wait for a device or a disk, so call it off the main thread.
pub fn run(app: &tauri::AppHandle, origin: crate::dispatch::Origin, request: crate::dispatch::Request) -> Result<Value, &'static str> {
    use crate::dispatch::Request;
    use tauri::Manager;
    let mailbox = app.try_state::<Shared>().map(|state| state.inner().clone()).ok_or("unsupported")?;
    let peer = || origin.peer().map(str::to_owned).ok_or("notPermitted");
    match request {
        Request::MailboxPut { id, text } => mailbox.put(&peer()?, &id, &text),
        Request::MailboxPutSecret { id, text } => {
            let text = Zeroizing::new(text);
            mailbox.put_secret(&peer()?, &id, &text)
        }
        Request::MailboxPollSecrets => Ok(mailbox.outbox_secrets(&peer()?)),
        Request::MailboxBegin { id, name, size } => mailbox.begin(&peer()?, &id, &name, size),
        Request::MailboxWrite { upload_id, offset, data } => mailbox.write(&peer()?, &upload_id, offset, &data),
        Request::MailboxFinish { upload_id } => mailbox.finish(&peer()?, &upload_id),
        Request::MailboxAbort { upload_id } => mailbox.abort(&peer()?, &upload_id),
        Request::MailboxPoll => Ok(mailbox.outbox(&peer()?)),
        Request::MailboxRead { id, offset } => mailbox.read(&peer()?, &id, offset),
        Request::MailboxAck { ids } => mailbox.ack(&peer()?, &ids),
        Request::MailboxList { party } => serde_json::to_value(mailbox.conversation(&party_of(party)?)).map_err(crate::journal::because("workerUnavailable")),
        Request::MailboxSummary => serde_json::to_value(mailbox.summary()).map_err(crate::journal::because("workerUnavailable")),
        Request::MailboxCheck { party } => match party_of(party)? {
            Party::Device(id) => mailbox.poll(&id).map(|()| Value::Null).or_else(|code| if code == "notPermitted" { Ok(Value::Null) } else { Err(code) }),
            Party::Peer(_) => Ok(Value::Null),
        },
        Request::MailboxSendText { party, text, secret } => {
            let text = Zeroizing::new(text);
            let party = party_of(party)?;
            if secret { mailbox.send_secret(&party, &text) } else { mailbox.send_text(&party, &text) }.map(|()| Value::Null)
        }
        Request::MailboxCopySecret { party, id } => {
            // The dispatcher allows it to the person here only. This says so again where the text leaves memory.
            if !matches!(origin, crate::dispatch::Origin::Local) {
                return Err("localOnly");
            }
            let text = mailbox.copy_secret(&party_of(party)?, &id)?;
            crate::clipboard::write_concealed(&text).map(|()| Value::Null)
        }
        Request::MailboxSendPaths { party, paths } => mailbox.send_paths(&party_of(party)?, &paths).map(|()| Value::Null),
        Request::MailboxPaste { party } => {
            let party = party_of(party)?;
            let clipboard = app.state::<crate::platform::System>().clipboard.clone();
            mailbox.paste(&party, &*clipboard, chrono::Local::now().naive_local())
        }
        Request::MailboxCancel { party, id } => mailbox.cancel(&party_of(party)?, &id).map(|()| Value::Null),
        Request::MailboxRetry { party, id } => mailbox.retry(&party_of(party)?, &id).map(|()| Value::Null),
        Request::MailboxRemove { party, id } => mailbox.remove(&party_of(party)?, &id).map(|()| Value::Null),
        Request::MailboxClear { party } => {
            mailbox.clear(&party_of(party)?);
            Ok(Value::Null)
        }
        Request::MailboxMarkRead { party } => {
            let party = party_of(party)?;
            mailbox.mark_read(&party);
            // The person here opened the conversation, so the bell no longer needs to point to it.
            if matches!(origin, crate::dispatch::Origin::Local) {
                crate::inbox::dismiss_route(app, &party.route(), None);
            }
            Ok(Value::Null)
        }
        Request::MailboxReveal { party, id } => crate::platform::documents().reveal(&mailbox.file_of(&party_of(party)?, &id)?).map(|()| Value::Null),
        Request::MailboxOpen { party, id } => crate::platform::documents().open(&mailbox.file_of(&party_of(party)?, &id)?).map(|()| Value::Null),
        Request::MailboxSetFolder { folder } => mailbox.set_folder(folder).map(|()| Value::Null),
        _ => Err("badRequest"),
    }
}


/// The app as the mailbox sees it.
pub struct AppHost(pub tauri::AppHandle);

/// The event that tells the webview a conversation changed.
pub const CHANGED_EVENT: &str = "mailbox-changed";

impl Host for AppHost {
    fn call(&self, device: &str, request: &Value) -> Result<Value, &'static str> {
        use tauri::Manager;
        self.0.state::<service::Service>().forward(device, request)
    }

    fn send_file(&self, device: &str, item: &str, name: &str, local: PathBuf, finish: Finish) -> Option<u64> {
        use tauri::Manager;
        let transfers = self.0.try_state::<transfers::Transfers>()?;
        Some(transfers.queue_mailbox_send(device, item, name, local, finish))
    }

    fn fetch_file(&self, device: &str, item: &str, name: &str, size: u64, part: PathBuf, finish: Finish) -> Option<u64> {
        use tauri::Manager;
        let transfers = self.0.try_state::<transfers::Transfers>()?;
        Some(transfers.queue_mailbox_fetch(device, item, name, size, part, finish))
    }

    fn stop_job(&self, job: u64) {
        use tauri::Manager;
        if let Some(transfers) = self.0.try_state::<transfers::Transfers>() {
            transfers.stop(job);
        }
    }

    fn job(&self, job: u64) -> Option<(u64, u64, JobState)> {
        use tauri::Manager;
        self.0.try_state::<transfers::Transfers>()?.progress_of(job)
    }

    fn changed(&self, party: &Party) {
        use tauri::Emitter;
        let _ = self.0.emit_to("main", CHANGED_EVENT, party);
    }

    fn arrived(&self, party: &Party, item: &Item) {
        let device = self.name_of(party).unwrap_or_default();
        let mut params = std::collections::BTreeMap::new();
        params.insert("device".to_owned(), device);
        let key = match (&item.text, &item.name) {
            // A secret says only that it came, never what it holds.
            _ if item.secret => "mailboxSecret",
            (Some(text), _) => {
                params.insert("item".to_owned(), crate::inbox::preview(text));
                "mailboxText"
            }
            (None, name) => {
                params.insert("item".to_owned(), name.clone().unwrap_or_default());
                "mailboxFile"
            }
        };
        params.insert("detail".to_owned(), if item.secret { "mailboxSecretOpen" } else { "mailboxOpen" }.to_owned());
        params.insert(crate::inbox::ITEM_PARAM.to_owned(), item.id.clone());
        crate::inbox::record(
            &self.0,
            crate::inbox::NewEntry { kind: crate::inbox::Kind::Message, key: key.to_owned(), params, route: Some(party.route()), live: false },
            crate::inbox::Alert::Yes,
            crate::inbox::Repeat::Replace,
        );
    }

    fn online(&self, party: &Party) -> Option<bool> {
        use tauri::Manager;
        let Party::Device(id) = party else { return None };
        let service = self.0.try_state::<service::Service>()?;
        service.remote_devices().into_iter().find(|device| device.id == *id)?.online
    }

    fn failed(&self, party: &Party, item: &Item) {
        let device = self.name_of(party).unwrap_or_default();
        let mut params = std::collections::BTreeMap::new();
        params.insert("device".to_owned(), device.clone());
        params.insert("name".to_owned(), device);
        if !item.secret {
            params.insert("item".to_owned(), crate::inbox::preview(item.text.as_deref().or(item.name.as_deref()).unwrap_or_default()));
        }
        if let Some(reason) = &item.error {
            params.insert("detail".to_owned(), reason.clone());
        }
        params.insert(crate::inbox::ITEM_PARAM.to_owned(), item.id.clone());
        crate::inbox::record(
            &self.0,
            crate::inbox::NewEntry {
                kind: crate::inbox::Kind::Error,
                key: if item.secret { "mailboxSecretSendFailed" } else { "mailboxSendFailed" }.to_owned(),
                params,
                route: Some(party.route()),
                live: false,
            },
            crate::inbox::Alert::No,
            crate::inbox::Repeat::Replace,
        );
    }

    fn removed(&self, party: &Party, id: Option<&str>) {
        crate::inbox::dismiss_item(&self.0, &party.route(), id);
    }

    fn name_of(&self, party: &Party) -> Option<String> {
        use tauri::Manager;
        let service = self.0.try_state::<service::Service>()?;
        match party {
            Party::Device(id) => service.device(id).map(|device| device.name),
            Party::Peer(id) => service.peer_name(id),
        }
    }

    fn allowed(&self, party: &Party) -> bool {
        use tauri::Manager;
        let Some(service) = self.0.try_state::<service::Service>() else { return false };
        match party {
            Party::Device(id) => service.device(id).is_some(),
            Party::Peer(id) => service.peer_may_use_mailbox(id),
        }
    }
}

/// Removes the conversation of a device that is gone.
pub fn forget(app: &tauri::AppHandle, party: &Party) {
    use tauri::Manager;
    if let Some(mailbox) = app.try_state::<Shared>() {
        mailbox.forget(party);
    }
}

/// Asks every device that this one controls for its outbox, once a minute, for as long as the app lives.
pub fn start(app: &tauri::AppHandle) {
    let handle = app.clone();
    let _ = std::thread::Builder::new().name("mailbox-poll".into()).spawn(move || loop {
        use tauri::Manager;
        let Some(mailbox) = handle.try_state::<Shared>().map(|state| state.inner().clone()) else { return };
        let at = now();
        mailbox.expire(at);
        mailbox.trim_all(at);
        if let Some(service) = handle.try_state::<service::Service>() {
            for device in service.remote_devices() {
                // A device that was not reached lately is skipped, so a poll never waits on it.
                if device.online == Some(false) {
                    continue;
                }
                let _ = mailbox.poll(&device.id);
            }
        }
        std::thread::sleep(POLL_EVERY);
    });
}

