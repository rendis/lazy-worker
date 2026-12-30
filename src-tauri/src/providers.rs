//! AI providers on this Mac: provider servers, their keys, their gateways, and the launches that use them.
//!
//! A provider key never leaves the app. It is in the Keychain, the gateway reads it to put it in the
//! requests it sends, and no request answers it. Every client, on this Mac included, reaches the
//! provider through a gateway on `127.0.0.1` with a token of its own launch.
//!
//! A paired device with Control uses a server here over SSH (`serve_stream`), and a launch here may
//! use a server of a paired device (`launch_device`). See `relay` and `remote::stream`.
//!
//! A launch here may also leave through the Pass-through of a paired device (`launch_pass_through`):
//! its own proxy listener and proxy key, handed over and ended like a token. See `pass_through`.
//!
//! A server that is off is used by nobody: no launch here, no stream of another device, and no model
//! list. Its power button is the one switch.
//!
//! Every launch may also give its line to copy instead of opening it (`Delivery::Copy`): the person
//! runs it in any terminal, and its token lives until revoked, idle for `sessions::COPY_IDLE`, its
//! route ends, or the app quits. Only the pasteboard gets the full line, marked concealed.
//!
//! A launch whose process runs is written down without its key (`launches`), so after a restart of
//! Lazy Worker the keyless listener of a desktop app comes back on its port (`restore`), and a launch
//! that cannot come back is listed for its card (`lost`).

pub(crate) mod gateway;
mod keys;
pub mod launch;
pub mod launches;
mod pass_through;
mod relay;
mod sessions;
mod settings;
mod templates;
pub mod tls_check;
mod upstream;

pub use gateway::LogEntry;
pub use keys::{check_key, KeyStore};
#[cfg(test)]
pub use keys::MemoryKeys;
pub use relay::{DeviceStream, DeviceStreams, StreamEnd, StreamTarget};
pub use sessions::{Copied, Scope};
pub use settings::{check_model, is_slug, sanitize, KeyHeader, ProviderServer, PublicServer, SharedServer, FIRST_PORT, MAX_SERVERS};
pub use templates::{find as template, TEMPLATES};
pub use upstream::{client as upstream_client, install_crypto, target as upstream_target, TestResult};

/// A saved server of the tests, for tests outside this module.
#[cfg(test)]
pub fn sample_server() -> ProviderServer {
    settings::tests::sample()
}

use gateway::{Config, Gateway, Log, Upstreams};
use launch::{Client, Handoff};
use serde::Serialize;
use crate::platform::{self, ProcessId, Processes};
use sessions::{new_token, random_hex, Route, Session, Sessions};
pub use keys::Secret;
use std::{
    collections::HashMap,
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
    thread,
    time::{Duration, Instant},
};

/// What the panel shows of one provider server's gateway.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub id: String,
    pub on: bool,
    pub port: Option<u16>,
    /// Launches that hold a token for this server.
    pub sessions: usize,
    pub error: Option<&'static str>,
    /// How long its gateway has been on, in whole seconds, while it is on.
    pub elapsed_seconds: Option<u64>,
}

/// The model names of one server, for each side, as its provider listed them with the key of this Mac.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelList {
    pub anthropic: Vec<String>,
    pub responses: Vec<String>,
}

/// The bytes of model names one side of a `ModelList` may hold, so the answer fits in one line to another device.
const MODEL_LIST_BYTES: usize = 384 * 1024;

/// The first names of `names` that fit in `MODEL_LIST_BYTES`.
fn bounded(names: Vec<String>) -> Vec<String> {
    let mut used = 0;
    names
        .into_iter()
        .take_while(|name| {
            used += name.len() + 3;
            used <= MODEL_LIST_BYTES
        })
        .collect()
}

/// Opens the hand-off in a terminal under a title. Tests give their own.
pub type Opener = dyn Fn(&str, &platform::Run) -> Result<(), &'static str> + Send + Sync;

/// Opens a desktop app and finds its process by bundle id. Tests give their own.
pub trait Desktop: Send + Sync {
    /// The process of the app with this bundle id, while one runs.
    fn pid(&self, bundle: &str) -> Option<i32>;
    fn open(&self, launch: &platform::AppLaunch) -> Result<(), &'static str>;
    /// Asks the app with this bundle id and process to quit, as its Quit menu does.
    fn quit(&self, bundle: &str, pid: i32) -> Result<(), &'static str>;
}

/// The client and the saved route of a launch that opens, for the record that outlives a restart.
#[derive(Clone, Debug)]
pub struct Owner {
    pub client: String,
    pub route: crate::proxy::Route,
}

/// What a launch does with its plan: opens it in Terminal, gives its line to copy with a token that
/// lives without a process, or shows its line with no token and no listener.
pub enum Delivery<'a> {
    Open(&'a Opener, Option<Owner>),
    Copy(Copied),
    Preview,
}

/// What the line of a copied token or a preview shows in place of its token.
pub const MASK: &str = "•••";
/// The token of a preview, which `MASK` replaces.
const PREVIEW_TOKEN: &str = "lw_preview";
/// The Keychain account where an earlier test build kept a Claude sign-in (`warm_up` removes it).
const OLD_CLAUDE_SIGN_IN: &str = "claude-plan";

/// A line of a launch, for any terminal. `shown` never holds a token. `secret` is the full line of a
/// copy, for the pasteboard only.
#[derive(Debug)]
pub struct Line {
    pub shown: String,
    pub secret: Option<Secret>,
    /// The id of the copied session, for Revoke.
    pub session: Option<String>,
}

impl Line {
    fn copied(plan: &launch::Plan, token: &str, session: &str) -> Result<Self, &'static str> {
        let full = launch::shell_line(plan)?;
        Ok(Self { shown: full.replace(token, MASK), secret: Some(Secret::new(full.into_bytes())), session: Some(session.to_owned()) })
    }

    /// A plan built with `PREVIEW_TOKEN` and port 0, which a launch gives its own port in place of.
    fn preview(plan: &launch::Plan) -> Result<Self, &'static str> {
        let shown = launch::shell_line(plan)?.replace(PREVIEW_TOKEN, MASK).replace("127.0.0.1:0", "127.0.0.1:<port>");
        Ok(Self { shown, secret: None, session: None })
    }
}

/// A copied session as the panel lists it.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CopyView {
    pub id: String,
    pub app: String,
    pub at: u64,
    /// The line with its key masked.
    pub line: String,
}

/// How long a desktop app has to show its process after `open`, and how often it is looked for.
const APP_START_TIMEOUT: Duration = Duration::from_secs(60);
const APP_POLL: Duration = Duration::from_millis(250);
/// How long Reopen waits for the app to quit before it says so.
const QUIT_WAIT: Duration = Duration::from_secs(20);

/// A launch from before a restart whose process runs, but that could not come back.
#[derive(Clone, Debug)]
struct Lost {
    entry: launches::Remembered,
    reason: &'static str,
}

/// A client whose launch from before a restart lost its way out, as its card shows it.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LostLaunch {
    pub client: String,
    pub reason: &'static str,
    /// True for a desktop app, which only Reopen can move to a new port.
    pub reopen: bool,
}

struct Inner {
    keys: Box<dyn KeyStore>,
    sessions: Arc<Sessions>,
    log: Arc<Log>,
    /// The gateways on their saved ports, by server id.
    saved: Mutex<HashMap<String, Gateway>>,
    /// The gateways that live for one launch, by launch id.
    own: Mutex<HashMap<String, Gateway>>,
    /// The Pass-through listeners that live for one launch, by launch id.
    relays: Mutex<HashMap<String, pass_through::Relay>>,
    /// The launches whose process runs, also in the config folder.
    launches: launches::Store,
    /// The launches from before a restart that could not come back, while their process runs.
    lost: Mutex<Vec<Lost>>,
    errors: Mutex<HashMap<String, &'static str>>,
    /// True once this launch read the saved keys (`warm_up`).
    warmed: AtomicBool,
    /// The model lists that a paired device asked for, by server id, for this session.
    model_lists: Mutex<HashMap<String, ModelList>>,
    /// The checks of whether the network of a device inspects encrypted traffic, for this session.
    tls_checks: tls_check::Checks,
    /// The HTTP clients of the streams that paired devices send here.
    device_upstreams: Upstreams,
    handoff: PathBuf,
    /// The program the `.command` script starts for the hand-off.
    program: PathBuf,
    scripts: PathBuf,
    /// Which processes run: the clients of the launches, and the one that takes a hand-off.
    processes: Arc<dyn Processes>,
}

#[derive(Clone)]
pub struct Providers(Arc<Inner>);

/// A way out through another device (`Providers::open_route`).
pub struct EngineRoute {
    /// `user:key@host:port` for `upstream::client`. It holds a key, so it is never logged or shown.
    proxy: String,
    _relay: pass_through::Relay,
}

impl EngineRoute {
    pub fn proxy(&self) -> &str {
        &self.proxy
    }

    /// True when the relay failed to reach the paired device/hub or the exit refused the stream.
    pub fn failed(&self) -> bool {
        self._relay.route_failed()
    }
}

/// The handoff sockets live in a private folder of the user's temp folder, or in the short private one when that
/// path is too long for a socket.
fn handoff_directory() -> PathBuf {
    let preferred = std::env::temp_dir().join("lw-launch");
    // A launch id is 16 characters, and its socket `<launch>.sock`.
    if crate::platform::channel_path(&preferred, &format!("{}.sock", "0".repeat(16))).is_ok() {
        preferred
    } else {
        crate::platform::short_private_dir("lw-launch")
    }
}

fn config(server: &ProviderServer, key: Option<keys::Secret>) -> Config {
    Config {
        server: server.id.clone(),
        anthropic_url: server.anthropic_url.clone(),
        responses_url: server.responses_url.clone(),
        key_header: server.key_header,
        headers: server
            .extra_headers
            .iter()
            .map(|header| (header.name.clone(), header.value.clone()))
            .collect(),
        key,
    }
}

impl Providers {
    pub fn new(keys: Box<dyn KeyStore>, launches: launches::Store, processes: Arc<dyn Processes>) -> Self {
        let program = crate::platform::own_program().unwrap_or_default();
        let providers = Self::with(keys, handoff_directory(), program, std::env::temp_dir().join("lazy-worker"), launches, processes);
        let watched = Arc::downgrade(&providers.0);
        thread::spawn(move || watch(watched));
        providers
    }

    fn with(
        keys: Box<dyn KeyStore>,
        handoff: PathBuf,
        program: PathBuf,
        scripts: PathBuf,
        launches: launches::Store,
        processes: Arc<dyn Processes>,
    ) -> Self {
        Self(Arc::new(Inner {
            keys,
            sessions: Arc::default(),
            log: Arc::default(),
            saved: Mutex::default(),
            own: Mutex::default(),
            relays: Mutex::default(),
            launches,
            lost: Mutex::default(),
            errors: Mutex::default(),
            warmed: AtomicBool::new(false),
            model_lists: Mutex::default(),
            tls_checks: tls_check::Checks::default(),
            device_upstreams: Upstreams::default(),
            handoff,
            program,
            scripts,
            processes,
        }))
    }

