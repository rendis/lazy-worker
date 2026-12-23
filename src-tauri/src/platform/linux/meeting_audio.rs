//! The Linux adapter of `MeetingAudio`, through PipeWire. A session is one thread with one connection to the audio
//! server: it follows which programs use audio, and it records through streams of its own.
//!
//! Each channel is a stream that nothing connects by itself. The adapter links to it the ports that it must hear: the
//! playback of the programs of the meeting, or the input that the person speaks into. A change of the graph (another
//! input, a program that opens a second stream) changes the links and nothing else, so no audio is lost, and the server
//! mixes what goes to the same port. Our own sound is never linked.

mod graph;

use crate::platform::{echo::EchoCanceller, unix::echo::Aec3, AudioSession, Channel, Code, Command, Event, MeetingAudio, Message, Source, SAMPLE_RATE};
use graph::{Change, Class, Graph, Program, Slot};
use pipewire::{
    self as pw,
    core::{CoreRc, PW_ID_CORE},
    keys,
    link::Link,
    loop_::Timeout,
    node::{Node, NodeState},
    properties::{properties, PropertiesBox},
    proxy::{Listener, ProxyT},
    registry::{GlobalObject, RegistryRc},
    spa::{
        param::{
            audio::{AudioFormat, AudioInfoRaw, MAX_CHANNELS},
            ParamType,
        },
        pod::{deserialize::PodDeserializer, serialize::PodSerializer, Object, Pod, Value},
        sys,
        utils::{dict::DictRef, Direction, SpaTypes},
    },
    stream::{StreamFlags, StreamListener, StreamRc},
    types::ObjectType,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    io::Cursor,
    rc::Rc,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const FAILED: Code = "meetingAudioFailed";
const NO_MICROPHONE: Code = "meetingsMicrophoneUnavailable";
const INPUT_GONE: Code = "meetingVoiceInputGone";
/// Audio that waits for the app to read it, in samples (4 MiB). A slow reader loses audio, never memory.
const MAX_QUEUED: usize = 1 << 20;
/// A link that the server refused or took away is asked for again after this long, and no sooner.
const RETRY: Duration = Duration::from_secs(2);

pub fn adapter() -> Arc<dyn MeetingAudio> {
    Arc::new(Desktop)
}

struct Desktop;

impl MeetingAudio for Desktop {
    fn open(&self) -> Result<Box<dyn AudioSession>, Code> {
        let (outbox, inbox) = Outbox::new();
        let (commands, received) = pw::channel::channel();
        let (opened, answer) = mpsc::channel();
        let queued = outbox.queued.clone();
        let runner = thread::Builder::new()
            .name("meeting-audio".into())
            .spawn(move || {
                let result = run(received, &outbox, || {
                    let _ = opened.send(());
                });
                if result.is_err() {
                    eprintln!("lazy-worker: the audio server does not answer");
                }
                // Without an answer yet, `opened` closes and `open` fails.
                outbox.send(Message::Ended);
            })
            .map_err(|_| FAILED)?;
        let session = Session { commands, inbox: Mutex::new(inbox), queued, runner: Some(runner) };
        answer.recv().map_err(|_| FAILED)?;
        Ok(Box::new(session))
    }

    fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, Code> {
        Ok(Box::new(Aec3::new()?))
    }
}

/// What the session sends to its thread.
enum Order {
    Command(Command),
    Quit,
}

struct Session {
    commands: pw::channel::Sender<Order>,
    inbox: Mutex<mpsc::Receiver<Message>>,
    queued: Arc<AtomicUsize>,
    runner: Option<thread::JoinHandle<()>>,
}

impl AudioSession for Session {
    fn send(&self, command: Command) -> Result<(), Code> {
        if self.runner.as_ref().is_none_or(thread::JoinHandle::is_finished) {
            return Err(FAILED);
        }
        self.commands.send(Order::Command(command)).map_err(|_| FAILED)
    }

    fn receive(&self, wait: Duration) -> Option<Message> {
        let message = self.inbox.lock().unwrap().recv_timeout(wait).ok()?;
        if let Message::Audio { samples, .. } = &message {
            self.queued.fetch_sub(samples.len(), Ordering::Relaxed);
        }
        Some(message)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.commands.send(Order::Quit);
        if let Some(runner) = self.runner.take() {
            let _ = runner.join();
        }
    }
}

/// The way to the app. Events always go; audio is dropped when the app does not keep up.
#[derive(Clone)]
struct Outbox {
    messages: mpsc::Sender<Message>,
    queued: Arc<AtomicUsize>,
}

impl Outbox {
    fn new() -> (Self, mpsc::Receiver<Message>) {
        let (messages, inbox) = mpsc::channel();
        (Self { messages, queued: Arc::default() }, inbox)
    }

    fn send(&self, message: Message) {
        if let Message::Audio { samples, .. } = &message {
            if self.queued.load(Ordering::Relaxed) > MAX_QUEUED {
                return;
            }
            self.queued.fetch_add(samples.len(), Ordering::Relaxed);
        }
        let _ = self.messages.send(message);
    }

    fn event(&self, event: Event) {
        self.send(Message::Event(event));
    }
}

/// What the callbacks saw, in order. They only write it down: the loop works on it when no callback runs.
enum Seen {
    Added(GlobalObject<PropertiesBox>),
    Changed(Change),
    Order(Order),
    /// The server has answered everything that was asked before.
    Answered,
    Lost,
}

type Log = Rc<RefCell<Vec<Seen>>>;

fn note(log: &Log, seen: Seen) {
    log.borrow_mut().push(seen);
}

fn run(orders: pw::channel::Receiver<Order>, outbox: &Outbox, opened: impl FnOnce()) -> Result<(), pw::Error> {
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main, None)?;
    let core = context.connect_rc(None)?;
    let registry = core.get_registry_rc()?;
    let log = Log::default();
    let _orders = orders.attach(main.loop_(), {
        let log = log.clone();
        move |order| note(&log, Seen::Order(order))
    });
    let _core = core
        .add_listener_local()
        .error({
            let log = log.clone();
            // Only a broken connection ends the session. Any other error answers a request about something that is
            // gone, and the server gives some of those to the connection itself.
            move |id, _, code, message| {
                if id == PW_ID_CORE && code == -libc::EPIPE {
                    note(&log, Seen::Lost);
                } else {
                    eprintln!("lazy-worker: the audio server refused a request: {message}");
                }
            }
        })
        .done({
            let log = log.clone();
            move |id, _| {
                if id == PW_ID_CORE {
                    note(&log, Seen::Answered);
                }
            }
        })
        .register();
    let _registry = registry
        .add_listener_local()
        .global({
            let log = log.clone();
            move |global| note(&log, Seen::Added(global.to_owned()))
        })
        .global_remove({
            let log = log.clone();
            move |id| note(&log, Seen::Changed(Change::Removed(id)))
        })
        .register();

    let mut live = Live { core, registry, log: log.clone(), outbox: outbox.clone(), graph: Graph::new(std::process::id()), bound: HashMap::new(), capture: None, told: Told::default() };
    // The first answer comes after the list of what there is, and the second one after what each of them says of itself.
    let mut opened = Some(opened);
    let mut answers = 0;
    live.core.sync(0)?;
    loop {
        main.loop_().iterate(live.wait());
        let seen = std::mem::take(&mut *log.borrow_mut());
        if seen.is_empty() && live.capture.is_none() {
            continue;
        }
        for one in seen {
            match one {
                Seen::Added(global) => live.add(&global),
                Seen::Changed(change) => {
                    if let Change::Removed(id) = change {
                        live.bound.remove(&id);
                    }
                    live.graph.apply(change);
                }
                Seen::Order(Order::Command(command)) => live.command(command)?,
                Seen::Answered if answers == 0 => {
                    answers = 1;
                    live.core.sync(0)?;
                }
                Seen::Answered => {
                    if let Some(opened) = opened.take() {
                        opened();
                        outbox.event(Event::Ready);
                    }
                }
                Seen::Order(Order::Quit) | Seen::Lost => return Ok(()),
            }
        }
        if opened.is_none() {
            live.settle();
        }
    }
}

