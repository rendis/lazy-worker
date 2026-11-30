//! The macOS adapter of `MeetingScreen`: the capture helper (`native/capture/Screen.swift`) started in its screen mode,
//! a program of its own that needs macOS 14.2 for ScreenCaptureKit's window capture. The app starts it with its standard
//! input and output as pipes and talks to it in bounded frames. No socket, no file, and no frame on the disk.
//!
//! A frame is `[kind: u8][length: u32 little endian][payload]`, at most `MAX_FRAME` bytes.
//! - To the helper, kind 1: a JSON command (`watch`, `read`, `keep`, `stop`, `quit`).
//! - From the helper, kind 2: a JSON event (`ready`, `window`, `nowindow`, `denied`, `dropped`, `analysis`, `faces`, `failed`), kind 3: a JSON look (a reading), kind 5: a small frame (a picture of at most 512 pixels wide), and
//!   kind 4: a picture (frame `u64`, width `u32`, height `u32`, then the pixels as red, green, blue, alpha). A frame of
//!   another kind, or one that breaks a limit of its kind, is skipped.

use crate::platform::{
    meeting_screen::{Analysis, Command, Event, Layout, Look, MeetingScreen, Message, Picture, Rect, ScreenSession, Text, Thumb},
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

/// The largest frame the helper may send: a cut of a window of 4096 by 2304 pixels, and a little more.
pub const MAX_FRAME: usize = 4096 * 2304 * 4 + 64;
/// Messages that wait for the reader. A full queue slows the helper, which then drops frames, never grows memory.
const QUEUE: usize = 8;
/// How long the helper has to end after it is asked.
const END_WAIT: Duration = Duration::from_secs(2);
/// What a look may hold. A window with more than this is a mess, and the rest is left out.
const MAX_FACES: usize = 64;
const MAX_TILES: usize = 64;
const MAX_FACE_SCORES: usize = 64;
const MAX_TEXTS: usize = 400;
const MAX_TEXT_CHARS: usize = 200;

pub const FAILED: Code = "meetingScreenFailed";

pub fn adapter() -> Arc<dyn MeetingScreen> {
    Arc::new(Helper)
}

struct Helper;

impl MeetingScreen for Helper {
    fn open(&self) -> Result<Box<dyn ScreenSession>, Code> {
        let program = std::env::current_exe().map_err(|_| FAILED)?.with_file_name("meeting-capture-helper");
        let mut child = crate::spawn::command(program)
            .arg("--screen")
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
}

struct Session {
    stdin: Mutex<Option<ChildStdin>>,
    messages: Mutex<Receiver<Message>>,
    child: Mutex<Child>,
}

impl ScreenSession for Session {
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
    /// The helper stops its capture when its input closes. A helper that does not end in time is killed.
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
        Command::Watch { apps, browsers, pictures } => serde_json::json!({ "cmd": "watch", "bundles": apps, "browsers": browsers, "pictures": pictures }),
        Command::Read => serde_json::json!({ "cmd": "read" }),
        Command::Keep { frame, rect } => serde_json::json!({ "cmd": "keep", "frame": frame, "x": rect.x, "y": rect.y, "w": rect.w, "h": rect.h }),
        Command::Analyze { frame } => serde_json::json!({ "cmd": "analyze", "frame": frame }),
        Command::Screen { frame, rect } => serde_json::json!({ "cmd": "screen", "frame": frame, "x": rect.x, "y": rect.y, "w": rect.w, "h": rect.h }),
        Command::Stop => serde_json::json!({ "cmd": "stop" }),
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

fn parse(kind: u8, payload: &[u8]) -> Option<Message> {
    match kind {
        2 => event(payload).map(Message::Event),
        3 => look(payload).map(Message::Look),
        4 => picture(payload),
        5 => thumb(payload),
        _ => None,
    }
}

fn layout(name: &str) -> Layout {
    match name {
        "zoom" => Layout::Zoom,
        "meet" => Layout::Meet,
        "teams" => Layout::Teams,
        _ => Layout::Other,
    }
}

fn event(payload: &[u8]) -> Option<Event> {
    let value: Value = serde_json::from_slice(payload).ok()?;
    match value["event"].as_str()? {
        "ready" => Some(Event::Ready),
        "window" => Some(Event::Window(layout(value["layout"].as_str()?))),
        "nowindow" => Some(Event::NoWindow),
        "denied" => Some(Event::Denied),
        "dropped" => Some(Event::Dropped(value["frame"].as_u64()?)),
        "analysis" => {
            let answer = value["answer"].as_object().and_then(|answer| {
                Some(Analysis { shared: answer.get("shared")?.as_bool()?, people: answer.get("people")?.as_bool()?, rect: answer.get("box").and_then(rect) })
            });
            Some(Event::Analysis { frame: value["frame"].as_u64()?, answer })
        }
        "faces" => {
            let scores = value["scores"].as_array().map(|list| list.iter().take(MAX_FACE_SCORES).map(|score| score.as_f64().filter(|n| n.is_finite()).map_or(1.0, |n| n.clamp(0.0, 1.0) as f32)).collect());
            Some(Event::Faces { frame: value["frame"].as_u64()?, scores })
        }
        "failed" => Some(Event::Failed(FAILED)),
        _ => None,
    }
}

/// A rectangle of four fractions, each clamped to the window. Anything else is no rectangle.
fn rect(value: &Value) -> Option<Rect> {
    let [x, y, w, h] = value.as_array()?.as_slice() else { return None };
    let fraction = |value: &Value| value.as_f64().filter(|number| number.is_finite()).map(|number| number.clamp(0.0, 1.0) as f32);
    let rect = Rect::new(fraction(x)?, fraction(y)?, fraction(w)?, fraction(h)?);
    (rect.area() > 0.0).then_some(rect)
}

fn rects(value: &Value, most: usize) -> Vec<Rect> {
    value.as_array().map(|list| list.iter().take(most).filter_map(rect).collect()).unwrap_or_default()
}

fn look(payload: &[u8]) -> Option<Look> {
    let value: Value = serde_json::from_slice(payload).ok()?;
    let (width, height) = (u32::try_from(value["w"].as_u64()?).ok()?, u32::try_from(value["h"].as_u64()?).ok()?);
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return None;
    }
    let texts = value["texts"]
        .as_array()
        .map(|list| {
            list.iter()
                .take(MAX_TEXTS)
                .filter_map(|entry| {
                    let text: String = entry["t"].as_str()?.chars().take(MAX_TEXT_CHARS).collect();
                    Some(Text { text, rect: rect(&entry["r"])? })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Look {
        frame: value["frame"].as_u64()?,
        layout: layout(value["layout"].as_str().unwrap_or("")),
        width,
        height,
        faces: rects(&value["faces"], MAX_FACES),
        tiles: rects(&value["tiles"], MAX_TILES),
        texts,
        highlight: rect(&value["highlight"]),
    })
}

/// A small frame: the same shape as a picture, at most 512 pixels wide so that the app can hash it cheaply.
fn thumb(payload: &[u8]) -> Option<Message> {
    let Some(Message::Picture(picture)) = picture(payload) else { return None };
    (picture.width <= 512 && picture.height <= 512).then(|| Message::Frame(Thumb { frame: picture.frame, width: picture.width, height: picture.height, rgba: picture.rgba }))
}

fn picture(payload: &[u8]) -> Option<Message> {
    let (head, rgba) = payload.split_at_checked(16)?;
    let frame = u64::from_le_bytes(head[..8].try_into().ok()?);
    let width = u32::from_le_bytes(head[8..12].try_into().ok()?);
    let height = u32::from_le_bytes(head[12..16].try_into().ok()?);
    // Whole pixels, and exactly the size that the head says.
    (width > 0 && height > 0 && rgba.len() as u64 == u64::from(width) * u64::from(height) * 4).then(|| Message::Picture(Picture { frame, width, height, rgba: rgba.to_vec() }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn events_of_the_helper_become_domain_events() {
        let json = |text: &str| frame(2, text.as_bytes());
        let mut bytes = Vec::new();
        bytes.extend(json(r#"{"event":"ready"}"#));
        bytes.extend(json(r#"{"event":"window","layout":"meet"}"#));
        bytes.extend(json(r#"{"event":"window","layout":"somethingNew"}"#));
        bytes.extend(json(r#"{"event":"nowindow"}"#));
        bytes.extend(json(r#"{"event":"denied"}"#));
        bytes.extend(json(r#"{"event":"dropped","frame":7}"#));
        bytes.extend(json(r#"{"event":"dropped"}"#));
        bytes.extend(json(r#"{"event":"analysis","frame":4,"answer":{"shared":true,"people":false,"box":[0.1,0.2,0.8,0.7]}}"#));
        bytes.extend(json(r#"{"event":"analysis","frame":5,"answer":{"shared":"yes"}}"#));
        bytes.extend(json(r#"{"event":"faces","frame":6,"scores":[0.9,"x"]}"#));
        bytes.extend(json(r#"{"event":"faces","frame":7}"#));
        bytes.extend(json(r#"{"event":"failed","code":"x"}"#));
        let mut input = Cursor::new(bytes);
        let mut events = Vec::new();
        while let Some(Message::Event(event)) = read_message(&mut input).unwrap() {
            events.push(event);
        }
        assert_eq!(events, vec![Event::Ready, Event::Window(Layout::Meet), Event::Window(Layout::Other), Event::NoWindow, Event::Denied, Event::Dropped(7), Event::Analysis { frame: 4, answer: Some(Analysis { shared: true, people: false, rect: Some(Rect::new(0.1, 0.2, 0.8, 0.7)) }) }, Event::Analysis { frame: 5, answer: None }, Event::Faces { frame: 6, scores: Some(vec![0.9, 1.0]) }, Event::Faces { frame: 7, scores: None }, Event::Failed(FAILED)]);
    }

    #[test]
    fn a_look_carries_its_numbers_and_words_inside_the_limits() {
        let text = "a".repeat(500);
        let json = format!(
            r#"{{"frame":3,"layout":"zoom","w":1280,"h":720,"faces":[[0.8,0.1,0.1,0.2],[2,2,2,2],[0.1,0.1,0,0]],"tiles":[],"texts":[{{"t":"{text}","r":[0.1,0.2,0.3,0.1]}},{{"t":"no box"}}],"highlight":[0.5,0.5,0.4,0.4]}}"#
        );
        let Some(Message::Look(look)) = read_message(&mut Cursor::new(frame(3, json.as_bytes()))).unwrap() else { panic!("look") };
        assert_eq!((look.frame, look.layout, look.width, look.height), (3, Layout::Zoom, 1280, 720));
        // The second rectangle is clamped to the window, the third has no area and goes.
        assert_eq!(look.faces, vec![Rect::new(0.8, 0.1, 0.1, 0.2), Rect::new(1.0, 1.0, 1.0, 1.0)]);
        assert_eq!(look.texts.len(), 1);
        assert_eq!(look.texts[0].text.chars().count(), MAX_TEXT_CHARS);
        assert_eq!(look.highlight, Some(Rect::new(0.5, 0.5, 0.4, 0.4)));
        // A window with no size is not a look.
        assert!(read_message(&mut Cursor::new(frame(3, br#"{"frame":1,"w":0,"h":9}"#))).unwrap().is_none());
    }

    #[test]
    fn a_picture_is_whole_pixels_of_the_size_it_says() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&7u64.to_le_bytes());
        payload.extend_from_slice(&2u32.to_le_bytes());
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255]);
        let Some(Message::Picture(picture)) = read_message(&mut Cursor::new(frame(4, &payload))).unwrap() else { panic!("picture") };
        assert_eq!((picture.frame, picture.width, picture.height, picture.rgba.len()), (7, 2, 1, 8));
        payload.pop();
        assert!(read_message(&mut Cursor::new(frame(4, &payload))).unwrap().is_none(), "a cut picture is skipped");
    }

    #[test]
    fn frames_the_app_does_not_know_are_skipped_and_one_over_the_limit_ends_the_stream() {
        let mut bytes = frame(9, b"whatever");
        bytes.extend(frame(2, b"not json"));
        bytes.extend(frame(2, br#"{"event":"somethingNew"}"#));
        bytes.extend(frame(2, br#"{"event":"nowindow"}"#));
        assert_eq!(read_message(&mut Cursor::new(bytes)).unwrap(), Some(Message::Event(Event::NoWindow)));
        let mut long = vec![4u8];
        long.extend_from_slice(&((MAX_FRAME as u32) + 1).to_le_bytes());
        assert!(read_message(&mut Cursor::new(long)).is_err());
        assert_eq!(read_message(&mut Cursor::new(vec![2u8, 2])).unwrap(), None);
    }

    #[test]
    fn commands_are_one_bounded_json_frame() {
        let bytes = encode(&Command::Keep { frame: 5, rect: Rect::new(0.25, 0.5, 0.5, 0.25) });
        assert_eq!(bytes[0], 1);
        let length = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) as usize;
        assert_eq!(length, bytes.len() - 5);
        let value: Value = serde_json::from_slice(&bytes[5..]).unwrap();
        assert_eq!(value, serde_json::json!({ "cmd": "keep", "frame": 5, "x": 0.25, "y": 0.5, "w": 0.5, "h": 0.25 }));
        let watch: Value = serde_json::from_slice(&encode(&Command::Watch { apps: vec!["us.zoom.xos".into(), "com.google.Chrome".into()], browsers: vec!["com.google.Chrome".into()], pictures: true })[5..]).unwrap();
        assert_eq!(watch, serde_json::json!({ "cmd": "watch", "bundles": ["us.zoom.xos", "com.google.Chrome"], "browsers": ["com.google.Chrome"], "pictures": true }));
    }
}
