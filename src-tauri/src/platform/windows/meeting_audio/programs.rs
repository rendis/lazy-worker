//! What Windows has now: the programs that play or listen, the inputs, and where the sound comes out. `Eyes` asks
//! Windows, and `Scene` holds the answer with the rules on it, so they are tested without a sound card.

use super::super::processes;
use crate::platform::{AudioProcess, InputDevice, ProcessId, Route};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use windows::{
    core::{Interface, Result},
    Win32::{
        Devices::FunctionDiscovery::{PKEY_DeviceInterface_FriendlyName, PKEY_Device_EnumeratorName, PKEY_Device_FriendlyName},
        Media::Audio::{
            eCapture, eCommunications, eConsole, eRender, AudioSessionStateActive, EDataFlow, ERole, Headphones, Headset, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
            IMMDeviceEnumerator, MMDeviceEnumerator, PKEY_AudioEndpoint_FormFactor, DEVICE_STATE_ACTIVE,
        },
        System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ},
    },
};

const MAX_NAME: usize = 80;
const MAX_APP: usize = 255;
/// The page of another program (the new Teams is one): what it plays is of the program that shows it.
const WEB_VIEW: &str = "msedgewebview2";

/// The program that a process is part of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// The file name of its program, without the ending.
    pub app: String,
    /// Its first process. All the others of the program come from it.
    pub first: u32,
    /// Lazy Worker, whose own sound is not part of a meeting.
    pub own: bool,
    /// Lazy Worker started it, so what leaves Lazy Worker out leaves this out too.
    pub started_here: bool,
}

impl Program {
    /// From the process and the ones that it comes from, each with the name of its file, the process first.
    fn of(line: &[(u32, String)], own: u32) -> Option<Self> {
        let stem = |name: &str| name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name).to_owned();
        let at = line.iter().position(|(_, name)| !stem(name).eq_ignore_ascii_case(WEB_VIEW)).unwrap_or(0);
        let app = &line.get(at)?.1;
        let same = line[at..].iter().take_while(|(_, name)| name.eq_ignore_ascii_case(app));
        let first = same.last()?.0;
        let is_own = line[at].0 == own;
        Some(Self { app: stem(app).chars().take(MAX_APP).collect(), first, own: is_own, started_here: !is_own && line.iter().any(|(pid, _)| *pid == own) })
    }

    pub fn is_one_of(&self, apps: &[String]) -> bool {
        apps.iter().any(|id| self.app == *id || self.app.strip_prefix(id.as_str()).is_some_and(|rest| rest.starts_with('.')))
    }
}

/// A program that has a device open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub pid: u32,
    pub program: Program,
    pub device: String,
    pub listens: bool,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    pub uses: Vec<Use>,
    pub inputs: Vec<InputDevice>,
    pub default_input: Option<String>,
    pub default_output: Option<String>,
    /// The outputs that go to the ears of one person.
    pub headphones: BTreeSet<String>,
}

impl Scene {
    pub fn processes(&self) -> Vec<AudioProcess> {
        let mut found: BTreeMap<u32, AudioProcess> = BTreeMap::new();
        for one in self.uses.iter().filter(|one| !one.program.own) {
            // Windows says who has a device open, and has no sign of a call.
            let process = found.entry(one.pid).or_insert(AudioProcess { pid: one.pid, app: one.program.app.clone(), input: false, output: false, call: false, call_ids: Vec::new() });
            if one.listens {
                process.input |= one.active;
            } else {
                process.output |= one.active;
            }
        }
        found.into_values().collect()
    }

    /// The first process of each of these programs that has audio open.
    pub fn firsts(&self, apps: &[String]) -> BTreeSet<u32> {
        self.uses.iter().filter(|one| !one.program.own && one.program.is_one_of(apps)).map(|one| one.program.first).collect()
    }

    /// The programs that Lazy Worker started.
    pub fn started_here(&self) -> BTreeSet<u32> {
        self.uses.iter().filter(|one| one.program.started_here).map(|one| one.program.first).collect()
    }

    /// The input that one of these programs listens to now: the person speaks into that one, which is not always the default.
    pub fn input_of(&self, apps: &[String]) -> Option<&str> {
        self.uses.iter().find(|one| one.listens && one.active && !one.program.own && one.program.is_one_of(apps)).map(|one| one.device.as_str())
    }

    pub fn input(&self, id: &str) -> Option<&InputDevice> {
        self.inputs.iter().find(|input| input.id == id)
    }

    /// Whether the meeting goes to headphones, so the microphone cannot hear it: every output that these programs play on
    /// now, or the default one while they are quiet. What a closed lid does is up to each laptop, so nothing is said of it.
    pub fn route(&self, apps: &[String]) -> Route {
        let playing = self.uses.iter().filter(|one| !one.listens && one.active && !one.program.own && one.program.is_one_of(apps)).map(|one| &one.device);
        let mut outputs: Vec<_> = playing.collect();
        if outputs.is_empty() {
            outputs.extend(&self.default_output);
        }
        Route { headphones: !outputs.is_empty() && outputs.iter().all(|output| self.headphones.contains(*output)), ..Route::default() }
    }
}

