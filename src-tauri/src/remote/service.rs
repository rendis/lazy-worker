//! The target side of remote control as the app uses it: the peers, the log, the managed lines,
//! and the socket server, kept in step when a device is removed or all access is cut.

use super::{
    authorized_keys::AuthorizedKeys,
    client::{Clients, SshTransport},
    controlled::{Controlled, SshProbe, Store},
    destination::Destination,
    files::{self, Files, Uploads},
    icons::Icons,
    identity::{self, DeviceId},
    known_hosts,
    log::{Entry, Log},
    mirror,
    mirror_quick,
    pair_client,
    pake::{Own, OwnDevice},
    pairing::{Opened, Pairing},
    peers::{clean_name, Peer, PeerPermissions, Peers},
    route::Route,
    now,
    server::{Handler, ScreenServe, Server, StreamServe},
    screen,
    smooth::Smooth,
    shell::{self, Watch},
    ssh, Layout,
};
use crate::{
    apps,
    capabilities::{Capability, Level},
    devices::{self, Controller, FilesGrant, FilesMode, FilesScope, FilesView, KeysWarning, Remote, ShellGrant, ShellUntil, Socket},
    dispatch::{self, Origin, Request},
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

/// How often the grants are checked against the wall clock, and so how late a shell can outlive its end.
const TICK: Duration = Duration::from_secs(2);
/// A device that answers is asked for its tailnet address at most this often.
const TAILNET_EVERY: Duration = Duration::from_secs(10 * 60);
/// The longest grant that can be asked for, in minutes: one day.
pub const MAX_SHELL_MINUTES: u32 = 1440;
use tauri::{AppHandle, Manager};

/// Runs a remote request through the dispatcher that the webview uses.
struct Dispatcher(AppHandle);

impl Handler for Dispatcher {
    fn handle(&self, origin: Origin, request: Request) -> Result<Value, &'static str> {
        tauri::async_runtime::block_on(dispatch::handle(&self.0, origin, request))
    }

    fn shell_started(&self, peer: &str) {
        if let Some(service) = self.0.try_state::<Service>() {
            service.shell_started(peer);
        }
    }

    fn askpass(&self, caller: Option<&super::askpass::Caller>, prompt: &str) -> Result<super::device_key::Secret, &'static str> {
        self.0.try_state::<Service>().ok_or("askpassNoKey")?.askpass(caller, prompt)
    }

    fn attach(&self, peer: &str, token: &str) -> Result<StreamServe, &'static str> {
        self.0.try_state::<Service>().ok_or("shellUnavailable")?.attach(peer, token)
    }

    fn shell_ended(&self, peer: &str) {
        if let Some(service) = self.0.try_state::<Service>() {
            service.shell_ended(peer);
        }
    }

    /// The saved provider server, served by the providers of this app with the key of this Mac, while
    /// its gateway is on here. A server that is off serves nobody (`providerOff`).
    fn provider_stream(&self, peer: &str, server: &str) -> Result<StreamServe, &'static str> {
        provider_serve(&self.0, peer, server)
    }

    fn controls_held(&self, peer: &str) -> bool {
        self.0.try_state::<Service>().and_then(|service| service.device(peer)).is_some_and(|device| device.held)
    }

    /// The Pass-through of this Mac, while it is on. A target it refuses is a security event, with
    /// its code only: the host stays in the request log in memory.
    fn pass_through_stream(&self, peer: &str) -> Result<StreamServe, &'static str> {
        pass_through_serve(&self.0, peer)
    }

    /// The screen of this device, while it is on. The server checked Screen.
    fn screen_stream(&self, _peer: &str) -> Result<ScreenServe, &'static str> {
        screen::serve_stream()
    }

    /// One application of this device, for a device that may use it (`mirror::serve`), while fewer than
    /// `MAX_MIRRORS_PER_PEER` of that device's are shown.
    fn mirror_stream(&self, peer: &str) -> Result<StreamServe, &'static str> {
        let service = self.0.try_state::<Service>().ok_or(crate::platform::MIRROR_FAILED)?;
        let running = service.running()?;
        let slot = mirror::Served::take(&running.served, peer, super::server::MAX_MIRRORS_PER_PEER)?;
        let system = self.0.try_state::<crate::platform::System>().ok_or(crate::platform::MIRROR_FAILED)?.app_mirror.clone();
        let smooth = running.smooth.get().cloned();
        let (log, name) = (running.log.clone(), running.peers.get(peer).map(|peer| peer.name));
        let (handle, peer) = (self.0.clone(), peer.to_owned());
        Ok(Box::new(move |stream| {
            let changed = || smooth.iter().for_each(|smooth| smooth.recompute());
            changed();
            // Without its way to end it, nothing is shared: a terminal must end with the shell grant.
            let Ok(closing) = stream.try_clone() else {
                stream.end();
                drop(slot);
                return changed();
            };
            slot.closes(move || closing.end());
            let entry = |request: &str, outcome: &str, bundle: &str| Entry::new(Some(&peer), name.as_deref(), request, outcome).with_detail(bundle);
            // A terminal is the shell (`mirror::admit`); `end_shell` ends it with the grant.
            let find = |bundle: &str| {
                let shell = || handle.try_state::<Service>().and_then(|service| service.shell_of(&peer)).is_some();
                let found = mirror::admit(apps::path_of(bundle), system.runs_commands(bundle), &slot, shell);
                if found == Err(crate::platform::MIRROR_NEEDS_SHELL) {
                    let _ = log.append(&entry("appMirrorStreamRefused", crate::platform::MIRROR_NEEDS_SHELL, bundle));
                }
                // The desktop app of an AI client opens as Open of Open my apps does: by its saved route.
                let path = found?;
                if let Some(routes) = handle.try_state::<apps::Routes>() {
                    if let Err(code) = routes.0.open(bundle) {
                        let _ = log.append(&entry("appMirrorStreamRefused", code, bundle));
                        return Err(code);
                    }
                }
                Ok(path)
            };
            // The log of this device says which application was used and until when, with ids only. A device
            // repeats these as often as it likes, so they are activity events, counted per minute.
            let shared = Mutex::new(None::<String>);
            let started = |bundle: &str| {
                let _ = log.append(&entry("appMirrorUse", "ok", bundle));
                *shared.lock().unwrap_or_else(|error| error.into_inner()) = Some(bundle.to_owned());
            };
            let exit = mirror::serve(stream, &*system, &find, &started);
            if let Some(bundle) = shared.into_inner().unwrap_or_else(|error| error.into_inner()) {
                // How the program ended goes with the application, so a close always has a reason.
                let detail = exit.map_or(bundle.clone(), |exit| format!("{bundle} · {exit}"));
                let _ = log.append(&entry("appMirrorUseEnd", "ok", &detail));
            }
            drop(slot);
            changed();
        }))
    }

    /// The link of the device that controls this one. It stays here while apps here open streams in
    /// it (`hub_channels`).
    fn hub_link(&self, peer: &str, service: &super::stream::Service) -> Result<StreamServe, &'static str> {
        let channels = self.0.try_state::<Service>().ok_or("hubUnavailable")?.running()?.hub_channels.clone();
        let (app, peer, service) = (self.0.clone(), peer.to_owned(), service.clone());
        Ok(Box::new(move |stream| {
            channels.hold_with(&peer, service, stream.into_inner(), |up| {
                let _ = tauri::Emitter::emit_to(&app, "main", super::hub_channels::CHANGED_EVENT, ());
                if up {
                    if let Some(guard) = app.try_state::<crate::dispatch::AppGuard>() {
                        guard.check_pending();
                    }
                    if let Some(summaries) = app
                        .try_state::<crate::Controller>()
                        .and_then(|controller| controller.lock().ok().map(|tools| tools.meetings.summaries()))
                    {
                        std::thread::spawn(move || summaries.resume());
                    }
                }
            });
        }))
    }
}

/// What the window of an application says until its first picture, in the language of the app, plus its idle auto-close setting.
pub fn waiting_words(app: &AppHandle) -> crate::platform::MirrorWords {
    let (spanish, close_after) = app
        .try_state::<crate::Controller>()
        .and_then(|controller| {
            controller.lock().ok().map(|tools| {
                let prefs = tools.activity.preferences();
                (crate::preferences::speaks_spanish(prefs.language), prefs.mirror_auto_close.minutes())
            })
        })
        .unwrap_or((false, 0));
    let base = if spanish { crate::platform::MirrorWords::SPANISH } else { crate::platform::MirrorWords::ENGLISH };
    base.with_close_after(close_after)
}

/// Serves a provider server of this Mac to the device `peer`, with the key of this Mac, while its
/// gateway is on. The key never leaves this Mac.
fn provider_serve(app: &AppHandle, peer: &str, server: &str) -> Result<StreamServe, &'static str> {
    let controller = app.try_state::<crate::Controller>().ok_or("providerInvalid")?;
    let tools = controller.lock().map_err(|_| "workerUnavailable")?;
    let saved = tools
        .activity
        .preferences()
        .providers
        .into_iter()
        .find(|saved| saved.id == server)
        .ok_or("providerInvalid")?;
    tools.providers.check_stream(server)?;
    let (providers, peer) = (tools.providers.clone(), peer.to_owned());
    Ok(Box::new(move |stream| providers.serve_stream(&saved, &peer, stream)))
}

/// Serves the Pass-through of this Mac to the device `peer`, while it is on, to the public internet
/// only. A target it refuses is a security event, with its code only.
fn pass_through_serve(app: &AppHandle, peer: &str) -> Result<StreamServe, &'static str> {
    let controller = app.try_state::<crate::Controller>().ok_or("passThroughOff")?;
    let streams = controller.lock().map_err(|_| "workerUnavailable")?.proxy.streams().ok_or("passThroughOff")?;
    let service = app.try_state::<Service>();
    let name = service.as_ref().and_then(|service| service.peer_name(peer).or_else(|| service.device(peer).map(|device| device.name)));
    let (app, peer) = (app.clone(), peer.to_owned());
    Ok(Box::new(move |stream| {
        if let Some(code) = streams.serve(&peer, name, stream) {
            if let Some(service) = app.try_state::<Service>() {
                service.record(Entry::new(Some(&peer), None, "passThroughStreamRefused", code));
            }
        }
    }))
}

/// Opens the links of this hub, each on an SSH connection of its own.
struct SshOpener(Arc<super::stream::SshStreams>);

impl super::hub::LinkOpener for SshOpener {
    fn open(&self, device: &str, service: &super::stream::Service) -> Result<crate::providers::DeviceStream, &'static str> {
        self.0.open_link(device, service)
    }
}

/// The app around the links of this hub: what it shares with each device it controls, and how.
struct HubApp(AppHandle);

impl HubApp {
    /// What this hub shares with the devices it controls (`hub_wanted`).
    fn shared_with(&self, devices: &[Controlled], bridges: std::collections::HashMap<String, super::hub::Bridge>) -> std::collections::HashMap<String, super::hub::Wanted> {
        if devices.is_empty() {
            return std::collections::HashMap::new();
        }
        let Some(controller) = self.0.try_state::<crate::Controller>() else { return std::collections::HashMap::new() };
        let Ok((servers, providers, pass_through_on)) = controller
            .lock()
            .map(|mut tools| (tools.activity.preferences().providers, tools.providers.clone(), tools.proxy.status().mode != "off"))
        else {
            return std::collections::HashMap::new();
        };
        // Model names go with the share, so the device can launch with them. Never a key or an address.
        let servers = providers.shared(&servers, true);
        hub_wanted(devices, pass_through_on, &servers, &bridges)
    }
}

impl super::hub::HubServices for HubApp {
    fn wanted(&self) -> std::collections::HashMap<String, super::hub::Wanted> {
        let Some(service) = self.0.try_state::<Service>() else { return std::collections::HashMap::new() };
        let mut wanted = self.shared_with(&service.hub_devices(), service.bridges());
        // The devices that control this one, and that cannot be waited for: this one keeps their link open.
        for device in service.controllers_to_hold() {
            let entry = wanted.entry(device).or_insert_with(|| super::hub::Wanted { services: Vec::new(), shares: None });
            entry.services.push(super::stream::Service::Control);
        }
        wanted
    }

    fn shares_now(&self, device: &str, service: &super::stream::Service) -> bool {
        let Some(app) = self.0.try_state::<Service>() else { return false };
        if *service == super::stream::Service::Control {
            return app.keeps_control_link(device);
        }
        app.hub_covers(device, service)
            && match service {
                super::stream::Service::Provider(server) => self.0.try_state::<crate::Controller>().is_some_and(|controller| {
                    controller.lock().is_ok_and(|tools| tools.activity.preferences().providers.iter().any(|saved| saved.id == *server))
                }),
                super::stream::Service::PassThrough => true,
                super::stream::Service::Screen | super::stream::Service::UseApplication | super::stream::Service::Control => false,
                super::stream::Service::Bridged { .. } => {
                    super::hub::bridge_covers(device, service, &app.hub_devices(), &app.bridges())
                }
            }
    }

    fn ready(&self, device: &str, service: &super::stream::Service) -> Result<super::hub::Serve, &'static str> {
        match service {
            super::stream::Service::PassThrough => pass_through_serve(&self.0, device),
            super::stream::Service::Provider(server) => provider_serve(&self.0, device, server),
            super::stream::Service::Control => {
                let (app, device) = (self.0.clone(), device.to_owned());
                Ok(Box::new(move |stream| {
                    if let Some(Ok(server)) = app.try_state::<Service>().as_ref().and_then(|service| service.running().ok()).map(|running| running.server.as_ref()) {
                        server.serve_control(&device, stream);
                    }
                }))
            }
            super::stream::Service::Screen | super::stream::Service::UseApplication => Err("hubUnavailable"),
            // One stream on the link of this hub to the device that serves it, which checks Control and the
            // service again.
            super::stream::Service::Bridged { device: from, service: inner } => {
                let streams = self.0.try_state::<Service>().ok_or("hubUnavailable")?.device_streams()?;
                let target = match &**inner {
                    super::stream::Service::PassThrough => crate::providers::StreamTarget::PassThrough,
                    super::stream::Service::Provider(server) => crate::providers::StreamTarget::Provider(server),
                    _ => return Err("hubUnavailable"),
                };
                super::hub::bridge(streams.open(from, target)?, super::hub::BRIDGE_ANSWER)
            }
        }
    }

    fn push(&self, device: &str, shares: &Value) -> Result<(), &'static str> {
        let service = self.0.try_state::<Service>().ok_or("hubUnavailable")?;
        service.forward(device, &serde_json::json!({ "command": "setHubShares", "args": { "shares": shares } }))?;
        Ok(())
    }

    fn record(&self, device: &str, event: &str, outcome: &str, service: &super::stream::Service) {
        if let Some(app) = self.0.try_state::<Service>() {
            let name = app.device(device).map(|found| found.name);
            app.record(Entry::new(Some(device), name.as_deref(), event, outcome).with_detail(&service.argument()));
        }
    }
}

/// What this hub shares now with each device it controls: everything that is on here, and what it
/// bridges from the other devices it controls (`bridges`), less what the person here kept back from
/// that device. Only `devices`, the devices this Mac controls, get anything. A device with nothing on
/// for it is left out, so its links close.
fn hub_wanted(
    devices: &[Controlled],
    pass_through_on: bool,
    servers: &[crate::providers::SharedServer],
    bridges: &std::collections::HashMap<String, super::hub::Bridge>,
) -> std::collections::HashMap<String, super::hub::Wanted> {
    let on: Vec<String> = servers.iter().filter(|server| server.on).map(|server| server.id.clone()).collect();
    let mut wanted = std::collections::HashMap::new();
    for device in devices {
        let mut services = device.share.services(pass_through_on, &on);
        let (bridged_services, bridged) = super::hub::bridged_for(device, devices, bridges);
        services.extend(bridged_services);
        if services.is_empty() {
            continue;
        }
        let pass_through = !device.share.no_pass_through;
        let listed: Vec<_> = servers.iter().filter(|server| device.share.covers_provider(&server.id)).cloned().collect();
        let mut shares = serde_json::json!({
            "passThrough": pass_through,
            "passThroughOn": pass_through && pass_through_on,
            "providers": listed,
        });
        // Only when there is something, so a device of a version before bridging reads the rest.
        if !bridged.is_empty() {
            shares["bridged"] = serde_json::to_value(&bridged).unwrap_or(Value::Null);
        }
        wanted.insert(device.id.clone(), super::hub::Wanted { services, shares: Some(shares) });
    }
    wanted
}

/// How often the hub reads what each device it controls has on, to bridge it to the others.
const BRIDGE_TICK: Duration = Duration::from_secs(15);
/// How long the hub waits before it reads a device again that did not answer.
const BRIDGE_RETRY: Duration = Duration::from_secs(60);
/// How long one read of a device may take.
const BRIDGE_READ: Duration = Duration::from_secs(10);

/// What the devices this Mac controls have on, as the hub read it last, to bridge it.
#[derive(Default)]
struct Bridges {
    known: std::collections::HashMap<String, super::hub::Bridge>,
    /// A device that did not answer is read again after this.
    retry: std::collections::HashMap<String, Instant>,
}

/// What a device answered to `getSharedProviders`: what this hub may bridge, as the level of this
/// hub there grants it. `control` is the Providers capability there, and `usePassThrough` the
/// Pass-through one; a device of an older version answers only `control`, which then covers both.
/// With neither, nothing.
fn read_bridge(name: &str, answer: Value) -> Result<super::hub::Bridge, &'static str> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        servers: Vec<crate::providers::SharedServer>,
        pass_through: bool,
        #[serde(default)]
        control: bool,
        #[serde(default)]
        use_pass_through: Option<bool>,
    }
    let answer: Answer = serde_json::from_value(answer).map_err(|_| "remoteFailed")?;
    let use_pass_through = answer.use_pass_through.unwrap_or(answer.control);
    if !answer.control && !use_pass_through {
        return Err("notPermitted");
    }
    let mut providers: Vec<_> = if answer.control {
        answer.servers.into_iter().filter(|server| crate::providers::is_slug(&server.id)).collect()
    } else {
        Vec::new()
    };
    providers.truncate(crate::providers::MAX_SERVERS);
    Ok(super::hub::Bridge { name: clean_name(name), pass_through: answer.pass_through && use_pass_through, providers })
}

