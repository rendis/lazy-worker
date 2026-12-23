//! The lines that the helper and the app socket exchange.
//!
//! Every message is one JSON object on one line. A reader never holds more than its limit.

use super::stream::StreamName;
use std::{
    io::{self, BufRead, Write},
    sync::{Arc, Mutex},
};

/// The longest line of a hello or of a pairing message.
pub const MAX_REQUEST_LINE: usize = 64 * 1024;
/// The longest request line of a paired device. A chunk of a file is 512 KiB, which is a little
/// under 700 KB as base64, so it fits.
pub const MAX_DISPATCH_LINE: usize = 1024 * 1024;
/// The longest response line that the helper relays. A log of 1000 entries stays well under it.
pub const MAX_RESPONSE_LINE: usize = 1024 * 1024;

#[derive(Debug)]
pub enum LineError {
    TooLong,
    Io,
}

/// Reads one line without its end mark. Returns `None` at the end of the input.
/// A line over `max` bytes is an error, and the reader stops after at most `max` + one buffer of it.
pub fn read_line(reader: &mut impl BufRead, max: usize) -> Result<Option<Vec<u8>>, LineError> {
    let mut line = Vec::new();
    loop {
        let buffer = match reader.fill_buf() {
            Ok(buffer) => buffer,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(LineError::Io),
        };
        if buffer.is_empty() {
            return Ok((!line.is_empty()).then_some(line));
        }
        let (take, found) = match buffer.iter().position(|&byte| byte == b'\n') {
            Some(index) => (index, true),
            None => (buffer.len(), false),
        };
        if line.len() + take > max {
            return Err(LineError::TooLong);
        }
        line.extend_from_slice(&buffer[..take]);
        reader.consume(take + usize::from(found));
        if found {
            return Ok(Some(line));
        }
    }
}

/// `{"error":"<code>"}` with its end mark. Codes are fixed words, never text from outside.
pub fn error_line(code: &str) -> String {
    format!("{}\n", serde_json::json!({ "error": code }))
}

/// The writer that the two relay threads share, so their lines never mix.
#[derive(Clone)]
pub struct Output(Arc<Mutex<Box<dyn Write + Send>>>);

impl Output {
    pub fn new(writer: impl Write + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Box::new(writer))))
    }

    pub fn line(&self, line: &str) {
        let mut writer = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let _ = writer
            .write_all(line.as_bytes())
            .and_then(|()| writer.flush());
    }

    /// Bytes of a stream, as they came, at once.
    pub fn raw(&self, bytes: &[u8]) -> bool {
        let mut writer = self.0.lock().unwrap_or_else(|error| error.into_inner());
        writer.write_all(bytes).and_then(|()| writer.flush()).is_ok()
    }

    pub fn bytes(&self, line: &[u8]) {
        let mut writer = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let _ = writer
            .write_all(line)
            .and_then(|()| writer.write_all(b"\n"))
            .and_then(|()| writer.flush());
    }
}

/// The remote command of every ssh call of ours, the same for each, so the process list of either
/// Mac never shows what a session is for. What it is for comes as its first line (`Opening`).
pub const REMOTE_WORD: &str = "lw";
/// The longest first line of a session. A stream name is far shorter.
pub const MAX_OPENING_LINE: usize = 256;

/// What an ssh session of ours asks the helper for, as the first line on its input, inside the
/// encrypted session. Only the exact lines of `line` are read; anything else is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opening {
    Dispatch,
    Pair,
    /// A pairing where the device that shows the code is the one that dials (`super::pair_held`).
    PairHeld,
    /// One link to a named service (`super::stream`).
    Stream(StreamName),
    /// A full shell, in a terminal that the helper opens (`helper::shell_session`). The rest of the
    /// session is the frames of `super::terminal`.
    Shell,
}

const STREAM_START: &str = "{\"op\":\"stream\",\"name\":\"";
const STREAM_END: &str = "\"}";

impl Opening {
    /// The line with its end mark. A stream name holds only `[a-z0-9:-]`, so it needs no escape.
    pub fn line(&self) -> String {
        match self {
            Self::Dispatch => "{\"op\":\"dispatch\"}\n".to_owned(),
            Self::Pair => "{\"op\":\"pair\"}\n".to_owned(),
            Self::PairHeld => "{\"op\":\"pairHeld\"}\n".to_owned(),
            Self::Shell => "{\"op\":\"shell\"}\n".to_owned(),
            Self::Stream(name) => format!("{STREAM_START}{}{STREAM_END}\n", name.argument()),
        }
    }

