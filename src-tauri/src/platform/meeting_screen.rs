//! What this device sees of a meeting window: which parts of it change, where faces, rectangles, and text are, and,
//! when the caller asks, a cut of the window as pixels. The adapter runs whatever the system needs for it (on macOS a
//! helper that captures the window by its id and reads it with the system's face and text detection) and answers in
//! these domain terms. Nothing here names a helper, a pipe, or a system framework.
//!
//! The adapter only describes and answers questions about frames. Whether a frame is kept, and when a picture is new,
//! is the caller's rule (`meetings::screens`): the adapter sends a small picture of each frame (`Message::Frame`), the
//! caller hashes it, and only a frame that changed is sent to analysis (`Command::Analyze`). A frame is kept in the adapter's memory until the caller asks for a cut of it or the
//! next frame replaces it, and it never reaches a disk.

use super::Code;
use std::{fs::File, time::Duration};

/// A rectangle as fractions of the window, from its top left corner: `0.0..=1.0` each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn area(&self) -> f32 {
        self.w.max(0.0) * self.h.max(0.0)
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }

    /// The part that both share, if there is one.
    pub fn intersection(&self, other: &Rect) -> Option<Rect> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let (right, bottom) = (self.right().min(other.right()), self.bottom().min(other.bottom()));
        (right > x && bottom > y).then(|| Rect::new(x, y, right - x, bottom - y))
    }
}

/// How the meeting program lays its window out. The program changes how the window marks a speaker and where it puts
/// its own controls, so the caller needs to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Zoom,
    Meet,
    Teams,
    Other,
}

/// A line of text that the system read on the window, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub text: String,
    pub rect: Rect,
}

/// What one frame of the window holds. Numbers and words only: the pixels stay in the adapter.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The number to ask a cut of this frame with. `0` for a reading that keeps nothing (`Command::Read`).
    pub frame: u64,
    pub layout: Layout,
    pub width: u32,
    pub height: u32,
    /// Where the system found faces.
    pub faces: Vec<Rect>,
    /// Rectangles of the size of a participant's tile.
    pub tiles: Vec<Rect>,
    pub texts: Vec<Text>,
    /// The tile that the program marks as the one that speaks now (its border), when the layout has such a mark.
    pub highlight: Option<Rect>,
}

/// A small picture of a frame of the window, to tell whether it changed: `width * height` pixels of four bytes. Its
/// frame number is the one to ask `Analyze`, `Screen` and `Keep` with.
#[derive(Clone, Debug, PartialEq)]
pub struct Thumb {
    pub frame: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What the engine says of a frame (`meetings::screens::look`). It is untrusted data.
#[derive(Clone, Debug, PartialEq)]
pub struct Analysis {
    /// The frame shows content that somebody shares (a slide, a document, a program), not only the meeting.
    pub shared: bool,
    /// People appear in the shared content itself.
    pub people: bool,
    /// Where the shared content is, as fractions of the window.
    pub rect: Option<Rect>,
}

/// A cut of a frame, `width * height` pixels of four bytes (red, green, blue, alpha).
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub frame: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Starts looking for the window of these programs (application ids). A program in `browsers` is a browser: only
    /// a window that is a meeting page counts, never any other page. With `pictures` the window is also watched, one
    /// frame at a time while it changes; without it the window is only found, for `Read`. It replaces a watch that runs.
    Watch { apps: Vec<String>, browsers: Vec<String>, pictures: bool },
    /// One reading of the window now: a `Look` with `frame` 0. Nothing is kept.
    Read,
    /// The cut of this frame, as a `Picture`. The adapter keeps nothing of the frame afterwards, and measures later
    /// changes against this cut.
    Keep { frame: u64, rect: Rect },
    /// Asks for the frame to show the engine: a `Message::Glance` with the faces that the adapter found covered, at most
    /// 512 pixels wide, or `Event::Dropped` when it cannot.
    Analyze { frame: u64 },
    /// Looks for faces in the cut `rect` of a frame, the gate before a picture is kept: `Event::Faces`.
    Screen { frame: u64, rect: Rect },
    /// Stops watching. The session stays open.
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Ready,
    /// A window of the meeting was found.
    Window(Layout),
    /// The window is gone or none is on screen yet.
    NoWindow,
    /// Whether a call window of a program (never a browser page) is open, on screen or not, and the name of the meeting
    /// that a call window shows, said at the start of a watch and on each change. The name is text of the meeting: it goes
    /// to the vault only. `windows` tells the windows of its meetings apart (a name or a room): it is compared in memory.
    Call { open: bool, title: Option<String>, windows: Vec<String> },
    /// The person did not allow this device to read other programs' windows, or chose none, or took the choice back.
    Denied,
    /// The adapter dropped the cut that was asked for (the frame was replaced, or the cut was empty): no `Picture` follows.
    Dropped(u64),
    /// The answer to `Screen`: the score (`0.0..=1.0`) of each face found, or `None` when it cannot look (then the caller
    /// drops the frame: a picture is never kept without this gate).
    Faces { frame: u64, scores: Option<Vec<f32>> },
    /// The watch cannot run. `Code` is a message key of the webview.
    Failed(Code),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Look(Look),
    Frame(Thumb),
    Picture(Picture),
    /// The answer to `Analyze`: the frame to show the engine, faces covered.
    Glance(Picture),
    Event(Event),
    /// The session is over.
    Ended,
}

pub trait ScreenSession: Send + Sync {
    fn send(&self, command: Command) -> Result<(), Code>;
    /// The next message, waiting at most `wait`. `None` when nothing came.
    fn receive(&self, wait: Duration) -> Option<Message>;
}

/// The model file of the face gate, already opened and checked by the caller. The adapter hands it on and never opens a file
/// by name. It loads with the first cut, and goes after a while without work or with the session.
pub struct ScreenModels {
    /// The face detector of the gate (YuNet).
    pub faces: File,
}

pub trait MeetingScreen: Send + Sync {
    /// Opens a session. Asking the system's permission to read windows happens at `Command::Watch`, never here. Without
    /// `models` the session answers every `Screen` with no answer, so no picture is ever kept.
    fn open(&self, models: Option<ScreenModels>) -> Result<Box<dyn ScreenSession>, Code>;

    /// Whether the system already lets this app read the screen, without asking. The app explains the permission before
    /// a recording asks for it. A system that asks nothing answers yes.
    fn screen_allowed(&self) -> bool {
        true
    }

    /// The system lets the person choose the window for each recording, and no program finds it by itself. The choice
    /// holds for every session until `forget_window`.
    fn asks_for_window(&self) -> bool {
        false
    }

    /// Forgets the window that the person chose, or that they chose none: the recording is over, or they want another.
    fn forget_window(&self) {}
}