struct Running {
    layout: Layout,
    peers: Arc<Peers>,
    log: Arc<Log>,
    keys: Result<AuthorizedKeys, &'static str>,
    pairing: Arc<Pairing>,
    own: OwnDevice,
    /// The devices that this one controls. An error code when the file could not be opened.
    controlled: Result<Store, &'static str>,
    /// Where the devices are that this one keeps a link open to, so that they control it.
    homes: Store,
    /// The open sessions with those devices.
    clients: Clients,
    /// The icons of the applications of those devices.
    icons: Result<Icons, &'static str>,
    server: Result<Server, &'static str>,
    /// The open shell sessions and the changes of `~/.ssh/authorized_keys` seen during them.
    watch: Watch,
    /// The time of the last comparison of that file during a session.
    last_keys_check: AtomicU64,
    /// The devices whose line could not be written when their access shrank or ended. Each tick tries again.
    line_needs_rewrite: Mutex<HashSet<String>>,
    /// The home folder of this user, for the paths that Files never shares and for how paths are shown.
    home: Option<PathBuf>,
    /// The uploads that devices have in progress here.
    uploads: Arc<Uploads>,
    /// The tokens of the terminal shells that the person here asked for. See `attach`.
    shell_tokens: super::attach::Tokens,
    /// The links that the device controlling this one opened here, and what it shares.
    hub_channels: Arc<super::hub_channels::HubChannels>,
    /// The links this Mac keeps open to the devices it shares something with.
    hub: std::sync::OnceLock<super::hub::Hub>,
    /// The links of this Mac to the services of the devices it controls, and the ssh of its hub links.
    device_streams: Option<Arc<super::stream::SshStreams>>,
    /// The applications of devices that this Mac shows in a window now.
    mirrors: Arc<mirror::Mirrors>,
    /// The applications of this device that other devices show now.
    served: Arc<mirror::Served>,
    /// The applications of devices that startup Quick start opens. An error code when the file could not be opened.
    quick_apps: Result<mirror_quick::Marks, &'static str>,
    /// What startup Quick start still has to open in this run of the app.
    quick_pending: mirror_quick::Pending,
    /// Holds the system's side links while an application is shown, when the person asked for it.
    smooth: std::sync::OnceLock<Arc<Smooth>>,
    /// The screen listener of each device this Mac controls, while a screen of it is open.
    screens: Mutex<std::collections::HashMap<String, Arc<screen::Relay>>>,
    /// When each device this Mac controls was last asked for its tailnet address.
    tailnet_asked: Mutex<std::collections::HashMap<String, Instant>>,
    /// What the devices this Mac controls have on, which its hub bridges to the others.
    bridges: Mutex<Bridges>,
    /// The devices this Mac stopped controlling while they were out of reach. It asks each one to
    /// take its key out when it reaches it again.
    leaving: Result<super::leaving::Leaving, &'static str>,
    /// The sessions that carry those requests. They go to the saved addresses of the device only.
    leave_clients: Clients,
    /// When the pending removals were last tried, and whether a try is running.
    leaves_tried: Mutex<Option<Instant>>,
    leaves_running: AtomicBool,
    /// Held while one pending removal is tried, brought back, or dropped, so the three never race.
    leave_gate: Mutex<()>,
}

impl Running {
    /// A mirror started or ended here: the side links follow.
    fn mirrors_changed(&self) {
        if let Some(smooth) = self.smooth.get() {
            smooth.recompute();
        }
    }
}

/// What forgetting a device leaves undone. A device that answered took our key out itself. One out
/// of reach is asked when this Mac reaches it again (`pending`). One whose version does not know the
/// request keeps our key until the person there removes it (`remove_on_device`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Forgotten {
    pub remove_on_device: bool,
    pub pending: bool,
}

/// How long a device has to answer that it took our key out.
const LEAVE_WAIT: Duration = Duration::from_secs(8);
/// How often the devices that still hold our key are tried again.
const LEAVE_EVERY: Duration = Duration::from_secs(60);
/// How often the bell checks whether Remote Login accepts passwords.
const ACCESS_EVERY: Duration = Duration::from_secs(60);

/// The answer of a device that does not know `leaveDevice`: an older version.
fn leave_unsupported(code: &str) -> bool {
    matches!(code, "badRequest" | "argumentsInvalid")
}

/// True when the device refuses this Mac's key: it already took it out, so nothing is left to ask there.
fn already_left(code: &str) -> bool {
    code == "sshDenied"
}

/// True when a device was not asked for its tailnet address within `TAILNET_EVERY`.
fn tailnet_due(asked: Option<Instant>, now: Instant) -> bool {
    asked.is_none_or(|asked| now.saturating_duration_since(asked) >= TAILNET_EVERY)
}

/// The tailnet address in the answer of a device: a text, or nothing when it is on no tailnet.
/// `controlled::Store::set_tailnet` checks the text.
fn reported_tailnet(answer: &Value) -> Result<Option<&str>, &'static str> {
    match answer {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(text)),
        _ => Err("badRequest"),
    }
}

/// The longest version text that an icon is kept for.
const MAX_VERSION: usize = 64;

/// The bytes of the icon in the answer of a device: `{"png": "<base64>"}` and nothing else.
fn decode_icon(answer: &Value) -> Result<Vec<u8>, &'static str> {
    use base64::Engine;
    let text = answer
        .as_object()
        .filter(|object| object.len() == 1)
        .and_then(|object| object.get("png"))
        .and_then(Value::as_str)
        // Base64 grows the bytes by a third. The bytes are checked again before they are kept.
        .filter(|text| text.len() <= 4 * super::icons::MAX_BYTES / 3 + 8)
        .ok_or("appIconFailed")?;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|_| "appIconFailed")
}

/// The name of a device that the system does not name.
const UNNAMED: &str = "Unnamed device";

/// This device as a party of a pairing. It creates the identity when there is none.
fn own_device(layout: &Layout) -> Result<Own, &'static str> {
    // The key of this device lives in the Keychain, so a first launch waits for the setup guide.
    if !crate::keychain_gate::is_open() {
        return Err(crate::keychain_gate::WAITING);
    }
    let identity = identity::load_or_create(layout)?;
    let device = devices::this_device();
    let name = clean_name(&device.name);
    Ok(Own {
        id: identity.device_id,
        name: if name.is_empty() { UNNAMED.to_owned() } else { name },
        kind: device.kind,
        public_key: identity.public_key,
    })
}

/// Whether a device shows as online. A session that works says more than a check of the port. A device that
/// dials is there only while its link is: its last session knows of a cut only when something uses it again.
fn seen_online(device: &Controlled, session: bool, checked: Option<bool>) -> Option<bool> {
    if session && !device.held {
        Some(true)
    } else {
        checked
    }
}

