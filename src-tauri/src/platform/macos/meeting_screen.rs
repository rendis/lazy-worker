//! The macOS adapter of `MeetingScreen`: the capture helper (`native/capture/Screen.swift`) started in its screen mode,
//! a program of its own that needs macOS 14.2 for ScreenCaptureKit's window capture. The app starts it with its standard
//! input and output as pipes and talks to it in bounded frames. No socket, no file, and no frame on the disk.
//!
//! A frame is `[kind: u8][length: u32 little endian][payload]`, at most `MAX_FRAME` bytes.
//! - To the helper, kind 1: a JSON command (`watch`, `read`, `keep`, `stop`, `quit`).
//! - From the helper, kind 2: a JSON event (`ready`, `window`, `nowindow`, `denied`, `dropped`, `analysis`, `faces`, `failed`), kind 3: a JSON look (a reading), kind 5: a small frame (a picture of at most 512 pixels wide), and
//!   kind 4: a picture (frame `u64`, width `u32`, height `u32`, then the pixels as red, green, blue, alpha). A frame of
//!   another kind, or one that breaks a limit of its kind, is skipped.
//! - Two more kinds answer `analyze` and `screen`, in the shape of a picture: kind 6 is the frame for the vision model,
//!   and kind 7 the cut for the face gate. They never reach the caller: this adapter reads them with the models of
//!   `ScreenModels` and answers with `Event::Analysis` and `Event::Faces`. The models run in helpers of their own, start
//!   with the first picture and end after `IDLE` without work or with the session; the pictures stay in memory for the call.

use super::{
    language_model::{open_eyes, Eyes},
    transcriber::{open_faces, Faces},
};
use crate::platform::{
    meeting_screen::{Analysis, Command, Event, Layout, Look, MeetingScreen, Message, Picture, Rect, ScreenModels, ScreenSession, Text, Thumb},
    Code,
};
use serde_json::Value;
use std::{
    io::{self, Read, Write},
    process::{Child, ChildStdin, Stdio},
    sync::{
        mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender},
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

/// The models of the pictures leave memory after this long without a picture to read.
const IDLE: Duration = Duration::from_secs(120);
/// After a model fails to load, the next try waits this long, and the pictures in between have no answer.
const RETRY_LOAD: Duration = Duration::from_secs(60);
/// Pictures that wait for the models. One is asked at a time, so a longer queue only means the caller lost count.
const JOBS: usize = 4;

pub fn adapter() -> Arc<dyn MeetingScreen> {
    Arc::new(Helper)
}

struct Helper;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    /// Whether this process may read the screen, without asking (macOS 10.15 and later).
    fn CGPreflightScreenCaptureAccess() -> bool;
}

impl MeetingScreen for Helper {
    fn screen_allowed(&self) -> bool {
        // SAFETY: a plain query that takes nothing and only reads the privacy settings of this app.
        unsafe { CGPreflightScreenCaptureAccess() }
    }