/// An object of the server that is followed. Dropping the listener first stops its callbacks.
struct Bound {
    _listener: Box<dyn Listener>,
    _proxy: Box<dyn ProxyT>,
}

/// What the app was told last, so that it hears each thing once.
#[derive(Default)]
struct Told {
    processes: Option<Vec<crate::platform::AudioProcess>>,
    inputs: Option<Vec<crate::platform::InputDevice>>,
    route: Option<crate::platform::Route>,
    input: Option<(String, bool)>,
}

struct Live {
    core: CoreRc,
    registry: RegistryRc,
    log: Log,
    outbox: Outbox,
    graph: Graph,
    bound: HashMap<u32, Bound>,
    capture: Option<Capture>,
    told: Told,
}

/// What is being heard.
struct Capture {
    source: Source,
    microphone: Hearing,
    /// None when only the microphone is recorded.
    meeting: Option<Hearing>,
    /// The microphone cannot be heard now, and the app knows.
    failed: bool,
}

/// One channel: its stream, and the links that feed it, by the port they come from and the port they go to.
struct Hearing {
    // In this order: the links go, then the listener, then its stream.
    links: HashMap<(u32, u32), Held>,
    /// A link was asked for and is not there yet.
    waiting: bool,
    _listener: StreamListener<()>,
    stream: StreamRc,
}

