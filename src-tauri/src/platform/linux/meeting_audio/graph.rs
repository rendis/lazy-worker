//! What the audio server has now, as the adapter needs it: the programs that play or listen, the inputs, and the ports
//! to link. It holds no connection, so its rules are tested without a server.

use crate::platform::{AudioProcess, InputDevice, Route};
use std::collections::{BTreeMap, HashMap};

pub type Properties = HashMap<String, String>;

const MAX_NAME: usize = 80;
const MAX_APP: usize = 255;

/// What the server tells, one thing at a time.
#[derive(Debug)]
pub enum Change {
    Client(u32, Properties),
    Node { id: u32, running: bool, properties: Properties },
    Device(u32, Properties),
    Port(u32, Properties),
    Link(u32, Properties),
    Route { device: u32, place: Slot, headphones: bool },
    /// A setting of the server, such as the default input, with the name of the node that it holds.
    Default(String, Option<String>),
    Removed(u32),
}

/// One side of a device: its speakers, its microphone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Slot {
    pub place: i32,
    pub plays: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// A program that plays.
    Playing,
    /// A program that listens.
    Listening,
    Input,
    Output,
}

impl Class {
    pub fn of(properties: &Properties) -> Option<Self> {
        match properties.get("media.class")?.as_str() {
            "Stream/Output/Audio" => Some(Self::Playing),
            "Stream/Input/Audio" => Some(Self::Listening),
            "Audio/Source" | "Audio/Source/Virtual" => Some(Self::Input),
            "Audio/Sink" | "Audio/Duplex" => Some(Self::Output),
            _ => None,
        }
    }
}

struct Node {
    class: Class,
    running: bool,
    properties: Properties,
}

struct Port {
    node: u32,
    gives: bool,
    channel: String,
}

struct Join {
    from: u32,
    to: u32,
    ports: (u32, u32),
}

/// Which programs count.
pub enum Program<'a> {
    Any,
    OneOf(&'a [String]),
}

pub struct Graph {
    /// Lazy Worker, whose own sound is not part of a meeting.
    own: u32,
    clients: BTreeMap<u32, Properties>,
    nodes: BTreeMap<u32, Node>,
    devices: BTreeMap<u32, Properties>,
    ports: BTreeMap<u32, Port>,
    links: BTreeMap<u32, Join>,
    headphones: HashMap<(u32, Slot), bool>,
    defaults: HashMap<String, String>,
}

fn number<T: std::str::FromStr>(properties: &Properties, key: &str) -> Option<T> {
    properties.get(key)?.parse().ok()
}

