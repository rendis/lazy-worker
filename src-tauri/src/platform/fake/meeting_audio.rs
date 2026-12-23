use super::Calls;
use crate::platform::{
    echo::{EchoCanceller, Passthrough},
    meeting_audio::{AudioSession, Channel, Command, Event, MeetingAudio as Intent, Message, MicrophoneAccess, Route},
    Code, SAMPLE_RATE,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Audio that a test plays: the messages of a session in order, then silence. Every command the domain sends is kept.
pub struct MeetingAudio {
    script: Mutex<Option<VecDeque<Message>>>,
    /// The scripts of the sessions that open after the first one. With none left, a session does not open.
    pub next: Mutex<VecDeque<Vec<Message>>>,
    /// How many times the domain asked for a session.
    pub opens: std::sync::atomic::AtomicUsize,
    pub commands: Arc<Calls<Command>>,
    /// What the fake system says about the microphone, and how many times the person was asked.
    pub microphone: Mutex<MicrophoneAccess>,
    pub asked: std::sync::atomic::AtomicUsize,
    /// While `true` the session plays no audio (events still come): a test lets it start when the domain is ready for it.
    pub hold: Arc<std::sync::atomic::AtomicBool>,
    /// How many audio messages still come while held: the first sound of an input, which makes it ready.
    pub pass: Arc<std::sync::atomic::AtomicUsize>,
    /// What the test says while the session runs, after the script: calls that begin and end, and their audio.
    pub later: Arc<Mutex<VecDeque<Message>>>,
}

impl Default for MeetingAudio {
    fn default() -> Self {
        Self::scripted(Vec::new())
    }
}

impl MeetingAudio {
    pub fn scripted(messages: Vec<Message>) -> Self {
        Self { script: Mutex::new(Some(messages.into())), next: Mutex::default(), opens: Default::default(), commands: Arc::default(), microphone: Mutex::new(MicrophoneAccess::Allowed), asked: Default::default(), hold: Arc::default(), pass: Arc::default(), later: Arc::default() }
    }

    /// Replays two recordings as one session: `chunk_ms` of each channel in turn, on one clock that starts at
    /// `start_ns`, after a route event. The samples are 16 kHz mono.
    pub fn replay(microphone: &[f32], meeting: &[f32], route: Route, chunk_ms: usize, start_ns: u64) -> Self {
        let step = SAMPLE_RATE as usize * chunk_ms / 1000;
        let mut messages = vec![Message::Event(Event::Ready), Message::Event(Event::Route(route)), Message::Event(Event::Started)];
        let longest = microphone.len().max(meeting.len());
        for from in (0..longest).step_by(step) {
            let at_ns = start_ns + (from as u64) * 1_000_000_000 / u64::from(SAMPLE_RATE);
            for (channel, source) in [(Channel::Microphone, microphone), (Channel::Meeting, meeting)] {
                let part = source.get(from..(from + step).min(source.len())).unwrap_or(&[]);
                if !part.is_empty() {
                    messages.push(Message::Audio { channel, at_ns, samples: part.to_vec() });
                }
            }
        }
        Self::scripted(messages)
    }
}

impl Intent for MeetingAudio {
    /// The engine of this system where there is one, so a test hears what a recording would.
    fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, Code> {
        Ok(crate::platform::system().meeting_audio.echo_canceller().unwrap_or_else(|_| Box::new(Passthrough)))
    }

    fn microphone_access(&self) -> MicrophoneAccess {
        *self.microphone.lock().unwrap()
    }

    /// The person says yes: the system now allows the microphone.
    fn request_microphone(&self) -> bool {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        *self.microphone.lock().unwrap() = MicrophoneAccess::Allowed;
        true
    }

    fn open(&self) -> Result<Box<dyn AudioSession>, Code> {
        self.opens.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let first = self.script.lock().unwrap().take();
        let script = first.or_else(|| self.next.lock().unwrap().pop_front().map(Into::into)).ok_or("meetingAudioFailed")?;
        Ok(Box::new(Session { script: Mutex::new(script), commands: self.commands.clone(), hold: self.hold.clone(), pass: self.pass.clone(), later: self.later.clone() }))
    }
}

struct Session {
    script: Mutex<VecDeque<Message>>,
    commands: Arc<Calls<Command>>,
    hold: Arc<std::sync::atomic::AtomicBool>,
    pass: Arc<std::sync::atomic::AtomicUsize>,
    later: Arc<Mutex<VecDeque<Message>>>,
}

impl AudioSession for Session {
    fn send(&self, command: Command) -> Result<(), Code> {
        self.commands.push(command);
        Ok(())
    }

    fn receive(&self, wait: Duration) -> Option<Message> {
        let held = self.hold.load(std::sync::atomic::Ordering::SeqCst);
        let next = {
            let mut script = self.script.lock().unwrap();
            // Held audio waits; the events before it still come.
            let audio = matches!(script.front(), Some(Message::Audio { .. }));
            let passes = audio && self.pass.fetch_update(std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst, |n| n.checked_sub(1)).is_ok();
            if held && audio && !passes { None } else { script.pop_front().or_else(|| self.later.lock().unwrap().pop_front()) }
        };
        if next.is_none() {
            std::thread::sleep(wait.min(Duration::from_millis(5)));
        }
        next
    }
}

/// The samples of a WAV file held in memory: 16-bit or 32-bit float PCM, the first channel, at 16 kHz. A test builds
/// its WAV with `wav` below, so no audio file is needed on the disk.
pub fn wav_samples(bytes: &[u8]) -> Vec<f32> {
    assert!(bytes.len() > 44 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE", "not a WAV file");
    let format = u16::from_le_bytes([bytes[20], bytes[21]]);
    let channels = usize::from(u16::from_le_bytes([bytes[22], bytes[23]]));
    let rate = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
    let bits = u16::from_le_bytes([bytes[34], bytes[35]]);
    assert_eq!(rate, SAMPLE_RATE, "the replay wants 16 kHz");
    let width = usize::from(bits / 8);
    bytes[44..]
        .chunks_exact(width * channels)
        .map(|frame| match (format, bits) {
            (1, 16) => f32::from(i16::from_le_bytes([frame[0], frame[1]])) / 32768.0,
            (3, 32) => f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]),
            _ => panic!("unsupported WAV format"),
        })
        .collect()
}

/// A mono 16-bit 16 kHz WAV of the samples.
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let data: Vec<u8> = samples.iter().flat_map(|sample| ((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut bytes = Vec::with_capacity(44 + data.len());
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&data);
    bytes
}