    /// The keys live in the secret store of the system. `launches` keeps the launches that run, for the next start of
    /// the app.
    pub fn system(secrets: Arc<dyn crate::platform::SecretStore>, launches: launches::Store, processes: Arc<dyn Processes>) -> Self {
        Self::new(Box::new(keys::Stored(secrets)), launches, processes)
    }

    /// The key of a server, for the engines of Meetings, which send their own requests through `upstream::client`.
    pub fn key(&self, id: &str) -> Option<keys::Secret> {
        self.0.keys.get(id).ok().flatten()
    }

    /// A way out through the Pass-through of the paired device `device`, for one HTTP client of this Mac (the
    /// engine of Meetings, `Output::Device`). A listener on `127.0.0.1` takes connections with a key that only this
    /// route has, and relays each over a stream of `streams`. It ends when the route drops.
    pub fn open_route(&self, device: &str, streams: Arc<dyn DeviceStreams>) -> Result<EngineRoute, &'static str> {
        let token = new_token();
        let relay = pass_through::Relay::start(device, pass_through::Admission::Key(token.clone()), streams)?;
        Ok(EngineRoute { proxy: format!("{}:{token}@127.0.0.1:{}", pass_through::USER, relay.port()), _relay: relay })
    }

    fn set_error(&self, id: &str, error: Option<&'static str>) {
        if let Ok(mut errors) = self.0.errors.lock() {
            match error {
                Some(error) => errors.insert(id.to_owned(), error),
                None => errors.remove(id),
            };
        }
    }

    /// How long the gateway of a server has been on, while it is on.
    pub fn elapsed_seconds(&self, id: &str) -> Option<u64> {
        let saved = self.0.saved.lock().ok()?;
        saved.get(id).filter(|gateway| gateway.is_running()).map(Gateway::elapsed_seconds)
    }

    pub fn is_on(&self, id: &str) -> bool {
        self.0
            .saved
            .lock()
            .is_ok_and(|saved| saved.get(id).is_some_and(Gateway::is_running))
    }

    /// A stream of another device reaches a server only while its gateway is on here.
    pub fn check_stream(&self, id: &str) -> Result<(), &'static str> {
        self.is_on(id).then_some(()).ok_or("providerOff")
    }

    /// Reads each saved key once and drops it at once, so a Keychain prompt shows now, while the
    /// person is at this Mac, and not later when another device turns a server on. It runs once per
    /// launch and answers nothing: a key that cannot be read leaves `providerKeyFailed` in its status.
    pub fn warm_up(&self, servers: &[ProviderServer]) {
        if self.0.warmed.swap(true, Ordering::AcqRel) {
            return;
        }
        // An earlier test build kept a Claude sign-in under this account. It is no longer used, so it
        // goes once here and no secret stays behind. Its value is never read.
        let _ = self.0.keys.delete(OLD_CLAUDE_SIGN_IN);
        for id in servers.iter().map(|server| server.id.as_str()) {
            match self.0.keys.get(id) {
                // The key is wiped when it drops here.
                Ok(key) => drop(key),
                Err(error) => {
                    if let Ok(mut errors) = self.0.errors.lock() {
                        errors.entry(id.to_owned()).or_insert(error);
                    }
                }
            }
        }
    }

    /// The models of a server as its provider lists them with the key of this Mac, names only. A list
    /// is kept for the session. A server that is off lists nothing.
    pub fn list_models(&self, server: &ProviderServer) -> Result<ModelList, &'static str> {
        self.check_stream(&server.id)?;
        if let Some(list) = self.0.model_lists.lock().ok().and_then(|lists| lists.get(&server.id).cloned()) {
            return Ok(list);
        }
        let result = self.test(server, Some(server), None)?;
        if !result.ok {
            return Err(result.error.unwrap_or("providerNoList"));
        }
        let list = ModelList { anthropic: bounded(result.anthropic_models), responses: bounded(result.responses_models) };
        if let Ok(mut lists) = self.0.model_lists.lock() {
            lists.insert(server.id.clone(), list.clone());
        }
        Ok(list)
    }

    /// A changed server or key may list other models.
    fn forget_model_lists(&self) {
        if let Ok(mut lists) = self.0.model_lists.lock() {
            lists.clear();
        }
    }

    pub fn statuses(&self, servers: &[ProviderServer]) -> Vec<Status> {
        let saved = self.0.saved.lock().ok();
        let errors = self.0.errors.lock().ok();
        servers
            .iter()
            .map(|server| {
                let gateway = saved.as_ref().and_then(|saved| saved.get(&server.id)).filter(|gateway| gateway.is_running());
                Status {
                    id: server.id.clone(),
                    on: gateway.is_some(),
                    port: gateway.map(Gateway::port),
                    sessions: self.0.sessions.count(&server.id),
                    error: errors.as_ref().and_then(|errors| errors.get(&server.id).copied()),
                    elapsed_seconds: gateway.map(Gateway::elapsed_seconds),
                }
            })
            .collect()
    }

    /// The fields that another device may read. `hasKey` comes from the Keychain without reading the key.
    pub fn public(&self, servers: &[ProviderServer]) -> Vec<PublicServer> {
        servers
            .iter()
            .map(|server| PublicServer {
                id: server.id.clone(),
                name: server.name.clone(),
                template: server.template.clone(),
                icon: server.icon.clone(),
                port: server.port,
                on: self.is_on(&server.id),
                has_key: self.has_key(&server.id).unwrap_or(false),
                elapsed_seconds: self.elapsed_seconds(&server.id),
            })
            .collect()
    }

    /// Every server of `servers` as a paired device reads it. Only a device with `control`, which may
    /// use them, reads their model names.
    pub fn shared(&self, servers: &[ProviderServer], control: bool) -> Vec<SharedServer> {
        servers
            .iter()
            .map(|server| SharedServer {
                id: server.id.clone(),
                name: server.name.clone(),
                template: server.template.clone(),
                icon: server.icon.clone(),
                on: self.is_on(&server.id),
                has_key: self.has_key(&server.id).unwrap_or(false),
                anthropic: server.anthropic_url.is_some(),
                responses: server.responses_url.is_some(),
                models: control.then(|| server.models.clone()),
            })
            .collect()
    }

    /// Serves one request that the paired device `peer` streamed here over SSH, with the key of this
    /// Mac, by the rules of every gateway. The app socket checked the device and its grant. It
    /// waits for the end of the answer.
    pub fn serve_stream(&self, server: &ProviderServer, peer: &str, stream: crate::platform::Duplex) {
        let config = config(server, self.key(&server.id));
        gateway::serve_device(stream, &config, peer, &self.0.device_upstreams, &self.0.log);
    }

    /// Starts the gateway of a server on its saved port. A port it cannot bind is reported, and
    /// nothing else happens.
    pub fn start(&self, server: &ProviderServer) -> Result<(), &'static str> {
        let mut saved = self.0.saved.lock().map_err(crate::journal::because("workerUnavailable"))?;
        if saved.get(&server.id).is_some_and(Gateway::is_running) {
            return Ok(());
        }
        saved.remove(&server.id);
        match Gateway::start(server.port, config(server, self.key(&server.id)), self.0.sessions.clone(), self.0.log.clone()) {
            Ok(gateway) => {
                saved.insert(server.id.clone(), gateway);
                drop(saved);
                self.set_error(&server.id, None);
                Ok(())
            }
            Err(error) => {
                drop(saved);
                self.set_error(&server.id, Some(error));
                Err(error)
            }
        }
    }

    /// Stops the gateway of a server and ends the launches that used it.
    pub fn stop(&self, id: &str) {
        let gateway = self.0.saved.lock().ok().and_then(|mut saved| saved.remove(id));
        self.set_error(id, None);
        let ended = self.0.sessions.revoke(|session| session.server == id && session.route == Route::Saved);
        self.cleanup(ended);
        drop(gateway);
    }

    /// Applies saved servers to the running gateways: new addresses and headers at once, a new port
    /// with a restart, and a removed server stops.
    pub fn apply(&self, servers: &[ProviderServer]) {
        self.forget_model_lists();
        let running: Vec<(String, u16)> = self
            .0
            .saved
            .lock()
            .map(|saved| saved.iter().map(|(id, gateway)| (id.clone(), gateway.port())).collect())
            .unwrap_or_default();
        for (id, port) in running {
            match servers.iter().find(|server| server.id == id) {
                None => self.stop(&id),
                Some(server) if server.port != port => {
                    self.stop(&id);
                    let _ = self.start(server);
                }
                Some(server) => {
                    if let Ok(saved) = self.0.saved.lock() {
                        if let Some(gateway) = saved.get(&id) {
                            gateway.set_config(config(server, self.key(&id)));
                        }
                    }
                }
            }
        }
        self.reconfigure_own(servers);
    }

    fn reconfigure_own(&self, servers: &[ProviderServer]) {
        if let Ok(own) = self.0.own.lock() {
            for gateway in own.values() {
                if let Some(server) = servers.iter().find(|server| server.id == gateway.server()) {
                    gateway.set_config(config(server, self.key(&server.id)));
                }
            }
        }
    }

    /// Quick start: the gateways of the servers marked for it.
    pub fn start_quick(&self, servers: &[ProviderServer]) {
        for server in servers.iter().filter(|server| server.quick_start) {
            let _ = self.start(server);
        }
    }

    /// On app exit: every token ends and every gateway stops.
    /// Ends everything when the app quits. The launches whose process runs stay written down, so the
    /// next start can bring them back.
    pub fn stop_all(&self) {
        let ended = self.0.sessions.revoke(|_| true);
        self.end(ended, false);
        if let Ok(mut saved) = self.0.saved.lock() {
            saved.clear();
        }
        if let Ok(mut own) = self.0.own.lock() {
            own.clear();
        }
        if let Ok(mut relays) = self.0.relays.lock() {
            relays.clear();
        }
    }

    pub fn set_key(&self, id: &str, key: &str) -> Result<(), &'static str> {
        self.0.keys.set(id, key)?;
        self.refresh_key(id);
        Ok(())
    }

    pub fn has_key(&self, id: &str) -> Result<bool, &'static str> {
        self.0.keys.has(id)
    }

    pub fn delete_key(&self, id: &str) -> Result<(), &'static str> {
        self.0.keys.delete(id)?;
        self.refresh_key(id);
        Ok(())
    }

    fn refresh_key(&self, id: &str) {
        self.forget_model_lists();
        if let Ok(saved) = self.0.saved.lock() {
            if let Some(gateway) = saved.get(id) {
                gateway.set_key(self.key(id));
            }
        }
        if let Ok(own) = self.0.own.lock() {
            for gateway in own.values().filter(|gateway| gateway.server() == id) {
                gateway.set_key(self.key(id));
            }
        }
    }

    /// A deleted server takes its gateway, its launches, its log, and its key with it.
    pub fn delete_server(&self, id: &str) -> Result<(), &'static str> {
        self.stop(id);
        self.forget_model_lists();
        let ended = self.0.sessions.revoke(|session| session.server == id);
        self.cleanup(ended);
        self.0.log.clear(id);
        self.0.keys.delete(id)
    }

    /// Tests a draft. A key typed in the form goes to the draft's addresses. Without one, the saved key
    /// goes only to the saved addresses, so a draft cannot send a stored key somewhere new.
    pub fn test(&self, draft: &ProviderServer, saved: Option<&ProviderServer>, key: Option<&str>) -> Result<TestResult, &'static str> {
        let (server, key) = match key.map(str::trim).filter(|key| !key.is_empty()) {
            Some(key) => {
                check_key(key)?;
                (draft, Some(keys::Secret::new(key.as_bytes().to_vec())))
            }
            None => match saved {
                Some(saved) => (saved, self.key(&saved.id)),
                None => (draft, None),
            },
        };
        let fallback = template(&server.template).map_or(&[][..], |template| template.model_list);
        let headers: Vec<(String, String)> = server
            .extra_headers
            .iter()
            .map(|header| (header.name.clone(), header.value.clone()))
            .collect();
        let probe = upstream::Probe {
            anthropic_url: server.anthropic_url.as_deref(),
            responses_url: server.responses_url.as_deref(),
            key_header: server.key_header,
            headers: &headers,
        };
        // The blocking client keeps its own runtime, which must not live on an async worker.
        thread::scope(|scope| scope.spawn(|| upstream::test(&probe, key.as_ref(), fallback)).join())
            .map_err(|_| "providerTestFailed")
    }

    pub fn log(&self) -> Vec<LogEntry> {
        self.0.log.list()
    }

    /// Ends what the sessions held: a gateway of their own and the script that started them. They are
    /// forgotten too, for none of them comes back.
    fn cleanup(&self, ended: Vec<Session>) {
        self.end(ended, true);
    }

    fn end(&self, ended: Vec<Session>, forget: bool) {
        for session in ended {
            if forget {
                self.0.launches.remove(&session.launch);
            }
            if session.route == Route::Own {
                let gateway = self.0.own.lock().ok().and_then(|mut own| own.remove(&session.launch));
                drop(gateway);
                let relay = self.0.relays.lock().ok().and_then(|mut relays| relays.remove(&session.launch));
                drop(relay);
            }
            let _ = std::fs::remove_file(self.script_path(&session.launch));
            let _ = std::fs::remove_file(self.0.handoff.join(format!("{}.sock", session.launch)));
        }
    }

    fn script_path(&self, launch: &str) -> PathBuf {
        self.0.scripts.join(format!("provider-{launch}.command"))
    }

    pub fn tick(&self) {
        let processes = &*self.0.processes;
        let ended = self.0.sessions.sweep(|pid| u32::try_from(pid).is_ok_and(|pid| processes.exists(ProcessId(pid))));
        self.cleanup(ended);
        // A lost launch whose process exited is forgotten.
        let gone: Vec<Lost> = match self.0.lost.lock() {
            Ok(mut lost) => {
                let (gone, kept) = std::mem::take(&mut *lost).into_iter().partition(|lost| !launches::alive(processes, &lost.entry));
                *lost = kept;
                gone
            }
            Err(_) => Vec::new(),
        };
        for lost in gone {
            self.0.launches.remove(&lost.entry.launch);
        }
    }

    /// Brings back the launches of `remembered` after a restart of the app. A launch whose process is
    /// gone is forgotten. The keyless listener of a desktop app comes back on its port, for the same
    /// saved route, with the streams that `place` gives for it as a new launch gets them, so the device
    /// checks Control and its share on each connection as before. One whose route changed or is gone,
    /// or whose port stays taken for `wait`, is lost, and so is every keyed launch: its key lived in
    /// memory only. A lost launch is listed until its process exits.
    pub fn restore(
        &self,
        remembered: Vec<launches::Remembered>,
        apps: &[crate::proxy::ProxyApp],
        place: impl Fn(&crate::proxy::Route) -> Result<(String, Arc<dyn DeviceStreams>), &'static str>,
        desktop: &dyn Desktop,
        wait: Duration,
    ) {
        for entry in remembered {
            let alive = launches::alive(&*self.0.processes, &entry)
                && match entry.listener {
                    // The app with that bundle id must be that process.
                    launches::Listener::Open { .. } => {
                        crate::proxy::desktop_bundle(&entry.client).and_then(|bundle| desktop.pid(bundle)) == Some(entry.pid)
                    }
                    launches::Listener::Keyed => true,
                };
            if !alive {
                self.0.launches.remove(&entry.launch);
                continue;
            }
            let outcome = match entry.listener {
                launches::Listener::Keyed => Err("restartKeyEnded"),
                launches::Listener::Open { port } => self.bring_back(&entry, port, apps, &place, wait),
            };
            if let Err(reason) = outcome {
                if let Ok(mut lost) = self.0.lost.lock() {
                    lost.push(Lost { entry, reason });
                }
            }
        }
    }

    fn bring_back(
        &self,
        entry: &launches::Remembered,
        port: u16,
        apps: &[crate::proxy::ProxyApp],
        place: &impl Fn(&crate::proxy::Route) -> Result<(String, Arc<dyn DeviceStreams>), &'static str>,
        wait: Duration,
    ) -> Result<(), &'static str> {
        // The route comes from the saved client, never from the file: a client that moved stays where it is.
        let app = apps
            .iter()
            .find(|app| app.id == entry.client && app.route == entry.route)
            .filter(|app| matches!(app.route, crate::proxy::Route::DevicePlan { .. } | crate::proxy::Route::HubPassThrough { .. }))
            .ok_or("restartRouteChanged")?;
        let (device, streams) = place(&app.route)?;
        let relay = pass_through::Relay::start_on(port, wait, &device, pass_through::Admission::Open { client: app.name.clone() }, streams)?;
        self.0.relays.lock().map_err(crate::journal::because("workerUnavailable"))?.insert(entry.launch.clone(), relay);
        self.0.sessions.add(Session {
            launch: entry.launch.clone(),
            server: format!("{device}:pass-through-app"),
            token: new_token(),
            route: Route::Own,
            proxy: None,
            pid: Some(entry.pid),
            created: Instant::now(),
            copy: None,
        });
        Ok(())
    }

    /// Whether the client `client` runs from a launch of its saved route, in this run or brought back after a restart.
    pub fn routed(&self, client: &str) -> bool {
        self.0.launches.runs(client, &*self.0.processes)
    }

    /// The clients whose launch from before a restart lost its way out, while their process runs.
    pub fn lost(&self) -> Vec<LostLaunch> {
        let Ok(lost) = self.0.lost.lock() else { return Vec::new() };
        lost.iter()
            .map(|lost| LostLaunch {
                client: lost.entry.client.clone(),
                reason: lost.reason,
                reopen: matches!(lost.entry.listener, launches::Listener::Open { .. }),
            })
            .collect()
    }

    /// Whether the client `client` runs from a launch through exactly `route`, the one it has saved now.
    pub fn routed_through(&self, client: &str, route: &crate::proxy::Route) -> bool {
        self.0.launches.runs_through(client, route, &*self.0.processes)
    }

    /// Whether the desktop client `client` was opened by Lazy Worker on its current saved `route` and that exact process still runs.
    pub fn managed(&self, client: &str, route: &crate::proxy::Route) -> bool {
        match route {
            crate::proxy::Route::Plan => self.0.launches.runs_direct(client, &*self.0.processes),
            crate::proxy::Route::DevicePlan { .. } | crate::proxy::Route::HubPassThrough { .. } => self.routed_through(client, route),
            _ => false,
        }
    }

    /// Remembers a direct desktop launch (`Route::Plan`) by its current process identity `(pid, started)`.
    pub fn remember_direct(&self, client: &str, pid: i32) {
        let Some(started) = launches::started(&*self.0.processes, pid) else { return };
        self.0.launches.set_direct(client, pid, started);
    }

    /// Watches briefly for a directly opened desktop app (`Route::Plan`) to appear and remembers its `(pid, started)`.
    /// Holds `permit` alive until the PID is claimed (or the timeout elapses) so an external-launch watcher never
    /// mistakes this launch for an external one.
    pub fn watch_direct_launch(&self, client: String, desktop: Arc<dyn Desktop>, permit: Option<Box<dyn Send>>) {
        let Some(bundle) = crate::proxy::desktop_bundle(&client) else { return };
        let weak = Arc::downgrade(&self.0);
        thread::spawn(move || {
            let _permit = permit;
            let deadline = Instant::now() + APP_START_TIMEOUT;
            while Instant::now() < deadline {
                if let Some(pid) = desktop.pid(bundle) {
                    let Some(inner) = weak.upgrade() else { return };
                    Providers(inner).remember_direct(&client, pid);
                    return;
                }
                thread::sleep(APP_POLL);
            }
        });
    }

    /// For Reopen, which the person clicked and confirmed: asks the desktop app `client` to quit, as its own Quit does,
    /// and waits until it did. The caller opens it again through its saved `route`. Two apps qualify. One whose launch
    /// from before a restart lost its listener quits only if its process is the one given that launch. One that runs
    /// without a launch through `route` (opened by hand, or before this route was chosen) quits too, because the
    /// confirmation was asked for it. One that runs through `route` already has nothing to reopen.
    pub fn quit_to_reopen(&self, client: &str, route: &crate::proxy::Route, desktop: &dyn Desktop) -> Result<(), &'static str> {
        let lost = self
            .0
            .lost
            .lock()
            .map_err(crate::journal::because("workerUnavailable"))?
            .iter()
            .find(|lost| lost.entry.client == client && matches!(lost.entry.listener, launches::Listener::Open { .. }))
            .cloned();
        let bundle = crate::proxy::desktop_bundle(client).ok_or_else(crate::journal::missing("proxyLaunchFailed"))?;
        let processes = &*self.0.processes;
        if let Some(lost) = lost {
            if launches::alive(processes, &lost.entry) && desktop.pid(bundle) == Some(lost.entry.pid) {
                desktop.quit(bundle, lost.entry.pid)?;
                let deadline = Instant::now() + QUIT_WAIT;
                while launches::alive(processes, &lost.entry) {
                    if Instant::now() >= deadline {
                        return Err("reopenQuitTimeout");
                    }
                    thread::sleep(APP_POLL);
                }
                if let Ok(mut all) = self.0.lost.lock() {
                    all.retain(|kept| kept.entry.launch != lost.entry.launch);
                }
                self.0.launches.remove(&lost.entry.launch);
                return Ok(());
            }
            // The lost pre-restart process already exited (or a different PID is running now): drop the stale record
            // and fall through so the current external process still gets cleanly quit.
            if let Ok(mut all) = self.0.lost.lock() {
                all.retain(|kept| kept.entry.launch != lost.entry.launch);
            }
            self.0.launches.remove(&lost.entry.launch);
        }
        if self.routed_through(client, route) {
            return Err("reopenNothing");
        }
        let Some(pid) = desktop.pid(bundle) else { return Ok(()) };
        desktop.quit(bundle, pid)?;
        let deadline = Instant::now() + QUIT_WAIT;
        while desktop.pid(bundle) == Some(pid) {
            if Instant::now() >= deadline {
                return Err("reopenQuitTimeout");
            }
            thread::sleep(APP_POLL);
        }
        Ok(())
    }

    /// Writes down a launch whose process took it, without its key.
    fn remember(&self, launch: &str, owner: &Owner, listener: launches::Listener, pid: i32) {
        let Some(started) = launches::started(&*self.0.processes, pid) else { return };
        self.0.launches.add(launches::Remembered {
            launch: launch.to_owned(),
            client: owner.client.clone(),
            route: owner.route.clone(),
            listener,
            pid,
            started,
        });
    }

    /// Opens a client with a provider through the gateway of its server. A server that is off opens
    /// nothing (`providerOff`): off means off for every client, on this Mac and on other devices.
    pub fn launch(
        &self,
        server: &ProviderServer,
        client: &Client,
        model: Option<&str>,
        proxy: Option<&str>,
        shell: &str,
        delivery: Delivery,
    ) -> Result<Option<Line>, &'static str> {
        if let Delivery::Preview = delivery {
            return Line::preview(&launch::plan(client, server, server.port, PREVIEW_TOKEN, model, proxy, shell)?).map(Some);
        }
        let port = self.saved_port(&server.id).ok_or("providerOff")?;
        self.start_session(random_hex(8), &server.id, Route::Saved, proxy, delivery, |token| {
            launch::plan(client, server, port, token, model, proxy, shell)
        })
    }

    /// Opens a client with a provider server of the paired device `device`. `server` stands for that
    /// server (`SharedServer::stand_in`). A gateway of this launch takes the client's requests with a
    /// token of its own and relays each over a stream of `streams`. It ends with the client.
    #[allow(clippy::too_many_arguments)]
    pub fn launch_device(
        &self,
        device: &str,
        server: &ProviderServer,
        client: &Client,
        model: Option<&str>,
        shell: &str,
        delivery: Delivery,
        streams: Arc<dyn DeviceStreams>,
    ) -> Result<Option<Line>, &'static str> {
        if let Delivery::Preview = delivery {
            return Line::preview(&launch::plan(client, server, 0, PREVIEW_TOKEN, model, None, shell)?).map(Some);
        }
        let launch = random_hex(8);
        // A name that no server of this Mac has, so a token of this launch opens no gateway of this Mac.
        let key = format!("{device}/{}", server.id);
        let relay = relay::Relay::new(device, &server.id, streams);
        let config = Config {
            server: key.clone(),
            anthropic_url: None,
            responses_url: None,
            key_header: settings::KeyHeader::Bearer,
            headers: Vec::new(),
            key: None,
        };
        let gateway = Gateway::start_relay(config, self.0.sessions.clone(), self.0.log.clone(), relay)?;
        let port = gateway.port();
        self.0.own.lock().map_err(crate::journal::because("workerUnavailable"))?.insert(launch.clone(), gateway);
        self.start_session(launch, &key, Route::Own, None, delivery, |token| launch::plan(client, server, port, token, model, None, shell))
    }

    /// Opens a client whose plan leaves through the Pass-through of the paired device `device`. A
    /// listener of this launch takes its connections with the proxy key of this launch only, and
    /// relays each over a stream of `streams`. It ends with the client.
    pub fn launch_pass_through(
        &self,
        device: &str,
        client: &Client,
        shell: &str,
        delivery: Delivery,
        streams: Arc<dyn DeviceStreams>,
    ) -> Result<Option<Line>, &'static str> {
        if let Delivery::Preview = delivery {
            return Line::preview(&launch::pass_through_plan(client, &pass_through::proxy_url(0, PREVIEW_TOKEN), shell)).map(Some);
        }
        let launch = random_hex(8);
        // A name that no provider server has, so the key of this launch opens no gateway.
        let key = format!("{device}:pass-through");
        let token = new_token();
        let relay = pass_through::Relay::start(device, pass_through::Admission::Key(token.clone()), streams)?;
        if let Delivery::Copy(copy) = &delivery {
            relay.track(copy.used.clone());
        }
        let port = relay.port();
        self.0.relays.lock().map_err(crate::journal::because("workerUnavailable"))?.insert(launch.clone(), relay);
        self.start_session_with(launch, &key, token, Route::Own, None, delivery, |token| {
            Ok(launch::pass_through_plan(client, &pass_through::proxy_url(port, token), shell))
        })
    }

    /// Whether the network of the paired device `device` inspects encrypted traffic, as the trust store
    /// of this Mac sees it through the Pass-through there. The check is kept for the session, and
    /// `again` runs it anew. It sends no request (`tls_check`).
    pub fn check_pass_through(
        &self,
        device: &str,
        again: bool,
        streams: Arc<dyn DeviceStreams>,
    ) -> Result<tls_check::PassThroughCheck, &'static str> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier = tls_check::system_verifier(provider.clone())?;
        self.0.tls_checks.get(device, again, || tls_check::check(device, streams, provider, verifier, tls_check::HOST_TIMEOUT))
    }

    /// The same check through the Pass-through that the hub `hub`, which controls this device, shares
    /// with it, over one stream on its link. Kept apart from the checks of devices this Mac controls.
    pub fn check_hub_pass_through(
        &self,
        hub: &str,
        again: bool,
        streams: Arc<dyn DeviceStreams>,
    ) -> Result<tls_check::PassThroughCheck, &'static str> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier = tls_check::system_verifier(provider.clone())?;
        self.0.tls_checks.get(&format!("hub:{hub}"), again, || tls_check::check(hub, streams, provider, verifier, tls_check::HOST_TIMEOUT))
    }

    /// Opens the desktop app of the built-in tool `id` (`name` in the log) through the Pass-through of
    /// the paired device `device`. Its Chromium network stack cannot send a key, so the listener of this
    /// launch takes connections without one and logs each. It lives while the app's process runs, so an
    /// app that runs already is refused: `open` would not give it the proxy.
    ///
    /// The background thread that finds the app's process holds `permit` until it does or `APP_START_TIMEOUT` elapses.
    /// Its flag is set only after `desktop.open` succeeds, so an earlier error leaves no post-drop grace window behind.
    pub fn launch_pass_through_app(
        &self,
        device: &str,
        owner: Owner,
        name: &str,
        desktop: Arc<dyn Desktop>,
        streams: Arc<dyn DeviceStreams>,
        permit: Option<(Box<dyn Send>, Arc<AtomicBool>)>,
    ) -> Result<(), &'static str> {
        let id = owner.client.as_str();
        let bundle = crate::proxy::desktop_bundle(id).ok_or_else(crate::journal::missing("proxyLaunchFailed"))?;
        if desktop.pid(bundle).is_some() {
            return Err("passThroughAppRunning");
        }
        let relay = pass_through::Relay::start(device, pass_through::Admission::Open { client: name.to_owned() }, streams)?;
        let plan = crate::proxy::desktop_launch(id, relay.port()).ok_or_else(crate::journal::missing("proxyLaunchFailed"))?;
        let launch = random_hex(8);
        self.0.relays.lock().map_err(crate::journal::because("workerUnavailable"))?.insert(launch.clone(), relay);
        // A session holds the listener until the app's process exits, as a token holds a gateway.
        // Its token and its name open no gateway: no provider server has that name.
        self.0.sessions.add(Session {
            launch: launch.clone(),
            server: format!("{device}:pass-through-app"),
            token: new_token(),
            route: Route::Own,
            proxy: None,
            pid: None,
            created: Instant::now(),
            copy: None,
        });
        if let Err(error) = desktop.open(&plan) {
            let ended = self.0.sessions.revoke(|session| session.launch == launch);
            self.cleanup(ended);
            return Err(error);
        }
        let token = permit.map(|(token, opened)| {
            opened.store(true, Ordering::Release);
            token
        });
        // The app's process shows a moment after `open` returns. One that never shows ends with the claim timeout.
        // Its launch is written down, so a restart of this app brings its listener back on the same port.
        let port = plan.args.first().and_then(|arg| arg.rsplit(':').next()).and_then(|port| port.parse().ok()).unwrap_or(0);
        let weak = Arc::downgrade(&self.0);
        thread::spawn(move || {
            let _permit = token;
            let deadline = Instant::now() + APP_START_TIMEOUT;
            while Instant::now() < deadline {
                if let Some(pid) = desktop.pid(bundle) {
                    let Some(inner) = weak.upgrade() else { return };
                    let providers = Providers(inner);
                    providers.0.sessions.claim(&launch, pid);
                    providers.remember(&launch, &owner, launches::Listener::Open { port }, pid);
                    return;
                }
                thread::sleep(APP_POLL);
            }
        });
        Ok(())
    }

    /// The connections that the keyless listeners of desktop apps logged, newest first.
    pub fn connections(&self) -> Vec<crate::proxy::LogEntry> {
        let mut entries: Vec<_> = self
            .0
            .relays
            .lock()
            .map(|relays| relays.values().flat_map(pass_through::Relay::log).collect())
            .unwrap_or_default();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.time));
        entries
    }

    /// Gives the launch its token, hands it over, and opens the client, or gives its line to copy.
    /// Everything of the launch ends when it cannot open.
    fn start_session(
        &self,
        launch: String,
        key: &str,
        route: Route,
        proxy: Option<&str>,
        delivery: Delivery,
        plan: impl FnOnce(&str) -> Result<launch::Plan, &'static str>,
    ) -> Result<Option<Line>, &'static str> {
        self.start_session_with(launch, key, new_token(), route, proxy, delivery, plan)
    }

    /// `start_session` with a token made before, for a listener that needed it first.
    #[allow(clippy::too_many_arguments)]
    fn start_session_with(
        &self,
        launch: String,
        key: &str,
        token: String,
        route: Route,
        proxy: Option<&str>,
        delivery: Delivery,
        plan: impl FnOnce(&str) -> Result<launch::Plan, &'static str>,
    ) -> Result<Option<Line>, &'static str> {
        // A preview never gets here: it starts nothing.
        let (open, owner, copy) = match delivery {
            Delivery::Open(open, owner) => (Some(open), owner, None),
            Delivery::Copy(copy) => (None, None, Some(copy)),
            Delivery::Preview => (None, None, None),
        };
        let mut session = Session {
            launch: launch.clone(),
            server: key.to_owned(),
            token: token.clone(),
            route,
            proxy: proxy.map(str::to_owned),
            pid: None,
            created: Instant::now(),
            copy,
        };
        let fail = |error: &'static str| {
            let ended = self.0.sessions.revoke(|session| session.launch == launch);
            self.cleanup(ended);
            if let Ok(mut own) = self.0.own.lock() {
                own.remove(&launch);
            }
            if let Ok(mut relays) = self.0.relays.lock() {
                relays.remove(&launch);
            }
            Err(error)
        };
        let plan = match plan(&token) {
            Ok(plan) => plan,
            Err(error) => return fail(error),
        };
        // A copied line holds the token. Nothing opens, and only the pasteboard gets the full line.
        if let Some(copy) = &mut session.copy {
            let line = match Line::copied(&plan, &token, &launch) {
                Ok(line) => line,
                Err(error) => return fail(error),
            };
            copy.line = line.shown.clone();
            self.0.sessions.add(session);
            return Ok(Some(line));
        }
        drop(token);
        let Some(open) = open else { return fail("proxyLaunchFailed") };
        self.0.sessions.add(session);
        let handoff = match Handoff::create(&self.0.handoff, &launch) {
            Ok(handoff) => handoff,
            Err(error) => return fail(error),
        };
        let run = launch::hand_off_run(&self.0.program, handoff.path());
        let sessions = self.0.sessions.clone();
        let waiting = launch.clone();
        let weak = Arc::downgrade(&self.0);
        let processes = self.0.processes.clone();
        thread::spawn(move || match handoff.serve(&*processes, &plan, sessions::CLAIM_TIMEOUT) {
            Ok(pid) => {
                sessions.claim(&waiting, pid);
                // Written down without its key or token, so a restart can say that it lost its way out.
                if let (Some(owner), Some(inner)) = (&owner, weak.upgrade()) {
                    Providers(inner).remember(&waiting, owner, launches::Listener::Keyed, pid);
                }
            }
            Err(_) => {
                let ended = sessions.revoke(|session| session.launch == waiting);
                if let Some(inner) = weak.upgrade() {
                    Providers(inner).cleanup(ended);
                }
            }
        });
        match open(&format!("provider-{launch}"), &run) {
            Ok(()) => Ok(None),
            Err(error) => fail(error),
        }
    }

    /// The copied lines whose token lives now.
    pub fn copies(&self) -> Vec<CopyView> {
        self.0.sessions.copies().into_iter().map(|(id, copy)| CopyView { id, app: copy.app, at: copy.at, line: copy.line }).collect()
    }

    /// Ends one copied line, its token, and the listener of its launch.
    pub fn revoke_copy(&self, id: &str) -> Result<(), &'static str> {
        let ended = self.0.sessions.revoke(|session| session.launch == id && session.copy.is_some());
        if ended.is_empty() {
            return Err("copyEnded");
        }
        self.cleanup(ended);
        Ok(())
    }

    /// Ends the copied lines whose route ended: a device this Mac no longer controls, or a hub that no
    /// longer shares that route.
    pub fn end_copies(&self, keep: impl Fn(&Copied) -> bool) {
        let ended = self.0.sessions.revoke(|session| session.copy.as_ref().is_some_and(|copy| !keep(copy)));
        self.cleanup(ended);
    }

    fn saved_port(&self, id: &str) -> Option<u16> {
        let saved = self.0.saved.lock().ok()?;
        saved.get(id).filter(|gateway| gateway.is_running()).map(Gateway::port)
    }
}