fn short(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

impl Graph {
    pub fn new(own: u32) -> Self {
        Self { own, clients: BTreeMap::new(), nodes: BTreeMap::new(), devices: BTreeMap::new(), ports: BTreeMap::new(), links: BTreeMap::new(), headphones: HashMap::new(), defaults: HashMap::new() }
    }

    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Client(id, properties) => {
                self.clients.insert(id, properties);
            }
            Change::Node { id, running, properties } => {
                // A change of the state alone comes without the properties.
                match self.nodes.get_mut(&id) {
                    Some(node) => {
                        node.running = running;
                        node.properties.extend(properties);
                    }
                    None => {
                        if let Some(class) = Class::of(&properties) {
                            self.nodes.insert(id, Node { class, running, properties });
                        }
                    }
                }
            }
            Change::Device(id, properties) => {
                self.devices.insert(id, properties);
            }
            Change::Port(id, properties) => {
                let Some(node) = number(&properties, "node.id") else { return };
                // What a device plays can be read back from it, and that is no input.
                if properties.get("port.monitor").is_some_and(|monitor| monitor == "true") {
                    return;
                }
                let gives = properties.get("port.direction").is_some_and(|direction| direction == "out");
                let channel = properties.get("audio.channel").cloned().unwrap_or_default();
                self.ports.insert(id, Port { node, gives, channel });
            }
            Change::Link(id, properties) => {
                let end = |key: &str| number(&properties, key);
                if let (Some(from), Some(to), Some(out), Some(into)) = (end("link.output.node"), end("link.input.node"), end("link.output.port"), end("link.input.port")) {
                    self.links.insert(id, Join { from, to, ports: (out, into) });
                }
            }
            Change::Route { device, place, headphones } => {
                self.headphones.insert((device, place), headphones);
            }
            Change::Default(key, Some(name)) => {
                self.defaults.insert(key, name);
            }
            Change::Default(key, None) => {
                self.defaults.remove(&key);
            }
            Change::Removed(id) => {
                self.clients.remove(&id);
                self.nodes.remove(&id);
                self.devices.remove(&id);
                self.ports.remove(&id);
                self.links.remove(&id);
                self.headphones.retain(|(device, _), _| *device != id);
            }
        }
    }

    /// A property of the node, or of the program that made it.
    fn property<'a>(&'a self, node: &'a Node, key: &str) -> Option<&'a str> {
        let client = || self.clients.get(&number(&node.properties, "client.id")?)?.get(key);
        node.properties.get(key).or_else(client).map(String::as_str)
    }

    fn pid(&self, node: &Node) -> u32 {
        // A program of PulseAudio is a client of the server that speaks PulseAudio, and says its own process.
        ["application.process.id", "pipewire.sec.pid"].iter().find_map(|key| self.property(node, key)?.parse().ok()).unwrap_or(0)
    }

    /// What names the program: the id of its package when it runs in a sandbox, or its executable.
    fn app(&self, node: &Node) -> String {
        let named = ["pipewire.access.portal.app_id", "application.process.binary", "application.name"].iter().find_map(|key| self.property(node, key).filter(|name| !name.is_empty()));
        short(named.unwrap_or_default(), MAX_APP)
    }

    /// Our own sound: this process, and the one that shows our pages.
    fn is_own(&self, node: &Node) -> bool {
        let pid = self.pid(node);
        pid == self.own || (self.app(node).starts_with("WebKit") && parent(pid) == Some(self.own))
    }

    /// The streams of other programs.
    fn streams(&self) -> impl Iterator<Item = (u32, &Node)> {
        self.nodes.iter().filter(|(_, node)| matches!(node.class, Class::Playing | Class::Listening) && !self.is_own(node)).map(|(id, node)| (*id, node))
    }

    pub fn processes(&self) -> Vec<AudioProcess> {
        let mut found: BTreeMap<(u32, String), AudioProcess> = BTreeMap::new();
        // PipeWire has streams and no calls. A program opens its streams again when its input changes, so their numbers would
        // cut one call in two.
        for (_, node) in self.streams() {
            let (pid, app) = (self.pid(node), self.app(node));
            let process = found.entry((pid, app.clone())).or_insert(AudioProcess { pid, app, input: false, output: false, call: false, call_ids: Vec::new() });
            match node.class {
                Class::Listening => process.input |= node.running,
                _ => process.output |= node.running,
            }
        }
        found.into_values().collect()
    }

    fn matches(&self, node: &Node, program: &Program) -> bool {
        match program {
            Program::Any => true,
            Program::OneOf(apps) => {
                let app = self.app(node);
                apps.iter().any(|id| app == *id || app.strip_prefix(id.as_str()).is_some_and(|rest| rest.starts_with('.')))
            }
        }
    }

    /// The streams that these programs play, also the ones that are quiet now.
    pub fn playing(&self, program: Program) -> Vec<u32> {
        self.streams().filter(|(_, node)| node.class == Class::Playing && self.matches(node, &program)).map(|(id, _)| id).collect()
    }

    fn inputs_of(&self) -> impl Iterator<Item = (u32, &Node)> {
        self.nodes.iter().filter(|(_, node)| node.class == Class::Input).map(|(id, node)| (*id, node))
    }

    pub fn inputs(&self) -> Vec<InputDevice> {
        let mut found: Vec<_> = self
            .inputs_of()
            .filter_map(|(id, node)| Some(InputDevice { id: node.properties.get("node.name")?.clone(), name: self.name_of(id) }))
            .collect();
        found.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        found
    }

    /// The input with this id, as `inputs` gives it.
    pub fn input(&self, name: &str) -> Option<u32> {
        self.inputs_of().find(|(_, node)| node.properties.get("node.name").is_some_and(|own| own == name)).map(|(id, _)| id)
    }

    pub fn default_input(&self) -> Option<u32> {
        self.defaults.get("default.audio.source").and_then(|name| self.input(name)).or_else(|| self.inputs_of().next().map(|(id, _)| id))
    }

    /// The input that one of these programs listens to now: the person speaks into that one, which is not always the default.
    pub fn input_of(&self, apps: &[String]) -> Option<u32> {
        let listening = self.streams().filter(|(_, node)| node.class == Class::Listening && node.running && self.matches(node, &Program::OneOf(apps)));
        let mut from = listening.flat_map(|(id, _)| self.links.values().filter(move |link| link.to == id).map(|link| link.from));
        from.find(|id| self.nodes.get(id).is_some_and(|node| node.class == Class::Input))
    }

    pub fn name_of(&self, id: u32) -> String {
        let Some(node) = self.nodes.get(&id) else { return String::new() };
        let name = ["node.description", "node.nick", "node.name"].iter().find_map(|key| node.properties.get(*key));
        short(name.map(String::as_str).unwrap_or_default(), MAX_NAME)
    }

    /// Whether the output goes to headphones, so the microphone cannot hear the meeting. Only what the system says for
    /// sure counts, or a name that says so. Anything else may be a speaker: to cancel the echo with real headphones costs
    /// little, and not to cancel it with speakers writes the meeting twice.
    ///
    /// The lid says nothing here: a laptop with Linux keeps its microphone when it is closed.
    pub fn route(&self) -> Route {
        let output = self.defaults.get("default.audio.sink").and_then(|name| {
            self.nodes.values().find(|node| node.class == Class::Output && node.properties.get("node.name").is_some_and(|own| own == name))
        });
        Route { headphones: output.is_some_and(|node| self.is_headphones(node)), ..Route::default() }
    }

    fn is_headphones(&self, node: &Node) -> bool {
        let device: Option<u32> = number(&node.properties, "device.id");
        let place = number(&node.properties, "card.profile.device").unwrap_or(0);
        if device.is_some_and(|device| self.headphones.get(&(device, Slot { place, plays: true })) == Some(&true)) {
            return true;
        }
        let factor = |properties: &Properties| properties.get("device.form-factor").is_some_and(|kind| matches!(kind.as_str(), "headphone" | "headset" | "hands-free"));
        if factor(&node.properties) || device.and_then(|device| self.devices.get(&device)).is_some_and(factor) {
            return true;
        }
        let name = node.properties.get("node.description").map(|name| name.to_lowercase()).unwrap_or_default();
        let says = |words: &[&str]| words.iter().any(|word| name.contains(word));
        !says(&["speaker", "soundbar", "homepod", "boombox"]) && says(&["headphone", "headset", "airpods", "earbuds", "earpods", "buds"])
    }

    /// The links that take the sound of these nodes to our stream, by their ports, with the node that gives it. What has
    /// one channel goes to both of ours. Of more than two, the front ones count, where people speak.
    pub fn links(&self, from: &[u32], own: u32) -> BTreeMap<(u32, u32), u32> {
        let into = |channel: &str| self.ports.iter().find(|(_, port)| port.node == own && !port.gives && port.channel == channel).map(|(id, _)| *id);
        let (Some(left), Some(right)) = (into("FL"), into("FR")) else { return BTreeMap::new() };
        let mut found = BTreeMap::new();
        for (id, port) in self.ports.iter().filter(|(_, port)| port.gives && from.contains(&port.node)) {
            let to: &[u32] = match port.channel.as_str() {
                "FL" | "AUX0" => &[left],
                "FR" | "AUX1" => &[right],
                "MONO" | "FC" | "" => &[left, right],
                _ => &[],
            };
            found.extend(to.iter().map(|to| ((*id, *to), port.node)));
        }
        found
    }

    pub fn linked(&self, ports: (u32, u32)) -> bool {
        self.links.values().any(|link| link.ports == ports)
    }
}

fn parent(pid: u32) -> Option<u32> {
    use crate::platform::{linux::processes, ProcessId};
    processes::adapter().info(ProcessId(pid)).map(|info| info.parent.0)
}
