//! What this device hears of a meeting: the microphone, the audio of the meeting program, and which programs use
//! audio now. The adapter runs whatever the system needs for it (on macOS a helper program with a Core Audio process
//! tap) and answers in these domain terms. Nothing here names a helper, a pipe, or a system framework.
//!
//! The audio is 16 kHz mono and lives in memory only. Both channels share one clock (`at_ns`, nanoseconds), so the
//! caller can line them up.

use super::{echo::EchoCanceller, Code};
use std::time::Duration;

/// The sample rate of every sample in this intent.
pub const SAMPLE_RATE: u32 = 16_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    /// The person at this device.
    Microphone,
    /// The meeting: what the programs of the meeting play.
    Meeting,
}

/// An input that can record: a stable id that the person's choice is kept by, and its name for display (never content).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputDevice {
    pub id: String,
    pub name: String,
}

/// A program that has audio open: the id of its application, and whether it listens or plays now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioProcess {
    pub pid: u32,
    /// The application id (a bundle identifier on macOS). Never longer than 255 characters.
    pub app: String,
    pub input: bool,
    pub output: bool,
    /// The program holds what the system knows as a call (on macOS, a power assertion of a call): it starts with the
    /// call and ends with it, while the microphone of some programs stays open after it. A process may be listed for
    /// this alone, with no audio open.
    pub call: bool,
    /// The ids that the system gave to that sign, each new for a new call, in the order of their numbers. Empty where the
    /// system has none.
    pub call_ids: Vec<u64>,
}

/// How this device is set up to hear and play audio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Route {
    /// The output goes to headphones, so the microphone does not hear the meeting.
    pub headphones: bool,
    /// The lid is closed. A laptop cuts its own microphone then.
    pub lid_closed: bool,
    /// The microphone in use is the one built into this device.
    pub built_in_microphone: bool,
}

impl Route {
    /// The microphone is the one that the closed lid cut: the person will not be heard.
    pub fn microphone_is_cut(&self) -> bool {
        self.lid_closed && self.built_in_microphone
    }
}

/// Which audio is the meeting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The audio of these applications, with every process of each (a browser has many).
    Apps(Vec<String>),
    /// Everything the device plays, except this program.
    Everything,
    /// The microphone alone: nothing of the meeting is captured. For the person who records their own voice. It names
    /// the input the person chose (`InputDevice::id`), or `None` for the system's default.
    Microphone(Option<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Starts hearing the microphone and the meeting. It replaces a capture that runs.
    Capture(Source),
    /// Stops hearing. The session still reports which programs use audio.
    Stop,
    /// Makes the system ask for the permission to record the audio of other programs, and hears nothing. `Started`
    /// answers once the person has answered the system (or at once, when it was answered before).
    Ask,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Ready,
    /// The programs that have audio open now. It comes when the list changes.
    Processes(Vec<AudioProcess>),
    Route(Route),
    /// The inputs that can record now. It comes when the list changes, and once when the session starts.
    Inputs(Vec<InputDevice>),
    /// The capture runs.
    Started,
    /// The adapter set a channel up again, for example because a headset joined. Some audio may be missing.
    Rebuilt(Channel),
    /// The input device that the microphone records from: its name (never content) and whether it follows the program
    /// of the meeting (`true`) or the system's default input (`false`).
    Input { name: String, followed: bool },
    /// A channel cannot be heard. `Code` is a message key of the webview.
    Failed(Channel, Code),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// Samples that start at `at_ns` on the shared clock.
    Audio { channel: Channel, at_ns: u64, samples: Vec<f32> },
    Event(Event),
    /// The session is over: the adapter stopped, or the system took it away.
    Ended,
}

/// One session with the system's audio. Dropping it ends it and frees everything it opened.
pub trait AudioSession: Send + Sync {
    fn send(&self, command: Command) -> Result<(), Code>;
    /// The next message, waiting at most `wait`. `None` when nothing came.
    fn receive(&self, wait: Duration) -> Option<Message>;
}

/// Whether this program may use the microphone, as the system says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicrophoneAccess {
    Allowed,
    /// The person has not been asked yet: the system asks when `request_microphone` runs.
    NotAsked,
    /// The person said no (or the system forbids it). Only System Settings can change it.
    Denied,
}

pub trait MeetingAudio: Send + Sync {
    /// Whether this program may use the microphone. A system with no such permission answers `Allowed`.
    fn microphone_access(&self) -> MicrophoneAccess {
        MicrophoneAccess::Allowed
    }

    /// Asks the system to ask the person, from this program itself, and waits for the answer (`true`: allowed). The
    /// helper that records is attributed to this program, so the permission must exist here first.
    fn request_microphone(&self) -> bool {
        true
    }

    /// Opens a session. It starts by watching which programs use audio; `Command::Capture` starts the capture.
    fn open(&self) -> Result<Box<dyn AudioSession>, Code>;

    /// The engine that takes the meeting out of the microphone. Without one the recording goes on with a little echo.
    fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, Code> {
        Err("unsupported")
    }

    /// Shows where the person allows this program to record the audio of other programs. It changes nothing.
    fn open_permission_settings(&self) -> Result<(), Code> {
        Err("unsupported")
    }
}