impl Live {
    /// How long the loop may sleep: a link that is not there yet may have to be asked for again.
    fn wait(&self) -> Timeout {
        let waiting = |hearing: &Hearing| hearing.waiting;
        if self.capture.as_ref().is_some_and(|capture| waiting(&capture.microphone) || capture.meeting.as_ref().is_some_and(waiting)) {
            Timeout::Finite(Duration::from_millis(500))
        } else {
            Timeout::Infinite
        }
    }

    /// Something new of the server. What can change is followed.
    fn add(&mut self, global: &GlobalObject<PropertiesBox>) {
        let id = global.id;
        let properties = |dict: Option<&DictRef>| -> graph::Properties { dict.map(|dict| dict.iter().map(|(key, value)| (key.to_owned(), value.to_owned())).collect()).unwrap_or_default() };
        let props = properties(global.props.as_ref().map(|props| props.as_ref()));
        match global.type_ {
            ObjectType::Client => {
                let Ok(client) = self.registry.bind::<pw::client::Client, _>(global) else { return };
                let log = self.log.clone();
                let listener = client
                    .add_listener_local()
                    .info(move |info| {
                        if let Some(props) = info.props() {
                            note(&log, Seen::Changed(Change::Client(id, properties(Some(props)))));
                        }
                    })
                    .register();
                self.follow(id, client, listener);
            }
            ObjectType::Node => {
                if Class::of(&props).is_none() {
                    return;
                }
                let Ok(node) = self.registry.bind::<Node, _>(global) else { return };
                let log = self.log.clone();
                let listener = node
                    .add_listener_local()
                    .info(move |info| {
                        let running = matches!(info.state(), NodeState::Running);
                        note(&log, Seen::Changed(Change::Node { id, running, properties: properties(info.props()) }));
                    })
                    .register();
                self.follow(id, node, listener);
            }
            ObjectType::Device => {
                if props.get("media.class").map(String::as_str) != Some("Audio/Device") {
                    return;
                }
                let Ok(device) = self.registry.bind::<pw::device::Device, _>(global) else { return };
                let log = self.log.clone();
                let listener = device
                    .add_listener_local()
                    .param(move |_, kind, _, _, param| {
                        if let (ParamType::Route, Some((place, headphones))) = (kind, param.and_then(route)) {
                            note(&log, Seen::Changed(Change::Route { device: id, place, headphones }));
                        }
                    })
                    .register();
                device.subscribe_params(&[ParamType::Route]);
                self.graph.apply(Change::Device(id, props));
                self.follow(id, device, listener);
            }
            ObjectType::Port => self.graph.apply(Change::Port(id, props)),
            ObjectType::Link => self.graph.apply(Change::Link(id, props)),
            ObjectType::Metadata if props.get("metadata.name").map(String::as_str) == Some("default") => {
                let Ok(metadata) = self.registry.bind::<pw::metadata::Metadata, _>(global) else { return };
                let log = self.log.clone();
                let listener = metadata
                    .add_listener_local()
                    .property(move |_, key, _, value| {
                        if let Some(key) = key {
                            note(&log, Seen::Changed(Change::Default(key.to_owned(), value.and_then(named))));
                        }
                        0
                    })
                    .register();
                self.follow(id, metadata, listener);
            }
            _ => {}
        }
    }

    fn follow(&mut self, id: u32, proxy: impl ProxyT + 'static, listener: impl Listener + 'static) {
        self.bound.insert(id, Bound { _listener: Box::new(listener), _proxy: Box::new(proxy) });
    }