/// Ends the tokens of processes that exited, every second, while the providers exist.
fn watch(providers: Weak<Inner>) {
    loop {
        thread::sleep(Duration::from_secs(1));
        let Some(inner) = providers.upgrade() else {
            break;
        };
        Providers(inner).tick();
    }
}

/// A free port for a new provider server: not the port of another server of the app, and one that
/// binds on `127.0.0.1` now.
pub fn suggest_port(servers: &[ProviderServer], proxy_port: u16) -> Option<u16> {
    suggest_port_with(servers, proxy_port, port_free)
}

/// The first port of the range that no server and not the proxy uses, and that `free` finds free.
fn suggest_port_with(servers: &[ProviderServer], proxy_port: u16, free: impl Fn(u16) -> bool) -> Option<u16> {
    (FIRST_PORT..=FIRST_PORT + 200).find(|port| *port != proxy_port && servers.iter().all(|server| server.port != *port) && free(*port))
}

/// Whether a listener can take `port` on loopback now.
fn port_free(port: u16) -> bool {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
}

/// Saves a server into the list: a new id for a new one, and the checks of every field.
pub fn save(servers: &mut Vec<ProviderServer>, server: ProviderServer, proxy_port: u16) -> Result<ProviderServer, &'static str> {
    let is_new = server.id.is_empty();
    if !is_new && servers.iter().all(|saved| saved.id != server.id) {
        return Err("providerInvalid");
    }
    if is_new && servers.len() >= MAX_SERVERS {
        return Err("providerTooMany");
    }
    let mut server = server.validated(servers, &[proxy_port])?;
    if is_new {
        server.id = format!("p-{}", random_hex(6));
    }
    match servers.iter_mut().find(|saved| saved.id == server.id) {
        Some(saved) => *saved = server.clone(),
        None => servers.push(server.clone()),
    }
    Ok(server)
}