/// Managed by the app. Holds an error code when the files could not be opened, so the Devices
/// view says why and no request is served.
pub struct Service(Result<Running, &'static str>);

impl Service {
    /// Opens the stores and starts the socket. Call it once, after the instance lock.
    pub fn start(app: &AppHandle, config_dir: &std::path::Path) -> Self {
        // Before the first link or listener: every stream needs several open files.
        crate::platform::raise_open_files();
        let home = app.path().home_dir().ok();
        // A preview must not reconcile or remove the installed app's grants, even on first launch.
        let helper = if cfg!(feature = "local-preview") {
            None
        } else {
            crate::platform::own_program().and_then(std::fs::canonicalize).ok()
        };
        let layout = Layout::open(config_dir, &std::env::temp_dir());
        let processes = app.state::<crate::platform::System>().processes.clone();
        // No other device can dial a system without a server for remote logins.
        let dials = !app.state::<crate::platform::System>().capabilities.remote_login;
        let service =
            Self(layout.and_then(|layout| Self::open(&layout, home, helper, Dispatcher(app.clone()), processes, dials)));
        if let Ok(running) = &service.0 {
            let system = app.state::<crate::platform::System>();
            system.app_mirror.keep_log(config_dir.join("remote").join("mirror.log"));
            let (wanted, close_after) = app
                .try_state::<crate::Controller>()
                .and_then(|tools| {
                    tools.lock().ok().map(|tools| {
                        let prefs = tools.activity.preferences();
                        (prefs.smooth_mirror, prefs.mirror_auto_close.minutes())
                    })
                })
                .unwrap_or((false, 0));
            running.mirrors.set_close_after(close_after);
            let _ = running.smooth.set(Smooth::new(system.link_priority.clone(), running.mirrors.clone(), running.served.clone(), wanted));
            if let Some(streams) = &running.device_streams {
                let _ = running.hub.set(super::hub::Hub::start(SshOpener(streams.clone()), HubApp(app.clone()), super::hub::LIMITS));
                let handle = app.clone();
                let _ = std::thread::Builder::new().name("hub-bridges".into()).spawn(move || loop {
                    if let Some(service) = handle.try_state::<Service>() {
                        service.refresh_bridges();
                    }
                    std::thread::sleep(BRIDGE_TICK);
                });
            }
        }
        // The wall clock ends the grants. A sleep of the Mac only delays the next tick.
        if service.0.is_ok() {
            let handle = app.clone();
            let _ = std::thread::Builder::new().name("shell-timer".into()).spawn(move || loop {
                std::thread::sleep(TICK);
                if let Some(service) = handle.try_state::<Service>() {
                    service.tick(now());
                    service.end_copies(&handle);
                    service.learn_tailnets(&handle);
                    service.retry_leaves(&handle);
                    service.open_quick_applications(&handle);
                    if let Some(guard) = handle.try_state::<crate::dispatch::AppGuard>() {
                        guard.check_pending();
                    }
                }
            });
            // Remote Login that accepts passwords is a live notice in the bell until it is protected or off.
            let handle = app.clone();
            let _ = std::thread::Builder::new().name("access-watch".into()).spawn(move || loop {
                let access = super::access::status();
                let open = access.remote_login == crate::devices::RemoteLogin::On
                    && access.password_login == crate::devices::PasswordLogin::Allowed;
                crate::inbox::set_live(
                    &handle,
                    crate::inbox::NewEntry {
                        kind: crate::inbox::Kind::Error,
                        key: "remoteOpenToPasswords".into(),
                        params: [("detail".to_owned(), "remoteOpenToPasswordsDetail".to_owned())].into(),
                        route: Some("devices:access".into()),
                        live: true,
                    },
                    open,
                );
                std::thread::sleep(ACCESS_EVERY);
            });
        }
        service
    }

    fn open(
        layout: &Layout,
        home: Option<PathBuf>,
        helper: Option<PathBuf>,
        handler: impl Handler,
        processes: Arc<dyn crate::platform::Processes>,
        dials: bool,
    ) -> Result<Running, &'static str> {
        let peers = Arc::new(Peers::open(layout.peers_file())?);
        let log = Arc::new(Log::open(layout.log_file())?);
        let own_home = home.clone();
        let keys = match (home, helper) {
            _ if dials => Ok(AuthorizedKeys::unused()),
            (Some(home), Some(helper)) => AuthorizedKeys::new(home, helper),
            (_, None) if cfg!(feature = "local-preview") => Err("previewControlDisabled"),
            _ => Err("helperPathInvalid"),
        };
        // A grant that ended while the app was not running is revoked before anything else.
        for id in peers.shell_expired(now()) {
            if let Some(peer) = peers.get(&id) {
                if peers.set_shell(&id, None).is_ok() {
                    let _ = log.append(&Entry::new(Some(&id), Some(&peer.name), "shellExpired", "ok"));
                }
            }
        }
        // The same for the files that a device was allowed to reach.
        for id in peers.files_expired(now()) {
            if let Some(peer) = peers.get(&id) {
                if peers.set_files(&id, None).is_ok() {
                    let _ = log.append(&Entry::new(Some(&id), Some(&peer.name), "filesExpired", "ok"));
                }
            }
        }
        // After a move of the app, the lines must name the new program, and a managed line that
        // this app did not write goes. A line of an older build that still carries `pty` is
        // written again without it.
        if let Ok(keys) = &keys {
            let _ = keys.refresh_all(&peers.list(), &peers.networks());
        }
        // A pairing line that is still there belongs to a window that ended with the last run.
        if let Ok(keys) = &keys {
            let _ = keys.remove_pairing();
        }
        let own: OwnDevice = {
            let layout = layout.clone();
            Arc::new(move || own_device(&layout))
        };
        let hub_channels = Arc::new(super::hub_channels::HubChannels::new(Some(log.clone())));
        let controlled = Store::open(
            layout.devices_file(),
            Arc::new(SshProbe::new(layout.clone(), hub_channels.clone())),
        );
        let homes = Store::open(layout.homes_file(), Arc::new(SshProbe::new(layout.clone(), hub_channels.clone())))?;
        let pairing = Pairing::new(peers.clone(), log.clone(), keys.clone(), own.clone());
        // On a system that no other device can dial, the person still gives the same code, and this device dials.
        let pairing = Arc::new(match dials {
            true => pairing.dialing(Arc::new(pair_client::Dialer::new(layout.clone(), homes.clone()))),
            false => pairing,
        });
        // The host file of a try or a pairing that a crash left behind, or of a device that is gone.
        if let Ok(store) = &controlled {
            let devices: Vec<DeviceId> = store.list().iter().chain(&homes.list()).filter_map(|device| DeviceId::parse(&device.id).ok()).collect();
            ssh::sweep_hosts(layout, &devices);
        }
        // New links ask the store which address of a device answers.
        let routes = controlled.as_ref().ok().cloned();
        let device_streams = routes.clone().map(|store| {
            let (homes, channels) = (homes.clone(), hub_channels.clone());
            let routes = Box::new(move |id: &str| {
                let store = if store.get(id).is_some() { &store } else { &homes };
                Route::to(&store.get(id).ok_or("notPaired")?, Some(store), &channels)
            });
            Arc::new(super::stream::SshStreams::new(layout.clone(), routes))
        });
        let server = Server::start(
            layout.socket_file(),
            peers.clone(),
            log.clone(),
            pairing.clone(),
            handler,
            processes,
        );
        Ok(Running {
            layout: layout.clone(),
            peers,
            log,
            keys,
            pairing,
            own,
            controlled,
            homes,
            clients: Clients::new(SshTransport::new(layout.clone(), routes, hub_channels.clone())),
            icons: Icons::open(layout.icons_dir()),
            server,
            watch: Watch::default(),
            last_keys_check: AtomicU64::new(now()),
            line_needs_rewrite: Mutex::default(),
            home: own_home,
            uploads: Arc::default(),
            shell_tokens: super::attach::Tokens::default(),
            hub_channels: hub_channels.clone(),
            hub: std::sync::OnceLock::new(),
            device_streams,
            mirrors: Arc::default(),
            served: Arc::default(),
            quick_apps: mirror_quick::Marks::open(layout.mirror_quick_file()),
            quick_pending: mirror_quick::Pending::default(),
            smooth: std::sync::OnceLock::new(),
            screens: Mutex::default(),
            tailnet_asked: Mutex::default(),
            bridges: Mutex::default(),
            leaving: super::leaving::Leaving::open(layout.leaving_file()),
            leave_clients: Clients::new(SshTransport::new(layout.clone(), None, hub_channels.clone())),
            leaves_tried: Mutex::default(),
            leaves_running: AtomicBool::new(false),
            leave_gate: Mutex::default(),
        })
    }

    #[cfg(test)]
    fn for_test(layout: &Layout, home: PathBuf, handler: impl Handler) -> Self {
        let helper = PathBuf::from("/Applications/Lazy Worker.app/Contents/MacOS/lazy-worker");
        Self(Self::open(layout, Some(home), Some(helper), handler, Arc::new(crate::platform::fake::Processes::default()), false))
    }

    fn running(&self) -> Result<&Running, &'static str> {
        self.0.as_ref().map_err(|code| *code)
    }

    pub fn socket(&self) -> Socket {
        match &self.0 {
            Err(error)
            | Ok(Running {
                server: Err(error), ..
            }) => Socket::unavailable(error),
            // Without a safe helper no line can be written, so no device can reach the socket.
            Ok(running) => match running
                .keys
                .as_ref()
                .map_err(|code| *code)
                .and_then(|keys| keys.trusted_helper())
            {
                Ok(_) => Socket::listening(),
                Err(code) => Socket::unavailable(code),
            },
        }
    }

    /// A device that this one controls.
    pub fn device(&self, id: &str) -> Option<Controlled> {
        match &self.0 {
            Ok(Running {
                controlled: Ok(store),
                ..
            }) => store.get(id),
            _ => None,
        }
    }

    /// Checks now whether a device that this one controls answers and lets this Mac in. A working
    /// session counts as an answer. It can wait a few seconds, so call it off the main thread.
    pub fn check_device(&self, id: &str) -> Result<bool, &'static str> {
        let Ok(Running {
            controlled: Ok(store),
            ..
        }) = &self.0
        else {
            return Err("unsupported");
        };
        let device = store.get(id).ok_or("notPaired")?;
        let reachable = store.check_now(&device);
        // A device that is there but refuses this Mac is not one to use: its session goes, so nothing reads it on.
        if store.refusal(id).is_some() {
            self.running()?.clients.close(id);
            return Ok(false);
        }
        Ok(reachable || self.running()?.clients.connected(id))
    }

    /// Sends a request to a device that this one controls, and returns its answer as it came.
    /// It waits for the device, so call it off the main thread.
    pub fn forward(&self, id: &str, request: &Value) -> Result<Value, &'static str> {
        let running = self.running()?;
        let device = self.device(id).ok_or("notPermitted")?;
        running.clients.call(&device, request)
    }

    /// `forward` with its own wait for the answer, for a request that may wait for the person there.
    pub fn forward_within(&self, id: &str, request: &Value, timeout: Duration) -> Result<Value, &'static str> {
        let running = self.running()?;
        let device = self.device(id).ok_or("notPermitted")?;
        let answer = running.clients.call_within(&device, request, timeout)?;
        // A session says which version the device runs: it is kept to show when the device does not answer.
        if request.get("command").and_then(Value::as_str) == Some("getSession") {
            if let (Ok(store), Some(version)) = (&running.controlled, answer.get("version").and_then(Value::as_str)) {
                let _ = store.note_version(id, version);
            }
        }
        Ok(answer)
    }

    /// Where an already-cached icon sits on disk, without making a network request.
    pub fn cached_icon_local(&self, id: &str, bundle_id: &str, version: &str) -> Option<String> {
        DeviceId::parse(id).ok()?;
        if !crate::platform::valid_bundle_id(bundle_id) || version.len() > MAX_VERSION {
            return None;
        }
        let running = self.running().ok()?;
        let icons = running.icons.as_ref().ok()?;
        icons
            .cached(id, bundle_id, version)
            .and_then(|path| path.to_str().map(str::to_owned))
    }

    /// Where the icon of an application of a device is kept. It asks the device for the icon when
    /// none is kept, and drops one that is not a small PNG. It waits for the device, so call it
    /// off the main thread.
    pub fn cached_icon(
        &self,
        id: &str,
        bundle_id: &str,
        version: &str,
    ) -> Result<String, &'static str> {
        DeviceId::parse(id)?;
        if !crate::platform::valid_bundle_id(bundle_id) || version.len() > MAX_VERSION {
            return Err("badRequest");
        }
        let running = self.running()?;
        let icons = running.icons.as_ref().map_err(|code| *code)?;
        self.device(id).ok_or("notPermitted")?;
        let path = match icons.cached(id, bundle_id, version) {
            Some(path) => path,
            None => {
                let answer = self.forward(
                    id,
                    &serde_json::json!({"command": "getAppIcon", "args": {"bundleId": bundle_id}}),
                )?;
                let png = decode_icon(&answer)?;
                icons.store(id, bundle_id, version, &png)?
            }
        };
        path.to_str().map(str::to_owned).ok_or("remoteIo")
    }

    /// Saves the applications that the Devices view shows first for a device that this one controls.
    pub fn set_pinned(&self, id: &str, bundle_ids: &[String]) -> Result<(), &'static str> {
        DeviceId::parse(id)?;
        let store = self.running()?.controlled.as_ref().map_err(|code| *code)?;
        store.set_pinned(id, bundle_ids)
    }

    /// This device as the other devices see it. It reads the system, so call it off the main thread.
    pub fn own_device(&self) -> impl FnOnce() -> Result<Own, &'static str> {
        let own = self.running().map(|running| running.own.clone());
        move || own.and_then(|own| own())
    }

    /// The name that a paired device has now.
    pub fn peer_name(&self, id: &str) -> Option<String> {
        self.running().ok()?.peers.get(id).map(|peer| peer.name)
    }

    /// Adds an entry to the log of remote access, with the name that the device has now.
    pub fn record(&self, mut entry: Entry) {
        let Ok(running) = self.running() else { return };
        if entry.name.is_none() {
            entry.name = entry.peer.as_deref().and_then(|id| running.peers.get(id)).map(|peer| peer.name);
        }
        let _ = running.log.append(&entry);
    }

    pub fn controllers(&self) -> Vec<Controller> {
        let Ok(running) = self.running() else {
            return Vec::new();
        };
        let connected = running
            .server
            .as_ref()
            .map(Server::connected)
            .unwrap_or_default();
        running
            .peers
            .list()
            .into_iter()
            // A device that this one controls and that may do nothing here is no controller.
            .filter(|peer| !self.only_keeps_its_link(peer))
            .map(|peer| Controller::new(&peer, connected.contains(&peer.id), running.home.as_deref()))
            .collect()
    }

    /// Sets the level of a device, Screen included. Returns the capabilities that it lost, so the
    /// caller can end what they started; the links that used them end here.
    pub fn set_permissions(&self, id: &str, level: Level) -> Result<Vec<Capability>, &'static str> {
        DeviceId::parse(id)?;
        let running = self.running()?;
        let name = running.peers.get(id).ok_or("notPaired")?.name;
        let before = running.peers.set_permissions(id, level.clone())?;
        let lost: Vec<Capability> = before.level.granted().lost(level.granted()).collect();
        // Screen covers the screen links here, so they end with it.
        if lost.contains(&Capability::Screen) {
            if let Ok(server) = &running.server {
                server.close_screens(id);
            }
        }
        // Use applications covers the application links here, so they end with it, and the programs behind them.
        if lost.contains(&Capability::UseApplications) {
            if let Ok(server) = &running.server {
                server.close_mirrors(id);
            }
        }
        // Pass-through and Providers cover the links to the services here, so they end with either.
        // A link that opens again is checked again, stream by stream.
        if lost.iter().any(|capability| matches!(capability, Capability::PassThrough | Capability::Providers)) {
            if let Ok(server) = &running.server {
                server.close_links(id);
            }
        }
        // Only a device with Hub here shares with this one, so its links end with it.
        if lost.contains(&Capability::Hub) {
            if let Ok(server) = &running.server {
                server.close_links(id);
            }
            running.hub_channels.stop_sharing(id);
        }
        if before.level != level.normalized() {
            let _ = running.log.append(&Entry::new(Some(id), Some(&name), "peerPermissions", "ok"));
        }
        Ok(lost)
    }

    /// Whether a device is paired and its level grants `capability` here.
    pub fn peer_allows(&self, id: &str, capability: Capability) -> bool {
        self.running()
            .ok()
            .and_then(|running| running.peers.get(id))
            .is_some_and(|peer| peer.permissions.allows(capability))
    }

    /// Whether a device is paired and may use the mailbox here.
    pub fn peer_may_use_mailbox(&self, id: &str) -> bool {
        self.peer_allows(id, Capability::Mailbox)
    }

    /// Whether a device is paired and may run actions here.
    pub fn peer_may_run_actions(&self, id: &str) -> bool {
        self.peer_allows(id, Capability::Actions)
    }

    /// Notes a line that must be written again, and tries on each tick until it works.
    fn line_failed(running: &Running, id: &str) {
        running
            .line_needs_rewrite
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(id.to_owned());
    }

    fn retry_lines(&self, running: &Running) {
        let ids: Vec<String> = running
            .line_needs_rewrite
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .cloned()
            .collect();
        for id in ids {
            // A device that is gone has its line removed. One that is still paired has it written as its grant says.
            let outcome = if running.peers.get(&id).is_some() {
                self.rewrite_line(running, &id)
            } else {
                running.keys.as_ref().map_err(|code| *code).and_then(|keys| keys.remove(&id))
            };
            if outcome.is_ok() {
                running
                    .line_needs_rewrite
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .remove(&id);
            }
        }
    }

    /// The device loses access first, in memory and on its open connections, and then its line goes.
    /// A line that cannot be removed is reported, and the device is gone either way.
    pub fn remove_peer(&self, id: &str) -> Result<(), &'static str> {
        DeviceId::parse(id)?;
        let running = self.running()?;
        // This device still controls it, over a link that needs its key here: it only loses what it may do.
        if self.device(id).is_some_and(|device| device.held) {
            return self.leave_only_its_link(id);
        }
        let peer = running.peers.remove(id)?.ok_or("notPaired")?;
        running.uploads.cancel_peer(id);
        running.hub_channels.forget(id);
        // This device stops dialing it.
        if running.homes.remove(id)?.is_some() {
            if let Some(hub) = running.hub.get() {
                hub.cut(id);
            }
            if self.device(id).is_none() {
                DeviceId::parse(id).and_then(|id| known_hosts::unpin(&running.layout, &id))?;
            }
        }
        if let Ok(server) = &running.server {
            server.close_peer(id);
        }
        let outcome = running
            .keys
            .as_ref()
            .map_err(|code| *code)
            .and_then(|keys| keys.remove(id));
        if outcome.is_err() {
            Self::line_failed(running, id);
        }
        let _ = running.log.append(&Entry::new(
            Some(id),
            Some(&peer.name),
            "removePeer",
            outcome.err().unwrap_or("ok"),
        ));
        outcome
    }

    /// Takes from a device everything that it may do here, and leaves its key.
    fn leave_only_its_link(&self, id: &str) -> Result<(), &'static str> {
        let running = self.running()?;
        let name = running.peers.get(id).ok_or("notPaired")?.name;
        let _ = self.revoke_shell(id);
        let _ = self.revoke_files(id);
        let outcome = self.set_permissions(id, Level::custom([])).map(|_| ());
        let _ = running.log.append(&Entry::new(Some(id), Some(&name), "removePeer", outcome.err().unwrap_or("ok")));
        outcome
    }

    /// Grants a full shell to a device for `minutes` (1 to 1440), or until it is turned off. The
    /// line of the device stays as it is: no line carries `pty`, and the helper there opens its own
    /// terminal while the grant lasts.
    pub fn grant_shell(&self, id: &str, minutes: Option<u32>) -> Result<ShellGrant, &'static str> {
        DeviceId::parse(id)?;
        if minutes.is_some_and(|minutes| !(1..=MAX_SHELL_MINUTES).contains(&minutes)) {
            return Err("shellDurationInvalid");
        }
        let running = self.running()?;
        let name = running.peers.get(id).ok_or("notPaired")?.name;
        let until = minutes.map_or(ShellUntil::OFF, |minutes| {
            ShellUntil::At(now() + u64::from(minutes) * 60)
        });
        running.peers.set_shell(id, Some(until))?;
        let _ = running.log.append(&Entry::new(Some(id), Some(&name), "shellGranted", "ok"));
        Ok(ShellGrant { until })
    }

    /// Ends the shell of a device now.
    pub fn revoke_shell(&self, id: &str) -> Result<(), &'static str> {
        DeviceId::parse(id)?;
        self.end_shell(self.running()?, id, "shellRevoked")
    }

    /// Whether a restart would cut remote work short here: a device has a shell open on this one, this app relays a
    /// shell to a device it controls, or a device uploads to this one.
    pub fn busy(&self) -> (bool, bool) {
        let Ok(running) = self.running() else { return (false, false) };
        (running.watch.active() || super::attach::relaying(), running.uploads.active())
    }

    /// The shell that a device has now, as it is told in `GetSession`.
    pub fn shell_of(&self, id: &str) -> Option<ShellGrant> {
        let peer = self.running().ok()?.peers.get(id)?;
        peer.shell_until
            .filter(|until| until.active(now()))
            .map(|until| ShellGrant { until })
    }

    /// Lets a device reach files here, for `minutes` (1 to 1440) or until the person turns it off.
    /// `folders` holds the folders the person chose, and is ignored for the whole disk. Only the
    /// person at this device grants it. Uploads that the device had in progress end first.
    pub fn grant_files(
        &self,
        id: &str,
        scope: FilesScope,
        folders: &[String],
        mode: FilesMode,
        minutes: Option<u32>,
    ) -> Result<FilesView, &'static str> {
        DeviceId::parse(id)?;
        if minutes.is_some_and(|minutes| !(1..=MAX_SHELL_MINUTES).contains(&minutes)) {
            return Err("shellDurationInvalid");
        }
        let running = self.running()?;
        let name = running.peers.get(id).ok_or("notPaired")?.name;
        let protected = self.protected(running);
        let checked = match scope {
            FilesScope::Folders => files::check_folders(folders, running.home.as_deref(), &protected),
            FilesScope::Home => running
                .home
                .as_deref()
                .and_then(|home| fs::canonicalize(home).ok())
                .filter(|home| home.is_dir() && !protected.iter().any(|path| home.starts_with(path)))
                .and_then(|home| home.to_str().map(|home| vec![home.to_owned()]))
                .ok_or("filesFolderInvalid"),
            FilesScope::Disk => Ok(Vec::new()),
        };
        let folders = match checked {
            Ok(folders) => folders,
            Err(code) => {
                let _ = running.log.append(&Entry::new(Some(id), Some(&name), "filesGranted", code));
                return Err(code);
            }
        };
        let until = minutes.map_or(ShellUntil::OFF, |minutes| ShellUntil::At(now() + u64::from(minutes) * 60));
        let grant = FilesGrant { scope, folders, mode, until };
        let result = running.peers.set_files(id, Some(grant.clone()));
        if let Err(code) = result {
            let _ = running.log.append(&Entry::new(Some(id), Some(&name), "filesGranted", code));
            return Err(code);
        }
        running.uploads.cancel_peer(id);
        let scope_name = match scope {
            FilesScope::Disk => "disk",
            FilesScope::Home => "home",
            FilesScope::Folders => "folders",
        };
        let mode_name = if mode == FilesMode::ReadWrite { "readWrite" } else { "read" };
        let _ = running.log.append(
            &Entry::new(Some(id), Some(&name), "filesGranted", "ok").with_file(&format!("{scope_name} {mode_name}"), None),
        );
        Ok(FilesView {
            scope,
            folders: grant.folders.iter().map(|folder| files::tilde(folder, running.home.as_deref())).collect(),
            mode,
            until,
        })
    }

    /// Reads each protected location that a grant reaches, one after the other, so the system asks its
    /// privacy questions now, while the person is at this device. It waits for the answers.
    pub fn files_privacy(&self, view: &FilesView) -> Vec<files::Checked> {
        let Ok(running) = self.running() else { return Vec::new() };
        let home = running.home.as_deref();
        let folders: Vec<String> = view
            .folders
            .iter()
            .map(|folder| match (folder.strip_prefix("~"), home) {
                (Some(rest), Some(home)) => format!("{}{rest}", home.display()),
                _ => folder.clone(),
            })
            .collect();
        let documents = crate::platform::documents();
        let volumes = if view.scope == FilesScope::Home { Vec::new() } else { documents.guarded_disks() };
        let protected = home.map(|home| documents.guarded_places(home)).unwrap_or_default();
        // A system that asks nothing has no answer to show.
        if volumes.is_empty() && protected.is_empty() {
            return Vec::new();
        }
        files::touch_locations(&files::privacy_locations(view.scope, &folders, protected, &volumes), home)
    }

    /// Ends the files that a device may reach, and the uploads it has in progress, now.
    pub fn revoke_files(&self, id: &str) -> Result<(), &'static str> {
        DeviceId::parse(id)?;
        self.end_files(self.running()?, id, "filesRevoked")
    }

    fn end_files(&self, running: &Running, id: &str, event: &str) -> Result<(), &'static str> {
        let name = running.peers.get(id).ok_or("notPaired")?.name;
        if running.peers.set_files(id, None)?.is_none() {
            return Ok(());
        }
        running.uploads.cancel_peer(id);
        let _ = running.log.append(&Entry::new(Some(id), Some(&name), event, "ok"));
        Ok(())
    }

    fn protected(&self, running: &Running) -> Vec<PathBuf> {
        let program = crate::platform::own_program().ok();
        files::protected_paths(running.layout.remote_dir().parent(), running.home.as_deref(), program.as_deref())
    }

    /// What one device may do with files here, read just now. A device that has no grant, or whose
    /// grant ended, gets `notPermitted`, and its uploads end.
    pub fn files_for(&self, id: &str) -> Result<Files, &'static str> {
        let running = self.running()?;
        let peer = running.peers.get(id).ok_or("notPaired")?;
        let Some(grant) = peer.files_grant.filter(|grant| grant.until.active(now())) else {
            running.uploads.cancel_peer(id);
            return Err("notPermitted");
        };
        Ok(Files {
            grant,
            peer: peer.id,
            name: peer.name,
            protected: self.protected(running),
            startup: files::startup_paths(running.home.as_deref()),
            uploads: running.uploads.clone(),
            log: Some(running.log.clone()),
        })
    }

    /// The folders that a device may reach here, as that device reads them.
    pub fn files_share(&self, id: &str) -> Value {
        let Ok(running) = self.running() else { return serde_json::json!({ "on": false }) };
        let peer = running.peers.get(id);
        files::share_view(peer.as_ref().and_then(|peer| peer.files_grant.as_ref()), running.home.as_deref())
    }

    /// Opens streams to the provider servers and the Pass-through of the devices that this one controls.
    pub fn device_streams(&self) -> Result<std::sync::Arc<dyn crate::providers::DeviceStreams>, &'static str> {
        let running = self.running()?;
        let streams = running.device_streams.clone().ok_or_else(|| running.controlled.as_ref().err().copied().unwrap_or("remoteUnavailable"))?;
        Ok(streams)
    }

    /// The devices this Mac controls, which are the only ones that its hub shares with.
    fn hub_devices(&self) -> Vec<Controlled> {
        self.running().ok().and_then(|running| running.controlled.as_ref().ok().map(Store::list))
            .unwrap_or_default()
    }

    /// Whether the peer `id` is here only to keep the link by which this device controls it: it may do nothing.
    fn only_keeps_its_link(&self, peer: &Peer) -> bool {
        self.device(&peer.id).is_some_and(|device| device.held)
            && peer.permissions.is_nothing()
            && !peer.shell_until.is_some_and(|until| until.active(now()))
    }

    /// Whether this device keeps a link open to `device`: the person here let that one in, and it cannot dial.
    fn keeps_control_link(&self, device: &str) -> bool {
        self.running().is_ok_and(|running| running.homes.get(device).is_some() && running.peers.get(device).is_some())
    }

    /// The devices that this one keeps a link open to, so that they control it.
    fn controllers_to_hold(&self) -> Vec<String> {
        let Ok(running) = self.running() else { return Vec::new() };
        running.homes.list().into_iter().map(|home| home.id).filter(|id| running.peers.get(id).is_some()).collect()
    }

    /// Whether this Mac shares `service` with `device`, when it is on here: only with a device it
    /// controls, and only what the person here did not keep back.
    fn hub_covers(&self, device: &str, service: &super::stream::Service) -> bool {
        self.device(device).is_some_and(|found| found.share.covers(service))
    }

    /// Saves what this Mac keeps back from a device it controls, and applies it at once: a service
    /// kept back loses its link, and every connection in it. Only the person here sets it.
    pub fn set_hub_share(&self, id: &str, share: &super::controlled::Share) -> Result<(), &'static str> {
        DeviceId::parse(id)?;
        let running = self.running()?;
        let store = running.controlled.as_ref().map_err(|code| *code)?;
        let device = store.get(id).ok_or("notPaired")?;
        if device.share == *share {
            return Ok(());
        }
        store.set_share(id, share)?;
        let _ = running.log.append(&Entry::new(Some(id), Some(&device.name), "hubShareChanged", "ok"));
        if let Some(hub) = running.hub.get() {
            hub.sync_now();
        }
        Ok(())
    }

    /// Asks each device this Mac controls that answers now for its tailnet address, at most once in
    /// `TAILNET_EVERY`, each on a thread of its own. It is only data: it becomes the third address
    /// that `controlled::Store` tries, and the pinned host key still decides which host is the device.
    fn learn_tailnets(&self, app: &AppHandle) {
        let Ok(running) = self.running() else { return };
        let Ok(store) = &running.controlled else { return };
        let now = Instant::now();
        let due: Vec<String> = {
            let mut asked = running.tailnet_asked.lock().unwrap_or_else(|error| error.into_inner());
            let devices = store.list();
            asked.retain(|id, _| devices.iter().any(|device| device.id == *id));
            let due: Vec<String> = devices
                .into_iter()
                .filter(|device| store.known_online(&device.id) || running.clients.connected(&device.id))
                .filter(|device| tailnet_due(asked.get(&device.id).copied(), now))
                .map(|device| device.id)
                .collect();
            for id in &due {
                asked.insert(id.clone(), now);
            }
            due
        };
        for id in due {
            let handle = app.clone();
            let _ = std::thread::Builder::new().name("remote-tailnet".into()).spawn(move || {
                let Some(service) = handle.try_state::<Service>() else { return };
                let Ok(Running { controlled: Ok(store), .. }) = service.running() else { return };
                // An older device does not know the request. Only an answer changes what is saved.
                if let Ok(answer) = service.forward(&id, &serde_json::json!({ "command": "getTailnetAddress" })) {
                    if let Ok(reported) = reported_tailnet(&answer) {
                        let _ = store.set_tailnet(&id, reported);
                    }
                }
            });
        }
    }

    /// Ends the copied lines whose route ended: a device this Mac no longer controls, or a service that
    /// a hub no longer shares with this device.
    fn end_copies(&self, app: &AppHandle) {
        use crate::providers::Scope;
        let Some(providers) = app.try_state::<crate::Controller>().and_then(|controller| controller.lock().ok().map(|tools| tools.providers.clone())) else {
            return;
        };
        providers.end_copies(|copy| match &copy.scope {
            Scope::Here => true,
            Scope::Device(id) => self.device(id).is_some(),
            Scope::Hub { hub, service } => {
                let shared = super::stream::Service::parse_shared(service);
                self.hub_share(hub).is_some_and(|shares| shared.is_some_and(|shared| shares.covers(&shared)))
            }
        });
    }

    /// Looks at what this Mac shares again, after a provider server or the Pass-through changed.
    pub fn hub_changed(&self) {
        if let Some(hub) = self.running().ok().and_then(|running| running.hub.get()) {
            hub.sync();
        }
    }

    /// Keeps what the device `hub`, which controls this one, shares with it now. Data only. A service of
    /// this device that a hub would bridge back to it is dropped.
    pub fn set_hub_shares(&self, hub: &str, mut shares: super::hub_channels::HubShares) -> Result<super::hub_channels::HubShares, &'static str> {
        DeviceId::parse(hub)?;
        let running = self.running()?;
        running.peers.get(hub).filter(|peer| peer.permissions.allows(Capability::Hub)).ok_or("notPermitted")?;
        let own = (running.own)().map(|own| own.id.as_str().to_owned()).ok();
        shares.bridged.retain(|bridged| own.as_deref() != Some(bridged.device.as_str()));
        Ok(running.hub_channels.set_shares(hub, shares))
    }

    /// What the devices this Mac controls have on, as its hub read it last.
    fn bridges(&self) -> std::collections::HashMap<String, super::hub::Bridge> {
        self.running().ok().and_then(|running| running.bridges.lock().ok().map(|bridges| bridges.known.clone())).unwrap_or_default()
    }

    /// Reads what each device this Mac controls has on, with its Control there (`getSharedProviders`),
    /// so the hub bridges it to the other devices it controls. With one device or none, there is
    /// nothing to bridge and nothing is read. What ends a bridge (Control lost there, the device
    /// gone or not answering) is logged once, and the hub looks at its links again at once.
    fn refresh_bridges(&self) {
        let Ok(running) = self.running() else { return };
        let devices = self.hub_devices();
        let now = Instant::now();
        let due: Vec<Controlled> = match running.bridges.lock() {
            Ok(bridges) if devices.len() >= 2 => {
                devices.iter().filter(|device| bridges.retry.get(&device.id).is_none_or(|at| *at <= now)).cloned().collect()
            }
            _ => Vec::new(),
        };
        let mut read: Vec<(String, String, Result<super::hub::Bridge, &'static str>)> = Vec::new();
        for device in due {
            let answer = self.forward_within(&device.id, &serde_json::json!({ "command": "getSharedProviders" }), BRIDGE_READ);
            read.push((device.id.clone(), device.name.clone(), answer.and_then(|answer| read_bridge(&device.name, answer))));
        }
        let mut ended: Vec<(String, String, &'static str)> = Vec::new();
        let changed = {
            let Ok(mut bridges) = running.bridges.lock() else { return };
            let before = bridges.known.clone();
            // A device this Mac no longer controls is forgotten, and with one device there is no bridge.
            let kept: HashSet<&str> = if devices.len() >= 2 { devices.iter().map(|device| device.id.as_str()).collect() } else { HashSet::new() };
            bridges.known.retain(|id, _| kept.contains(id.as_str()));
            bridges.retry.retain(|id, _| kept.contains(id.as_str()));
            for (id, name, outcome) in read {
                match outcome {
                    Ok(bridge) => {
                        bridges.retry.remove(&id);
                        bridges.known.insert(id, bridge);
                    }
                    Err(code) => {
                        if bridges.known.remove(&id).is_some_and(|old| !old.is_empty()) {
                            ended.push((id.clone(), name, code));
                        }
                        bridges.retry.insert(id, now + BRIDGE_RETRY);
                    }
                }
            }
            for (id, old) in &before {
                if !bridges.known.contains_key(id) && !old.is_empty() && !ended.iter().any(|(ended, _, _)| ended == id) {
                    ended.push((id.clone(), old.name.clone(), "notPaired"));
                }
            }
            bridges.known != before
        };
        for (id, name, code) in ended {
            let _ = running.log.append(&Entry::new(Some(&id), Some(&name), "hubBridgeEnded", code));
        }
        if changed {
            if let Some(hub) = running.hub.get() {
                hub.sync();
            }
        }
    }

    /// Whether the link of a hub for a service is up now.
    pub fn hub_ready(&self, hub: &str, service: &super::stream::Service) -> bool {
        self.running().is_ok_and(|running| running.hub_channels.ready(hub, service))
    }

    /// The connections that the Pass-through link carries now, never what they carry: on this hub, the
    /// link of each device it controls; on this device, the link of each hub that controls it.
    pub fn link_streams(&self) -> LinkStreams {
        use super::stream::Service as Shared;
        let mut counts = LinkStreams { limit: super::mux::MAX_STREAMS, ..LinkStreams::default() };
        let Ok(running) = self.running() else { return counts };
        if let Some(hub) = running.hub.get() {
            for device in self.hub_devices() {
                let streams = hub.streams(&device.id, &Shared::PassThrough);
                if streams > 0 {
                    counts.devices.insert(device.id, streams);
                }
            }
        }
        for (hub, _) in running.hub_channels.all_shares() {
            let streams = running.hub_channels.streams(&hub, &Shared::PassThrough);
            if streams > 0 {
                counts.hubs.insert(hub, streams);
            }
        }
        counts
    }

    /// What each device that controls this one shares with it, with its name as this device knows it.
    pub fn hub_shares(&self) -> Vec<(String, String, super::hub_channels::HubShares)> {
        let Ok(running) = self.running() else { return Vec::new() };
        running
            .hub_channels
            .all_shares()
            .into_iter()
            .filter_map(|(hub, shares)| {
                let peer = running.peers.get(&hub).filter(|peer| peer.permissions.allows(Capability::Hub))?;
                Some((hub, peer.name, shares))
            })
            .collect()
    }

    /// What one device that controls this one shares with it now.
    pub fn hub_share(&self, hub: &str) -> Option<super::hub_channels::HubShares> {
        let running = self.running().ok()?;
        running.peers.get(hub).filter(|peer| peer.permissions.allows(Capability::Hub))?;
        running.hub_channels.shares(hub)
    }

    /// Whether `hub` is a paired device whose level here grants Hub.
    pub fn hub_controls(&self, hub: &str) -> bool {
        self.peer_allows(hub, Capability::Hub)
    }

    /// The streams of a launch here whose route goes to a device that controls this one.
    pub fn hub_streams(&self) -> Result<Arc<dyn crate::providers::DeviceStreams>, &'static str> {
        self.hub_streams_via(None)
    }

    /// The same, or with `via`, the streams to a service of that other device, which the hub bridges.
    pub fn hub_streams_via(&self, via: Option<String>) -> Result<Arc<dyn crate::providers::DeviceStreams>, &'static str> {
        let channels = self.running()?.hub_channels.clone();
        Ok(match via {
            None => Arc::new(super::hub_channels::HubStreams(channels)),
            Some(via) => Arc::new(super::hub_channels::BridgedStreams(channels, via)),
        })
    }

    /// The Pass-through that a hub shares with this device now, its own or (`via`) the one of another device that it
    /// bridges. Refuses when the hub is not permitted, does not share it, or has it off. Its link may be down.
    pub fn hub_pass_through_service(&self, hub: &str, via: Option<&str>) -> Result<super::stream::Service, &'static str> {
        use super::stream::Service as Shared;
        let shared = self.hub_share(hub).ok_or("hubNotShared")?;
        match via {
            // The hub bridges only a Pass-through that is on there.
            Some(via) if shared.bridged_from(via).is_some_and(|bridged| bridged.pass_through) => Ok(Shared::bridged(via, Shared::PassThrough)),
            None if shared.pass_through && shared.pass_through_on => Ok(Shared::PassThrough),
            None if shared.pass_through => Err("passThroughOffOn"),
            _ => Err("hubNotShared"),
        }
    }

    /// The streams to that Pass-through, for a request that must not wait for a link that is down.
    pub fn hub_pass_through_streams(&self, hub: &str, via: Option<&str>) -> Result<Arc<dyn crate::providers::DeviceStreams>, &'static str> {
        let service = self.hub_pass_through_service(hub, via)?;
        if !self.hub_ready(hub, &service) {
            return Err("hubChannelUnavailable");
        }
        self.hub_streams_via(via.map(str::to_owned))
    }

    /// Writes the line of a peer again, as its access says.
    fn rewrite_line(&self, running: &Running, id: &str) -> Result<(), &'static str> {
        let peer = running.peers.get(id).ok_or("notPaired")?;
        running
            .keys
            .as_ref()
            .map_err(|code| *code)
            .and_then(|keys| keys.install(&peer, &running.peers.networks()))
    }

    /// Takes the grant away, ends the open shell sessions, and writes every managed line again. The
    /// access ends first, in memory and on the open connections. Does nothing when there is no grant.
    fn end_shell(&self, running: &Running, id: &str, event: &str) -> Result<(), &'static str> {
        let name = running.peers.get(id).ok_or("notPaired")?.name;
        if running.peers.set_shell(id, None)?.is_none() {
            return Ok(());
        }
        if let Ok(server) = &running.server {
            server.close_shell(id);
            // A terminal that the device uses in a window is the shell too, so it ends with it. Its other
            // applications stay.
            running.served.end_commands(id);
        }
        // Warn about what the shell changed before the lines are written again, and then write
        // every managed line, so a line that the shell planted with our comment goes too.
        self.compare_keys(running, |digest| running.watch.check(digest, now()));
        let outcome = running
            .keys
            .as_ref()
            .map_err(|code| *code)
            .and_then(|keys| keys.refresh_all(&running.peers.list(), &running.peers.networks()));
        if outcome.is_err() {
            Self::line_failed(running, id);
        }
        let _ = running.log.append(&Entry::new(
            Some(id),
            Some(&name),
            event,
            outcome.err().unwrap_or("ok"),
        ));
        outcome
    }

    /// Ends the grants whose time has come, and compares `authorized_keys` once a minute while a
    /// shell is open. The timer calls it with the wall clock.
    pub fn tick(&self, at: u64) {
        let Ok(running) = self.running() else { return };
        for id in running.peers.shell_expired(at) {
            let _ = self.end_shell(running, &id, "shellExpired");
        }
        for id in running.peers.files_expired(at) {
            let _ = self.end_files(running, &id, "filesExpired");
        }
        running.uploads.sweep(Instant::now(), |peer| {
            running.peers.get(peer).is_some_and(|peer| {
                peer.files_grant
                    .is_some_and(|grant| grant.mode == FilesMode::ReadWrite && grant.until.active(now()))
            })
        });
        self.retry_lines(running);
        let last = running.last_keys_check.load(Ordering::Relaxed);
        if running.watch.active() && at.saturating_sub(last) >= shell::CHECK_EVERY.as_secs() {
            running.last_keys_check.store(at, Ordering::Relaxed);
            self.compare_keys(running, |digest| running.watch.check(digest, at));
        }
    }

    /// The hash of the lines of `authorized_keys` that are not ours, and nothing when it cannot be read.
    fn digest(running: &Running) -> Option<String> {
        running.keys.as_ref().ok()?.foreign_digest(&running.peers.list(), &running.peers.networks()).ok()
    }

    /// Runs a comparison and records each warning in the log.
    fn compare_keys(&self, running: &Running, compare: impl FnOnce(Option<&str>) -> Vec<(String, String)>) {
        let digest = Self::digest(running);
        for (peer, name) in compare(digest.as_deref()) {
            let _ = running.log.append(&Entry::new(Some(&peer), Some(&name), "keysChanged", "ok"));
        }
    }

    fn shell_started(&self, id: &str) {
        let Ok(running) = self.running() else { return };
        let Some(peer) = running.peers.get(id) else { return };
        running.last_keys_check.store(now(), Ordering::Relaxed);
        self.compare_keys(running, |digest| running.watch.started(id, &peer.name, digest, now()));
    }

    fn shell_ended(&self, id: &str) {
        let Ok(running) = self.running() else { return };
        self.compare_keys(running, |digest| running.watch.ended(id, digest, now()));
    }

    /// The changes of `authorized_keys` that the user has not dismissed.
    /// The home folder of this user, as text, for the window that shares it.
    pub fn home(&self) -> Option<String> {
        self.running().ok()?.home.as_deref()?.to_str().map(str::to_owned)
    }

    pub fn warnings(&self) -> Vec<KeysWarning> {
        self.running().map(|running| running.watch.warnings()).unwrap_or_default()
    }

    pub fn dismiss_warning(&self, id: u64) -> Result<(), &'static str> {
        self.running()?.watch.dismiss(id);
        Ok(())
    }

    /// The passphrase of this device's key, for an `ssh` that this app started. See `askpass::answer`.
    pub fn askpass(&self, caller: Option<&super::askpass::Caller>, prompt: &str) -> Result<super::device_key::Secret, &'static str> {
        if !crate::keychain_gate::is_open() {
            return Err(crate::keychain_gate::WAITING);
        }
        let running = self.running()?;
        let key = running.layout.private_key();
        let device = super::read_small(&running.layout.device_id_file()).ok().flatten();
        let app = i32::try_from(std::process::id()).unwrap_or(0);
        super::askpass::answer(caller, super::askpass::program().as_deref(), app, prompt, &key, || {
            let device = device?;
            super::device_key::store().get(device.trim_end()).ok().flatten()
        })
    }

    /// Opens a shell on a device that this one controls, in Terminal. The device decides whether it is
    /// granted. It writes a file and starts a program, so call it off the main thread.
    pub fn open_shell(&self, id: &str) -> Result<(), &'static str> {
        let peer = DeviceId::parse(id)?;
        let running = self.running()?;
        self.device(id).ok_or("notPermitted")?;
        let program = super::askpass::program().ok_or("terminalFailed")?;
        let token = running.shell_tokens.issue(&peer, super::attach::OPEN_FOR)?;
        shell::open(&program, &peer, &token)
    }

    /// Opens a shell on a device that this one controls, for a terminal that the person here
    /// started, and answers what relays it. The token works once. The caller was checked by the
    /// server to be this app's program. The shell has an ssh connection of its own, so the device
    /// checks the grant when it connects. It waits for the login, so the server calls it on the
    /// thread of the connection.
    pub fn attach(&self, id: &str, token: &str) -> Result<StreamServe, &'static str> {
        let peer = DeviceId::parse(id)?;
        let running = self.running()?;
        running.shell_tokens.take(id, token)?;
        // The shell has a connection of its own, so it goes to the address that answers now, as a link does.
        let store = running.controlled.as_ref().map_err(|_| "notPermitted")?;
        let device = store.get(id).ok_or("notPermitted")?;
        let opened = super::attach::open(&Route::to(&device, Some(store), &running.hub_channels)?, &running.layout, &peer)?;
        Ok(Box::new(move |socket| opened.serve(socket)))
    }

    /// Opens the screen of a device that this one controls, in the viewer of this system, through a listener
    /// here whose connections go over the device's `mux:screen` link (`screen::Relay`). A Mac asks
    /// for the password of its account. It opens a link and starts a program, so call it off the
    /// main thread.
    pub fn open_screen(&self, id: &str) -> Result<(), &'static str> {
        let device = self.device(id).ok_or("notPermitted")?;
        let destination = device.destination()?;
        let running = self.running()?;
        let streams = running.device_streams.clone().ok_or("screenOpenFailed")?;
        let relay = {
            let mut screens = running.screens.lock().map_err(|_| "screenOpenFailed")?;
            match screens.get(id).filter(|relay| relay.is_up()) {
                Some(relay) => relay.clone(),
                None => {
                    let (device_id, opening) = (id.to_owned(), streams.clone());
                    let opener: screen::Opener = Arc::new(move || opening.open_service(&device_id, &super::stream::Service::Screen));
                    let (log, name, device_id) = (running.log.clone(), device.name.clone(), id.to_owned());
                    let on_end: screen::OnEnd = Box::new(move |reason| {
                        streams.close(&device_id, &super::stream::Service::Screen);
                        let _ = log.append(&Entry::new(Some(&device_id), Some(&name), "screenRelayEnd", reason));
                    });
                    let relay = Arc::new(screen::Relay::start(opener, screen::IDLE, on_end)?);
                    let _ = running.log.append(&Entry::new(Some(id), Some(&device.name), "screenRelayStart", "ok"));
                    screens.insert(id.to_owned(), relay.clone());
                    relay
                }
            }
        };
        let password = relay.probe()?;
        screen::open(&device.name, &destination, password.as_deref(), relay.port())
    }

    /// Uses one application of a device that this one controls in a window here (`mirror`). A window of that
    /// application that is open comes forward. Otherwise it opens a stream on the device's `mux:app` link, asks
    /// for the application, and starts the viewer once the device says `ok`. The mirror ends when the window is
    /// closed, when the stream ends, when the device is removed, and when the app quits; each end calls
    /// `changed`. `waiting` is what the window says until its first picture. It waits for the device, so call it off
    /// the main thread.
    pub fn use_application(
        &self,
        id: &str,
        bundle_id: &str,
        viewer: Arc<dyn crate::platform::AppMirror>,
        waiting: crate::platform::MirrorWords,
        changed: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(), &'static str> {
        DeviceId::parse(id)?;
        if !crate::platform::valid_bundle_id(bundle_id) {
            return Err("badRequest");
        }
        let device = self.device(id).ok_or("notPermitted")?;
        let running = self.running()?;
        if let Some(live) = running.mirrors.get(id, bundle_id) {
            if live.front() {
                return Ok(());
            }
            // Its window cannot be reached any more: it ends, and a new one opens.
            running.mirrors.remove(&live);
            live.end();
        }
        let _opening = running.mirrors.opening(id, bundle_id)?;
        // The name is read before the stream opens, so the device never waits for the request line meanwhile.
        let title = format!("{} · {}", self.application_name(&device, bundle_id), device.name);
        let streams = running.device_streams.clone().ok_or("remoteUnavailable")?;
        let stream = streams.open_service(id, &super::stream::Service::UseApplication)?;
        let mirror::Connected { live, splice } = mirror::connect(stream, id, bundle_id, &title, waiting, &*viewer)?;
        running.mirrors.insert(live.clone(), waiting.close_after_minutes);
        running.mirrors_changed();
        let entry = |request: &str, outcome: &str| Entry::new(Some(id), Some(&device.name), request, outcome).with_detail(bundle_id);
        let _ = running.log.append(&entry("appMirrorStart", "ok"));
        changed();
        let (log, mirrors, shown) = (running.log.clone(), running.mirrors.clone(), live.clone());
        let (name, ends, peer, bundle) = (device.name.clone(), splice.ends.clone(), id.to_owned(), bundle_id.to_owned());
        let smooth = running.smooth.get().cloned();
        let spawned = std::thread::Builder::new().name("app-mirror".into()).spawn(move || {
            mirror::run(splice);
            mirrors.remove(&shown);
            if let Some(smooth) = smooth {
                smooth.recompute();
            }
            let detail = ends.exit().map_or(bundle.clone(), |exit| format!("{bundle} · {exit}"));
            let _ = log.append(&Entry::new(Some(&peer), Some(&name), "appMirrorEnd", "ok").with_detail(&detail));
            changed();
        });
        if spawned.is_err() {
            running.mirrors.remove(&live);
            live.end();
            running.mirrors_changed();
            return Err("remoteUnavailable");
        }
        Ok(())
    }

    /// The name of an application of a device, as that device lists it, for a window title. The bundle id when
    /// it does not answer or does not list it. It is an ordinary call with the ordinary wait: a shorter one would
    /// end the session of the device on a slow first scan. The name comes from the network, so it is cleaned.
    fn application_name(&self, device: &Controlled, bundle_id: &str) -> String {
        let listed = self
            .running()
            .ok()
            .and_then(|running| running.clients.call(device, &serde_json::json!({ "command": "listApplications" })).ok());
        listed
            .as_ref()
            .and_then(|list| list.as_array())
            .and_then(|list| list.iter().find(|app| app.get("bundleId").and_then(Value::as_str) == Some(bundle_id)))
            .and_then(|app| app.get("name").and_then(Value::as_str))
            .map(clean_name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| bundle_id.to_owned())
    }

    /// The applications that startup Quick start opens, by device.
    pub fn app_quick_start(&self) -> Result<Vec<mirror_quick::Mark>, &'static str> {
        Ok(self.running()?.quick_apps.as_ref().map_err(|code| *code)?.list())
    }

    /// Marks or unmarks an application of a device that this Mac controls for startup Quick start.
    pub fn set_app_quick_start(&self, id: &str, bundle_id: &str, on: bool) -> Result<(), &'static str> {
        let running = self.running()?;
        let marks = running.quick_apps.as_ref().map_err(|code| *code)?;
        marks.set(id, bundle_id, on, |id| self.device(id).is_some())
    }

    /// Whether a paired device currently answers or is already connected over SSH.
    pub fn device_reachable(&self, id: &str) -> bool {
        let Ok(running) = self.running() else { return false };
        let Ok(store) = &running.controlled else { return false };
        running.clients.connected(id) || (store.known_online(id) && store.refusal(id).is_none())
    }

    /// Triggers an asynchronous reachability probe for a paired device, if known.
    pub fn probe_device(&self, id: &str) {
        if let Ok(running) = self.running() {
            if let Ok(store) = &running.controlled {
                if let Some(device) = store.get(id) {
                    store.online(&[device]);
                }
            }
        }
    }

    /// Startup Quick start: takes the marks of this launch. Each device with marks is opened once, when it first
    /// answers in this run of the app (`open_quick_applications`).
    pub fn arm_quick_applications(&self) {
        if let Ok(running) = self.running() {
            if let Ok(marks) = &running.quick_apps {
                running.quick_pending.arm(&marks.list());
            }
        }
    }

    /// Opens the marked applications of each device that answers now and was not opened in this run. For
    /// `mirror_quick::LOOK_FOR` after launch it starts the reach checks of the devices that wait, and of those
    /// only (they never run on their own while nothing looks at the list); later a device opens when something
    /// else finds that it answers. Each device opens on a thread of its own, because an application may need time
    /// to open there. A failure goes to the log; nothing is shown.
    fn open_quick_applications(&self, app: &AppHandle) {
        let Ok(running) = self.running() else { return };
        let Ok(store) = &running.controlled else { return };
        if !running.quick_pending.waiting() {
            return;
        }
        if running.quick_pending.looking(mirror_quick::LOOK_FOR) {
            let waiting: Vec<Controlled> = running.quick_pending.devices().iter().filter_map(|id| store.get(id)).collect();
            store.online(&waiting);
        }
        let answers = |id: &str| running.clients.connected(id) || (store.known_online(id) && store.refusal(id).is_none());
        for (id, bundles) in running.quick_pending.take(answers, |id| store.get(id).is_some()) {
            let handle = app.clone();
            let _ = std::thread::Builder::new().name("app-mirror-quick".into()).spawn(move || {
                let Some(service) = handle.try_state::<Service>() else { return };
                let Some(system) = handle.try_state::<crate::platform::System>() else { return };
                let name = service.device(&id).map(|device| device.name);
                for bundle_id in bundles {
                    let notify = handle.clone();
                    let changed: Arc<dyn Fn() + Send + Sync> =
                        Arc::new(move || drop(tauri::Emitter::emit_to(&notify, "main", mirror::CHANGED_EVENT, ())));
                    let outcome = service.use_application(&id, &bundle_id, system.app_mirror.clone(), waiting_words(&handle), changed);
                    if let (Err(code), Ok(running)) = (outcome, service.running()) {
                        let _ = running.log.append(&Entry::new(Some(&id), name.as_deref(), "appMirrorQuickStart", code).with_detail(&bundle_id));
                    }
                }
            });
        }
    }

    /// The person chose to hold the side links while an application is shown, or not.
    pub fn set_smooth_wanted(&self, on: bool) {
        if let Some(smooth) = self.running().ok().and_then(|running| running.smooth.get()) {
            smooth.set_wanted(on);
        }
    }

    /// The device and application of each window that this Mac shows now.
    pub fn app_mirrors(&self) -> Vec<(String, String)> {
        self.running().map(|running| running.mirrors.list()).unwrap_or_default()
    }

    /// Ends the window of one application of a device.
    pub fn end_app_mirror(&self, id: &str, bundle_id: &str) -> Result<(), &'static str> {
        DeviceId::parse(id)?;
        let running = self.running()?;
        running.mirrors.end(id, bundle_id);
        running.mirrors_changed();
        Ok(())
    }

    /// Pushes an updated idle auto-close preference to every currently open mirror window on this device.
    pub fn set_mirror_auto_close(&self, minutes: u32) {
        if let Ok(running) = self.running() {
            running.mirrors.set_close_after(minutes);
        }
    }

    /// Ends the screen listener of a device, or of every device.
    fn end_screens(running: &Running, id: Option<&str>) {
        let gone: Vec<Arc<screen::Relay>> = running
            .screens
            .lock()
            .map(|mut screens| match id {
                Some(id) => screens.remove(id).into_iter().collect(),
                None => screens.drain().map(|(_, relay)| relay).collect(),
            })
            .unwrap_or_default();
        for relay in gone {
            relay.stop();
        }
    }

    /// The single-line ssh command that opens the same shell, for the person to paste in a terminal.
    /// It holds paths and options only.
    pub fn shell_command(&self, id: &str) -> Result<String, &'static str> {
        let peer = DeviceId::parse(id)?;
        let running = self.running()?;
        self.device(id).ok_or("notPermitted")?;
        let program = super::askpass::program().ok_or("terminalFailed")?;
        let token = running.shell_tokens.issue(&peer, super::attach::COPY_FOR)?;
        shell::copy_command(&program, &peer, &token)
    }

    /// Runs the text of an action in the default terminal of the user, the way an action runs, so the
    /// command can be tried before it is saved. It writes a file and starts a program, so call it
    /// off the main thread. Only the person at this device sends it.
    pub fn test_action(&self, command: &str) -> Result<(), &'static str> {
        self.running()?;
        shell::test_in_terminal(command)
    }

    pub fn pairing_state(&self) -> devices::Pairing {
        self.running()
            .map_or_else(|_| devices::Pairing::closed(), |running| running.pairing.state())
    }

    /// Opens a pairing window with the permissions that the user chose here. It reads the
    /// system, so call it off the main thread.
    pub fn open_pairing(&self, level: Level) -> Result<Opened, &'static str> {
        self.running()?.pairing.open(PeerPermissions::new(level))
    }


    /// Changes what the device that pairs next may do, while the window stays open.
    pub fn set_pairing_permissions(&self, level: Level) -> Result<(), &'static str> {
        self.running()?.pairing.set_permissions(PeerPermissions::new(level))
    }

    pub fn close_pairing(&self) -> Result<(), &'static str> {
        self.running()?.pairing.close()
    }

    /// The devices that this one controls, with what is known of whether they answer.
    pub fn remote_devices(&self) -> Vec<Remote> {
        let Ok(Running {
            controlled: Ok(store),
            ..
        }) = &self.0
        else {
            return Vec::new();
        };
        let list = store.list();
        let online = store.online(&list);
        let Ok(running) = self.running() else {
            return Vec::new();
        };
        let bridges = self.bridges();
        list.iter()
            .zip(online)
            .map(|(device, checked)| {
                let online = seen_online(device, running.clients.connected(&device.id), checked);
                let mut remote = Remote::new(device, online);
                remote.last_version = store.seen_version(&device.id);
                // A check logs in anew, so its refusal is newer than a session that worked before it: that session
                // is over, and its link goes, so the next request logs in again.
                remote.refusal = match store.refusal(&device.id) {
                    Some("sshDenied") => Some("denied"),
                    Some("sshRefused") => Some("remoteOff"),
                    _ => None,
                };
                if remote.refusal.is_some() {
                    running.clients.close(&device.id);
                    remote.online = checked;
                }
                let counts = running.hub.get().map(|hub| hub.counts(&device.id)).unwrap_or_default();
                remote.share_channels = counts.up;
                remote.share_services = counts.services;
                remote.share_bridged = super::hub::bridge_choices(&device.id, &list, &bridges);
                remote
            })
            .collect()
    }

    /// Pairs with the device at the address, with the code that it shows. It runs ssh and can
    /// take a minute, so call it off the main thread.
    pub fn pair_device(
        &self,
        user: &str,
        host: &str,
        port: Option<u16>,
        code: &str,
    ) -> Result<Remote, &'static str> {
        let running = self.running()?;
        let store = running.controlled.as_ref().map_err(|code| *code)?;
        let destination = Destination::new(user, host, port)?;
        let device = pair_client::pair(&running.layout, store, &running.own, &destination, code)?;
        // A device paired again is no longer one to ask to take the key out.
        if let Ok(leaving) = &running.leaving {
            let _ = leaving.remove(&device.id);
        }
        let _ = running.log.append(&Entry::new(
            Some(&device.id),
            Some(&device.name),
            "pairDevice",
            "ok",
        ));
        Ok(Remote::new(&device, None))
    }

    /// Pairs with a device that no other one can dial, with the code that it shows: this one waits until that
    /// device comes (`super::pair_held`). `host` is the name that it announced, for the person. It can take
    /// `pair_held::WAIT`, so call it off the main thread.
    pub fn pair_held(&self, id: &str, host: &str, code: &str) -> Result<Remote, &'static str> {
        let running = self.running()?;
        let id = DeviceId::parse(id)?;
        let store = running.controlled.as_ref().map_err(|code| *code)?.clone();
        let keys = running.keys.as_ref().map_err(|code| *code)?.clone();
        let (peers, host, target) = (running.peers.clone(), host.to_owned(), id.clone());
        let save: super::pair_held::Save = Box::new(move |party| {
            let device = Controlled::held(&target, &party.name, party.kind, &host, now())?;
            // The key of the device lets it in, to keep its link here, and it may do nothing else. What the
            // person allowed it before stays, while it is the same key.
            let previous = peers.get(&party.id);
            let mut peer = Peer::new(&target, &party.name, party.kind, &party.public_key, now())?;
            if let Some(mut known) = previous.clone().filter(|known| known.public_key == peer.public_key) {
                known.name = peer.name;
                peer = known;
            } else {
                peer.permissions = PeerPermissions::new(Level::custom([]));
            }
            peers.insert(peer.clone())?;
            let saved = keys.install(&peer, &peers.networks()).and_then(|()| store.insert(device));
            if saved.is_err() {
                let _ = match previous {
                    Some(previous) => peers.insert(previous),
                    None => keys.remove(&party.id).and_then(|()| peers.remove(&party.id).map(|_| ())),
                };
            }
            saved
        });
        let party = running.pairing.wait_for(&id, code, super::pair_held::WAIT, save)?;
        let _ = running.log.append(&Entry::new(Some(&party.id), Some(&party.name), "pairDevice", "ok"));
        self.device(&party.id).map(|device| Remote::new(&device, None)).ok_or("pairingSaveFailed")
    }

    /// Removes a device from this one: the entry, the pinned host key, and the open connection. A
    /// device that answers takes our key out first (`leaveDevice`). One out of reach is kept in
    /// `leaving`, with its host key still pinned, and asked when this Mac reaches it again.
    pub fn forget_device(&self, id: &str) -> Result<Forgotten, &'static str> {
        let device_id = DeviceId::parse(id)?;
        let running = self.running()?;
        let store = running.controlled.as_ref().map_err(|code| *code)?;
        let device = store.get(id).ok_or("notPaired")?;
        // Only a device that answers now is asked here, so a device out of reach never makes the
        // person wait. The others are asked later.
        let reachable = store.known_online(id) || running.clients.connected(id);
        let asked = if reachable {
            running.clients.call_within(&device, &serde_json::json!({ "command": "leaveDevice" }), LEAVE_WAIT).map(|_| ())
        } else {
            Err("sshUnreachable")
        };
        let device = store.remove(id)?.ok_or("notPaired")?;
        if let Some(hub) = running.hub.get() {
            hub.cut(id);
        }
        Self::end_screens(running, Some(id));
        running.mirrors.end_all(Some(id));
        running.mirrors_changed();
        if let Ok(marks) = &running.quick_apps {
            let _ = marks.drop_device(id);
        }
        if let Some(streams) = &running.device_streams {
            streams.cut(id);
        }
        running.clients.close(id);
        if let Ok(server) = &running.server {
            server.close_terminals(id);
        }
        let stopped = if device.held {
            Ok(())
        } else {
            device.destination().and_then(|destination| ssh::stop_master(&running.layout, &destination, &device_id))
        };
        let (detail, forgotten) = match asked {
            Ok(()) => ("left", Forgotten { remove_on_device: false, pending: false }),
            Err(code) if already_left(code) => ("alreadyLeft", Forgotten { remove_on_device: false, pending: false }),
            Err(code) if leave_unsupported(code) => ("removeThere", Forgotten { remove_on_device: true, pending: false }),
            // This device cannot dial it later to ask, and its key goes from here now.
            Err(_) if device.held => ("removeThere", Forgotten { remove_on_device: true, pending: false }),
            // The pinned host key stays, so only this device can take the request later.
            Err(_) => match running.leaving.as_ref().map_err(|code| *code).and_then(|leaving| leaving.add(device.clone())) {
                Ok(()) => ("pending", Forgotten { remove_on_device: false, pending: true }),
                Err(_) => ("removeThere", Forgotten { remove_on_device: true, pending: false }),
            },
        };
        // The device is gone either way. A step that fails is reported after the others ran.
        // The key of a held device leaves too, unless it controls this one.
        let unlisted = match running.peers.get(id).filter(|_| device.held) {
            Some(peer) if peer.permissions.is_nothing() => self.remove_peer(id),
            _ => Ok(()),
        };
        // This device may still dial it, so that it controls this one.
        let pinned = forgotten.pending || running.homes.get(id).is_some();
        let unpinned = if pinned { Ok(()) } else { known_hosts::unpin(&running.layout, &device_id) };
        ssh::forget_host(&running.layout, &device_id);
        let outcome = unpinned.and(stopped).and(unlisted);
        let _ = running.log.append(
            &Entry::new(Some(id), Some(&device.name), "forgetDevice", outcome.err().unwrap_or("ok")).with_detail(detail),
        );
        outcome.map(|()| forgotten)
    }

    /// Asks each device that still holds our key, at most once in `LEAVE_EVERY`, on a thread of its
    /// own. It tries the saved addresses of the device; the pinned host key decides which host is
    /// the device. A device that took the key out, or does not know the request, leaves the list.
    fn retry_leaves(&self, app: &AppHandle) {
        let Ok(running) = self.running() else { return };
        let Ok(leaving) = &running.leaving else { return };
        if leaving.list().is_empty() || running.leaves_running.load(Ordering::Acquire) {
            return;
        }
        {
            let mut tried = running.leaves_tried.lock().unwrap_or_else(|error| error.into_inner());
            if tried.is_some_and(|at| at.elapsed() < LEAVE_EVERY) {
                return;
            }
            *tried = Some(Instant::now());
        }
        running.leaves_running.store(true, Ordering::Release);
        let handle = app.clone();
        let spawned = std::thread::Builder::new().name("remote-leaving".into()).spawn(move || {
            let Some(service) = handle.try_state::<Service>() else { return };
            let Ok(running) = service.running() else { return };
            service.leave_pending();
            running.leaves_running.store(false, Ordering::Release);
        });
        if spawned.is_err() {
            running.leaves_running.store(false, Ordering::Release);
        }
    }

    /// The devices this Mac still asks to take its key out, for the Devices view.
    pub fn leaving_devices(&self) -> Vec<crate::devices::Leaving> {
        let Ok(Running { leaving: Ok(leaving), .. }) = self.running() else { return Vec::new() };
        leaving
            .list()
            .into_iter()
            .map(|device| crate::devices::Leaving { id: device.id, name: device.name, kind: device.kind })
            .collect()
    }

    /// Brings back a device forgotten while it was out of reach. It never got the request, so it
    /// still holds our key, and its host key is still pinned: it is controlled again as before.
    pub fn undo_forget(&self, id: &str) -> Result<(), &'static str> {
        DeviceId::parse(id)?;
        let running = self.running()?;
        let leaving = running.leaving.as_ref().map_err(|code| *code)?;
        let store = running.controlled.as_ref().map_err(|code| *code)?;
        let _gate = running.leave_gate.lock().unwrap_or_else(|error| error.into_inner());
        let device = leaving.list().into_iter().find(|device| device.id == id).ok_or("notPaired")?;
        store.insert(device.clone())?;
        leaving.remove(id)?;
        let _ = running.log.append(&Entry::new(Some(id), Some(&device.name), "forgetDevice", "ok").with_detail("undone"));
        Ok(())
    }

    /// Stops asking a device to take our key out. It keeps the key until the person there removes
    /// this Mac, which the view says.
    pub fn drop_forget(&self, id: &str) -> Result<(), &'static str> {
        let device_id = DeviceId::parse(id)?;
        let running = self.running()?;
        let leaving = running.leaving.as_ref().map_err(|code| *code)?;
        let _gate = running.leave_gate.lock().unwrap_or_else(|error| error.into_inner());
        let device = leaving.list().into_iter().find(|device| device.id == id).ok_or("notPaired")?;
        leaving.remove(id)?;
        let _ = known_hosts::unpin(&running.layout, &device_id);
        ssh::forget_host(&running.layout, &device_id);
        let _ = running.log.append(&Entry::new(Some(id), Some(&device.name), "forgetDevice", "ok").with_detail("removeThere"));
        Ok(())
    }

    /// One try of every pending removal. It waits for the devices, so call it off the main thread.
    fn leave_pending(&self) {
        let Ok(running) = self.running() else { return };
        let Ok(leaving) = &running.leaving else { return };
        for device in leaving.list() {
            let _gate = running.leave_gate.lock().unwrap_or_else(|error| error.into_inner());
            // The person may have brought it back or dropped it while the others were tried.
            if !leaving.list().iter().any(|known| known.id == device.id) {
                continue;
            }
            let Ok(device_id) = DeviceId::parse(&device.id) else {
                let _ = leaving.remove(&device.id);
                continue;
            };
            // A device paired again is controlled once more: there is nothing to ask.
            if running.controlled.as_ref().is_ok_and(|store| store.get(&device.id).is_some()) {
                let _ = leaving.remove(&device.id);
                continue;
            }
            let mut answer = Err("sshUnreachable");
            for destination in device.destinations().unwrap_or_default() {
                let at = Controlled { host: destination.host().to_owned(), ..device.clone() };
                answer = running.leave_clients.call_within(&at, &serde_json::json!({ "command": "leaveDevice" }), LEAVE_WAIT).map(|_| ());
                if answer.is_ok() || answer.is_err_and(|code| leave_unsupported(code) || already_left(code)) {
                    break;
                }
            }
            running.leave_clients.close(&device.id);
            let detail = match answer {
                Ok(()) => "left",
                Err(code) if already_left(code) => "alreadyLeft",
                Err(code) if leave_unsupported(code) => "removeThere",
                Err(_) => continue,
            };
            let _ = leaving.remove(&device.id);
            let _ = known_hosts::unpin(&running.layout, &device_id);
            if let Ok(destination) = device.destination() {
                let _ = ssh::stop_master(&running.layout, &destination, &device_id);
            }
            ssh::forget_host(&running.layout, &device_id);
            let _ = running.log.append(&Entry::new(Some(&device.id), Some(&device.name), "forgetDevice", "ok").with_detail(detail));
        }
    }

    pub fn cut_all(&self) -> Result<(), &'static str> {
        let running = self.running()?;
        // Nobody can pair while access is being cut.
        let _ = running.pairing.close();
        let gone = running.peers.clear()?;
        for peer in &gone {
            running.uploads.cancel_peer(&peer.id);
        }
        running.hub_channels.forget_all();
        if let Ok(server) = &running.server {
            server.close_all();
        }
        let outcome = running
            .keys
            .as_ref()
            .map_err(|code| *code)
            .and_then(AuthorizedKeys::remove_all);
        if outcome.is_err() {
            for peer in &gone {
                Self::line_failed(running, &peer.id);
            }
        }
        // A device that dialed this one keeps no way to do so.
        for home in running.homes.list() {
            let _ = running.homes.remove(&home.id);
            if let Some(hub) = running.hub.get() {
                hub.cut(&home.id);
            }
        }
        // The devices that this one controls over their own link come back with their key and no permission.
        for mut peer in gone.into_iter().filter(|peer| self.device(&peer.id).is_some_and(|device| device.held)) {
            peer.permissions = PeerPermissions::new(Level::custom([]));
            peer.shell_until = None;
            peer.files_grant = None;
            let _ = running.peers.insert(peer.clone());
            if let Ok(keys) = &running.keys {
                let _ = keys.install(&peer, &running.peers.networks());
            }
        }
        let _ = running.log.append(&Entry::new(
            None,
            None,
            "cutAll",
            outcome.err().unwrap_or("ok"),
        ));
        outcome
    }

    pub fn log(&self) -> Result<Vec<Entry>, &'static str> {
        Ok(self.running()?.log.read())
    }

    /// Ends the connections and removes the socket, when the app quits.
    pub fn stop(&self) {
        if let Ok(running) = &self.0 {
            running.log.flush();
            // The window and its line must not outlive the app.
            let _ = running.pairing.close();
            if let Some(hub) = running.hub.get() {
                hub.stop();
            }
            Self::end_screens(running, None);
            running.mirrors.end_all(None);
            // The side links come back with the app, never after it.
            if let Some(smooth) = running.smooth.get() {
                smooth.release();
            }
            if let Some(streams) = &running.device_streams {
                streams.stop();
            }
            running.hub_channels.forget_all();
            running.clients.close_all();
            if let Ok(server) = &running.server {
                server.stop();
            }
        }
    }
}