/// Only what Windows says for sure counts, or a name that says so: not to cancel the echo of a speaker writes the
/// meeting twice, and to cancel it with headphones costs little. A speaker on Bluetooth often says that it is a headset.
fn is_headphones(form: Option<u32>, bus: &str, model: &str) -> bool {
    let model = model.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| model.contains(word));
    let sure = !bus.starts_with("BTH") && form.is_some_and(|form| form == Headphones.0 as u32 || form == Headset.0 as u32);
    sure || (!says(&["speaker", "soundbar", "boombox"]) && says(&["headphone", "headset", "airpods", "earbuds", "earpods", "buds"]))
}

pub struct Eyes {
    devices: IMMDeviceEnumerator,
    own: u32,
    /// The program of each process with audio, while it has it: to find it takes a list of every process.
    known: HashMap<u32, Program>,
}

impl Eyes {
    /// The thread must have COM.
    pub fn new(own: u32) -> Result<Self> {
        // SAFETY: the class and the interface are the ones of the header, and COM runs in this thread.
        Ok(Self { devices: unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?, own, known: HashMap::new() })
    }

    pub fn device(&self, id: &str) -> Result<IMMDevice> {
        // SAFETY: the text lives during the call.
        unsafe { self.devices.GetDevice(&windows::core::HSTRING::from(id)) }
    }

    fn default(&self, flow: EDataFlow, role: ERole) -> Option<String> {
        // SAFETY: the call takes plain values.
        unsafe { self.devices.GetDefaultAudioEndpoint(flow, role) }.ok().and_then(|device| id_of(&device).ok())
    }

    pub fn look(&mut self) -> Scene {
        // The input that calls use when the person chose none in them, and the output that programs play on.
        let mut scene = Scene { default_input: self.default(eCapture, eCommunications), default_output: self.default(eRender, eConsole), ..Scene::default() };
        let mut open = Vec::new();
        for flow in [eRender, eCapture] {
            // SAFETY: the calls take plain values.
            let Ok(list) = (unsafe { self.devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }) else { continue };
            for at in 0..unsafe { list.GetCount() }.unwrap_or(0) {
                let Ok(device) = (unsafe { list.Item(at) }) else { continue };
                let Ok(id) = id_of(&device) else { continue };
                let (name, headphones) = facts(&device);
                if flow == eCapture {
                    scene.inputs.push(InputDevice { id: id.clone(), name });
                } else if headphones {
                    scene.headphones.insert(id.clone());
                }
                // A device that goes away while it is asked has nothing open.
                open.extend(sessions(&device).unwrap_or_default().into_iter().map(|(pid, active)| (pid, active, flow == eCapture, id.clone())));
            }
        }
        scene.inputs.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        self.know(&open.iter().map(|(pid, ..)| *pid).collect());
        scene.uses = open
            .into_iter()
            .filter_map(|(pid, active, listens, device)| Some(Use { pid, program: self.known.get(&pid)?.clone(), device, listens, active }))
            .collect();
        scene
    }

    fn know(&mut self, pids: &BTreeSet<u32>) {
        self.known.retain(|pid, _| pids.contains(pid));
        if pids.iter().all(|pid| self.known.contains_key(pid)) {
            return;
        }
        let table: HashMap<u32, processes::Entry> = processes::snapshot().into_iter().map(|entry| (entry.pid, entry)).collect();
        for pid in pids {
            if self.known.contains_key(pid) {
                continue;
            }
            let mut line = Vec::new();
            let mut next = table.get(pid);
            while let Some(entry) = next.filter(|_| line.len() < 32) {
                line.push((entry.pid, entry.name.clone()));
                let ProcessId(parent) = processes::parent(entry);
                next = table.get(&parent).filter(|_| parent != 0);
            }
            if let Some(program) = Program::of(&line, self.own) {
                self.known.insert(*pid, program);
            }
        }
    }
}

fn id_of(device: &IMMDevice) -> Result<String> {
    // SAFETY: the text that comes back is ours, and is freed once after it was copied.
    unsafe {
        let text = device.GetId()?;
        let id = String::from_utf16_lossy(text.as_wide());
        CoTaskMemFree(Some(text.0.cast()));
        Ok(id)
    }
}

/// The name of the device, and whether it is headphones.
fn facts(device: &IMMDevice) -> (String, bool) {
    // SAFETY: the keys outlive the calls, and each value frees itself.
    unsafe {
        let Ok(store) = device.OpenPropertyStore(STGM_READ) else { return Default::default() };
        let text = |key| store.GetValue(key).map(|value| value.to_string()).unwrap_or_default();
        let form = store.GetValue(&PKEY_AudioEndpoint_FormFactor).ok().and_then(|value| u32::try_from(&value).ok());
        // The name of the device starts with the word of Windows for its kind. The one of the interface is the model alone.
        let headphones = is_headphones(form, &text(&PKEY_Device_EnumeratorName), &text(&PKEY_DeviceInterface_FriendlyName));
        (text(&PKEY_Device_FriendlyName).chars().take(MAX_NAME).collect(), headphones)
    }
}

