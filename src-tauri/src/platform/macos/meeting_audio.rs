//! The macOS adapter of `MeetingAudio`: the capture helper (`native/capture/main.swift`), a program of its own that
//! needs macOS 14.2 for the Core Audio process tap. The app starts it with its standard input and output as pipes and
//! talks to it in bounded frames. No socket, no file, and no audio on the disk.
//!
//! A frame is `[kind: u8][length: u32 little endian][payload]`, at most `MAX_FRAME` bytes.
//! - To the helper, kind 1: a JSON command (`capture`, `stop`, `quit`).
//! - From the helper, kind 1: audio (channel `u8`, host time `u64` in nanoseconds, then `f32` samples), and kind 2: a
//!   JSON event. A frame of another kind, or an event this app does not know, is skipped.

use crate::platform::{
    echo::EchoCanceller,
    meeting_audio::{AudioProcess, AudioSession, Channel, Command, Event, InputDevice, MeetingAudio, Message, MicrophoneAccess, Route, Source},
    Code,
};
use serde_json::Value;
use std::{
    io::{self, Read, Write},
    process::{Child, ChildStdin, Stdio},
    sync::{
        mpsc::{sync_channel, Receiver, RecvTimeoutError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// The largest frame either side accepts.
pub const MAX_FRAME: usize = 1 << 20;
/// The most processes one list of the helper may hold.
const MAX_PROCESSES: usize = 512;
/// The calls of one process.
const MAX_CALLS: usize = 32;
/// The most input devices one list of the helper may hold.
const MAX_INPUTS: usize = 64;
/// Messages that wait for the reader. A full queue slows the helper, which then drops audio, never memory.
const QUEUE: usize = 256;
/// How long the helper has to end after it is asked.
const END_WAIT: Duration = Duration::from_secs(2);

pub const FAILED: Code = "meetingAudioFailed";

pub fn adapter() -> Arc<dyn MeetingAudio> {
    Arc::new(Helper)
}

struct Helper;

/// The microphone permission, asked from this program itself (AVFoundation). The capture helper is attributed to the
/// app that starts it, so the app must hold the permission (and, under the hardened runtime, the entitlement).
mod microphone {
    use super::{Duration, MicrophoneAccess};
    use block2::RcBlock;
    use objc2::{msg_send, runtime::{AnyClass, Bool}};
    use objc2_foundation::NSString;
    use std::sync::mpsc::channel;

    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {
        static AVMediaTypeAudio: &'static NSString;
    }

    /// How long a person has to answer the system's question.
    const ANSWER_WAIT: Duration = Duration::from_secs(120);

    pub fn access() -> MicrophoneAccess {
        let Some(class) = AnyClass::get(c"AVCaptureDevice") else { return MicrophoneAccess::Allowed };
        // AVAuthorizationStatus: 0 not determined, 1 restricted, 2 denied, 3 authorized.
        let status: isize = unsafe { msg_send![class, authorizationStatusForMediaType: AVMediaTypeAudio] };
        match status {
            3 => MicrophoneAccess::Allowed,
            0 => MicrophoneAccess::NotAsked,
            _ => MicrophoneAccess::Denied,
        }
    }

    pub fn request() -> bool {
        let Some(class) = AnyClass::get(c"AVCaptureDevice") else { return true };
        let (sender, receiver) = channel();
        let answer = RcBlock::new(move |granted: Bool| {
            let _ = sender.send(granted.as_bool());
        });
        let _: () = unsafe { msg_send![class, requestAccessForMediaType: AVMediaTypeAudio, completionHandler: &*answer] };
        receiver.recv_timeout(ANSWER_WAIT).unwrap_or(false)
    }
}

impl MeetingAudio for Helper {
    fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, Code> {
        Ok(Box::new(crate::platform::unix::echo::Aec3::new()?))
    }

    fn microphone_access(&self) -> MicrophoneAccess {
        microphone::access()
    }

    fn request_microphone(&self) -> bool {
        microphone::request()
    }

    fn open(&self) -> Result<Box<dyn AudioSession>, Code> {
        let mut child = crate::spawn::command(helper().ok_or(FAILED)?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| FAILED)?;
        let (Some(stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(FAILED);
        };
        let (sender, receiver) = sync_channel(QUEUE);
        thread::spawn(move || {
            while let Ok(Some(message)) = read_message(&mut stdout) {
                if sender.send(message).is_err() {
                    return;
                }
            }
            let _ = sender.send(Message::Ended);
        });
        Ok(Box::new(Session { stdin: Mutex::new(Some(stdin)), messages: Mutex::new(receiver), child: Mutex::new(child) }))
    }

    /// Privacy & Security, at "Screen & System Audio Recording" (the permission of the process tap). macOS has no
    /// public list of these anchors; one it does not know still opens Privacy & Security.
    fn open_permission_settings(&self) -> Result<(), Code> {
        super::settings::adapter().open(crate::platform::Pane::SystemAudio)
    }
}

struct Session {
    stdin: Mutex<Option<ChildStdin>>,
    messages: Mutex<Receiver<Message>>,
    child: Mutex<Child>,
}

/// The helper beside this program. In a development build it is in `binaries/`, so the tests need no bundle.
fn helper() -> Option<std::path::PathBuf> {
    let beside = std::env::current_exe().ok()?.with_file_name("meeting-capture-helper");
    if beside.is_file() || !cfg!(debug_assertions) {
        return Some(beside);
    }
    Some(std::path::PathBuf::from(format!("{}/binaries/meeting-capture-helper-{}-apple-darwin", env!("CARGO_MANIFEST_DIR"), std::env::consts::ARCH)))
}

impl AudioSession for Session {
    fn send(&self, command: Command) -> Result<(), Code> {
        let mut stdin = self.stdin.lock().map_err(|_| FAILED)?;
        let pipe = stdin.as_mut().ok_or(FAILED)?;
        pipe.write_all(&encode(&command)).and_then(|()| pipe.flush()).map_err(|_| FAILED)
    }

    fn receive(&self, wait: Duration) -> Option<Message> {
        match self.messages.lock().ok()?.recv_timeout(wait) {
            Ok(message) => Some(message),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Message::Ended),
        }
    }
}

impl Drop for Session {
    /// The helper tears its devices down when its input closes. A helper that does not end in time is killed.
    fn drop(&mut self) {
        if let Ok(mut stdin) = self.stdin.lock() {
            if let Some(mut pipe) = stdin.take() {
                let _ = pipe.write_all(&frame(1, br#"{"cmd":"quit"}"#));
            }
        }
        let Ok(mut child) = self.child.lock() else { return };
        let started = Instant::now();
        while started.elapsed() < END_WAIT {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(payload.len() + 5);
    bytes.push(kind);
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

fn encode(command: &Command) -> Vec<u8> {
    let json = match command {
        Command::Capture(Source::Everything) => serde_json::json!({ "cmd": "capture", "scope": "global" }),
        Command::Capture(Source::Microphone(None)) => serde_json::json!({ "cmd": "capture", "scope": "microphone" }),
        Command::Capture(Source::Microphone(Some(device))) => serde_json::json!({ "cmd": "capture", "scope": "microphone", "device": device }),
        Command::Capture(Source::Apps(apps)) => serde_json::json!({ "cmd": "capture", "scope": "apps", "bundles": apps }),
        Command::Stop => serde_json::json!({ "cmd": "stop" }),
        Command::Ask => serde_json::json!({ "cmd": "ask" }),
    };
    frame(1, json.to_string().as_bytes())
}

/// Reads frames until one is a message. `Ok(None)` at the end of the input, an error for a frame that breaks the rules
/// (the session ends, because the stream cannot be trusted past it).
fn read_message(reader: &mut impl Read) -> io::Result<Option<Message>> {
    loop {
        let mut header = [0u8; 5];
        match reader.read_exact(&mut header) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(error) => return Err(error),
        }
        let length = u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize;
        if length > MAX_FRAME {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too long"));
        }
        let mut payload = vec![0u8; length];
        reader.read_exact(&mut payload)?;
        if let Some(message) = parse(header[0], &payload) {
            return Ok(Some(message));
        }
    }
}

/// One frame as a message, or none for a frame that means nothing to this app.
fn parse(kind: u8, payload: &[u8]) -> Option<Message> {
    match kind {
        1 => audio(payload),
        2 => event(payload).map(Message::Event),
        _ => None,
    }
}

fn audio(payload: &[u8]) -> Option<Message> {
    let (head, body) = payload.split_at_checked(9)?;
    let channel = match head[0] {
        0 => Channel::Microphone,
        1 => Channel::Meeting,
        _ => return None,
    };
    if body.len() % 4 != 0 {
        return None;
    }
    let at_ns = u64::from_le_bytes(head[1..9].try_into().ok()?);
    let samples = body
        .as_chunks::<4>().0.iter().copied()
        .map(f32::from_le_bytes)
        // A sample that is not a number would poison the canceller.
        .map(|sample| if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 })
        .collect();
    Some(Message::Audio { channel, at_ns, samples })
}

fn channel_named(name: &str) -> Option<Channel> {
    match name {
        "microphone" => Some(Channel::Microphone),
        "meeting" => Some(Channel::Meeting),
        _ => None,
    }
}

fn event(payload: &[u8]) -> Option<Event> {
    let value: Value = serde_json::from_slice(payload).ok()?;
    let flag = |name: &str| value[name].as_bool().unwrap_or(false);
    match value["event"].as_str()? {
        "ready" => Some(Event::Ready),
        "started" => Some(Event::Started),
        "route" => Some(Event::Route(Route { headphones: flag("headphones"), personal_microphone: flag("personalMicrophone"), lid_closed: flag("lidClosed"), built_in_microphone: flag("builtInMicrophone") })),
        "inputs" => {
            // Names come from devices (a camera, a headset): bounded, with no control characters, and a bounded list.
            let list = value["list"].as_array()?;
            let devices = list
                .iter()
                .take(MAX_INPUTS)
                .filter_map(|entry| {
                    let id = entry["id"].as_str().filter(|id| !id.is_empty() && id.len() <= 255)?.to_owned();
                    let name: String = entry["name"].as_str()?.chars().filter(|c| !c.is_control()).take(80).collect();
                    Some(InputDevice { id, name: if name.is_empty() { "?".into() } else { name } })
                })
                .collect();
            Some(Event::Inputs(devices))
        }
        "rebuilt" => Some(Event::Rebuilt(channel_named(value["channel"].as_str()?)?)),
        "input" => {
            // A name comes from a device (a camera, a headset): bounded, with no control characters.
            let name: String = value["name"].as_str()?.chars().filter(|c| !c.is_control()).take(80).collect();
            (!name.is_empty()).then(|| Event::Input { name, followed: flag("followed") })
        }
        "failed" => {
            let code = match value["code"].as_str()? {
                "microphoneDenied" => "meetingsMicrophoneDenied",
                "microphoneUnavailable" => "meetingsMicrophoneUnavailable",
                "inputGone" => "meetingVoiceInputGone",
                "meetingSilent" => "meetingsAudioSilent",
                // The program of the meeting has no audio yet. The helper tries again by itself.
                "noProcess" => return None,
                _ => FAILED,
            };
            Some(Event::Failed(channel_named(value["channel"].as_str()?)?, code))
        }
        "processes" => {
            let list = value["list"].as_array()?;
            let processes = list
                .iter()
                .take(MAX_PROCESSES)
                .filter_map(|entry| {
                    let app = entry["bundle"].as_str().filter(|app| app.len() <= 255)?;
                    Some(AudioProcess {
                        pid: u32::try_from(entry["pid"].as_i64()?).ok()?,
                        app: app.to_owned(),
                        input: entry["input"].as_bool().unwrap_or(false),
                        output: entry["output"].as_bool().unwrap_or(false),
                        call: entry["call"].as_bool().unwrap_or(false),
                        call_ids: entry["calls"].as_array().map(|ids| ids.iter().take(MAX_CALLS).filter_map(Value::as_u64).collect()).unwrap_or_default(),
                    })
                })
                .collect();
            Some(Event::Processes(processes))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn audio_frame(channel: u8, at: u64, samples: &[f32]) -> Vec<u8> {
        let mut payload = vec![channel];
        payload.extend_from_slice(&at.to_le_bytes());
        for sample in samples {
            payload.extend_from_slice(&sample.to_le_bytes());
        }
        frame(1, &payload)
    }

    #[test]
    fn an_audio_frame_carries_its_channel_clock_and_samples() {
        let mut input = Cursor::new(audio_frame(1, 123_456_789, &[0.5, -0.25]));
        assert_eq!(
            read_message(&mut input).unwrap(),
            Some(Message::Audio { channel: Channel::Meeting, at_ns: 123_456_789, samples: vec![0.5, -0.25] })
        );
        assert_eq!(read_message(&mut input).unwrap(), None);
    }

    #[test]
    fn samples_that_are_not_numbers_become_silence_and_loud_ones_are_clamped() {
        let mut input = Cursor::new(audio_frame(0, 1, &[f32::NAN, f32::INFINITY, 4.0, -9.0]));
        let Some(Message::Audio { samples, .. }) = read_message(&mut input).unwrap() else { panic!("audio") };
        assert_eq!(samples, vec![0.0, 0.0, 1.0, -1.0]);
    }

    #[test]
    fn events_of_the_helper_become_domain_events() {
        let json = |text: &str| frame(2, text.as_bytes());
        let mut bytes = Vec::new();
        bytes.extend(json(r#"{"event":"ready","version":1}"#));
        bytes.extend(json(r#"{"event":"route","headphones":true,"lidClosed":true,"builtInMicrophone":true,"personalMicrophone":true}"#));
        bytes.extend(json(r#"{"event":"processes","list":[{"pid":42,"bundle":"us.zoom.xos","input":true,"output":false},{"pid":43,"bundle":"com.microsoft.teams2","input":false,"output":false,"call":true,"calls":[7,9]}]}"#));
        bytes.extend(json(r#"{"event":"rebuilt","channel":"meeting","reason":"silence"}"#));
        bytes.extend(json("{\"event\":\"input\",\"name\":\"Brio\\u0007\",\"followed\":true}"));
        bytes.extend(json("{\"event\":\"inputs\",\"list\":[{\"id\":\"BuiltInMic\",\"name\":\"Micr\\u00f3fono\\u0007\"},{\"id\":\"\",\"name\":\"x\"}]}"));
        bytes.extend(json(r#"{"event":"failed","channel":"microphone","code":"inputGone"}"#));
        bytes.extend(json(r#"{"event":"failed","channel":"microphone","code":"microphoneDenied"}"#));
        bytes.extend(json(r#"{"event":"failed","channel":"meeting","code":"aggregateFailed"}"#));
        bytes.extend(json(r#"{"event":"failed","channel":"meeting","code":"meetingSilent"}"#));
        let mut input = Cursor::new(bytes);
        let mut events = Vec::new();
        while let Some(Message::Event(event)) = read_message(&mut input).unwrap() {
            events.push(event);
        }
        assert_eq!(
            events,
            vec![
                Event::Ready,
                Event::Route(Route { headphones: true, personal_microphone: true, lid_closed: true, built_in_microphone: true }),
                Event::Processes(vec![
                    AudioProcess { pid: 42, app: "us.zoom.xos".into(), input: true, output: false, call: false, call_ids: vec![] },
                    AudioProcess { pid: 43, app: "com.microsoft.teams2".into(), input: false, output: false, call: true, call_ids: vec![7, 9] },
                ]),
                Event::Rebuilt(Channel::Meeting),
                Event::Input { name: "Brio".into(), followed: true },
                Event::Inputs(vec![InputDevice { id: "BuiltInMic".into(), name: "Micr\u{f3}fono".into() }]),
                Event::Failed(Channel::Microphone, "meetingVoiceInputGone"),
                Event::Failed(Channel::Microphone, "meetingsMicrophoneDenied"),
                Event::Failed(Channel::Meeting, FAILED),
                Event::Failed(Channel::Meeting, "meetingsAudioSilent"),
            ]
        );
    }

    #[test]
    fn frames_the_app_does_not_know_are_skipped() {
        let mut bytes = frame(9, b"whatever");
        bytes.extend(frame(2, br#"{"event":"somethingNew"}"#));
        bytes.extend(frame(2, b"not json"));
        bytes.extend(frame(2, br#"{"event":"failed","channel":"meeting","code":"noProcess"}"#));
        bytes.extend(audio_frame(7, 0, &[0.0]));
        bytes.extend(frame(2, br#"{"event":"started"}"#));
        assert_eq!(read_message(&mut Cursor::new(bytes)).unwrap(), Some(Message::Event(Event::Started)));
    }

    #[test]
    fn a_frame_over_the_limit_or_cut_short_ends_the_stream() {
        let mut long = vec![2u8];
        long.extend_from_slice(&((MAX_FRAME as u32) + 1).to_le_bytes());
        assert!(read_message(&mut Cursor::new(long)).is_err());
        // A header that promises more than the input holds is an error, not a message.
        let mut cut = frame(1, &[0u8; 20]);
        cut.truncate(12);
        assert!(read_message(&mut Cursor::new(cut)).is_err());
        // Half a header is the end of the input.
        assert_eq!(read_message(&mut Cursor::new(vec![1u8, 2])).unwrap(), None);
    }

    #[test]
    fn an_audio_payload_that_is_not_whole_samples_is_dropped() {
        assert_eq!(audio(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3]), None);
        assert_eq!(audio(&[0, 1, 2]), None);
    }

    #[test]
    fn commands_are_one_bounded_json_frame() {
        let bytes = encode(&Command::Capture(Source::Apps(vec!["us.zoom.xos".into()])));
        assert_eq!(bytes[0], 1);
        let length = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) as usize;
        assert_eq!(length, bytes.len() - 5);
        let value: Value = serde_json::from_slice(&bytes[5..]).unwrap();
        assert_eq!(value, serde_json::json!({ "cmd": "capture", "scope": "apps", "bundles": ["us.zoom.xos"] }));
        let stop: Value = serde_json::from_slice(&encode(&Command::Stop)[5..]).unwrap();
        assert_eq!(stop, serde_json::json!({ "cmd": "stop" }));
        let everything: Value = serde_json::from_slice(&encode(&Command::Capture(Source::Everything))[5..]).unwrap();
        assert_eq!(everything["scope"], "global");
        let microphone: Value = serde_json::from_slice(&encode(&Command::Capture(Source::Microphone(None)))[5..]).unwrap();
        assert_eq!(microphone, serde_json::json!({ "cmd": "capture", "scope": "microphone" }));
        let chosen: Value = serde_json::from_slice(&encode(&Command::Capture(Source::Microphone(Some("BuiltInMic".into()))))[5..]).unwrap();
        assert_eq!(chosen, serde_json::json!({ "cmd": "capture", "scope": "microphone", "device": "BuiltInMic" }));
    }
}
