//! The text of handwriting, with the Tesseract of the device: a dependency of the Ubuntu package, optional on macOS. Only raw grayscale pixels cross the app boundary.
use crate::{platform::Code, spawn};
use std::{
    io::{Read, Write},
    path::Path,
    process::Stdio,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

const UNAVAILABLE: Code = "whiteboardRecognitionUnavailable";
const MAX_OUTPUT: u64 = 65_536;
static RECOGNIZER: Mutex<()> = Mutex::new(());

pub fn recognize(width: u32, height: u32, pixels: &[u8]) -> Result<String, Code> {
    if !(1..=2048).contains(&width)
        || !(1..=2048).contains(&height)
        || pixels.len() != (width * height) as usize
    {
        return Err("whiteboardInvalidInk");
    }
    let _guard = RECOGNIZER.try_lock().map_err(|_| UNAVAILABLE)?;
    let program = [
        "/opt/homebrew/bin/tesseract",
        "/usr/local/bin/tesseract",
        "/opt/local/bin/tesseract",
        "/usr/bin/tesseract",
    ]
    .into_iter()
    .find(|path| Path::new(path).is_file())
    .ok_or(UNAVAILABLE)?;
    let mut child = spawn::command(program)
        .args(["stdin", "stdout", "-l", "spa+eng", "--psm", "6"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| UNAVAILABLE)?;
    let mut input = child.stdin.take().expect("piped stdin");
    let output = child.stdout.take().expect("piped stdout");
    let deadline = Instant::now() + Duration::from_secs(8);
    thread::scope(|scope| {
        // Keep the deadline effective even if the recognizer stops draining stdin.
        let io = scope.spawn(move || -> std::io::Result<String> {
            write!(input, "P5\n{width} {height}\n255\n")?;
            input.write_all(pixels)?;
            drop(input);
            let mut text = String::new();
            output.take(MAX_OUTPUT + 1).read_to_string(&mut text)?;
            Ok(text)
        });
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(UNAVAILABLE);
                }
            }
        }
        let text = io
            .join()
            .map_err(|_| UNAVAILABLE)?
            .map_err(|_| UNAVAILABLE)?;
        if text.len() > MAX_OUTPUT as usize {
            return Err(UNAVAILABLE);
        }
        Ok(text.trim().to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_ink_before_launching_recognition() {
        for (width, height, pixels) in [
            (0, 1, 0),
            (2049, 1, 2049),
            (1, u32::MAX, 0),
            (10, 10, 99),
            (10, 10, 101),
        ] {
            assert_eq!(
                recognize(width, height, &vec![255; pixels]),
                Err("whiteboardInvalidInk")
            );
        }
    }
}