/// The hand-off folder of a launch, for the tests of other modules.
#[cfg(test)]
pub fn test_providers(keys: Box<dyn KeyStore>, directory: &std::path::Path) -> Providers {
    Providers::with(
        keys,
        directory.join("handoff"),
        std::env::current_exe().unwrap(),
        directory.join("scripts"),
        launches::Store::memory(),
        crate::platform::system().processes,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words of a hand-off, as the terminal gets them.
    fn words(run: &platform::Run) -> String {
        run.args.iter().map(|arg| arg.to_string_lossy()).collect::<Vec<_>>().join(" ")
    }
    use settings::tests::sample;
    use std::sync::atomic::AtomicUsize;

    fn directory(name: &str) -> PathBuf {
        let directory = crate::test_support::temp_root().join(format!("prov-{name}"));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    /// A port that the system just gave out, so tests that run at once do not pick the same one, as
    /// they would from `suggest_port`. Only for a port that nothing binds: a child that another test
    /// forks may hold the closed listener for an instant, so a bind right after it can fail.
    fn free_port() -> u16 {
        TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port()
    }

    /// Starts the gateway of `server` on a port that the system gives it, and saves that port in
    /// `server`, so no other listener held the port a moment before.
    fn start_free(providers: &Providers, server: &mut ProviderServer) {
        server.port = 0;
        providers.start(server).unwrap();
        server.port = providers.0.saved.lock().unwrap()[&server.id].port();
    }

    #[test]
    fn a_new_port_is_free_and_not_used_by_another_server_and_duplicates_are_refused() {
        let mut first = sample();
        first.port = FIRST_PORT;
        // The ports of the range are shared with every process of this Mac, so the test says which are taken.
        let suggested = suggest_port_with(&[first.clone()], FIRST_PORT + 2, |port| port != FIRST_PORT + 1).unwrap();
        assert_eq!(suggested, FIRST_PORT + 3, "not the server, the busy port, or the proxy");
        // The probe of the app sees a port that a listener holds as taken.
        let held = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        assert!(!port_free(held.local_addr().unwrap().port()));

        let mut servers = Vec::new();
        let mut draft = sample();
        draft.id = String::new();
        let saved = save(&mut servers, draft.clone(), 8899).unwrap();
        assert!(saved.id.starts_with("p-") && saved.id.len() == 14);
        assert_eq!(save(&mut servers, draft.clone(), 8899).err(), Some("providerPortTaken"));
        draft.port = 8899;
        assert_eq!(save(&mut servers, draft.clone(), 8899).err(), Some("providerPortTaken"));
        let mut renamed = saved.clone();
        renamed.name = "Kimi work".into();
        assert_eq!(save(&mut servers, renamed, 8899).unwrap().name, "Kimi work");
        assert_eq!(servers.len(), 1);
        let mut unknown = saved;
        unknown.id = "p-unknown".into();
        assert_eq!(save(&mut servers, unknown, 8899).err(), Some("providerInvalid"));
    }

    #[test]
    fn every_server_is_listed_to_a_paired_device_and_only_control_reads_its_models() {
        let dir = directory("shared");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let mut first = sample();
        first.extra_headers = vec![settings::Header { name: "X-Workspace".into(), value: "ws-secret".into() }];
        let mut second = sample();
        second.id = "p-other".into();
        providers.set_key(&first.id, "sk-very-secret").unwrap();
        let paired = providers.shared(&[first.clone(), second.clone()], false);
        assert_eq!(paired.iter().map(|server| server.id.as_str()).collect::<Vec<_>>(), ["p-kimi", "p-other"]);
        assert!(paired.iter().all(|server| server.models.is_none()));
        assert!(paired[0].has_key && paired[0].anthropic && paired[0].responses);
        let control = providers.shared(&[first.clone(), second], true);
        assert_eq!(control[0].models, Some(first.models.clone()));
        let text = serde_json::to_string(&[paired, control]).unwrap();
        for hidden in ["sk-very-secret", "moonshot", "ws-secret", "X-Workspace", "anthropicUrl", "extraEnv", "port"] {
            assert!(!text.contains(hidden), "{hidden}: {text}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn key_requests_never_answer_the_key_and_deleting_a_server_deletes_its_key() {
        let dir = directory("keys");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let server = sample();
        providers.set_key(&server.id, "sk-very-secret").unwrap();
        assert_eq!(providers.has_key(&server.id), Ok(true));
        let public = serde_json::to_string(&providers.public(std::slice::from_ref(&server))).unwrap();
        assert!(!public.contains("sk-very-secret"));
        assert!(!public.contains("moonshot"), "no address goes to another device: {public}");
        assert!(public.contains("\"hasKey\":true"));
        let statuses = serde_json::to_string(&providers.statuses(std::slice::from_ref(&server))).unwrap();
        assert!(!statuses.contains("sk-very-secret"));
        assert_eq!(providers.set_key(&server.id, "bad key"), Err("providerKeyInvalid"));
        providers.delete_server(&server.id).unwrap();
        assert_eq!(providers.has_key(&server.id), Ok(false));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_busy_port_is_coded_and_nothing_launches_without_a_gateway() {
        let dir = directory("busy");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let busy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut server = sample();
        server.port = busy.local_addr().unwrap().port();
        assert_eq!(providers.start(&server), Err("providerPortInUse"));
        let status = &providers.statuses(&[server.clone()])[0];
        assert_eq!((status.on, status.error), (false, Some("providerPortInUse")));
        drop(busy);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_server_that_is_off_opens_nothing_and_a_token_ends_with_its_client() {
        let dir = directory("launch");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let mut server = sample();
        let opened = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = opened.clone();
        let open = move |_: &str, run: &platform::Run| {
            seen.lock().unwrap().push(words(run));
            Ok(())
        };
        // Off means off: no gateway of its own starts, and nothing opens.
        assert_eq!(providers.launch(&server, &Client::ClaudeCode, None, None, "/bin/zsh", Delivery::Open(&open, None)).err(), Some("providerOff"));
        assert!(opened.lock().unwrap().is_empty());
        assert!(providers.0.own.lock().unwrap().is_empty());
        assert_eq!(providers.statuses(&[server.clone()])[0].sessions, 0);

        start_free(&providers, &mut server);
        providers.launch(&server, &Client::ClaudeCode, None, None, "/bin/zsh", Delivery::Open(&open, None)).unwrap();
        let line = opened.lock().unwrap()[0].clone();
        assert!(!line.contains("lw_"), "the script holds no token: {line}");
        assert!(providers.0.own.lock().unwrap().is_empty(), "the gateway of the server serves it");
        assert_eq!(providers.statuses(&[server.clone()])[0].sessions, 1);

        // This test process plays the part of the program the script starts.
        let socket = line.rsplit(' ').next().unwrap().trim_matches('\'').to_owned();
        let plan = launch::receive(std::path::Path::new(&socket)).unwrap();
        let token = plan.env.iter().find(|(name, _)| name == "ANTHROPIC_AUTH_TOKEN").unwrap().1.clone();
        assert!(token.starts_with("lw_"));
        let port: u16 = plan.env.iter().find(|(name, _)| name == "ANTHROPIC_BASE_URL").unwrap().1
            ["http://127.0.0.1:".len()..]
            .trim_end_matches("/anthropic")
            .parse()
            .unwrap();
        assert_eq!(port, server.port);
        // The app learned the id of the process that took the plan: this one, which is alive.
        let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
        let claimed = || providers.0.sessions.0.lock().unwrap().iter().find_map(|session| session.pid);
        while claimed().is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(claimed(), Some(std::process::id() as i32));
        providers.tick();
        assert!(providers.0.sessions.check(&server.id, &token).is_some());
        // When that process exits, the next tick ends its token. The gateway of the server stays on.
        let launch = providers.0.sessions.0.lock().unwrap()[0].launch.clone();
        providers.0.sessions.claim(&launch, dead_pid());
        providers.tick();
        assert_eq!(providers.0.sessions.check(&server.id, &token), None, "the token ended with its process");
        assert!(providers.is_on(&server.id));
        providers.stop(&server.id);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A store that counts each read of a key and can refuse them all.
    #[derive(Default)]
    struct Counted {
        keys: MemoryKeys,
        reads: Mutex<HashMap<String, usize>>,
        refuse: AtomicBool,
    }

    impl KeyStore for Arc<Counted> {
        fn set(&self, id: &str, key: &str) -> Result<(), &'static str> {
            self.keys.set(id, key)
        }
        fn get(&self, id: &str) -> Result<Option<keys::Secret>, &'static str> {
            *self.reads.lock().unwrap().entry(id.to_owned()).or_default() += 1;
            if self.refuse.load(Ordering::SeqCst) {
                return Err("providerKeyFailed");
            }
            self.keys.get(id)
        }
        fn has(&self, id: &str) -> Result<bool, &'static str> {
            self.keys.has(id)
        }
        fn delete(&self, id: &str) -> Result<(), &'static str> {
            self.keys.delete(id)
        }
    }

    #[test]
    fn the_warm_up_reads_each_saved_key_once_per_launch_and_drops_the_old_claude_sign_in() {
        let dir = directory("warm");
        let store = Arc::new(Counted::default());
        let providers = test_providers(Box::new(store.clone()), &dir);
        let first = sample();
        let mut second = sample();
        second.id = "p-other".into();
        providers.set_key(&first.id, "sk-very-secret").unwrap();
        providers.set_key(&second.id, "sk-other-secret").unwrap();
        store.set(OLD_CLAUDE_SIGN_IN, "sk-ant-oat01-old").unwrap();
        store.reads.lock().unwrap().clear();
        let servers = [first.clone(), second.clone()];
        providers.warm_up(&servers);
        let expected = HashMap::from([(first.id.clone(), 1), (second.id.clone(), 1)]);
        assert_eq!(*store.reads.lock().unwrap(), expected);
        // The sign-in of an earlier build goes without being read.
        assert_eq!(store.has(OLD_CLAUDE_SIGN_IN), Ok(false));
        // Once per launch: a second call reads nothing.
        providers.warm_up(&servers);
        assert_eq!(store.reads.lock().unwrap().values().sum::<usize>(), 2);
        // Nothing of the key is kept or shown.
        let shown = serde_json::to_string(&(providers.statuses(&servers), providers.public(&servers), providers.shared(&servers, true))).unwrap();
        assert!(!shown.contains("secret"), "{shown}");
        assert!(providers.statuses(&servers).iter().all(|status| status.error.is_none()));

        // A Keychain that refuses leaves a status only.
        let refusing = Arc::new(Counted::default());
        refusing.refuse.store(true, Ordering::SeqCst);
        let other = test_providers(Box::new(refusing.clone()), &dir);
        other.warm_up(&servers);
        assert!(other.statuses(&servers).iter().all(|status| status.error == Some("providerKeyFailed")));
        assert_eq!(refusing.reads.lock().unwrap().values().sum::<usize>(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_server_that_is_off_serves_no_stream() {
        let dir = directory("off");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let mut server = sample();
        assert_eq!(providers.check_stream(&server.id), Err("providerOff"));
        start_free(&providers, &mut server);
        assert_eq!(providers.check_stream(&server.id), Ok(()));
        providers.stop(&server.id);
        assert_eq!(providers.check_stream(&server.id), Err("providerOff"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_model_list_is_kept_for_the_session_and_a_server_that_is_off_lists_none() {
        let dir = directory("models");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let mut server = sample();
        assert_eq!(providers.list_models(&server), Err("providerOff"));
        start_free(&providers, &mut server);
        // A list that the session keeps answers without asking the provider again.
        let kept = ModelList { anthropic: vec!["kimi-k3".into()], responses: vec![] };
        providers.0.model_lists.lock().unwrap().insert(server.id.clone(), kept.clone());
        assert_eq!(providers.list_models(&server), Ok(kept));
        let text = serde_json::to_string(&providers.list_models(&server).unwrap()).unwrap();
        assert_eq!(text, "{\"anthropic\":[\"kimi-k3\"],\"responses\":[]}");
        // A new key may list other models.
        providers.set_key(&server.id, "sk-new").unwrap();
        assert!(providers.0.model_lists.lock().unwrap().is_empty());
        providers.stop(&server.id);
        assert_eq!(providers.list_models(&server), Err("providerOff"));
        assert_eq!(bounded(vec!["a".repeat(100); 10_000]).len(), MODEL_LIST_BYTES / 103);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_launch_with_a_server_of_another_device_relays_with_a_token_of_its_own_and_ends_with_the_client() {
        let dir = directory("device");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let mut server = sample();
        server.id = "p-remote".into();
        let streams = Arc::new(relay::tests::Fake {
            answer: b"{\"ok\":\"stream\"}\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec(),
            received: Arc::default(),
            opened: Arc::default(),
        });
        let opened = streams.opened.clone();
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = lines.clone();
        let open = move |_: &str, run: &platform::Run| {
            seen.lock().unwrap().push(words(run));
            Ok(())
        };
        let device = "0123456789abcdef0123456789abcdef";
        providers.launch_device(device, &server, &Client::ClaudeCode, None, "/bin/zsh", Delivery::Open(&open, None), streams).unwrap();
        // A token of this launch opens no gateway of a server of this Mac with the same id.
        assert_eq!(providers.statuses(&[server.clone()])[0].sessions, 0);
        let line = lines.lock().unwrap()[0].clone();
        let socket = line.rsplit(' ').next().unwrap().trim_matches('\'').to_owned();
        let plan = launch::receive(std::path::Path::new(&socket)).unwrap();
        let token = plan.env.iter().find(|(name, _)| name == "ANTHROPIC_AUTH_TOKEN").unwrap().1.clone();
        let port: u16 = plan.env.iter().find(|(name, _)| name == "ANTHROPIC_BASE_URL").unwrap().1
            ["http://127.0.0.1:".len()..]
            .trim_end_matches("/anthropic")
            .parse()
            .unwrap();
        let answer = gateway::tests::send(
            port,
            &format!("GET /anthropic/v1/models HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert!(answer.ends_with("ok"), "{answer}");
        assert_eq!(opened.load(Ordering::SeqCst), 1);
        let launch = providers.0.sessions.0.lock().unwrap()[0].launch.clone();
        providers.0.sessions.claim(&launch, dead_pid());
        providers.tick();
        assert!(providers.0.own.lock().unwrap().is_empty(), "the relay of the launch stopped");
        gateway::tests::assert_unserved(port);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_launch_through_the_pass_through_of_a_device_gets_its_proxy_key_by_hand_off_only_and_ends_with_the_client() {
        use std::io::{Read, Write};
        let dir = directory("pass");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let streams = Arc::new(pass_through::tests::Device {
            answer: b"{\"ok\":\"stream\"}\nHTTP/1.1 200 Connection Established\r\n\r\n",
            received: Arc::default(),
            opened: Arc::default(),
        });
        let (opened, received) = (streams.opened.clone(), streams.received.clone());
        let lines = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let seen = lines.clone();
        let open = move |name: &str, run: &platform::Run| {
            seen.lock().unwrap().push((name.to_owned(), words(run)));
            Ok(())
        };
        let device = "0123456789abcdef0123456789abcdef";
        providers.launch_pass_through(device, &Client::ClaudeCode, "/bin/zsh", Delivery::Open(&open, None), streams).unwrap();
        let (name, line) = lines.lock().unwrap()[0].clone();
        let socket = line.rsplit(' ').next().unwrap().trim_matches('\'').to_owned();
        let plan = launch::receive(std::path::Path::new(&socket)).unwrap();
        let proxy = plan.env.iter().find(|(key, _)| key == "HTTPS_PROXY").unwrap().1.clone();
        assert_eq!(plan.env.iter().find(|(key, _)| key == "HTTP_PROXY").unwrap().1, proxy);
        let (key, port) = proxy.strip_prefix("http://lw:").unwrap().split_once("@127.0.0.1:").unwrap();
        let (key, port): (String, u16) = (key.to_owned(), port.parse().unwrap());
        assert!(key.starts_with("lw_") && key.len() == 67, "{key}");
        // The key is in no argument, no script line, no script name, and no file of the hand-off folders.
        assert_eq!((plan.program.as_str(), plan.args.len()), ("claude", 0));
        assert!(!line.contains(&key) && !name.contains(&key));
        for folder in [dir.join("handoff"), dir.join("scripts")] {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let data = std::fs::read(entry.path()).unwrap_or_default();
                assert!(!String::from_utf8_lossy(&data).contains(&key), "{:?}", entry.path());
            }
        }
        // A key of this launch opens no gateway either.
        assert_eq!(providers.0.sessions.check("0123456789abcdef0123456789abcdef/p-remote", &key), None);

        let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(
            client,
            "CONNECT api.anthropic.com:443 HTTP/1.1\r\nProxy-Authorization: {}\r\n\r\n",
            pass_through::tests::authorization(&key)
        )
        .unwrap();
        let mut established = [0; 39];
        client.read_exact(&mut established).unwrap();
        assert_eq!(opened.load(Ordering::SeqCst), 1);
        assert!(!received.lock().unwrap()[0].contains(&key));
        // The client exits: its listener and its open tunnel end.
        let launch = providers.0.sessions.0.lock().unwrap()[0].launch.clone();
        providers.0.sessions.claim(&launch, dead_pid());
        providers.tick();
        assert!(providers.0.relays.lock().unwrap().is_empty(), "the listener of the launch stopped");
        assert_eq!(client.read(&mut [0; 1]).unwrap_or(0), 0);
        gateway::tests::assert_unserved(port);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_preview_shows_the_line_of_each_route_with_no_key_and_starts_nothing() {
        let dir = directory("preview");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let streams = Arc::new(relay::tests::Fake { answer: Vec::new(), received: Arc::default(), opened: Arc::default() });
        let device = "0123456789abcdef0123456789abcdef";
        let through = providers.launch_pass_through(device, &Client::ClaudeCode, "/bin/zsh", Delivery::Preview, streams.clone()).unwrap().unwrap();
        assert_eq!(
            through.shown.strip_prefix(crate::platform::unlock_line().unwrap_or_default()).unwrap(),
            "HTTPS_PROXY=http://lw:•••@127.0.0.1:<port> HTTP_PROXY=http://lw:•••@127.0.0.1:<port> NO_PROXY=localhost,127.0.0.1,::1 claude"
        );
        let mut server = sample();
        server.port = free_port();
        // A preview of a server that is off shows its saved port and opens nothing.
        let codex = providers.launch(&server, &Client::Codex, None, None, "/bin/zsh", Delivery::Preview).unwrap().unwrap();
        assert!(codex.shown.starts_with("LAZY_WORKER_TOKEN=••• codex -c 'model_provider=\"lazyworker\"'"), "{}", codex.shown);
        assert!(codex.shown.contains(&format!("http://127.0.0.1:{}/openai/v1", server.port)), "{}", codex.shown);
        assert!(through.secret.is_none() && through.session.is_none());
        assert!(providers.0.sessions.0.lock().unwrap().is_empty() && providers.0.own.lock().unwrap().is_empty());
        assert!(providers.0.relays.lock().unwrap().is_empty());
        assert_eq!(streams.opened.load(Ordering::SeqCst), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_copied_line_holds_its_own_key_for_any_terminal_until_revoked_idle_or_its_route_ends() {
        use std::io::{Read, Write};
        let dir = directory("copy");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let streams = Arc::new(pass_through::tests::Device {
            answer: b"{\"ok\":\"stream\"}\nHTTP/1.1 200 Connection Established\r\n\r\n",
            received: Arc::default(),
            opened: Arc::default(),
        });
        let device = "0123456789abcdef0123456789abcdef";
        let copy = Copied::new("claude", Scope::Device(device.into()));
        let used = copy.used.clone();
        let line = providers.launch_pass_through(device, &Client::ClaudeCode, "/bin/zsh", Delivery::Copy(copy), streams.clone()).unwrap().unwrap();
        let full = line.secret.as_ref().and_then(Secret::as_str).unwrap().to_owned();
        let proxy = full.split("HTTPS_PROXY=").nth(1).unwrap().split(' ').next().unwrap().to_owned();
        let (key, port) = proxy.strip_prefix("http://lw:").unwrap().split_once("@127.0.0.1:").unwrap();
        let (key, port): (String, u16) = (key.to_owned(), port.parse().unwrap());
        assert!(key.starts_with("lw_") && full.ends_with(" claude"));
        // The shown line masks the key, and nothing of it reaches a file.
        assert!(!line.shown.contains(&key) && line.shown.contains("http://lw:•••@127.0.0.1:"), "{}", line.shown);
        for folder in [dir.join("handoff"), dir.join("scripts")] {
            assert!(std::fs::read_dir(&folder).map_or(true, |mut entries| entries.next().is_none()), "{folder:?}");
        }
        assert_eq!(providers.copies().iter().map(|copy| (copy.id.clone(), copy.app.as_str())).collect::<Vec<_>>(), [(line.session.clone().unwrap(), "claude")]);

        // Any terminal with the key goes through, and that use keeps the line alive.
        *used.lock().unwrap() = Instant::now() - sessions::COPY_IDLE - Duration::from_secs(1);
        let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(client, "CONNECT api.anthropic.com:443 HTTP/1.1\r\nProxy-Authorization: {}\r\n\r\n", pass_through::tests::authorization(&key)).unwrap();
        let mut established = [0; 39];
        client.read_exact(&mut established).unwrap();
        providers.tick();
        assert_eq!(providers.copies().len(), 1, "a used line stays");

        // Nothing used it for the idle time: it ends with its listener.
        drop(client);
        thread::sleep(Duration::from_millis(100));
        *used.lock().unwrap() = Instant::now() - sessions::COPY_IDLE - Duration::from_secs(1);
        providers.tick();
        assert!(providers.copies().is_empty() && providers.0.relays.lock().unwrap().is_empty());
        gateway::tests::assert_unserved(port);

        // Revoke, and the end of its route, end a line at once.
        let again = providers
            .launch_pass_through(device, &Client::Codex, "/bin/zsh", Delivery::Copy(Copied::new("codex", Scope::Device(device.into()))), streams.clone())
            .unwrap()
            .unwrap();
        assert_eq!(providers.revoke_copy(&again.session.unwrap()), Ok(()));
        assert_eq!(providers.revoke_copy("missing"), Err("copyEnded"));
        providers.launch_pass_through(device, &Client::Codex, "/bin/zsh", Delivery::Copy(Copied::new("codex", Scope::Device(device.into()))), streams).unwrap();
        providers.end_copies(|copy| copy.scope == Scope::Here);
        assert!(providers.copies().is_empty() && providers.0.relays.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A desktop that opens an app as a `sleep` process, so a test can end it.
    #[derive(Default)]
    struct FakeDesktop {
        running: Mutex<Option<std::process::Child>>,
        opened: Mutex<Vec<platform::AppLaunch>>,
        quits: Mutex<Vec<i32>>,
    }

    impl Desktop for FakeDesktop {
        fn pid(&self, bundle: &str) -> Option<i32> {
            assert_eq!(bundle, crate::proxy::desktop_bundle("claude-app").unwrap());
            let mut running = self.running.lock().unwrap();
            let alive = running.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None)));
            alive.then(|| running.as_ref().unwrap().id() as i32)
        }
        fn open(&self, launch: &platform::AppLaunch) -> Result<(), &'static str> {
            self.opened.lock().unwrap().push(launch.clone());
            *self.running.lock().unwrap() = Some(crate::test_support::sleeper());
            Ok(())
        }
        fn quit(&self, _bundle: &str, pid: i32) -> Result<(), &'static str> {
            self.quits.lock().unwrap().push(pid);
            if let Some(mut child) = self.running.lock().unwrap().take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            Ok(())
        }
    }

    /// The Claude App client on the Pass-through of `device`.
    fn app_owner(device: &str) -> Owner {
        Owner { client: "claude-app".into(), route: crate::proxy::Route::DevicePlan { device: device.into() } }
    }

    #[test]
    fn a_desktop_app_through_a_pass_through_gets_a_keyless_listener_that_ends_with_its_process() {
        use std::io::{Read, Write};
        let dir = directory("app");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let streams = Arc::new(pass_through::tests::Device {
            answer: b"{\"ok\":\"stream\"}\nHTTP/1.1 200 Connection Established\r\n\r\n",
            received: Arc::default(),
            opened: Arc::default(),
        });
        let opened = streams.opened.clone();
        let desktop = Arc::new(FakeDesktop::default());
        let device = "0123456789abcdef0123456789abcdef";
        providers.launch_pass_through_app(device, app_owner(device), "Claude App", desktop.clone(), streams.clone(), None).unwrap();
        let launch = desktop.opened.lock().unwrap()[0].clone();
        assert_eq!(launch.app.as_str(), crate::proxy::desktop_bundle("claude-app").unwrap());
        let port: u16 = launch.args[0].strip_prefix("--proxy-server=http://127.0.0.1:").unwrap().parse().unwrap();
        assert!(launch.args.iter().chain(launch.env.iter().map(|(_, value)| value)).all(|value| !value.contains("lw_") && !value.contains('@')));

        // No key: a desktop app cannot send one.
        let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(client, "CONNECT claude.ai:443 HTTP/1.1\r\nHost: claude.ai:443\r\n\r\n").unwrap();
        let mut established = [0; 39];
        client.read_exact(&mut established).unwrap();
        assert_eq!(&established, b"HTTP/1.1 200 Connection Established\r\n\r\n");
        assert_eq!(opened.load(Ordering::SeqCst), 1);
        let log = providers.connections();
        assert_eq!((log[0].peer.as_str(), log[0].target.as_str(), log[0].outcome), ("Claude App", "claude.ai:443", "ok"));

        // The app runs now, so a second launch could not give it the proxy.
        assert_eq!(
            providers.launch_pass_through_app(device, app_owner(device), "Claude App", desktop.clone(), streams, None).err(),
            Some("passThroughAppRunning")
        );
        // Its process is found and holds the listener. It quits: the listener and its tunnel end.
        // A busy machine can take a while to find it, and the quit counts only once it is found.
        let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
        while providers.0.sessions.0.lock().unwrap()[0].pid.is_none() {
            assert!(Instant::now() < deadline, "the process of the app was not found");
            thread::sleep(Duration::from_millis(50));
        }
        providers.tick();
        assert_eq!(providers.0.relays.lock().unwrap().len(), 1, "the listener lives while the app runs");
        let mut child = desktop.running.lock().unwrap().take().unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        providers.tick();
        assert!(providers.0.relays.lock().unwrap().is_empty(), "the listener of the launch stopped");
        assert!(providers.connections().is_empty());
        assert_eq!(client.read(&mut [0; 1]).unwrap_or(0), 0);
        gateway::tests::assert_unserved(port);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn providers_at(dir: &std::path::Path) -> Providers {
        Providers::with(
            Box::new(MemoryKeys::default()),
            dir.join("handoff"),
            std::env::current_exe().unwrap(),
            dir.join("scripts"),
            launches::Store::at(dir, launches::load(dir)),
            crate::platform::system().processes,
        )
    }

    const DEVICE: &str = "0123456789abcdef0123456789abcdef";

    fn claude_app(route: crate::proxy::Route) -> crate::proxy::ProxyApp {
        crate::proxy::ProxyApp {
            id: "claude-app".into(),
            name: "Claude App".into(),
            icon: "claude".into(),
            command: None,
            quick_start: false,
            enforce_app_launch: false,
            route,
            models: Default::default(),
        }
    }

    fn device_streams() -> Arc<pass_through::tests::Device> {
        Arc::new(pass_through::tests::Device {
            answer: b"{\"ok\":\"stream\"}\nHTTP/1.1 200 Connection Established\r\n\r\n",
            received: Arc::default(),
            opened: Arc::default(),
        })
    }

    /// Where a remembered launch leaves through, as `dispatch::restore_place` answers for a paired device.
    fn place(streams: Arc<pass_through::tests::Device>) -> impl Fn(&crate::proxy::Route) -> Result<(String, Arc<dyn DeviceStreams>), &'static str> {
        move |route| match route {
            crate::proxy::Route::DevicePlan { device } => Ok((device.clone(), streams.clone() as Arc<dyn DeviceStreams>)),
            _ => Err("restartRouteGone"),
        }
    }

    /// A desktop whose app runs now as a `sleep` process, and the launch of it that a restart finds.
    fn running_app(listener: launches::Listener) -> (Arc<FakeDesktop>, launches::Remembered) {
        let desktop = Arc::new(FakeDesktop::default());
        let child = crate::test_support::sleeper();
        let pid = child.id() as i32;
        *desktop.running.lock().unwrap() = Some(child);
        let entry = launches::Remembered {
            launch: random_hex(8),
            client: "claude-app".into(),
            route: crate::proxy::Route::DevicePlan { device: DEVICE.into() },
            listener,
            pid,
            started: launches::started(&*crate::platform::system().processes, pid).unwrap(),
        };
        (desktop, entry)
    }

    fn tunnel(port: u16) -> std::net::TcpStream {
        use std::io::{Read, Write};
        let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(client, "CONNECT claude.ai:443 HTTP/1.1\r\nHost: claude.ai:443\r\n\r\n").unwrap();
        let mut established = [0; 39];
        client.read_exact(&mut established).unwrap();
        assert_eq!(&established, b"HTTP/1.1 200 Connection Established\r\n\r\n");
        client
    }

    #[test]
    fn a_desktop_app_keeps_its_port_across_a_restart_and_the_file_holds_no_secret() {
        let dir = directory("restart");
        let streams = device_streams();
        let desktop = Arc::new(FakeDesktop::default());
        let first = providers_at(&dir);
        first.launch_pass_through_app(DEVICE, app_owner(DEVICE), "Claude App", desktop.clone(), streams.clone(), None).unwrap();
        let port: u16 = desktop.opened.lock().unwrap()[0].args[0].strip_prefix("--proxy-server=http://127.0.0.1:").unwrap().parse().unwrap();
        let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
        while launches::load(&dir).is_empty() {
            assert!(Instant::now() < deadline, "the launch was not written down");
            thread::sleep(Duration::from_millis(50));
        }
        let token = first.0.sessions.0.lock().unwrap()[0].token.clone();
        let written = std::fs::read_to_string(dir.join(launches::FILE)).unwrap();
        assert!(!written.contains(&token) && !written.contains("lw_"), "{written}");
        assert_eq!(launches::load(&dir)[0].listener, launches::Listener::Open { port });

        // Lazy Worker quits: its listener ends, and the launch stays written down.
        first.stop_all();
        drop(first);
        gateway::tests::assert_unserved(port);
        assert_eq!(launches::load(&dir).len(), 1);

        // The next one brings the listener back on the same port, for the saved route, logged under its name.
        let second = providers_at(&dir);
        let apps = [claude_app(crate::proxy::Route::DevicePlan { device: DEVICE.into() })];
        second.restore(launches::load(&dir), &apps, place(streams.clone()), desktop.as_ref(), Duration::from_secs(2));
        assert!(second.lost().is_empty());
        let _client = tunnel(port);
        assert_eq!(second.connections()[0].peer, "Claude App");

        // The app quits: the listener ends and the launch is forgotten.
        let mut child = desktop.running.lock().unwrap().take().unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        second.tick();
        assert!(second.0.relays.lock().unwrap().is_empty());
        assert!(launches::load(&dir).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_port_still_held_by_the_ending_app_is_tried_again_until_it_frees() {
        let dir = directory("retry");
        let busy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = busy.local_addr().unwrap().port();
        let (desktop, entry) = running_app(launches::Listener::Open { port });
        let providers = providers_at(&dir);
        let freed = thread::spawn(move || {
            thread::sleep(Duration::from_millis(700));
            drop(busy);
        });
        let apps = [claude_app(entry.route.clone())];
        providers.restore(vec![entry], &apps, place(device_streams()), desktop.as_ref(), Duration::from_secs(5));
        freed.join().unwrap();
        assert!(providers.lost().is_empty());
        let _client = tunnel(port);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_port_taken_for_good_is_reported_and_only_reopen_quits_the_app() {
        let dir = directory("taken");
        let busy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = busy.local_addr().unwrap().port();
        let (desktop, entry) = running_app(launches::Listener::Open { port });
        launches::Store::at(&dir, Vec::new()).add(entry.clone());
        let providers = providers_at(&dir);
        let apps = [claude_app(entry.route.clone())];
        providers.restore(launches::load(&dir), &apps, place(device_streams()), desktop.as_ref(), Duration::from_millis(400));
        assert_eq!(providers.lost(), vec![LostLaunch { client: "claude-app".into(), reason: "restartPortTaken", reopen: true }]);
        assert!(providers.0.relays.lock().unwrap().is_empty());
        // Nothing quits the app by itself: it runs, and it stays listed.
        providers.tick();
        assert!(desktop.quits.lock().unwrap().is_empty());
        assert_eq!(providers.lost().len(), 1);
        assert_eq!(launches::load(&dir).len(), 1);
        // Reopen quits that process only, and forgets the launch.
        assert_eq!(providers.quit_to_reopen("not-an-app", &entry.route, desktop.as_ref()).err(), Some("proxyLaunchFailed"));
        providers.quit_to_reopen("claude-app", &entry.route, desktop.as_ref()).unwrap();
        assert_eq!(*desktop.quits.lock().unwrap(), vec![entry.pid]);
        assert!(providers.lost().is_empty());
        assert!(launches::load(&dir).is_empty());
        drop(busy);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reopen_quits_an_app_that_runs_outside_its_route_and_leaves_one_that_runs_through_it() {
        let dir = directory("reopen-plain");
        let providers = providers_at(&dir);
        let (desktop, entry) = running_app(launches::Listener::Open { port: free_port() });
        // Opened by hand: no launch of this route holds it, so the confirmed Reopen quits it.
        assert!(!providers.routed_through("claude-app", &entry.route));
        providers.quit_to_reopen("claude-app", &entry.route, desktop.as_ref()).unwrap();
        assert_eq!(*desktop.quits.lock().unwrap(), vec![entry.pid]);
        assert!(desktop.pid(crate::proxy::desktop_bundle("claude-app").unwrap()).is_none());
        // Nothing runs now, so there is nothing to quit.
        providers.quit_to_reopen("claude-app", &entry.route, desktop.as_ref()).unwrap();
        assert_eq!(desktop.quits.lock().unwrap().len(), 1);
        // An app that runs from a launch through that route is already as chosen: Reopen refuses to quit it.
        let (running, held) = running_app(launches::Listener::Open { port: free_port() });
        launches::Store::at(&dir, Vec::new()).add(held.clone());
        let providers = providers_at(&dir);
        assert!(providers.routed_through("claude-app", &held.route));
        assert_eq!(providers.quit_to_reopen("claude-app", &held.route, running.as_ref()).err(), Some("reopenNothing"));
        assert!(running.quits.lock().unwrap().is_empty());
        // Another route is not the one it runs through, so it may be reopened onto it.
        let other = crate::proxy::Route::DevicePlan { device: "fedcba9876543210fedcba9876543210".into() };
        assert!(!providers.routed_through("claude-app", &other));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_launch_whose_app_is_gone_is_forgotten_and_one_that_cannot_come_back_says_why() {
        let dir = directory("gone");
        let (desktop, entry) = running_app(launches::Listener::Open { port: free_port() });
        let gone = launches::Remembered { pid: dead_pid(), launch: random_hex(8), ..entry.clone() };
        let keyed = launches::Remembered { listener: launches::Listener::Keyed, launch: random_hex(8), client: "claude-code".into(), ..entry.clone() };
        let store = launches::Store::at(&dir, Vec::new());
        for item in [&gone, &keyed, &entry] {
            store.add(item.clone());
        }
        let providers = providers_at(&dir);
        // The client moved to another route since: its listener does not come back.
        let apps = [claude_app(crate::proxy::Route::Plan)];
        providers.restore(launches::load(&dir), &apps, place(device_streams()), desktop.as_ref(), Duration::from_millis(200));
        assert_eq!(
            providers.lost(),
            vec![
                LostLaunch { client: "claude-code".into(), reason: "restartKeyEnded", reopen: false },
                LostLaunch { client: "claude-app".into(), reason: "restartRouteChanged", reopen: true },
            ]
        );
        assert!(providers.0.relays.lock().unwrap().is_empty());
        let kept: Vec<String> = launches::load(&dir).into_iter().map(|kept| kept.launch).collect();
        assert_eq!(kept, vec![keyed.launch.clone(), entry.launch.clone()], "the launch of the app that is gone is forgotten");
        // Once their process exits, they are forgotten too.
        let mut child = desktop.running.lock().unwrap().take().unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        providers.tick();
        assert!(providers.lost().is_empty());
        assert!(launches::load(&dir).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_keyed_launch_is_written_down_without_its_key_and_is_lost_after_a_restart() {
        let dir = directory("keyed");
        let providers = providers_at(&dir);
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = lines.clone();
        let open = move |_: &str, run: &platform::Run| {
            seen.lock().unwrap().push(words(run));
            Ok(())
        };
        let owner = Owner { client: "claude-code".into(), route: crate::proxy::Route::DevicePlan { device: DEVICE.into() } };
        providers.launch_pass_through(DEVICE, &Client::ClaudeCode, "/bin/zsh", Delivery::Open(&open, Some(owner)), device_streams()).unwrap();
        let line = lines.lock().unwrap()[0].clone();
        let socket = line.rsplit(' ').next().unwrap().trim_matches('\'').to_owned();
        let plan = launch::receive(std::path::Path::new(&socket)).unwrap();
        let proxy = plan.env.iter().find(|(key, _)| key == "HTTPS_PROXY").unwrap().1.clone();
        let key = proxy.strip_prefix("http://lw:").unwrap().split_once('@').unwrap().0.to_owned();
        let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
        while launches::load(&dir).is_empty() {
            assert!(Instant::now() < deadline, "the launch was not written down");
            thread::sleep(Duration::from_millis(20));
        }
        let written = std::fs::read_to_string(dir.join(launches::FILE)).unwrap();
        assert!(!written.contains(&key) && !written.contains("lw_"), "{written}");
        assert_eq!(launches::load(&dir)[0].listener, launches::Listener::Keyed);
        providers.stop_all();

        // Its key lived in memory only, so its listener does not come back. Its card says to open it again.
        let next = providers_at(&dir);
        next.restore(launches::load(&dir), &[], place(device_streams()), &FakeDesktop::default(), Duration::from_millis(100));
        assert_eq!(next.lost(), vec![LostLaunch { client: "claude-code".into(), reason: "restartKeyEnded", reopen: false }]);
        assert!(next.0.relays.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The id of a process that already exited.
    fn dead_pid() -> i32 {
        crate::test_support::ended_process()
    }

    #[test]
    fn a_launch_uses_the_running_gateway_and_stopping_it_ends_the_token() {
        let dir = directory("saved");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let mut server = sample();
        start_free(&providers, &mut server);
        assert!(providers.is_on(&server.id));
        let lines = Arc::new(AtomicUsize::new(0));
        let count = lines.clone();
        let open = move |_: &str, _: &platform::Run| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        };
        providers.launch(&server, &Client::Codex, None, None, "/bin/zsh", Delivery::Open(&open, None)).unwrap();
        assert!(providers.0.own.lock().unwrap().is_empty());
        assert_eq!(providers.statuses(&[server.clone()])[0].sessions, 1);
        providers.stop(&server.id);
        assert_eq!(providers.statuses(&[server.clone()])[0].sessions, 0);
        assert!(!providers.is_on(&server.id));

        // A launch that cannot open revokes its token at once.
        start_free(&providers, &mut server);
        let failing = |_: &str, _: &platform::Run| Err("proxyLaunchFailed");
        assert_eq!(providers.launch(&server, &Client::ClaudeCode, None, None, "/bin/zsh", Delivery::Open(&failing, None)).err(), Some("proxyLaunchFailed"));
        assert_eq!(providers.statuses(&[server.clone()])[0].sessions, 0);
        assert!(providers.0.own.lock().unwrap().is_empty());
        assert_eq!(lines.load(Ordering::SeqCst), 1);
        providers.stop(&server.id);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn quitting_ends_every_token_and_gateway() {
        let dir = directory("quit");
        let providers = test_providers(Box::new(MemoryKeys::default()), &dir);
        let mut server = sample();
        // A port that the system gives the gateway, as in `start_free`.
        server.port = 0;
        server.quick_start = true;
        providers.start_quick(&[server.clone()]);
        assert!(providers.is_on(&server.id));
        server.port = providers.0.saved.lock().unwrap()[&server.id].port();
        let open = |_: &str, _: &platform::Run| Ok(());
        providers.launch(&server, &Client::ClaudeCode, None, None, "/bin/zsh", Delivery::Open(&open, None)).unwrap();
        providers.stop_all();
        assert!(!providers.is_on(&server.id));
        assert_eq!(providers.statuses(&[server])[0].sessions, 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
