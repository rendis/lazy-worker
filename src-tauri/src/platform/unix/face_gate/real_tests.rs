//! The real models through the real helpers, over a synthetic Teams-like window. They skip, with a line on standard error,
//! when the models are not in `~/.cache/lazy-worker-poc/models` or when no helper was built. Run them with
//! `cargo test --manifest-path src-tauri/Cargo.toml real_tests -- --ignored --nocapture`.

use super::*;
use crate::platform::meeting_screen::{Analysis, Event, Layout, Rect, Thumb};
use image::{imageops, Rgba, RgbaImage};
use std::{
    fs::File,
    io::Write,
    path::PathBuf,
    process::Stdio,
};

fn cached(folder: &str, file: &str) -> Option<File> {
    let path = PathBuf::from(std::env::var_os("HOME")?).join(".cache/lazy-worker-poc/models").join(folder).join(file);
    let opened = File::open(&path).ok();
    if opened.is_none() {
        eprintln!("skipped: {} is not cached", path.display());
    }
    opened
}

fn models() -> Option<ScreenModels> {
    Some(ScreenModels { faces: cached("yunet", "face_detection_yunet_2023mar.onnx")? })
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
#[ignore = "needs LW_MEETING_TEST_PORTRAIT, ffmpeg, the cached YuNet and the built helpers"]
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
    let gate = FaceGate::new(Some(models().expect("YuNet")), out);
    let mut script = vec![Message::Event(Event::Window(Layout::Teams))];
    let mut said = crate::meetings::screens::tests::Answers::new();
    let mut slide_cut = None;
    for (number, window) in (1..).zip(&frames) {
        // Match thumbWidth in the ScreenCaptureKit helper.
        let thumbnail = imageops::resize(window, 384, 216, imageops::FilterType::Triangle);
        script.push(Message::Frame(Thumb { frame: number, width: thumbnail.width(), height: thumbnail.height(), rgba: thumbnail.into_raw() }));
        if number == 2 {
            continue;
        }
        // The engine's answer is scripted: what it says of a frame is its own test (`screens::look`). The gallery is not
        // shared, and the portrait frame gets an optimistic answer so the real face gate is what stops it.
        script.push(crate::meetings::screens::tests::glance(number));
        if number == 4 {
            said.insert(number, Ok(Some(Analysis { shared: false, people: false, rect: None })));
            continue;
        }
        said.insert(number, Ok(Some(Analysis { shared: true, people: false, rect: Some(truth) })));
        let mut part = cut(window, truth);
        part.frame = number;
        assert!(gate.look(part.clone(), scores));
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
    drop(gate);
    crate::meetings::transcribe::real_tests::record_video(script, said, slide_cut.unwrap());
}