    /// Reads a line without its end mark: exactly the bytes that `line` writes, and nothing else.
    pub fn parse(line: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(line).ok()?;
        let opening = match text {
            "{\"op\":\"dispatch\"}" => Self::Dispatch,
            "{\"op\":\"pair\"}" => Self::Pair,
            "{\"op\":\"pairHeld\"}" => Self::PairHeld,
            "{\"op\":\"shell\"}" => Self::Shell,
            _ => Self::Stream(StreamName::parse(text.strip_prefix(STREAM_START)?.strip_suffix(STREAM_END)?)?),
        };
        // The same bytes back, so no second spelling of a line passes.
        (opening.line().strip_suffix('\n') == Some(text)).then_some(opening)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn lines_are_read_one_at_a_time_and_the_last_may_lack_its_end_mark() {
        let mut input = Cursor::new(b"one\ntwo\nthree".to_vec());
        assert_eq!(read_line(&mut input, 16).unwrap().unwrap(), b"one");
        assert_eq!(read_line(&mut input, 16).unwrap().unwrap(), b"two");
        assert_eq!(read_line(&mut input, 16).unwrap().unwrap(), b"three");
        assert!(read_line(&mut input, 16).unwrap().is_none());
    }

    #[test]
    fn a_line_at_the_limit_passes_and_one_byte_more_does_not() {
        let mut ok = vec![b'a'; 8];
        ok.push(b'\n');
        assert_eq!(
            read_line(&mut Cursor::new(ok), 8).unwrap().unwrap().len(),
            8
        );
        let mut long = vec![b'a'; 9];
        long.push(b'\n');
        assert!(matches!(
            read_line(&mut Cursor::new(long), 8),
            Err(LineError::TooLong)
        ));
        // No end mark at all still stops at the limit.
        assert!(matches!(
            read_line(&mut Cursor::new(vec![b'a'; 100]), 8),
            Err(LineError::TooLong)
        ));
    }

    #[test]
    fn an_opening_is_one_exact_line_and_nothing_else() {
        let screen = Opening::Stream(StreamName::parse("mux:screen").unwrap());
        let hub = Opening::Stream(StreamName::parse("mux:hub:provider:p-kimi").unwrap());
        for (opening, line) in [
            (Opening::Dispatch, "{\"op\":\"dispatch\"}\n"),
            (Opening::Pair, "{\"op\":\"pair\"}\n"),
            (Opening::PairHeld, "{\"op\":\"pairHeld\"}\n"),
            (Opening::Shell, "{\"op\":\"shell\"}\n"),
            (screen, "{\"op\":\"stream\",\"name\":\"mux:screen\"}\n"),
            (hub, "{\"op\":\"stream\",\"name\":\"mux:hub:provider:p-kimi\"}\n"),
        ] {
            assert_eq!(opening.line(), line);
            // The helper reads it with the bounded reader, and the rest of the input stays.
            let mut input = Cursor::new(format!("{line}next").into_bytes());
            let read = read_line(&mut input, MAX_OPENING_LINE).unwrap().unwrap();
            assert_eq!(Opening::parse(&read), Some(opening));
            assert_eq!(read_line(&mut input, 16).unwrap().unwrap(), b"next");
        }
        for bad in [
            "", "lw", "dispatch", "stream mux:screen", "{\"op\":\"dispatch\"} ", " {\"op\":\"dispatch\"}",
            "{\"op\": \"dispatch\"}", "{\"op\":\"Dispatch\"}", "{\"op\":\"dispatch\",\"x\":1}", "{\"op\":\"dispatch\",\"op\":\"pair\"}",
            "{\"name\":\"mux:screen\",\"op\":\"stream\"}", "{\"op\":\"stream\"}", "{\"op\":\"stream\",\"name\":\"\"}",
            "{\"op\":\"stream\",\"name\":\"mux:screen \"}", "{\"op\":\"stream\",\"name\":\"mux:hub:screen\"}",
            "{\"op\":\"stream\",\"name\":\"mux:provider:../key\"}", "{\"op\":\"stream\",\"name\":\"mux:screen\",\"x\":\"\"}",
            "{\"op\":\"stream\",\"name\":\"mux:screen\\\"}", "{\"op\":\"stream\",\"name\":\"mux:\\u0073creen\"}",
            "{\"op\":\"exec\"}", "{\"op\":\"shell\"}\r", "{\"op\":\"pair\"}\0",
        ] {
            assert_eq!(Opening::parse(bad.as_bytes()), None, "{bad:?}");
        }
        assert_eq!(Opening::parse(&[0xff, b'{']), None);
        // A first line past the limit is never read whole.
        let long = format!("{STREAM_START}mux:provider:{}{STREAM_END}\n", "a".repeat(MAX_OPENING_LINE));
        assert!(matches!(read_line(&mut Cursor::new(long.into_bytes()), MAX_OPENING_LINE), Err(LineError::TooLong)));
    }

    #[test]
    fn error_lines_are_json() {
        assert_eq!(error_line("notPaired"), "{\"error\":\"notPaired\"}\n");
    }
}