    fn open(&self, models: Option<ScreenModels>) -> Result<Box<dyn ScreenSession>, Code> {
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
        let vision = models.map(|models| spawn_vision(models, sender.clone()));
        thread::spawn(move || {
            while let Ok(Some(inbound)) = read_inbound(&mut stdout) {
                let sent = match inbound {
                    Inbound::Message(message) => sender.send(message).is_ok(),
                    Inbound::Frame(picture) => ask(vision.as_ref(), Job::Analyze(picture), &sender),
                    Inbound::Cut(picture) => ask(vision.as_ref(), Job::Faces(picture), &sender),
                };
                if !sent {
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

/// What the helper's stream holds: a message for the caller, or a picture for the models.
enum Inbound {
    Message(Message),
    Frame(Picture),
    Cut(Picture),
}

enum Job {
    Analyze(Picture),
    Faces(Picture),
}

impl Job {
    /// What the caller hears when the models cannot answer: no answer, so the frame is dropped.
    fn unanswered(&self) -> Message {
        Message::Event(match self {
            Job::Analyze(picture) => Event::Analysis { frame: picture.frame, answer: None },
            Job::Faces(picture) => Event::Faces { frame: picture.frame, scores: None },
        })
    }
}

/// Hands a picture to the models. Without models, or when the queue is full, the caller gets "no answer" at once.
/// `false` when the caller is gone.
fn ask(vision: Option<&SyncSender<Job>>, job: Job, out: &SyncSender<Message>) -> bool {
    let unanswered = job.unanswered();
    match vision.map(|jobs| jobs.try_send(job)) {
        Some(Ok(())) => true,
        _ => out.send(unanswered).is_ok(),
    }
}

/// The thread of the models. It loads each model when the first picture for it comes, keeps it while pictures come, and
/// lets it go after `IDLE` without one and when the session ends (the jobs' sender goes). A model that fails to load is not
/// tried again for `RETRY_LOAD`.
fn spawn_vision(models: ScreenModels, out: SyncSender<Message>) -> SyncSender<Job> {
    let (jobs, queue) = sync_channel::<Job>(JOBS);
    thread::Builder::new()
        .name("meeting-vision".into())
        .spawn(move || {
            let mut eyes: Option<Eyes> = None;
            let mut faces: Option<Faces> = None;
            let mut failed: Option<Instant> = None;
            loop {
                let job = match queue.recv_timeout(IDLE) {
                    Ok(job) => job,
                    Err(RecvTimeoutError::Timeout) => {
                        eyes = None;
                        faces = None;
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                let blocked = failed.is_some_and(|at| at.elapsed() < RETRY_LOAD);
                let message = match &job {
                    Job::Analyze(picture) if !blocked => {
                        if eyes.is_none() {
                            eyes = open_eyes(&models.vision, &models.projector).ok();
                        }
                        let answer = eyes.as_mut().and_then(|eyes| look(eyes, picture));
                        if eyes.is_none() {
                            failed = Some(Instant::now());
                        } else if answer.is_none() {
                            // A helper that failed a request may be gone: the next picture opens it again.
                            eyes = None;
                        }
                        Message::Event(Event::Analysis { frame: picture.frame, answer })
                    }
                    Job::Faces(picture) if !blocked => {
                        if faces.is_none() {
                            faces = open_faces(&models.faces).ok();
                        }
                        let scores = faces.as_mut().and_then(|faces| scan(faces, picture));
                        if faces.is_none() {
                            failed = Some(Instant::now());
                        } else if scores.is_none() {
                            faces = None;
                        }
                        Message::Event(Event::Faces { frame: picture.frame, scores })
                    }
                    _ => job.unanswered(),
                };
                if out.send(message).is_err() {
                    return;
                }
            }
        })
        .map(|_| jobs.clone())
        .unwrap_or(jobs)
}

/// Red, green, blue from a picture of red, green, blue, alpha, when it is inside the limit of the helpers.
fn rgb(picture: &Picture) -> Option<Vec<u8>> {
    let pixels = u64::from(picture.width) * u64::from(picture.height);
    (pixels > 0 && pixels <= meetings_wire::MAX_IMAGE_PIXELS as u64).then(|| picture.rgba.chunks_exact(4).flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect())
}

fn look(eyes: &mut Eyes, picture: &Picture) -> Option<Analysis> {
    let seen = eyes.look(picture.width, picture.height, &rgb(picture)?).ok()?;
    let rect = seen.rect.map(|[x, y, w, h]| Rect::new(x, y, w, h));
    Some(Analysis { shared: seen.shared, people: seen.people, rect })
}

fn scan(faces: &mut Faces, picture: &Picture) -> Option<Vec<f32>> {
    faces.scan(picture.width, picture.height, &rgb(picture)?).ok()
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

/// Reads frames until one is a message or a picture for the models. `Ok(None)` at the end of the input, an error for a frame
/// that breaks the rules (the session ends, because the stream cannot be trusted past it).
fn read_inbound(reader: &mut impl Read) -> io::Result<Option<Inbound>> {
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
        if let Some(inbound) = parse(header[0], &payload) {
            return Ok(Some(inbound));
        }
    }
}

fn parse(kind: u8, payload: &[u8]) -> Option<Inbound> {
    match kind {
        2 => event(payload).map(|event| Inbound::Message(Message::Event(event))),
        3 => reading(payload).map(|look| Inbound::Message(Message::Look(look))),
        4 => picture(payload).map(|picture| Inbound::Message(Message::Picture(picture))),
        5 => thumb(payload).map(|thumb| Inbound::Message(Message::Frame(thumb))),
        6 => picture(payload).map(Inbound::Frame),
        7 => picture(payload).map(Inbound::Cut),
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
        "call" => Some(Event::Call { open: value["open"].as_bool()?, title: value["title"].as_str().and_then(meeting_name) }),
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

/// The longest name of a meeting kept from a window title, in characters (the helper sends at most 120).
const MEETING_NAME_CHARS: usize = 120;

/// The name of a meeting as a window shows it: one line of printable text, bounded, or none.
fn meeting_name(text: &str) -> Option<String> {
    let name: String = text.chars().filter(|c| !c.is_control()).take(MEETING_NAME_CHARS).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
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

fn reading(payload: &[u8]) -> Option<Look> {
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
fn thumb(payload: &[u8]) -> Option<Thumb> {
    let picture = picture(payload)?;
    (picture.width <= 512 && picture.height <= 512).then_some(Thumb { frame: picture.frame, width: picture.width, height: picture.height, rgba: picture.rgba })
}

fn picture(payload: &[u8]) -> Option<Picture> {
    let (head, rgba) = payload.split_at_checked(16)?;
    let frame = u64::from_le_bytes(head[..8].try_into().ok()?);
    let width = u32::from_le_bytes(head[8..12].try_into().ok()?);
    let height = u32::from_le_bytes(head[12..16].try_into().ok()?);
    // Whole pixels, and exactly the size that the head says.
    (width > 0 && height > 0 && rgba.len() as u64 == u64::from(width) * u64::from(height) * 4).then(|| Picture { frame, width, height, rgba: rgba.to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// The next message for the caller. A picture for the models is not one, so the test reads past it.
    fn read_message(reader: &mut impl Read) -> io::Result<Option<Message>> {
        loop {
            match read_inbound(reader)? {
                Some(Inbound::Message(message)) => return Ok(Some(message)),
                Some(_) => {}
                None => return Ok(None),
            }
        }
    }

    #[test]
    fn events_of_the_helper_become_domain_events() {
        let json = |text: &str| frame(2, text.as_bytes());
        let mut bytes = Vec::new();
        bytes.extend(json(r#"{"event":"ready"}"#));
        bytes.extend(json(r#"{"event":"window","layout":"meet"}"#));
        bytes.extend(json(r#"{"event":"window","layout":"somethingNew"}"#));
        bytes.extend(json(r#"{"event":"nowindow"}"#));
        bytes.extend(json(r#"{"event":"call","open":true,"title":" Weekly\nsync "}"#));
        bytes.extend(json(r#"{"event":"call","open":false,"title":""}"#));
        bytes.extend(json(r#"{"event":"call"}"#));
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
        assert_eq!(events, vec![Event::Ready, Event::Window(Layout::Meet), Event::Window(Layout::Other), Event::NoWindow, Event::Call { open: true, title: Some("Weeklysync".into()) }, Event::Call { open: false, title: None }, Event::Denied, Event::Dropped(7), Event::Analysis { frame: 4, answer: Some(Analysis { shared: true, people: false, rect: Some(Rect::new(0.1, 0.2, 0.8, 0.7)) }) }, Event::Analysis { frame: 5, answer: None }, Event::Faces { frame: 6, scores: Some(vec![0.9, 1.0]) }, Event::Faces { frame: 7, scores: None }, Event::Failed(FAILED)]);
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
    fn a_frame_and_a_cut_are_for_the_models_and_never_reach_the_caller() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&9u64.to_le_bytes());
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&[10, 20, 30, 255]);
        let mut bytes = frame(6, &payload);
        bytes.extend(frame(7, &payload));
        bytes.extend(frame(2, br#"{"event":"nowindow"}"#));
        let mut input = Cursor::new(bytes);
        assert!(matches!(read_inbound(&mut input).unwrap(), Some(Inbound::Frame(picture)) if picture.frame == 9));
        assert!(matches!(read_inbound(&mut input).unwrap(), Some(Inbound::Cut(picture)) if picture.rgba == [10, 20, 30, 255]));
        assert!(matches!(read_inbound(&mut input).unwrap(), Some(Inbound::Message(Message::Event(Event::NoWindow)))));
        assert_eq!(rgb(&Picture { frame: 1, width: 1, height: 1, rgba: vec![10, 20, 30, 255] }), Some(vec![10, 20, 30]));
        assert_eq!(rgb(&Picture { frame: 1, width: 2000, height: 2000, rgba: vec![0; 2000 * 2000 * 4] }), None, "over the limit of the helpers");
    }

    #[test]
    fn without_models_or_room_the_caller_hears_no_answer_at_once() {
        let (out, heard) = sync_channel(4);
        let picture = || Picture { frame: 3, width: 1, height: 1, rgba: vec![0, 0, 0, 255] };
        assert!(ask(None, Job::Analyze(picture()), &out));
        assert!(ask(None, Job::Faces(picture()), &out));
        let (jobs, _queue) = sync_channel(1);
        assert!(ask(Some(&jobs), Job::Faces(picture()), &out), "the first fits");
        assert!(ask(Some(&jobs), Job::Faces(picture()), &out), "the second finds the queue full");
        assert_eq!(heard.try_recv().unwrap(), Message::Event(Event::Analysis { frame: 3, answer: None }));
        assert_eq!(heard.try_recv().unwrap(), Message::Event(Event::Faces { frame: 3, scores: None }));
        assert_eq!(heard.try_recv().unwrap(), Message::Event(Event::Faces { frame: 3, scores: None }));
        assert!(heard.try_recv().is_err());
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

/// The real models through the real helpers, over a synthetic Teams-like window. They skip, with a line on standard error,
/// when the models are not in `~/.cache/lazy-worker-poc/models` or when no helper was built. Run them with
/// `cargo test --manifest-path src-tauri/Cargo.toml real_tests -- --ignored --nocapture`.
#[cfg(test)]
mod real_tests {
    use super::*;
    use image::{imageops, Rgba, RgbaImage};
    use std::{fs::File, path::PathBuf};

    fn cached(folder: &str, file: &str) -> Option<File> {
        let path = PathBuf::from(std::env::var_os("HOME")?).join(".cache/lazy-worker-poc/models").join(folder).join(file);
        let opened = File::open(&path).ok();
        if opened.is_none() {
            eprintln!("skipped: {} is not cached", path.display());
        }
        opened
    }

    /// The model under test: the pinned 4B, or with `LW_SCREEN_MODEL=2b` the 2B of the same family, to compare them.
    fn models() -> Option<ScreenModels> {
        let size = if std::env::var("LW_SCREEN_MODEL").is_ok_and(|size| size == "2b") { "2B" } else { "4B" };
        let folder = format!("qwen3-vl-{}", size.to_lowercase());
        Some(ScreenModels {
            vision: cached(&folder, &format!("Qwen3VL-{size}-Instruct-Q4_K_M.gguf"))?,
            projector: cached(&folder, &format!("mmproj-Qwen3VL-{size}-Instruct-Q8_0.gguf"))?,
            faces: cached("yunet", "face_detection_yunet_2023mar.onnx")?,
        })
    }

    fn load(path: &str) -> RgbaImage {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let bytes = std::fs::read(root.join(path)).expect("a picture of the repository");
        image::load_from_memory(&bytes).expect("a picture").to_rgba8()
    }

    fn fill(frame: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, color: [u8; 4]) {
        for yy in y..(y + h).min(frame.height()) {
            for xx in x..(x + w).min(frame.width()) {
                frame.put_pixel(xx, yy, Rgba(color));
            }
        }
    }

    fn disc(frame: &mut RgbaImage, cx: i32, cy: i32, r: i32, color: [u8; 4]) {
        for y in cy - r..=cy + r {
            for x in cx - r..=cx + r {
                if (x - cx).pow(2) + (y - cy).pow(2) <= r * r && x >= 0 && y >= 0 && (x as u32) < frame.width() && (y as u32) < frame.height() {
                    frame.put_pixel(x as u32, y as u32, Rgba(color));
                }
            }
        }
    }

    /// A 1600 by 900 window of a call: a bar on top, the shared content on the left, a strip of four participants on the
    /// right (one with the ring of the speaker), as an avatar each. Returns the frame and the content's box as fractions.
    fn teams(content: Option<&RgbaImage>) -> (RgbaImage, Rect) {
        let mut frame = RgbaImage::from_pixel(1600, 900, Rgba([31, 31, 31, 255]));
        fill(&mut frame, 0, 0, 1600, 70, [43, 43, 43, 255]);
        for n in 0..4 {
            disc(&mut frame, 700 + n * 80, 35, 18, [90, 90, 90, 255]);
        }
        fill(&mut frame, 1500, 20, 70, 30, [196, 49, 75, 255]);
        let rect = Rect::new(24.0 / 1600.0, 90.0 / 900.0, 1180.0 / 1600.0, 780.0 / 900.0);
        match content {
            Some(slide) => {
                let scaled = imageops::resize(slide, 1180, 664, imageops::FilterType::Lanczos3);
                imageops::overlay(&mut frame, &scaled, 24, 90 + (780 - 664) / 2);
            }
            None => {
                // Without content the same area is a grid of avatars.
                for (n, color) in [[88, 100, 190, 255], [180, 90, 60, 255], [60, 150, 110, 255], [150, 80, 160, 255]].iter().enumerate() {
                    let (cx, cy) = (24 + 295 + (n as i32 % 2) * 590, 90 + 195 + (n as i32 / 2) * 390);
                    fill(&mut frame, cx as u32 - 280, cy as u32 - 185, 560, 370, [45, 45, 45, 255]);
                    disc(&mut frame, cx, cy, 70, *color);
                }
            }
        }
        for n in 0..4u32 {
            let y = 90 + n * 200;
            fill(&mut frame, 1230, y, 340, 180, [45, 45, 45, 255]);
            disc(&mut frame, 1400, (y + 90) as i32, 50, [120 + n as u8 * 30, 120, 200 - n as u8 * 30, 255]);
            if n == 1 {
                fill(&mut frame, 1230, y, 340, 4, [106, 106, 245, 255]);
                fill(&mut frame, 1230, y + 176, 340, 4, [106, 106, 245, 255]);
                fill(&mut frame, 1230, y, 4, 180, [106, 106, 245, 255]);
                fill(&mut frame, 1566, y, 4, 180, [106, 106, 245, 255]);
            }
        }
        (frame, if content.is_some() { rect } else { Rect::default() })
    }

    /// What the helper of the capture program sends for a frame: at most 1024 wide.
    fn for_model(frame: &RgbaImage, frame_number: u64) -> Picture {
        let scaled = imageops::resize(frame, 1024, frame.height() * 1024 / frame.width(), imageops::FilterType::Triangle);
        Picture { frame: frame_number, width: scaled.width(), height: scaled.height(), rgba: scaled.into_raw() }
    }

    fn cut(frame: &RgbaImage, rect: Rect) -> Picture {
        let (w, h) = (frame.width() as f32, frame.height() as f32);
        let part = imageops::crop_imm(frame, (rect.x * w) as u32, (rect.y * h) as u32, (rect.w * w) as u32, (rect.h * h) as u32).to_image();
        Picture { frame: 9, width: part.width(), height: part.height(), rgba: part.into_raw() }
    }

    fn overlap(a: Rect, b: Rect) -> f32 {
        a.intersection(&b).map_or(0.0, |part| part.area() / (a.area() + b.area() - part.area()))
    }

    fn next_event(heard: &Receiver<Message>) -> Event {
        match heard.recv_timeout(Duration::from_secs(300)).expect("an answer") {
            Message::Event(event) => event,
            other => panic!("{other:?}"),
        }
    }

    fn resident(program: &str) -> u64 {
        let output = std::process::Command::new("/bin/ps").args(["-axo", "rss=,comm="]).output().expect("ps");
        String::from_utf8_lossy(&output.stdout).lines().filter(|line| line.contains(program)).filter_map(|line| line.split_whitespace().next()?.parse::<u64>().ok()).sum::<u64>() / 1024
    }

    #[test]
    #[ignore = "needs the cached models and the built helpers"]
    fn qwen_reads_a_teams_like_window_and_yunet_sees_no_face_in_it() {
        let Some(models) = models() else { return };
        let (jobs, heard) = {
            let (out, heard) = sync_channel(8);
            (spawn_vision(models, out), heard)
        };
        let slide = load("poc/meetings/p6-format/build/slide.png");
        let (shared_frame, truth) = teams(Some(&slide));
        let (idle_frame, _) = teams(None);
        for (label, frame) in [("slide", &shared_frame), ("slide again", &shared_frame), ("only people", &idle_frame)] {
            let started = Instant::now();
            jobs.send(Job::Analyze(for_model(frame, 1))).unwrap();
            let Event::Analysis { answer, .. } = next_event(&heard) else { panic!("analysis") };
            eprintln!("qwen {label}: {:?} in {:?} (resident {} MB)", answer, started.elapsed(), resident("meetings-llm"));
            if label == "only people" {
                assert!(answer.is_some_and(|answer| !answer.shared), "no content is shared");
            } else {
                let answer = answer.expect("an answer");
                assert!(answer.shared && !answer.people, "{answer:?}");
                let rect = answer.rect.expect("a box");
                eprintln!("  box {rect:?} against {truth:?}: overlap {:.2}", overlap(rect, truth));
                assert!(overlap(rect, truth) > 0.5);
            }
        }
        // The gate on the cut of the slide, on the whole frame, and on the clay figure.
        let hero = load("docs/images/hero.jpg");
        for (label, picture) in [("cut of the slide", cut(&shared_frame, truth)), ("whole window", for_model(&shared_frame, 9)), ("clay figure", Picture { frame: 9, width: hero.width(), height: hero.height(), rgba: hero.into_raw() })] {
            let started = Instant::now();
            jobs.send(Job::Faces(picture)).unwrap();
            let Event::Faces { scores, .. } = next_event(&heard) else { panic!("faces") };
            eprintln!("yunet {label}: {:?} in {:?} (resident {} MB)", scores, started.elapsed(), resident("meetings-models"));
            let scores = scores.expect("a gate");
            if label != "clay figure" {
                assert!(crate::meetings::screens::rule::faces_clear(Some(&scores)).is_ok(), "no face in {label}");
            }
        }
    }

    /// A 1600 by 900 window with the participants in a strip on top and the shared content under it, as Zoom lays it out.
    fn zoom(content: &RgbaImage) -> (RgbaImage, Rect) {
        let mut frame = RgbaImage::from_pixel(1600, 900, Rgba([20, 20, 20, 255]));
        for n in 0..5u32 {
            fill(&mut frame, 380 + n * 170, 12, 160, 96, [48, 48, 48, 255]);
            disc(&mut frame, (460 + n * 170) as i32, 60, 30, [90 + n as u8 * 30, 130, 180, 255]);
        }
        fill(&mut frame, 0, 850, 1600, 50, [34, 34, 34, 255]);
        let scaled = imageops::resize(content, 1240, 698, imageops::FilterType::Lanczos3);
        imageops::overlay(&mut frame, &scaled, 180, 130);
        (frame, Rect::new(180.0 / 1600.0, 130.0 / 900.0, 1240.0 / 1600.0, 698.0 / 900.0))
    }

    /// Compares the screen models on the same windows: `LW_SCREEN_MODEL=2b` or `4b` (default). It prints, for each
    /// window, what the model said, how well its box covers the content, and its time; then the totals. It asserts nothing.
    #[test]
    #[ignore = "a measurement: needs the cached models and the built helpers"]
    fn screen_model_benchmark() {
        let Some(first) = models() else { return };
        // A fresh helper with its model loaded: the first answer loads it, so it is asked once before any measure.
        let start = |models: ScreenModels, warm: &RgbaImage| {
            let (out, heard) = sync_channel(8);
            let jobs = spawn_vision(models, out);
            jobs.send(Job::Analyze(for_model(warm, 0))).unwrap();
            next_event(&heard);
            (jobs, heard)
        };
        // `LW_SCREEN_SLIDES`: a folder of slides to add (its `.png` files), outside the repository.
        let slides: Vec<PathBuf> = std::env::var_os("LW_SCREEN_SLIDES").into_iter().flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten())
            .map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|kind| kind == "png")).collect();
        let contents = [
            "docs/design/redesign/vidrio/capturas/light-reuniones.png",
            "docs/design/redesign/vidrio/capturas/dark-inicio.png",
            "docs/design/redesign/vidrio/capturas/dark-ia.png",
            "docs/design/redesign/vidrio/capturas/light-despierto.png",
            "docs/design/meetings/mockups/02-meeting.png",
            "docs/design/meetings/mockups/05-list.png",
            "docs/design/redesign/directions/B-monocromo.png",
        ];
        let mut windows: Vec<(String, RgbaImage, Option<Rect>)> = Vec::new();
        let mut pictures: Vec<(String, RgbaImage)> = slides.iter().map(|path| (path.file_name().unwrap().to_string_lossy().into_owned(), image::open(path).expect("a slide").to_rgba8())).collect();
        pictures.sort_by(|a, b| a.0.cmp(&b.0));
        pictures.extend(contents.iter().map(|path| (path.rsplit('/').next().unwrap().to_owned(), load(path))));
        for (name, picture) in &pictures {
            let (name, picture) = (name.as_str(), picture);
            let (frame, truth) = teams(Some(picture));
            windows.push((format!("teams {name}"), frame, Some(truth)));
            let (frame, truth) = zoom(picture);
            windows.push((format!("zoom {name}"), frame, Some(truth)));
        }
        windows.push(("teams only people".into(), teams(None).0, None));
        // `LW_SCREEN_EXPORT`: a folder that gets each window as the model sees it and `truth.tsv` (name, x, y, w, h, or
        // only the name for a window with nothing shared), to ask another program the same question. Nothing is measured then.
        if let Some(folder) = std::env::var_os("LW_SCREEN_EXPORT").map(PathBuf::from) {
            let mut truths = String::new();
            for (number, (label, frame, truth)) in (1..).zip(&windows) {
                let picture = for_model(frame, number);
                let name = format!("{number:02}.png");
                RgbaImage::from_raw(picture.width, picture.height, picture.rgba).unwrap().save(folder.join(&name)).expect("a picture written");
                truths += &match truth {
                    Some(rect) => format!("{name}\t{label}\t{}\t{}\t{}\t{}\n", rect.x, rect.y, rect.w, rect.h),
                    None => format!("{name}\t{label}\n"),
                };
            }
            std::fs::write(folder.join("truth.tsv"), truths).expect("the truths written");
            return;
        }
        let (mut right, mut overlaps, mut times, mut silent) = (0, Vec::new(), Vec::new(), 0);
        let (mut jobs, mut heard) = start(first, &windows[1].1);
        for (number, (label, frame, truth)) in (1..).zip(&windows) {
            let picture = for_model(frame, number);
            let started = Instant::now();
            jobs.send(Job::Analyze(picture)).unwrap();
            let Event::Analysis { answer, .. } = next_event(&heard) else { panic!("analysis") };
            let took = started.elapsed();
            if answer.is_none() {
                // No answer (the model wrote no valid object, or its program failed): the app drops that frame. The
                // next window gets a fresh helper, so one failure does not spoil the rest of the measure.
                silent += 1;
                (jobs, heard) = start(models().expect("the models"), &windows[1].1);
            }
            times.push(took.as_secs_f32());
            let shared = answer.as_ref().is_some_and(|answer| answer.shared);
            let area = crate::meetings::screens::rule::shared_area(answer.as_ref());
            let cover = match (truth, &area) {
                (Some(truth), Ok(area)) => Some(overlap(*area, *truth)),
                _ => None,
            };
            let ok = match truth {
                Some(_) => cover.is_some_and(|cover| cover > 0.5),
                None => !shared,
            };
            right += ok as u32;
            if let Some(cover) = cover {
                overlaps.push(cover);
            }
            eprintln!("{} {label}: shared {shared}, people {:?}, kept {}, overlap {:?}, {:.1} s", if ok { "ok  " } else { "MISS" },
                answer.as_ref().map(|answer| answer.people), area.is_ok(), cover.map(|cover| (cover * 100.0).round() / 100.0), took.as_secs_f32());
        }
        overlaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
        eprintln!("no answer on {silent} windows");
        eprintln!("TOTAL {} of {} right; overlap mean {:.2}, least {:.2}; time mean {:.1} s, most {:.1} s; resident {} MB",
            right, windows.len(), overlaps.iter().sum::<f32>() / overlaps.len().max(1) as f32, overlaps.first().copied().unwrap_or(0.0),
            times.iter().sum::<f32>() / times.len() as f32, times.iter().cloned().fold(0.0, f32::max), resident("meetings-llm"));
    }

    /// Round-trip the simulated call through a real H.264 stream. Keep test media in pipes,
    /// without a camera, screen capture, network, or a video file on disk.
    fn video(frames: &[&RgbaImage]) -> Vec<RgbaImage> {
        fn convert(args: &[&str], bytes: Vec<u8>) -> Vec<u8> {
            let mut child = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-nostdin", "-threads", "1"])
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .expect("ffmpeg with libx264");
            let mut input = child.stdin.take().unwrap();
            let writer = thread::spawn(move || input.write_all(&bytes));
            let result = child.wait_with_output().unwrap();
            assert!(result.status.success(), "ffmpeg failed");
            writer.join().unwrap().unwrap();
            result.stdout
        }
        let bytes = frames.iter().flat_map(|frame| frame.as_raw().iter().copied()).collect();
        let stream = convert(&["-f", "rawvideo", "-pix_fmt", "rgba", "-s", "1600x900", "-i", "pipe:0", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-threads", "1", "-f", "h264", "pipe:1"], bytes);
        let decoded = convert(&["-f", "h264", "-i", "pipe:0", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"], stream);
        let size = 1600 * 900 * 4;
        assert_eq!(decoded.len(), size * frames.len());
        decoded.chunks_exact(size).map(|chunk| RgbaImage::from_raw(1600, 900, chunk.to_vec()).unwrap()).collect()
    }

    /// LW_MEETING_TEST_PORTRAIT=/path/to/matplotlib/mpl-data/sample_data/grace_hopper.jpg npm run test:models
    /// Use a public test portrait only. The first frame is a slide, the second its duplicate,
    /// the third a shared portrait, and the fourth a gallery of participants.
    #[test]
    #[ignore = "needs LW_MEETING_TEST_PORTRAIT, ffmpeg, the cached models and the built helpers"]
    fn a_shared_video_saves_only_the_slide_through_the_real_face_gate() {
        use crate::meetings::screens::rule;
        let Some(path) = std::env::var_os("LW_MEETING_TEST_PORTRAIT") else {
            eprintln!("skipped: LW_MEETING_TEST_PORTRAIT is unset");
            return;
        };
        let portrait = image::open(path).expect("a public portrait fixture").to_rgba8();
        let slide = load("poc/meetings/p6-format/build/slide.png");
        let (shared, truth) = teams(Some(&slide));
        let mut with_face = shared.clone();
        let scaled = imageops::thumbnail(&portrait, 500, 600);
        imageops::overlay(&mut with_face, &scaled, 375, 180);
        let (idle, _) = teams(None);
        let frames = video(&[&shared, &shared, &with_face, &idle]);
        let (out, heard) = sync_channel(8);
        let jobs = spawn_vision(models().expect("Qwen3-VL and YuNet"), out);
        let mut script = vec![Message::Event(Event::Window(Layout::Teams))];
        let mut slide_cut = None;
        for (number, window) in (1..).zip(&frames) {
            // Match thumbWidth in the ScreenCaptureKit helper.
            let thumbnail = imageops::resize(window, 384, 216, imageops::FilterType::Triangle);
            script.push(Message::Frame(Thumb { frame: number, width: thumbnail.width(), height: thumbnail.height(), rgba: thumbnail.into_raw() }));
            if number == 2 {
                continue;
            }
            // Exercise the second gate independently even if Qwen would reject the portrait.
            // Give the watcher an optimistic first answer on this one frame.
            let area = if number == 3 {
                script.push(Message::Event(Event::Analysis { frame: number, answer: Some(Analysis { shared: true, people: false, rect: Some(truth) }) }));
                truth
            } else {
                jobs.send(Job::Analyze(for_model(window, number))).unwrap();
                let Event::Analysis { frame, answer } = next_event(&heard) else { panic!("expected an analysis") };
                assert_eq!(frame, number);
                let area = rule::shared_area(answer.as_ref());
                script.push(Message::Event(Event::Analysis { frame, answer }));
                if number == 4 {
                    assert_eq!(area, Err(rule::Dropped::NotShared));
                    continue;
                }
                let area = area.unwrap();
                assert!(overlap(area, truth) > 0.5 && area.right() <= 1230.0 / 1600.0, "the slide must exclude the participant strip");
                area
            };
            let mut part = cut(window, area);
            part.frame = number;
            jobs.send(Job::Faces(part.clone())).unwrap();
            let Event::Faces { frame, scores } = next_event(&heard) else { panic!("expected face scores") };
            assert_eq!(frame, number);
            let verdict = rule::faces_clear(scores.as_deref());
            eprintln!("video frame {frame}: {verdict:?}");
            script.push(Message::Event(Event::Faces { frame, scores }));
            if number == 3 {
                assert_eq!(verdict, Err(rule::Dropped::Face));
            } else {
                assert_eq!(verdict, Ok(()));
                script.push(Message::Picture(part.clone()));
                slide_cut = Some(part);
            }
        }
        drop(jobs);
        crate::meetings::transcribe::real_tests::record_video(script, slide_cut.unwrap());
    }
}
