//! What this device sees of a meeting window: which parts of it change, where faces, rectangles, and text are, and,
//! when the caller asks, a cut of the window as pixels. The adapter runs whatever the system needs for it (on macOS a
//! helper that captures the window by its id and reads it with the system's face and text detection) and answers in
//! these domain terms. Nothing here names a helper, a pipe, or a system framework.
//!
//! The adapter only describes. What counts as shared content, and what is a person, is the caller's rule
//! (`meetings::screens::rule`). A frame is kept in the adapter's memory until the caller asks for a cut of it or the
//! next frame replaces it, and it never reaches a disk.

use super::Code;
use std::time::Duration;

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
    /// How much of the frame changed since the picture that the caller kept last, `0.0..=1.0`.
    pub change: f32,
    /// Where the system found faces.
    pub faces: Vec<Rect>,
    /// Rectangles of the size of a participant's tile.
    pub tiles: Vec<Rect>,
    pub texts: Vec<Text>,
    /// The tile that the program marks as the one that speaks now (its border), when the layout has such a mark.
    pub highlight: Option<Rect>,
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
    /// Stops watching. The session stays open.
    Stop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Ready,
    /// A window of the meeting was found.
    Window(Layout),
    /// The window is gone or none is on screen yet.
    NoWindow,
    /// The person did not allow this device to read other programs' windows.
    Denied,
    /// The adapter dropped the cut that was asked for (the frame was replaced, or the cut was empty): no `Picture` follows.
    Dropped(u64),
    /// The watch cannot run. `Code` is a message key of the webview.
    Failed(Code),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Look(Look),
    Picture(Picture),
    Event(Event),
    /// The session is over.
    Ended,
}

pub trait ScreenSession: Send + Sync {
    fn send(&self, command: Command) -> Result<(), Code>;
    /// The next message, waiting at most `wait`. `None` when nothing came.
    fn receive(&self, wait: Duration) -> Option<Message>;
}

pub trait MeetingScreen: Send + Sync {
    /// Opens a session. Asking the system's permission to read windows happens at `Command::Watch`, never here.
    fn open(&self) -> Result<Box<dyn ScreenSession>, Code>;
}