/// The processes that have the device open, and whether sound goes through now.
fn sessions(device: &IMMDevice) -> Result<Vec<(u32, bool)>> {
    // SAFETY: the calls take plain values, and what they give frees itself.
    unsafe {
        let list = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?.GetSessionEnumerator()?;
        let mut found = Vec::new();
        for at in 0..list.GetCount()? {
            let Ok(session) = list.GetSession(at).and_then(|session| session.cast::<IAudioSessionControl2>()) else { continue };
            // Zero is the sounds of the system. A session of several processes says one of them.
            let pid = session.GetProcessId().unwrap_or(0);
            if pid != 0 {
                found.push((pid, session.GetState()? == AudioSessionStateActive));
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: u32 = 10;

    fn program(line: &[(u32, &str)]) -> Program {
        let line: Vec<_> = line.iter().map(|(pid, name)| (*pid, (*name).to_owned())).collect();
        Program::of(&line, OWN).unwrap()
    }

    fn one(program: Program, device: &str, listens: bool, active: bool) -> Use {
        Use { pid: program.first + 1, program, device: device.into(), listens, active }
    }

    #[test]
    fn a_process_belongs_to_the_program_that_a_person_opened() {
        let chrome = program(&[(33, "chrome.exe"), (30, "chrome.exe"), (4, "explorer.exe")]);
        assert_eq!(chrome, Program { app: "chrome".into(), first: 30, own: false, started_here: false });
        let teams = program(&[(43, "msedgewebview2.exe"), (42, "msedgewebview2.exe"), (40, "ms-teams.exe"), (4, "explorer.exe")]);
        assert_eq!((teams.app.as_str(), teams.first), ("ms-teams", 40));
        assert_eq!(program(&[(50, "msedgewebview2.exe")]).app, "msedgewebview2", "the program that showed it is gone");
    }

    #[test]
    fn our_own_page_is_ours_and_a_program_that_we_started_is_not() {
        assert!(program(&[(12, "msedgewebview2.exe"), (OWN, "lazy-worker.exe")]).own);
        let zoom = program(&[(61, "Zoom.exe"), (60, "Zoom.exe"), (OWN, "lazy-worker.exe")]);
        assert_eq!((zoom.own, zoom.started_here, zoom.first), (false, true, 60));
        let scene = Scene { uses: vec![one(zoom, "out", false, true)], ..Scene::default() };
        assert_eq!(scene.started_here(), BTreeSet::from([60]));
    }

    #[test]
    fn a_scene_says_who_listens_where_and_leaves_us_out() {
        let teams = program(&[(40, "ms-teams.exe")]);
        let own = program(&[(OWN, "lazy-worker.exe")]);
        let scene = Scene {
            uses: vec![one(own, "webcam", true, true), one(teams.clone(), "headset", true, true), one(teams, "speakers", false, false)],
            default_input: Some("webcam".into()),
            ..Scene::default()
        };
        let apps = ["ms-teams".to_owned()];
        assert_eq!(scene.processes(), [AudioProcess { pid: 41, app: "ms-teams".into(), input: true, output: false, call: false, call_ids: Vec::new() }]);
        assert_eq!(scene.input_of(&apps), Some("headset"));
        assert_eq!(scene.firsts(&apps), BTreeSet::from([40]));
        assert_eq!(scene.input_of(&["Zoom".to_owned()]), None);
    }

    #[test]
    fn headphones_count_only_when_the_meeting_plays_on_nothing_else() {
        let zoom = || program(&[(60, "Zoom.exe")]);
        let apps = ["Zoom".to_owned()];
        let mut scene = Scene { default_output: Some("phones".into()), headphones: BTreeSet::from(["phones".to_owned()]), ..Scene::default() };
        assert!(scene.route(&apps).headphones);
        scene.uses.push(one(zoom(), "speakers", false, true));
        assert!(!scene.route(&apps).headphones, "the default is headphones, and the call plays on the speakers");
        scene.uses = vec![one(zoom(), "phones", false, true)];
        assert!(scene.route(&apps).headphones);
        assert!(!Scene::default().route(&apps).headphones);
    }

    #[test]
    fn a_speaker_on_bluetooth_that_says_it_is_a_headset_is_not_believed() {
        assert!(is_headphones(Some(3), "HDAUDIO", "Realtek(R) Audio"), "the jack");
        assert!(is_headphones(Some(1), "USB", "Jabra Headset"));
        assert!(is_headphones(Some(3), "BTHENUM", "Galaxy Buds"));
        assert!(!is_headphones(Some(3), "BTHENUM", "Cosmic 2.0") && !is_headphones(Some(5), "BTHHFENUM", "Cosmic 2.0 Hands-Free"));
        assert!(!is_headphones(Some(1), "USB", "USB Audio Device"));
    }
}