/// The connections on the Pass-through links now, by device id, and how many one link carries.
#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkStreams {
    pub limit: usize,
    /// On this hub: the link of each device it controls.
    pub devices: std::collections::BTreeMap<String, usize>,
    /// On this device: the link of each hub that controls it.
    pub hubs: std::collections::BTreeMap<String, usize>,
}

#[cfg(test)]
mod by_hand;

#[cfg(test)]
mod tests {
    use crate::platform::LocalStream;
    use super::*;
    use crate::remote::{
        peers::testing::{peer, ID_A, ID_B},
        testing::scratch,
    };
    use crate::remote::peers::Peers;
    use std::{
        fs,
        io::{BufRead, BufReader, Write},
        time::Duration,
    };

    struct Deny;

    impl Handler for Deny {
        fn handle(&self, _: Origin, _: Request) -> Result<Value, &'static str> {
            Ok(Value::Null)
        }

        /// The test stands in for the helper.
        fn confirms(&self, _: Option<&crate::remote::askpass::Caller>, _: crate::remote::askpass::Claim) -> Result<(), &'static str> {
            Ok(())
        }
    }

    #[test]
    fn a_device_is_asked_for_its_tailnet_address_rarely_and_only_a_text_or_nothing_counts() {
        let now = Instant::now();
        assert!(tailnet_due(None, now));
        assert!(!tailnet_due(Some(now), now + TAILNET_EVERY - Duration::from_secs(1)));
        assert!(tailnet_due(Some(now), now + TAILNET_EVERY));
        assert_eq!(reported_tailnet(&Value::Null), Ok(None));
        assert_eq!(reported_tailnet(&serde_json::json!("100.88.1.2")), Ok(Some("100.88.1.2")));
        for bad in [serde_json::json!(1), serde_json::json!(["100.88.1.2"]), serde_json::json!({"address": "100.88.1.2"})] {
            assert_eq!(reported_tailnet(&bad), Err("badRequest"), "{bad}");
        }
    }

    #[test]
    fn a_device_that_dials_is_offline_with_its_link_even_when_its_last_session_looks_open() {
        let mut device = crate::remote::controlled::testing::device(ID_A, "Studio");
        assert_eq!(seen_online(&device, true, Some(false)), Some(true));
        device.held = true;
        assert_eq!(seen_online(&device, true, Some(false)), Some(false));
        assert_eq!(seen_online(&device, false, Some(true)), Some(true));
    }

    #[test]
    fn a_device_that_dials_needs_no_helper_line_to_be_controlled() {
        let short = crate::test_support::fresh_path("svc-dials");
        let _ = fs::remove_dir_all(&short);
        fs::create_dir(&short).unwrap();
        crate::platform::make_private(&short).unwrap();
        let layout = Layout::for_paths(short.clone(), None);
        let open = |dials| {
            Service(Service::open(&layout, None, None, Deny, Arc::new(crate::platform::fake::Processes::default()), dials))
        };
        let service = open(false);
        assert_eq!(service.socket(), Socket::unavailable("helperPathInvalid"));
        service.stop();
        let service = open(true);
        assert_eq!(service.socket(), Socket::listening());
        service.stop();
        fs::remove_dir_all(short).unwrap();
    }

    #[test]
    fn a_store_that_cannot_open_is_reported_and_nothing_runs() {
        let short = crate::test_support::fresh_path("svc-bad");
        let _ = fs::remove_dir_all(&short);
        fs::create_dir(&short).unwrap();
        crate::platform::make_private(&short).unwrap();
        fs::write(short.join("peers.json"), "garbage").unwrap();
        crate::platform::make_private(&short.join("peers.json"))
        .unwrap();
        let layout = Layout::for_paths(short.clone(), None);
        let service = Service::for_test(&layout, short.clone(), Deny);
        assert_eq!(service.cut_all(), Err("peersFileInvalid"));
        assert_eq!(service.socket(), Socket::unavailable("peersFileInvalid"));
        assert!(!layout.socket_file().exists());
        fs::remove_dir_all(short).unwrap();
    }

    #[test]
    fn hub_pass_through_streams_checks_permission_share_power_and_link_readiness() {
        use crate::remote::{
            hub_channels::{BridgedShares, HubShares},
            mux,
            stream::Service as Shared,
        };
        let short = crate::remote::testing::scratch("svc-hub-pt");
        let layout = Layout::for_paths(short.clone(), None);
        let service = Service::for_test(&layout, short.clone(), Deny);
        let running = service.running().unwrap();
        // Receiver has zero controlled devices, only a controlling Hub (ID_B).
        assert!(service.remote_devices().is_empty());
        running.peers.insert(peer(ID_B, "Hub")).unwrap();
        running.peers.set_permissions(ID_B, crate::capabilities::Level::Full).unwrap();

        // Before shares arrive: refused.
        assert_eq!(service.hub_pass_through_streams(ID_B, None).err(), Some("hubNotShared"));

        // Direct share with Pass-through off: refused.
        service
            .set_hub_shares(ID_B, HubShares { pass_through: true, pass_through_on: false, ..Default::default() })
            .unwrap();
        assert_eq!(service.hub_pass_through_streams(ID_B, None).err(), Some("passThroughOffOn"));

        // Direct share on + bridged share on, but no links up yet: refused (`hubChannelUnavailable`).
        let via_id = ID_A;
        service
            .set_hub_shares(
                ID_B,
                HubShares {
                    pass_through: true,
                    pass_through_on: true,
                    bridged: vec![BridgedShares { device: via_id.into(), name: "Office iMac".into(), pass_through: true, providers: Vec::new() }],
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(service.hub_pass_through_streams(ID_B, None).err(), Some("hubChannelUnavailable"));
        assert_eq!(service.hub_pass_through_streams(ID_B, Some(via_id)).err(), Some("hubChannelUnavailable"));

        // Open direct Hub link: direct succeeds, bridged still refuses until bridged link is up.
        let (app_direct, hub_direct) = LocalStream::pair().unwrap();
        let direct_channels = running.hub_channels.clone();
        let direct_held = std::thread::spawn(move || direct_channels.hold(ID_B, Shared::PassThrough, app_direct));
        let direct_link = mux::Link::start(hub_direct, None).unwrap();
        let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
        while !service.hub_ready(ID_B, &Shared::PassThrough) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(service.hub_pass_through_streams(ID_B, None).is_ok());
        assert_eq!(service.hub_pass_through_streams(ID_B, Some(via_id)).err(), Some("hubChannelUnavailable"));

        // Open bridged Hub link: bridged succeeds too.
        let bridged_svc = Shared::bridged(via_id, Shared::PassThrough);
        let (app_bridged, hub_bridged) = LocalStream::pair().unwrap();
        let bridged_channels = running.hub_channels.clone();
        let bridged_svc_thread = bridged_svc.clone();
        let bridged_held = std::thread::spawn(move || bridged_channels.hold(ID_B, bridged_svc_thread, app_bridged));
        let bridged_link = mux::Link::start(hub_bridged, None).unwrap();
        let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
        while !service.hub_ready(ID_B, &bridged_svc) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(service.hub_pass_through_streams(ID_B, Some(via_id)).is_ok());

        // Revoking Hub permission drops shares & links immediately.
        service.set_permissions(ID_B, crate::capabilities::Level::from_legacy(false, false, false, false)).unwrap();
        assert_eq!(service.hub_pass_through_streams(ID_B, None).err(), Some("hubNotShared"));
        assert_eq!(service.hub_pass_through_streams(ID_B, Some(via_id)).err(), Some("hubNotShared"));

        direct_link.close();
        bridged_link.close();
        let _ = direct_held.join();
        let _ = bridged_held.join();
        fs::remove_dir_all(short).unwrap();
    }

    #[test]
    fn the_hub_shares_what_is_on_with_every_device_it_controls_and_nobody_else() {
        use crate::{providers::SharedServer, remote::{controlled::Share, stream::Service as Shared}};
        let short = crate::test_support::fresh_path("svc-hubon");
        let _ = fs::remove_dir_all(&short);
        fs::create_dir(&short).unwrap();
        crate::platform::make_private(&short).unwrap();
        let layout = Layout::for_paths(short.clone(), None);
        let service = Service::for_test(&layout, short.clone(), Deny);
        let running = service.running().unwrap();
        running.controlled.as_ref().unwrap().insert(crate::remote::controlled::testing::device(ID_A, "Studio")).unwrap();
        // A paired device that this Mac does not control, even one with Control here, gets nothing.
        running.peers.insert(peer(ID_B, "Hub")).unwrap();
        running.peers.set_permissions(ID_B, crate::capabilities::Level::from_legacy(true, false, false, false)).unwrap();
        let server = |id: &str, on: bool| SharedServer {
            id: id.into(), name: id.into(), template: "custom".into(), icon: "server".into(), on, has_key: true,
            anthropic: true, responses: false, models: None,
        };
        let servers = vec![server("p-kimi", true), server("p-glm", false)];
        let devices = service.hub_devices();
        assert_eq!(devices.iter().map(|device| device.id.as_str()).collect::<Vec<_>>(), vec![ID_A]);
        // By default everything that is on goes, with nothing set for the device.
        let wanted = hub_wanted(&devices, true, &servers, &Default::default());
        assert_eq!(wanted.keys().collect::<Vec<_>>(), vec![ID_A]);
        let want = &wanted[ID_A];
        assert_eq!(want.services, vec![Shared::PassThrough, Shared::Provider("p-kimi".into())]);
        assert_eq!(want.shares.as_ref().unwrap()["passThroughOn"], true);
        assert_eq!(want.shares.as_ref().unwrap()["providers"].as_array().map(Vec::len), Some(2), "a server that is off shows as off");
        for shared in [Shared::PassThrough, Shared::Provider("p-kimi".into())] {
            assert!(service.hub_covers(ID_A, &shared));
            assert!(!service.hub_covers(ID_B, &shared), "a device this Mac does not control");
        }
        // Nothing on here, nothing goes, so the links close.
        assert!(hub_wanted(&devices, false, &[server("p-kimi", false)], &Default::default()).is_empty());
        // What the person here keeps back stays here. The rest still goes.
        service.set_hub_share(ID_A, &Share { no_pass_through: true, ..Default::default() }).unwrap();
        let devices = service.hub_devices();
        let want = &hub_wanted(&devices, true, &servers, &Default::default())[ID_A];
        assert_eq!(want.services, vec![Shared::Provider("p-kimi".into())]);
        assert_eq!(want.shares.as_ref().unwrap()["passThrough"], Value::Bool(false));
        assert!(!service.hub_covers(ID_A, &Shared::PassThrough));
        service.set_hub_share(ID_A, &Share { no_pass_through: true, no_providers: vec!["p-kimi".into()], ..Default::default() }).unwrap();
        assert!(hub_wanted(&service.hub_devices(), true, &servers, &Default::default()).is_empty());
        // Back to the default, it all goes again without any other step.
        service.set_hub_share(ID_A, &Share::default()).unwrap();
        assert_eq!(hub_wanted(&service.hub_devices(), true, &servers, &Default::default())[ID_A].services.len(), 2);
        fs::remove_dir_all(short).unwrap();
    }

    #[test]
    fn the_hub_bridges_what_a_device_has_on_only_with_control_there() {
        use crate::remote::{controlled::testing::device, stream::Service as Shared};
        let models = crate::providers::sample_server().models;
        let kimi = serde_json::json!({
            "id": "p-kimi", "name": "Kimi", "template": "kimi", "icon": "kimi", "on": true, "hasKey": true,
            "anthropic": true, "responses": false, "models": models,
        });
        let answer = |control: bool| serde_json::json!({ "servers": [kimi.clone()], "passThrough": true, "control": control, "remotePower": true });
        assert_eq!(read_bridge("Studio", answer(false)).err(), Some("notPermitted"));
        // The capabilities apart: Providers alone bridges the servers, Pass-through alone the Pass-through.
        let apart = |providers: bool, pass_through: bool| serde_json::json!({
            "servers": [kimi.clone()], "passThrough": true, "control": providers, "usePassThrough": pass_through,
        });
        let only_servers = read_bridge("Studio", apart(true, false)).unwrap();
        assert!(!only_servers.pass_through && only_servers.providers.len() == 1);
        let only_pass = read_bridge("Studio", apart(false, true)).unwrap();
        assert!(only_pass.pass_through && only_pass.providers.is_empty());
        assert_eq!(read_bridge("Studio", apart(false, false)).err(), Some("notPermitted"));

        assert_eq!(read_bridge("Studio", serde_json::json!({ "servers": "x" })).err(), Some("remoteFailed"));
        let bridge = read_bridge("Studio\u{7}", answer(true)).unwrap();
        assert_eq!((bridge.name.as_str(), bridge.pass_through, bridge.providers.len()), ("Studio", true, 1));
        // Each of the two devices gets what the other has on, with the name of that device, and nothing of its own.
        let devices = vec![device(ID_A, "Laptop"), device(ID_B, "Studio")];
        let bridges = std::collections::HashMap::from([(ID_B.to_owned(), bridge)]);
        let wanted = hub_wanted(&devices, false, &[], &bridges);
        assert_eq!(wanted.keys().collect::<Vec<_>>(), vec![ID_A]);
        assert_eq!(wanted[ID_A].services, vec![
            Shared::bridged(ID_B, Shared::PassThrough),
            Shared::bridged(ID_B, Shared::Provider("p-kimi".into())),
        ]);
        let told: crate::remote::hub_channels::HubShares = serde_json::from_value(wanted[ID_A].shares.clone().unwrap()).unwrap();
        assert_eq!((told.bridged[0].device.as_str(), told.bridged[0].name.as_str()), (ID_B, "Studio"));
        assert!(told.bridged[0].providers[0].models.is_some(), "the model names travel as data");
        // With nothing bridged, a device of a version before bridging reads the share as before.
        let own = hub_wanted(&devices, true, &[], &Default::default());
        assert!(own[ID_A].shares.as_ref().unwrap().get("bridged").is_none());
    }

    #[test]
    fn a_cached_icon_is_served_without_asking_and_bad_requests_are_refused() {
        let short = crate::test_support::fresh_path("svc-icon");
        let _ = fs::remove_dir_all(&short);
        fs::create_dir(&short).unwrap();
        crate::platform::make_private(&short).unwrap();
        let layout = Layout::for_paths(short.clone(), None);
        let service = Service::for_test(&layout, short.clone(), Deny);
        let running = service.running().unwrap();
        running
            .controlled
            .as_ref()
            .unwrap()
            .insert(crate::remote::controlled::testing::device(ID_A, "Studio"))
            .unwrap();
        // A device that this one does not control, and arguments that are not valid.
        assert_eq!(service.cached_icon(ID_B, "com.apple.Safari", "1"), Err("notPermitted"));
        assert_eq!(service.cached_icon("short", "com.apple.Safari", "1"), Err("deviceIdInvalid"));
        assert_eq!(service.cached_icon(ID_A, "../x", "1"), Err("badRequest"));
        assert_eq!(service.cached_icon(ID_A, "com.apple.Safari", &"v".repeat(65)), Err("badRequest"));
        // A kept icon comes back as a path in the icons folder, with no request to the device.
        let png = {
            let mut bytes = Vec::new();
            let mut encoder = png::Encoder::new(&mut bytes, 8, 8);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&[0; 8 * 8 * 4]).unwrap();
            bytes
        };
        let kept = running.icons.as_ref().unwrap().store(ID_A, "com.apple.Safari", "17.0", &png).unwrap();
        assert_eq!(service.cached_icon(ID_A, "com.apple.Safari", "17.0").unwrap(), kept.to_str().unwrap());
        assert!(kept.starts_with(layout.icons_dir()));
        service.set_pinned(ID_A, &["com.apple.Safari".to_owned()]).unwrap();
        assert_eq!(service.device(ID_A).unwrap().pinned, ["com.apple.Safari"]);
        assert_eq!(service.set_pinned(ID_A, &["bad id".to_owned()]), Err("badRequest"));
        service.stop();
        fs::remove_dir_all(short).unwrap();
    }

    #[test]
    fn the_answer_of_a_device_is_one_small_base64_png_and_nothing_else() {
        use serde_json::json;
        assert!(decode_icon(&json!({"png": "aGk="})).is_ok());
        for bad in [
            json!({}),
            json!({"png": 5}),
            json!({"png": "not base64!"}),
            json!({"png": "aGk=", "extra": 1}),
            json!({"png": "A".repeat(400_000)}),
            json!("aGk="),
        ] {
            assert_eq!(decode_icon(&bad), Err("appIconFailed"), "{bad}");
        }
    }

    /// What this device does while others control it, which only a Unix device can be.
    #[cfg(unix)]
    mod controlled {
        use super::*;

        #[test]
        fn removing_a_device_cuts_its_connection_and_its_line_and_is_logged() {
            let home = scratch("svc-home");
            let short = crate::test_support::fresh_path("svc");
            let _ = fs::remove_dir_all(&short);
            let layout = Layout::for_paths(short.clone(), None);
            fs::create_dir(&short).unwrap();
            crate::platform::make_private(&short).unwrap();
            let service = Service::for_test(&layout, home.clone(), Deny);
            let running = service.running().unwrap();
            for id in [ID_A, ID_B] {
                running.peers.insert(peer(id, "Studio")).unwrap();
                running
                    .keys
                    .as_ref()
                    .unwrap()
                    .install(&running.peers.get(id).unwrap(), &[])
                    .unwrap();
            }
            assert_eq!(service.controllers().len(), 2);

            let stream = LocalStream::connect(layout.socket_file()).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut writer = stream.try_clone().unwrap();
            let mut reader = BufReader::new(stream);
            writeln!(writer, "{{\"hello\":{{\"peer\":\"{ID_A}\"}}}}").unwrap();
            writeln!(writer, "{{\"request\":{{\"command\":\"getStatuses\"}}}}").unwrap();
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(
                service.controllers().iter().filter(|c| c.connected).count(),
                1
            );

            service.remove_peer(ID_A).unwrap();
            line.clear();
            assert_eq!(
                reader.read_line(&mut line).unwrap_or(0),
                0,
                "the connection ended"
            );
            let keys = fs::read_to_string(home.join(".ssh/authorized_keys")).unwrap();
            assert!(!keys.contains(ID_A) && keys.contains(ID_B));
            assert_eq!(service.remove_peer(ID_A), Err("notPaired"));
            assert_eq!(service.log().unwrap()[0].request, "removePeer");

            service.cut_all().unwrap();
            assert!(service.controllers().is_empty());
            assert_eq!(
                fs::read_to_string(home.join(".ssh/authorized_keys")).unwrap(),
                ""
            );
            assert_eq!(service.log().unwrap()[0].request, "cutAll");
            service.stop();
            fs::remove_dir_all(home).unwrap();
            fs::remove_dir_all(short).unwrap();
        }

        #[test]
        fn files_are_granted_only_here_for_a_time_and_end_with_their_uploads() {
            use crate::devices::{FilesMode, FilesScope};
            use serde_json::json;
            let home = fs::canonicalize(scratch("svc-files-home")).unwrap();
            // The folder over the layout is closed to every grant, so it holds nothing else.
            let short = crate::test_support::fresh_path("svc-files").join("remote");
            fs::create_dir_all(&short).unwrap();
            crate::platform::make_private(&short).unwrap();
            fs::create_dir(home.join("Shared")).unwrap();
            let layout = Layout::for_paths(short.clone(), None);
            let service = Service::for_test(&layout, home.clone(), Deny);
            let running = service.running().unwrap();
            running.peers.insert(peer(ID_A, "Studio")).unwrap();
            let folders = ["~/Shared".to_owned()];
            // Nothing is shared at first, and a grant needs a valid time, a known device, and real folders.
            assert!(matches!(service.files_for(ID_A), Err("notPermitted")));
            assert_eq!(service.files_share(ID_A), json!({"on": false}));
            assert_eq!(service.grant_files(ID_A, FilesScope::Folders, &folders, FilesMode::Read, Some(0)).err(), Some("shellDurationInvalid"));
            assert_eq!(service.grant_files(ID_A, FilesScope::Folders, &folders, FilesMode::Read, Some(1441)).err(), Some("shellDurationInvalid"));
            assert_eq!(service.grant_files(ID_B, FilesScope::Folders, &folders, FilesMode::Read, None).err(), Some("notPaired"));
            assert_eq!(service.grant_files(ID_A, FilesScope::Folders, &[], FilesMode::Read, None).err(), Some("filesFolderInvalid"));
            assert_eq!(service.grant_files(ID_A, FilesScope::Folders, &["/".to_owned()], FilesMode::Read, None).err(), Some("filesFolderInvalid"));
            // The suggested folder is created when it is chosen.
            let view = service
                .grant_files(ID_A, FilesScope::Folders, &["~/Lazy Worker".to_owned(), folders[0].clone()], FilesMode::ReadWrite, Some(5))
                .unwrap();
            assert_eq!(view.folders, ["~/Lazy Worker", "~/Shared"]);
            assert!(home.join("Lazy Worker").is_dir());
            let listed = service.controllers();
            assert!(listed[0].permissions.files && listed[0].files.is_some() && !listed[0].permissions.shell);
            assert_eq!(service.files_share(ID_A)["roots"].as_array().unwrap().len(), 2);
            // An upload in progress ends with the grant, and its partial file goes.
            let files = service.files_for(ID_A).unwrap();
            let root = files::roots(&files.grant).into_iter().find(|root| root.name == "Shared").unwrap().id;
            let call = |value: Value| files.run(serde_json::from_value(value).unwrap());
            let id = call(json!({"command": "beginUpload", "args": {"root": root, "path": "", "name": "n.bin", "size": 9}})).unwrap()["uploadId"].as_str().unwrap().to_owned();
            call(json!({"command": "writeFileChunk", "args": {"uploadId": id, "offset": 0, "data": "AAEC"}})).unwrap();
            assert_eq!(fs::read_dir(home.join("Shared")).unwrap().count(), 1);
            service.revoke_files(ID_A).unwrap();
            assert_eq!(fs::read_dir(home.join("Shared")).unwrap().count(), 0);
            assert!(matches!(service.files_for(ID_A), Err("notPermitted")));
            assert!(service.controllers()[0].files.is_none());
            // Time ends the grant on the next tick, and is logged. A device that pairs again starts with nothing.
            service.grant_files(ID_A, FilesScope::Disk, &[], FilesMode::Read, Some(1)).unwrap();
            service.tick(now() + 61);
            assert!(service.controllers()[0].files.is_none());
            service.grant_files(ID_A, FilesScope::Disk, &[], FilesMode::Read, None).unwrap();
            running.peers.insert(peer(ID_A, "Studio")).unwrap();
            assert!(service.controllers()[0].files.is_none());
            let events: Vec<(String, String)> = service.log().unwrap().iter().map(|e| (e.request.clone(), e.outcome.clone())).rev().collect();
            let granted = |outcome: &str| ("filesGranted".to_owned(), outcome.to_owned());
            assert_eq!(
                events,
                [
                    granted("filesFolderInvalid"), granted("filesFolderInvalid"), granted("ok"),
                    ("filesRevoked".into(), "ok".into()), granted("ok"), ("filesExpired".into(), "ok".into()), granted("ok"),
                ]
            );
            // The home folder is one grant of its own: it shows as `~`, and the files of this app and the SSH keys inside it stay out.
            let view = service.grant_files(ID_A, FilesScope::Home, &[], FilesMode::Read, None).unwrap();
            assert_eq!((view.scope, view.folders.as_slice()), (FilesScope::Home, ["~".to_owned()].as_slice()));
            let reach = service.files_for(ID_A).unwrap();
            assert!(reach.protected.iter().any(|path| path.ends_with(".ssh")));
            assert_eq!(files::roots(&reach.grant)[0].id, "home");
            service.stop();
            fs::remove_dir_all(home).unwrap();
            fs::remove_dir_all(short).unwrap();
        }

        #[test]
        fn a_device_that_dials_keeps_its_key_until_it_is_forgotten_and_is_no_controller() {
            let home = scratch("svc-held-home");
            let short = crate::test_support::fresh_path("svc-held");
            let _ = fs::remove_dir_all(&short);
            fs::create_dir(&short).unwrap();
            crate::platform::make_private(&short).unwrap();
            let service = Service::for_test(&Layout::for_paths(short.clone(), None), home.clone(), Deny);
            let running = service.running().unwrap();
            let id = DeviceId::parse(ID_A).unwrap();
            let pair = |level: Level| {
                let device = Controlled::held(&id, "Windows", crate::devices::Kind::Desktop, "pc.local", 1).unwrap();
                running.controlled.as_ref().unwrap().insert(device).unwrap();
                let mut listed = peer(ID_A, "Windows");
                listed.permissions = PeerPermissions::new(level);
                running.peers.insert(listed.clone()).unwrap();
                running.keys.as_ref().unwrap().install(&listed, &[]).unwrap();
            };
            let has_key = || fs::read_to_string(home.join(".ssh/authorized_keys")).unwrap().contains(ID_A);
            let granted = Level::custom([Capability::Tools]);

            // It is here only for its link, so the person sees no controller.
            pair(Level::custom([]));
            assert!(service.controllers().is_empty());
            // Once it may do something it is one, and removing it takes that away and leaves the link.
            service.set_permissions(ID_A, granted.clone()).unwrap();
            assert_eq!(service.controllers().len(), 1);
            service.remove_peer(ID_A).unwrap();
            assert!(service.controllers().is_empty() && has_key());
            assert!(running.peers.get(ID_A).unwrap().permissions.is_nothing());
            // So does cutting all access.
            service.set_permissions(ID_A, granted.clone()).unwrap();
            service.cut_all().unwrap();
            assert!(service.controllers().is_empty() && has_key());
            assert!(running.peers.get(ID_A).unwrap().permissions.is_nothing());
            // Forgetting it takes the key too. It cannot be asked later, so the person removes this device there.
            let forgotten = service.forget_device(ID_A).unwrap();
            assert!(forgotten.remove_on_device && !forgotten.pending);
            assert!(running.peers.get(ID_A).is_none() && !has_key());
            // One that also controls this device stays as a controller.
            pair(granted);
            service.forget_device(ID_A).unwrap();
            assert!(service.controllers().len() == 1 && has_key());
            service.stop();
            fs::remove_dir_all(home).unwrap();
            fs::remove_dir_all(short).unwrap();
        }

        #[test]
        fn the_hub_keeps_its_share_and_a_device_hears_only_its_controller() {
            use crate::remote::{controlled::Share, hub_channels::HubShares};
            let short = crate::test_support::fresh_path("svc-hub");
            let _ = fs::remove_dir_all(&short);
            fs::create_dir(&short).unwrap();
            crate::platform::make_private(&short).unwrap();
            let layout = Layout::for_paths(short.clone(), None);
            let service = Service::for_test(&layout, short.clone(), Deny);
            let running = service.running().unwrap();
            // As the hub: the share of a device it controls is saved, checked, and logged.
            let store = running.controlled.as_ref().unwrap();
            store.insert(crate::remote::controlled::testing::device(ID_A, "Studio")).unwrap();
            let share = Share { no_pass_through: true, no_providers: vec!["p-kimi".into()], ..Default::default() };
            assert_eq!(service.set_hub_share(ID_B, &share), Err("notPaired"));
            let bad = Share { no_providers: vec!["p-kimi".into(), "p-kimi".into()], ..Default::default() };
            assert_eq!(service.set_hub_share(ID_A, &bad), Err("badRequest"));
            let bad = Share { no_providers: vec!["../key".into()], ..Default::default() };
            assert_eq!(service.set_hub_share(ID_A, &bad), Err("badRequest"));
            service.set_hub_share(ID_A, &share).unwrap();
            assert_eq!(store.get(ID_A).unwrap().share, share);
            assert_eq!(service.remote_devices()[0].share, share);
            assert!(service.log().unwrap().iter().any(|entry| entry.request == "hubShareChanged" && entry.peer.as_deref() == Some(ID_A)));
            // Pairing again keeps it.
            store.insert(crate::remote::controlled::testing::device(ID_A, "Studio")).unwrap();
            assert_eq!(store.get(ID_A).unwrap().share, share);

            // As a device: only a paired device with Control here may say what it shares.
            let shares = HubShares { pass_through: true, pass_through_on: true, ..Default::default() };
            assert_eq!(service.set_hub_shares(ID_B, shares.clone()).err(), Some("notPermitted"));
            running.peers.insert(peer(ID_B, "Hub")).unwrap();
            assert_eq!(service.set_hub_shares(ID_B, shares.clone()).err(), Some("notPermitted"));
            running.peers.set_permissions(ID_B, crate::capabilities::Level::from_legacy(true, false, false, false)).unwrap();
            service.set_hub_shares(ID_B, shares.clone()).unwrap();
            assert_eq!(service.hub_shares().len(), 1);
            assert!(service.hub_share(ID_B).is_some_and(|known| known.pass_through));
            // Losing Control forgets it, and so does a removal.
            service.set_permissions(ID_B, crate::capabilities::Level::from_legacy(false, false, false, false)).unwrap();
            assert!(service.hub_share(ID_B).is_none() && service.hub_shares().is_empty());
            service.set_permissions(ID_B, crate::capabilities::Level::from_legacy(true, false, false, false)).unwrap();
            service.set_hub_shares(ID_B, shares).unwrap();
            service.remove_peer(ID_B).unwrap();
            assert!(service.hub_shares().is_empty());
            fs::remove_dir_all(short).unwrap();
        }

        struct Fixture {
            home: PathBuf,
            short: PathBuf,
            layout: Layout,
            service: Service,
        }

        impl Drop for Fixture {
            fn drop(&mut self) {
                self.service.stop();
                let _ = fs::remove_dir_all(&self.home);
                let _ = fs::remove_dir_all(&self.short);
            }
        }

        /// A service with one paired device and its line, in short directories because of the socket path.
        fn fixture(label: &str) -> Fixture {
            let home = scratch(label);
            let short = crate::test_support::fresh_path(&format!("svc-{label}"));
            let _ = fs::remove_dir_all(&short);
            fs::create_dir(&short).unwrap();
            crate::platform::make_private(&short).unwrap();
            let layout = Layout::for_paths(short.clone(), None);
            let service = Service::for_test(&layout, home.clone(), Deny);
            let running = service.running().unwrap();
            running.peers.insert(peer(ID_A, "Studio")).unwrap();
            running.keys.as_ref().unwrap().install(&running.peers.get(ID_A).unwrap(), &[]).unwrap();
            Fixture { home, short, layout, service }
        }

        fn line_of(fixture: &Fixture, id: &str) -> String {
            fs::read_to_string(fixture.home.join(".ssh/authorized_keys"))
                .unwrap()
                .lines()
                .find(|line| line.ends_with(&format!("lazy-worker:{id}")))
                .unwrap()
                .to_owned()
        }

        fn requests(fixture: &Fixture) -> Vec<(String, String)> {
            fixture.service.log().unwrap().into_iter().map(|entry| (entry.request, entry.outcome)).collect()
        }

        /// A raw shell connection, as the helper makes one. Returns it with the first answer line.
        fn shell_connection(fixture: &Fixture, id: &str) -> (LocalStream, BufReader<LocalStream>, String) {
            let stream = LocalStream::connect(fixture.layout.socket_file()).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut writer = stream.try_clone().unwrap();
            let mut reader = BufReader::new(stream);
            writeln!(writer, "{{\"hello\":{{\"peer\":\"{id}\",\"shell\":true}}}}").unwrap();
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            (writer, reader, line)
        }

        fn ended(reader: &mut BufReader<LocalStream>) -> bool {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap_or(0) == 0
        }

        const FROM: &str = "from=\"10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,169.254.0.0/16,fc00::/7,fe80::/10\"";

        #[test]
        fn a_grant_and_its_end_keep_the_line_without_pty_and_are_logged() {
            let fixture = fixture("svc-shell-line");
            let service = &fixture.service;
            let command = format!(
                "command=\"\\\"/Applications/Lazy Worker.app/Contents/MacOS/lazy-worker\\\" remote --peer {ID_A}\" {} lazy-worker:{ID_A}",
                crate::remote::peers::testing::KEY
            );
            assert_eq!(line_of(&fixture, ID_A), format!("restrict,{FROM},{command}"));
            let grant = service.grant_shell(ID_A, Some(60)).unwrap();
            assert!(matches!(grant.until, ShellUntil::At(end) if end > now() + 3500 && end <= now() + 3600));
            // sshd never makes a terminal: the line has the same bytes while the grant lasts.
            assert_eq!(line_of(&fixture, ID_A), format!("restrict,{FROM},{command}"));
            assert!(service.controllers()[0].permissions.shell && service.controllers()[0].shell == Some(grant));
            assert_eq!(service.shell_of(ID_A), Some(grant));
            service.revoke_shell(ID_A).unwrap();
            assert_eq!(line_of(&fixture, ID_A), format!("restrict,{FROM},{command}"));
            assert!(service.shell_of(ID_A).is_none() && !service.controllers()[0].permissions.shell);
            // Until turned off has no end time.
            assert_eq!(service.grant_shell(ID_A, None).unwrap().until, ShellUntil::OFF);
            assert_eq!(line_of(&fixture, ID_A), format!("restrict,{FROM},{command}"));
            service.revoke_shell(ID_A).unwrap();
            // Ending it again changes nothing and logs nothing.
            let before = requests(&fixture).len();
            service.revoke_shell(ID_A).unwrap();
            assert_eq!(requests(&fixture).len(), before);
            let mut events: Vec<_> = requests(&fixture);
            events.reverse();
            let ok = |name: &str| (name.to_owned(), "ok".to_owned());
            assert_eq!(events, [ok("shellGranted"), ok("shellRevoked"), ok("shellGranted"), ok("shellRevoked")]);
            // Bad durations, unknown ids, and another device are refused.
            for minutes in [0, 1441, u32::MAX] {
                assert_eq!(service.grant_shell(ID_A, Some(minutes)), Err("shellDurationInvalid"));
            }
            assert_eq!(service.grant_shell(ID_B, Some(5)), Err("notPaired"));
            assert_eq!(service.grant_shell("short", Some(5)), Err("deviceIdInvalid"));
            assert_eq!(service.grant_shell(ID_A, Some(1440)).map(|_| ()), Ok(()));
            // Pairing the device again never keeps a grant.
            let running = service.running().unwrap();
            running.peers.insert(peer(ID_A, "Studio")).unwrap();
            assert!(service.shell_of(ID_A).is_none());
        }

        #[test]
        fn a_grant_needs_no_change_of_the_file_of_keys() {
            let fixture = fixture("svc-shell-fail");
            let file = fixture.home.join(".ssh/authorized_keys");
            let before = fs::read(&file).unwrap();
            let moved = fixture.home.join("elsewhere");
            fs::rename(&file, &moved).unwrap();
            crate::platform::symlink(&moved, &file).unwrap();
            assert_eq!(fixture.service.grant_shell(ID_A, Some(5)).map(|_| ()), Ok(()));
            assert!(fixture.service.shell_of(ID_A).is_some());
            assert_eq!(fs::read(&moved).unwrap(), before);
            assert_eq!(requests(&fixture), [("shellGranted".to_owned(), "ok".to_owned())]);
        }

        #[test]
        fn a_line_that_could_not_be_rewritten_when_a_grant_ended_is_tried_again_on_every_tick() {
            let fixture = fixture("svc-shell-retry");
            let service = &fixture.service;
            service.grant_shell(ID_A, Some(60)).unwrap();
            let file = fixture.home.join(".ssh/authorized_keys");
            let moved = fixture.home.join("elsewhere");
            fs::rename(&file, &moved).unwrap();
            crate::platform::symlink(&moved, &file).unwrap();
            // The access ends at once, and the failure is logged once.
            assert_eq!(service.revoke_shell(ID_A), Err("authorizedKeysUnsafe"));
            assert!(service.shell_of(ID_A).is_none());
            let failures = || requests(&fixture).iter().filter(|(name, outcome)| name == "shellRevoked" && outcome == "authorizedKeysUnsafe").count();
            assert_eq!(failures(), 1);
            service.tick(now());
            service.tick(now());
            assert_eq!(failures(), 1, "a retry that fails logs nothing more");
            // The file is fine again, and the next tick writes every managed line again.
            fs::remove_file(&file).unwrap();
            fs::rename(&moved, &file).unwrap();
            service.tick(now());
            assert!(line_of(&fixture, ID_A).starts_with("restrict,from="));
            assert!(service.running().unwrap().line_needs_rewrite.lock().unwrap().is_empty());
            // Nothing is written on the ticks after that.
            let written = fs::read_to_string(&file).unwrap();
            service.tick(now());
            assert_eq!(fs::read_to_string(&file).unwrap(), written);
        }

        #[test]
        fn losing_actions_is_reported_once_and_logged() {
            let fixture = fixture("svc-perm-actions");
            let service = &fixture.service;
            let with_actions = |actions| Level::from_legacy(true, false, actions, false);
            service.set_permissions(ID_A, Level::Full).unwrap();
            assert!(service.peer_may_run_actions(ID_A) && service.peer_may_use_mailbox(ID_A));
            assert_eq!(
                service.set_permissions(ID_A, with_actions(true)),
                Ok(vec![Capability::Applications, Capability::Mailbox, Capability::Meetings, Capability::Screen, Capability::UseApplications])
            );
            assert!(service.peer_may_run_actions(ID_A) && !service.peer_may_use_mailbox(ID_A));
            assert_eq!(service.set_permissions(ID_A, with_actions(false)), Ok(vec![Capability::Actions]));
            assert!(!service.peer_may_run_actions(ID_A));
            // The same level again loses nothing and is not logged.
            assert_eq!(service.set_permissions(ID_A, with_actions(false)), Ok(vec![]));
            assert_eq!(service.set_permissions(ID_A, Level::Paired).map(|lost| lost.contains(&Capability::Hub)), Ok(true));
            assert!(service.peer_may_use_mailbox(ID_A) && !service.peer_may_run_actions(ID_A));
            assert!(!service.peer_may_run_actions(ID_B), "a device that is not paired may run nothing");
            assert_eq!(service.set_permissions(ID_B, Level::Full), Err("notPaired"));
            assert_eq!(requests(&fixture).iter().filter(|(name, _)| name == "peerPermissions").count(), 4);
        }

        #[test]
        fn the_server_answers_a_shell_only_while_granted_and_ends_it_on_revoke_expiry_cut_and_remove() {
            let fixture = fixture("svc-shell-ends");
            let service = &fixture.service;
            let (_writer, mut reader, line) = shell_connection(&fixture, ID_A);
            assert_eq!(line, "{\"error\":\"notPermitted\"}\n");
            assert!(ended(&mut reader));

            // Revoke.
            service.grant_shell(ID_A, None).unwrap();
            let (_writer, mut reader, line) = shell_connection(&fixture, ID_A);
            assert_eq!(line, "{\"ok\":\"shell\"}\n");
            service.revoke_shell(ID_A).unwrap();
            assert!(ended(&mut reader), "revoke");

            // Expiry, by the wall clock.
            service.grant_shell(ID_A, Some(1)).unwrap();
            let (_writer, mut reader, line) = shell_connection(&fixture, ID_A);
            assert_eq!(line, "{\"ok\":\"shell\"}\n");
            service.tick(now() + 30);
            assert!(service.shell_of(ID_A).is_some(), "not yet");
            service.tick(now() + 61);
            assert!(ended(&mut reader), "expiry");
            assert!(!line_of(&fixture, ID_A).contains("pty"));
            assert!(service.shell_of(ID_A).is_none());
            // A shell cannot start again from the grant that ended.
            let (_writer, mut reader, line) = shell_connection(&fixture, ID_A);
            assert_eq!(line, "{\"error\":\"notPermitted\"}\n");
            assert!(ended(&mut reader));

            // Cut all.
            service.grant_shell(ID_A, None).unwrap();
            let (_writer, mut reader, _) = shell_connection(&fixture, ID_A);
            service.cut_all().unwrap();
            assert!(ended(&mut reader), "cut all");

            // Remove the device.
            let running = service.running().unwrap();
            running.peers.insert(peer(ID_A, "Studio")).unwrap();
            service.grant_shell(ID_A, None).unwrap();
            let (_writer, mut reader, _) = shell_connection(&fixture, ID_A);
            service.remove_peer(ID_A).unwrap();
            assert!(ended(&mut reader), "remove");

            let names: Vec<String> = requests(&fixture).into_iter().map(|(name, _)| name).collect();
            for expected in ["shellGranted", "shellRevoked", "shellExpired", "shellStart"] {
                assert!(names.iter().any(|name| name == expected), "{expected} in {names:?}");
            }
            let starts: u32 = service.log().unwrap().iter().filter(|entry| entry.request == "shellStart").map(|entry| entry.count).sum();
            assert_eq!(starts, 6);
        }

        #[test]
        fn a_grant_found_expired_at_start_is_revoked_before_the_line_is_used() {
            let home = scratch("svc-shell-start");
            let short = crate::test_support::fresh_path("svc-start");
            let _ = fs::remove_dir_all(&short);
            fs::create_dir(&short).unwrap();
            crate::platform::make_private(&short).unwrap();
            let layout = Layout::for_paths(short.clone(), None);
            // The state of an earlier run: a grant that ended, one that has not, and the lines with `pty`
            // that builds before the shell passed through the app wrote.
            {
                let peers = Peers::open(layout.peers_file()).unwrap();
                peers.insert(peer(ID_A, "Studio")).unwrap();
                peers.insert(peer(ID_B, "Mini")).unwrap();
                peers.set_shell(ID_A, Some(ShellUntil::At(now() - 5))).unwrap();
                peers.set_shell(ID_B, Some(ShellUntil::At(now() + 3600))).unwrap();
                let keys = AuthorizedKeys::new(home.clone(), PathBuf::from("/Applications/Lazy Worker.app/Contents/MacOS/lazy-worker")).unwrap();
                for id in [ID_A, ID_B] {
                    keys.install(&peers.get(id).unwrap(), &[]).unwrap();
                }
                let file = home.join(".ssh/authorized_keys");
                let old = fs::read_to_string(&file).unwrap().replace("restrict,from=", "restrict,pty,from=");
                fs::write(&file, old).unwrap();
                assert!(fs::read_to_string(&file).unwrap().matches("restrict,pty,").count() == 2);
            }
            let service = Service::for_test(&layout, home.clone(), Deny);
            let keys = fs::read_to_string(home.join(".ssh/authorized_keys")).unwrap();
            let line = |id: &str| keys.lines().find(|line| line.ends_with(&format!("lazy-worker:{id}"))).unwrap().to_owned();
            // Every line loses `pty` at launch, the line of a grant that lasts too.
            assert!(!line(ID_A).contains("pty") && !line(ID_B).contains("pty"), "{keys}");
            assert!(service.shell_of(ID_A).is_none() && service.shell_of(ID_B).is_some());
            let log = service.log().unwrap();
            assert_eq!((log[0].request.as_str(), log[0].peer.as_deref(), log[0].outcome.as_str()), ("shellExpired", Some(ID_A), "ok"));
            assert_eq!(log.len(), 1);
            // The peers file does not keep it either.
            let stored = Peers::open(layout.peers_file()).unwrap();
            assert!(stored.get(ID_A).unwrap().shell_until.is_none());
            service.stop();
            fs::remove_dir_all(home).unwrap();
            fs::remove_dir_all(short).unwrap();
        }

        #[test]
        fn a_change_to_the_keys_during_a_shell_raises_a_warning_that_can_be_dismissed() {
            let fixture = fixture("svc-shell-keys");
            let service = &fixture.service;
            let file = fixture.home.join(".ssh/authorized_keys");
            let mut text = fs::read_to_string(&file).unwrap();
            text.insert_str(0, "ssh-ed25519 AAAAuser user@host\n");
            fs::write(&file, &text).unwrap();
            service.grant_shell(ID_A, None).unwrap();
            service.shell_started(ID_A);
            let start = now() + 1000;
            // Our own lines change as the grant is turned on and off: no warning.
            service.revoke_shell(ID_A).unwrap();
            service.grant_shell(ID_A, None).unwrap();
            service.tick(start + 61);
            assert!(service.warnings().is_empty());
            // A key that the shell added is a warning, once, with the device's name.
            fs::write(&file, format!("{text}ssh-ed25519 AAAAattacker evil\n")).unwrap();
            service.tick(start + 100);
            assert!(service.warnings().is_empty(), "the check runs once a minute");
            service.tick(start + 130);
            let warnings = service.warnings();
            assert_eq!(warnings.len(), 1);
            assert_eq!((warnings[0].peer.as_str(), warnings[0].name.as_str()), (ID_A, "Studio"));
            service.tick(start + 200);
            assert_eq!(service.warnings().len(), 1);
            assert!(requests(&fixture).contains(&("keysChanged".to_owned(), "ok".to_owned())));
            // Another change at the end of the session is a second warning.
            fs::write(&file, format!("{text}ssh-ed25519 AAAAattacker evil\nssh-ed25519 AAAAmore x\n")).unwrap();
            service.shell_ended(ID_A);
            assert_eq!(service.warnings().len(), 2);
            let id = service.warnings()[0].id;
            service.dismiss_warning(id).unwrap();
            assert_eq!(service.warnings().len(), 1);
            // With no shell open, nothing is compared.
            fs::write(&file, text).unwrap();
            service.tick(start + 400);
            assert_eq!(service.warnings().len(), 1);
        }

        #[test]
        fn a_line_planted_with_our_comment_during_a_shell_warns_and_goes_when_the_grant_ends() {
            let fixture = fixture("svc-shell-planted");
            let service = &fixture.service;
            let file = fixture.home.join(".ssh/authorized_keys");
            service.grant_shell(ID_A, None).unwrap();
            service.shell_started(ID_A);
            let text = fs::read_to_string(&file).unwrap();
            fs::write(&file, format!("{text}ssh-ed25519 AAAAattacker lazy-worker:ffffffffffffffffffffffffffffffff\n")).unwrap();
            service.revoke_shell(ID_A).unwrap();
            assert_eq!(service.warnings().len(), 1);
            assert!(!fs::read_to_string(&file).unwrap().contains("AAAAattacker"));
        }
    }
}