    fn command(&mut self, command: Command) -> Result<(), pw::Error> {
        match command {
            Command::Capture(source) => {
                self.capture = None;
                self.told.input = None;
                self.capture = Some(Capture {
                    microphone: self.hear(Channel::Microphone)?,
                    meeting: if matches!(source, Source::Microphone(_)) { None } else { Some(self.hear(Channel::Meeting)?) },
                    source,
                    failed: false,
                });
                self.outbox.event(Event::Started);
            }
            Command::Stop => self.capture = None,
            // Linux has no permission to ask for: what a program plays is open to the programs of the same person.
            Command::Ask => self.outbox.event(Event::Started),
        }
        Ok(())
    }

    /// A stream of this channel, which gives 16 kHz samples and which nothing connects but the links of `settle`.
    fn hear(&self, channel: Channel) -> Result<Hearing, pw::Error> {
        let name = match channel {
            Channel::Microphone => "lazy-worker.microphone",
            Channel::Meeting => "lazy-worker.meeting",
        };
        let stream = StreamRc::new(
            self.core.clone(),
            name,
            properties! {
                *keys::MEDIA_TYPE => "Audio",
                *keys::MEDIA_CATEGORY => "Capture",
                *keys::NODE_NAME => name,
                *keys::NODE_DESCRIPTION => "Lazy Worker",
                *keys::NODE_AUTOCONNECT => "false",
                // It also runs while nothing plays, so the silence of a meeting has its length.
                *keys::NODE_ALWAYS_PROCESS => "true",
                "state.restore-props" => "false",
                "state.restore-target" => "false",
            },
        )?;
        let outbox = self.outbox.clone();
        let listener = stream
            .add_local_listener::<()>()
            .process(move |stream, ()| {
                // The time of this turn of the server, and how long ago the last sample was heard.
                let at = stream.time().ok().map(|time| {
                    let rate = time.rate();
                    let late = i128::from(time.delay()) * i128::from(rate.num) * 1_000_000_000 / i128::from(rate.denom.max(1));
                    i128::from(time.now()) - late
                });
                while let Some(mut buffer) = stream.dequeue_buffer() {
                    let Some(data) = buffer.datas_mut().first_mut() else { continue };
                    let (from, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
                    let samples = data.data().and_then(|bytes| bytes.get(from..from + size)).map(mono).unwrap_or_default();
                    let (Some(at), false) = (at, samples.is_empty()) else { continue };
                    let long = samples.len() as i128 * 1_000_000_000 / i128::from(SAMPLE_RATE);
                    outbox.send(Message::Audio { channel, at_ns: (at - long).max(0) as u64, samples });
                }
            })
            .register()?;
        let mut positions = [0; MAX_CHANNELS];
        positions[..2].copy_from_slice(&[sys::SPA_AUDIO_CHANNEL_FL, sys::SPA_AUDIO_CHANNEL_FR]);
        let mut format = AudioInfoRaw::new();
        format.set_format(AudioFormat::F32LE);
        format.set_rate(SAMPLE_RATE);
        format.set_channels(2);
        format.set_position(positions);
        let format = Value::Object(Object { type_: SpaTypes::ObjectParamFormat.as_raw(), id: ParamType::EnumFormat.as_raw(), properties: format.into() });
        let bytes = PodSerializer::serialize(Cursor::new(Vec::new()), &format).map(|(cursor, _)| cursor.into_inner()).map_err(|_| pw::Error::CreationFailed)?;
        stream.connect(Direction::Input, None, StreamFlags::MAP_BUFFERS, &mut [Pod::from_bytes(&bytes).ok_or(pw::Error::CreationFailed)?])?;
        Ok(Hearing { links: HashMap::new(), waiting: false, _listener: listener, stream })
    }

    /// Tells the app what changed, and makes the links that each channel needs now.
    fn settle(&mut self) {
        fn changed<T: PartialEq + Clone>(told: &mut Option<T>, now: &T) -> bool {
            let new = told.as_ref() != Some(now);
            if new {
                *told = Some(now.clone());
            }
            new
        }
        let processes = self.graph.processes();
        if changed(&mut self.told.processes, &processes) {
            self.outbox.event(Event::Processes(processes));
        }
        let inputs = self.graph.inputs();
        if changed(&mut self.told.inputs, &inputs) {
            self.outbox.event(Event::Inputs(inputs));
        }
        let route = self.graph.route();
        if changed(&mut self.told.route, &route) {
            self.outbox.event(Event::Route(route));
        }

        let Some(capture) = &mut self.capture else { return };
        if let Some(meeting) = &mut capture.meeting {
            let programs = match &capture.source {
                Source::Apps(apps) => Program::OneOf(apps),
                _ => Program::Any,
            };
            meeting.link(&self.core, &self.graph, &self.graph.playing(programs));
        }
        let input = match &capture.source {
            Source::Microphone(Some(chosen)) => self.graph.input(chosen),
            Source::Apps(apps) => self.graph.input_of(apps).or_else(|| self.graph.default_input()),
            Source::Everything | Source::Microphone(None) => self.graph.default_input(),
        };
        match input {
            Some(input) => {
                capture.failed = false;
                let said = (self.graph.name_of(input), self.graph.default_input() != Some(input));
                if changed(&mut self.told.input, &said) {
                    self.outbox.event(Event::Input { name: said.0, followed: said.1 });
                }
            }
            // A chosen input that is gone is not replaced by another one: the app says so and the person picks again.
            None if !capture.failed => {
                capture.failed = true;
                self.told.input = None;
                let chosen = matches!(capture.source, Source::Microphone(Some(_)));
                self.outbox.event(Event::Failed(Channel::Microphone, if chosen { INPUT_GONE } else { NO_MICROPHONE }));
            }
            None => {}
        }
        capture.microphone.link(&self.core, &self.graph, input.as_slice());
    }
}

/// A link that was asked for. The server ends it when its proxy goes.
struct Held {
    _proxy: Option<Link>,
    asked: Instant,
}

impl Hearing {
    /// Links these nodes to the stream, and lets go of the others.
    fn link(&mut self, core: &CoreRc, graph: &Graph, from: &[u32]) {
        let own = self.stream.node_id();
        let wanted = graph.links(from, own);
        self.links.retain(|ports, held| {
            // The server may refuse a link, or take it away while both of its ends are still there.
            wanted.contains_key(ports) && (graph.linked(*ports) || held.asked.elapsed() < RETRY)
        });
        for (ports, node) in wanted {
            self.links.entry(ports).or_insert_with(|| Held {
                _proxy: core
                    .create_object::<Link>(
                        "link-factory",
                        &properties! {
                            *keys::LINK_OUTPUT_NODE => node.to_string(),
                            *keys::LINK_OUTPUT_PORT => ports.0.to_string(),
                            *keys::LINK_INPUT_NODE => own.to_string(),
                            *keys::LINK_INPUT_PORT => ports.1.to_string(),
                        },
                    )
                    .ok(),
                asked: Instant::now(),
            });
        }
        self.waiting = self.links.keys().any(|ports| !graph.linked(*ports));
    }
}

/// The two channels of the stream as one.
fn mono(bytes: &[u8]) -> Vec<f32> {
    let sample = |bytes: &[u8]| f32::from_le_bytes(bytes.try_into().unwrap_or_default());
    bytes.chunks_exact(8).map(|both| (sample(&both[..4]) + sample(&both[4..])) / 2.0).collect()
}

/// The name in the value of a default device: `{"name":"alsa_input.…"}`.
fn named(value: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(value).ok()?.get("name")?.as_str().map(str::to_owned)
}

/// Where a device plays or listens now, from its `Route`: the part of the device, and whether it is headphones.
fn route(param: &Pod) -> Option<(Slot, bool)> {
    let (_, Value::Object(object)) = PodDeserializer::deserialize_any_from(param.as_bytes()).ok()? else { return None };
    let value = |key: u32| object.properties.iter().find(|property| property.key == key).map(|property| &property.value);
    let Value::Id(direction) = value(sys::SPA_PARAM_ROUTE_direction)? else { return None };
    let Value::Int(place) = value(sys::SPA_PARAM_ROUTE_device)? else { return None };
    // The first field counts the pairs of key and value that follow it.
    let kind = match value(sys::SPA_PARAM_ROUTE_info) {
        Some(Value::Struct(fields)) => fields.get(1..).unwrap_or_default().chunks_exact(2).find_map(|pair| match pair {
            [Value::String(key), Value::String(kind)] if key == "port.type" => Some(kind.clone()),
            _ => None,
        }),
        _ => None,
    };
    let slot = Slot { place: *place, plays: direction.0 == Direction::Output.as_raw() };
    Some((slot, kind.is_some_and(|kind| matches!(kind.as_str(), "headphones" | "headset"))))
}

#[cfg(test)]
mod tests;
