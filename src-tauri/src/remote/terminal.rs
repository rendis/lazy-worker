//! The frames of a full shell, and the tick that hides the rhythm of typing.
//!
//! A shell travels as small typed frames on both of its legs: between the terminal program and the
//! app (the app socket), and between the app and the helper on the other device (the ssh session).
//! Each frame is `[kind][length, two bytes, big endian][payload]`, and every length is bounded, so a
//! reader never holds more than `MAX_DATA` of one frame. A frame that breaks a rule ends the shell.
//!
//! sshd never makes a terminal for us, so OpenSSH does not hide the timing of keystrokes either: its
//! `ObscureKeystrokeTiming` works only on a channel with a terminal (`channel_tty_open` in
//! `clientloop.c`). The app does it on the ssh leg instead, the way OpenSSH 9.5 does (`Pacer`): input
//! leaves on a fixed tick of 20 ms, every input frame has the same size, and empty input frames
//! follow for a random time after typing stops. The helper drops an empty frame and answers it with
//! one small `Chaff` frame, so an observer cannot tell a key from a fake one by whether an echo came
//! back. Output is not padded or held: what a program prints, and when, comes from the program, its
//! volume would cost padding on every byte, and the echo of a key already follows the input tick.
//! A file transfer never uses these frames.

use std::{
    collections::VecDeque,
    io::{self, Read},
    time::{Duration, Instant},
};

/// The most bytes of one data frame.
pub const MAX_DATA: usize = 16 * 1024;
/// The payload of every paced input frame (`Keys` and `Resize`): one byte of count, then the bytes.
pub const INPUT_PAYLOAD: usize = 64;
/// The most bytes of input that one `Keys` frame carries.
pub const MAX_KEYS: usize = INPUT_PAYLOAD - 1;
/// The largest number of rows or columns of a window.
pub const MAX_DIMENSION: u16 = 10_000;

const DATA: u8 = 1;
const KEYS: u8 = 2;
const RESIZE: u8 = 3;
const EXIT: u8 = 4;
const CHAFF: u8 = 5;

/// One frame of a shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    /// Bytes of output, or input on the app socket. Never empty.
    Data(Vec<u8>),
    /// Paced input on the ssh leg, at most `MAX_KEYS` bytes in a payload of `INPUT_PAYLOAD`. An
    /// empty one is a fake keystroke.
    Keys(Vec<u8>),
    /// The size of the window, padded as `Keys` is.
    Resize { rows: u16, cols: u16 },
    /// The exit code of the shell, 0 to 255.
    Exit(i32),
    /// The answer of the helper to a fake keystroke, as small as the echo of one key.
    Chaff,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    /// A kind that does not exist, a length that its kind does not allow, or a payload that breaks
    /// its rules.
    Malformed,
    /// The input ended inside a frame.
    Truncated,
    Io,
}

impl Frame {
    /// The bytes of the frame. A frame that `read` would refuse is never built: the caller splits
    /// data into `MAX_DATA` chunks and keys into `MAX_KEYS` chunks.
    pub fn encode(&self) -> Vec<u8> {
        let padded = |kind: u8, body: &[u8]| {
            let mut payload = vec![0u8; INPUT_PAYLOAD];
            payload[..body.len()].copy_from_slice(body);
            with_header(kind, &payload)
        };
        match self {
            Self::Data(bytes) => with_header(DATA, bytes),
            Self::Keys(bytes) => {
                let mut body = vec![u8::try_from(bytes.len()).unwrap_or(0)];
                body.extend_from_slice(&bytes[..bytes.len().min(MAX_KEYS)]);
                padded(KEYS, &body)
            }
            Self::Resize { rows, cols } => {
                let mut body = rows.to_be_bytes().to_vec();
                body.extend_from_slice(&cols.to_be_bytes());
                padded(RESIZE, &body)
            }
            Self::Exit(code) => with_header(EXIT, &code.to_be_bytes()),
            Self::Chaff => with_header(CHAFF, &[0]),
        }
    }

    /// Reads one frame. `None` at the end of the input between two frames.
    pub fn read(reader: &mut impl Read) -> Result<Option<Self>, FrameError> {
        let mut header = [0u8; 3];
        match read_full(reader, &mut header)? {
            0 => return Ok(None),
            3 => {}
            _ => return Err(FrameError::Truncated),
        }
        let length = usize::from(u16::from_be_bytes([header[1], header[2]]));
        let allowed = match header[0] {
            DATA => (1..=MAX_DATA).contains(&length),
            KEYS | RESIZE => length == INPUT_PAYLOAD,
            EXIT => length == 4,
            CHAFF => length == 1,
            _ => false,
        };
        if !allowed {
            return Err(FrameError::Malformed);
        }
        let mut payload = vec![0u8; length];
        if read_full(reader, &mut payload)? != length {
            return Err(FrameError::Truncated);
        }
        Self::parse(header[0], payload).map(Some).ok_or(FrameError::Malformed)
    }

    fn parse(kind: u8, payload: Vec<u8>) -> Option<Self> {
        // The padding must be zero, so a frame has one spelling only.
        let padding_clear = |used: usize| payload[used..].iter().all(|&byte| byte == 0);
        match kind {
            DATA => Some(Self::Data(payload)),
            KEYS => {
                let count = usize::from(payload[0]);
                (count <= MAX_KEYS && padding_clear(1 + count)).then(|| Self::Keys(payload[1..=count].to_vec()))
            }
            RESIZE => {
                let rows = u16::from_be_bytes([payload[0], payload[1]]);
                let cols = u16::from_be_bytes([payload[2], payload[3]]);
                let fits = |value: u16| (1..=MAX_DIMENSION).contains(&value);
                (fits(rows) && fits(cols) && padding_clear(4)).then_some(Self::Resize { rows, cols })
            }
            EXIT => {
                let code = i32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
                (0..=255).contains(&code).then_some(Self::Exit(code))
            }
            CHAFF => (payload[0] == 0).then_some(Self::Chaff),
            _ => None,
        }
    }
}

fn with_header(kind: u8, payload: &[u8]) -> Vec<u8> {
    let length = u16::try_from(payload.len()).unwrap_or(u16::MAX);
    let mut bytes = Vec::with_capacity(3 + payload.len());
    bytes.push(kind);
    bytes.extend_from_slice(&length.to_be_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

/// Reads until `buffer` is full or the input ends. Returns how much it read.
fn read_full(reader: &mut impl Read, buffer: &mut [u8]) -> Result<usize, FrameError> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(FrameError::Io),
        }
    }
    Ok(filled)
}

/// The data frames of `bytes`, each at most `MAX_DATA` long.
pub fn data_frames(bytes: &[u8]) -> impl Iterator<Item = Frame> + '_ {
    bytes.chunks(MAX_DATA).map(|chunk| Frame::Data(chunk.to_vec()))
}

/// The tick of paced input: OpenSSH's default (`SSH_KEYSTROKE_DEFAULT_INTERVAL_MS` in `readconf.h`).
pub const TICK: Duration = Duration::from_millis(20);
/// Fake keystrokes go on for this long after the last real one, plus up to `CHAFF_RANDOM`: OpenSSH's
/// `SSH_KEYSTROKE_CHAFF_MIN_MS` and `SSH_KEYSTROKE_CHAFF_RNG_MS`. The random part hides when typing
/// stopped, and the fixed part covers the pauses between words.
pub const CHAFF_MIN: Duration = Duration::from_millis(1024);
pub const CHAFF_RANDOM: Duration = Duration::from_millis(2048);
/// The most `Keys` frames of one tick. A paste fills several at once; it is bulk, as OpenSSH sees it
/// too, and it shows only that much came at once.
pub const MAX_FRAMES_PER_TICK: usize = 64;

/// The input of a shell, held for the next tick. It reads no clock: the caller passes the time, so
/// a test drives it with a time of its own.
#[derive(Debug)]
pub struct Pacer {
    interval: Duration,
    /// The next tick, while input or fake input is due.
    next: Option<Instant>,
    /// Fake keystrokes go until then.
    chaff_until: Option<Instant>,
    pending: VecDeque<u8>,
    /// The last size asked for. Only the newest one is sent.
    resize: Option<(u16, u16)>,
}

impl Pacer {
    pub fn new(interval: Duration) -> Self {
        Self { interval, next: None, chaff_until: None, pending: VecDeque::new(), resize: None }
    }

    /// Input that the person typed or pasted. It leaves on the next tick.
    pub fn keys(&mut self, bytes: &[u8], now: Instant) {
        if bytes.is_empty() {
            return;
        }
        self.pending.extend(bytes);
        self.wake(now);
    }

    /// A new size of the window.
    pub fn resize(&mut self, rows: u16, cols: u16, now: Instant) {
        self.resize = Some((rows, cols));
        self.wake(now);
    }

    fn wake(&mut self, now: Instant) {
        if self.next.is_none() {
            self.next = Some(now + self.interval);
        }
    }

    /// When `tick` has something to send, or nothing while all is quiet.
    pub fn due(&self) -> Option<Instant> {
        self.next
    }

    /// The frames of the tick that is due at `now`, and nothing before it. `chaff_for` gives the
    /// random time of fake keystrokes after the last real one.
    pub fn tick(&mut self, now: Instant, chaff_for: impl FnOnce() -> Duration) -> Vec<Frame> {
        let Some(next) = self.next.filter(|next| *next <= now) else { return Vec::new() };
        let mut frames = Vec::new();
        if let Some((rows, cols)) = self.resize.take() {
            frames.push(Frame::Resize { rows, cols });
        }
        if !self.pending.is_empty() {
            while !self.pending.is_empty() && frames.len() < MAX_FRAMES_PER_TICK {
                let take = self.pending.len().min(MAX_KEYS);
                frames.push(Frame::Keys(self.pending.drain(..take).collect()));
            }
            self.chaff_until = Some(now + chaff_for());
        } else if frames.is_empty() {
            if self.chaff_until.is_some_and(|until| now < until) {
                frames.push(Frame::Keys(Vec::new()));
            } else {
                self.chaff_until = None;
                self.next = None;
                return frames;
            }
        }
        // The grid stays fixed. A tick that came late skips the ones it missed, which carry nothing.
        let mut following = next + self.interval;
        if following <= now {
            following = now + self.interval;
        }
        self.next = Some(following);
        frames
    }
}

/// The random time of fake keystrokes, from the system's random source.
pub fn chaff_time() -> Duration {
    use rand_core::RngCore;
    let extra = u64::from(rand_core::OsRng.next_u32()) % (CHAFF_RANDOM.as_millis() as u64 + 1);
    CHAFF_MIN + Duration::from_millis(extra)
}

/// The size of the terminal on `fd`, or nothing when it is not a terminal.
pub fn window_size(fd: i32) -> Option<(u16, u16)> {
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    // SAFETY: `TIOCGWINSZ` writes one `winsize` into `size`, which outlives the call.
    let got = unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut size) };
    let fits = |value: u16| (1..=MAX_DIMENSION).contains(&value);
    (got == 0 && fits(size.ws_row) && fits(size.ws_col)).then_some((size.ws_row, size.ws_col))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn read_all(bytes: &[u8]) -> Result<Vec<Frame>, FrameError> {
        let mut input = Cursor::new(bytes.to_vec());
        let mut frames = Vec::new();
        while let Some(frame) = Frame::read(&mut input)? {
            frames.push(frame);
        }
        Ok(frames)
    }

    #[test]
    fn every_frame_reads_back_as_it_was_written() {
        let frames = [
            Frame::Data(b"hello".to_vec()),
            Frame::Data(vec![7; MAX_DATA]),
            Frame::Keys(Vec::new()),
            Frame::Keys(b"ls -l\r".to_vec()),
            Frame::Keys(vec![b'x'; MAX_KEYS]),
            Frame::Keys(vec![0, 0, 3]),
            Frame::Resize { rows: 24, cols: 80 },
            Frame::Resize { rows: MAX_DIMENSION, cols: 1 },
            Frame::Exit(0),
            Frame::Exit(255),
            Frame::Chaff,
        ];
        let mut bytes = Vec::new();
        for frame in &frames {
            bytes.extend(frame.encode());
        }
        assert_eq!(read_all(&bytes).unwrap(), frames);
    }

    #[test]
    fn every_paced_input_frame_has_the_same_size() {
        let sizes: Vec<usize> = [
            Frame::Keys(Vec::new()),
            Frame::Keys(b"a".to_vec()),
            Frame::Keys(vec![b'a'; MAX_KEYS]),
            Frame::Resize { rows: 50, cols: 200 },
        ]
        .iter()
        .map(|frame| frame.encode().len())
        .collect();
        assert!(sizes.iter().all(|&size| size == 3 + INPUT_PAYLOAD), "{sizes:?}");
        // The answer to a fake key is as small as the echo of one key.
        assert_eq!(Frame::Chaff.encode().len(), Frame::Data(b"a".to_vec()).encode().len());
    }

    #[test]
    fn a_frame_past_its_bounds_or_with_bad_content_is_refused() {
        let frame = |kind: u8, payload: &[u8]| with_header(kind, payload);
        let mut keys = vec![0u8; INPUT_PAYLOAD];
        keys[0] = 2;
        keys[1] = b'a';
        keys[2] = b'b';
        let mut dirty_keys = keys.clone();
        dirty_keys[10] = 1;
        let mut long_count = vec![0u8; INPUT_PAYLOAD];
        long_count[0] = INPUT_PAYLOAD as u8;
        let resize = |rows: u16, cols: u16| {
            let mut payload = vec![0u8; INPUT_PAYLOAD];
            payload[..2].copy_from_slice(&rows.to_be_bytes());
            payload[2..4].copy_from_slice(&cols.to_be_bytes());
            payload
        };
        assert_eq!(read_all(&frame(KEYS, &keys)).unwrap(), [Frame::Keys(b"ab".to_vec())]);
        for bad in [
            frame(0, b"x"),
            frame(9, b"x"),
            frame(DATA, b""),
            frame(DATA, &vec![1; MAX_DATA + 1]),
            frame(KEYS, &keys[..INPUT_PAYLOAD - 1]),
            frame(KEYS, &[keys.clone(), vec![0]].concat()),
            frame(KEYS, &dirty_keys),
            frame(KEYS, &long_count),
            frame(RESIZE, &resize(0, 80)),
            frame(RESIZE, &resize(24, 0)),
            frame(RESIZE, &resize(MAX_DIMENSION + 1, 80)),
            frame(RESIZE, &[resize(24, 80), vec![0]].concat()),
            frame(RESIZE, &{ let mut payload = resize(24, 80); payload[9] = 1; payload }),
            frame(EXIT, &256i32.to_be_bytes()),
            frame(EXIT, &(-1i32).to_be_bytes()),
            frame(EXIT, &[0, 0, 0]),
            frame(CHAFF, &[1]),
            frame(CHAFF, &[0, 0]),
        ] {
            assert_eq!(read_all(&bad), Err(FrameError::Malformed), "{bad:?}");
        }
        // A frame that stops in the middle.
        assert_eq!(read_all(&[DATA]), Err(FrameError::Truncated));
        assert_eq!(read_all(&[DATA, 0, 5, b'a']), Err(FrameError::Truncated));
        // A huge length is refused before any of it is read.
        assert_eq!(read_all(&[DATA, 0xff, 0xff]), Err(FrameError::Malformed));
    }

    #[test]
    fn long_data_is_split_into_frames_that_fit() {
        let bytes = vec![1u8; MAX_DATA * 2 + 5];
        let frames: Vec<Frame> = data_frames(&bytes).collect();
        assert_eq!(frames.len(), 3);
        let encoded: Vec<u8> = frames.iter().flat_map(Frame::encode).collect();
        let back: Vec<u8> = read_all(&encoded).unwrap().into_iter().flat_map(|frame| match frame {
            Frame::Data(bytes) => bytes,
            _ => panic!(),
        }).collect();
        assert_eq!(back, bytes);
    }

    /// Runs the pacer over `span` on its own clock, with input at the given offsets (ms), and
    /// returns each tick that sent something: its offset and its frames.
    fn run(inputs: &[(u64, &[u8])], span: u64, chaff: Duration) -> Vec<(u64, Vec<Frame>)> {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut pacer = Pacer::new(TICK);
        let mut sent = Vec::new();
        let mut inputs = inputs.iter().peekable();
        for ms in 0..=span {
            while let Some((when, bytes)) = inputs.peek() {
                if *when > ms {
                    break;
                }
                pacer.keys(bytes, at(ms));
                inputs.next();
            }
            let frames = pacer.tick(at(ms), || chaff);
            if !frames.is_empty() {
                sent.push((ms, frames));
            }
        }
        sent
    }

    #[test]
    fn input_leaves_only_on_the_tick_and_fake_keys_follow_for_the_chaff_time() {
        // Keys typed with an uneven rhythm.
        let typed: &[(u64, &[u8])] = &[(3, b"l"), (9, b"s"), (55, b" "), (61, b"-"), (130, b"l"), (131, b"\r")];
        let sent = run(typed, 2000, Duration::from_millis(500));
        let times: Vec<u64> = sent.iter().map(|(ms, _)| *ms).collect();
        // One frame on each tick of a fixed grid from the first key, never between ticks.
        assert!(times.windows(2).all(|pair| pair[1] - pair[0] == 20), "{times:?}");
        assert_eq!(times[0], 23);
        assert!(sent.iter().all(|(_, frames)| frames.len() == 1));
        // Every frame has the same size, and the keys come out whole and in order.
        let frames: Vec<&Frame> = sent.iter().flat_map(|(_, frames)| frames).collect();
        assert!(frames.iter().all(|frame| frame.encode().len() == 3 + INPUT_PAYLOAD));
        let keys: Vec<u8> = frames.iter().flat_map(|frame| match frame {
            Frame::Keys(bytes) => bytes.clone(),
            _ => panic!(),
        }).collect();
        assert_eq!(keys, b"ls -l\r");
        // The last real key left on the tick at 143. Fake keys go on for the chaff time after it, and then stop.
        let last_real = sent.iter().rev().find(|(_, frames)| frames != &[Frame::Keys(Vec::new())]).unwrap().0;
        assert_eq!(last_real, 143);
        let last = *times.last().unwrap();
        assert!(last >= last_real + 480 && last < last_real + 500, "{last}");
        // Nothing after that while all is quiet.
        assert!(times.iter().all(|&ms| ms <= last_real + 500));
    }

    #[test]
    fn the_frames_on_the_wire_do_not_show_when_keys_were_typed() {
        // Two people type the same text with a different rhythm. On the wire both are the same
        // count of ticks, of one size, at one interval: only the start and the length differ.
        let fast: &[(u64, &[u8])] = &[(0, b"a"), (1, b"b"), (2, b"c")];
        let slow: &[(u64, &[u8])] = &[(0, b"a"), (70, b"b"), (150, b"c")];
        let shape = |sent: &[(u64, Vec<Frame>)]| -> Vec<(u64, usize)> {
            sent.windows(2).map(|pair| (pair[1].0 - pair[0].0, pair[1].1.iter().map(|frame| frame.encode().len()).sum())).collect()
        };
        let (fast, slow) = (run(fast, 3000, Duration::from_millis(400)), run(slow, 3000, Duration::from_millis(400)));
        assert!(shape(&fast).iter().all(|&step| step == (20, 3 + INPUT_PAYLOAD)));
        assert!(shape(&slow).iter().all(|&step| step == (20, 3 + INPUT_PAYLOAD)));
    }

    #[test]
    fn a_paste_goes_out_in_full_frames_and_a_resize_takes_its_own() {
        let start = Instant::now();
        let mut pacer = Pacer::new(TICK);
        let paste = vec![b'p'; MAX_KEYS * 3 + 1];
        pacer.keys(&paste, start);
        pacer.resize(40, 120, start);
        assert!(pacer.tick(start, || CHAFF_MIN).is_empty(), "nothing before the tick");
        let frames = pacer.tick(start + TICK, || CHAFF_MIN);
        assert_eq!(frames[0], Frame::Resize { rows: 40, cols: 120 });
        assert_eq!(frames.len(), 5);
        assert!(frames.iter().all(|frame| frame.encode().len() == 3 + INPUT_PAYLOAD));
        // A paste larger than one tick holds waits for the next.
        let mut pacer = Pacer::new(TICK);
        pacer.keys(&vec![b'q'; MAX_KEYS * MAX_FRAMES_PER_TICK + 1], start);
        assert_eq!(pacer.tick(start + TICK, || CHAFF_MIN).len(), MAX_FRAMES_PER_TICK);
        assert_eq!(pacer.tick(start + TICK * 2, || CHAFF_MIN), [Frame::Keys(vec![b'q'])]);
    }

    #[test]
    fn a_late_tick_keeps_the_grid_and_skips_what_it_missed() {
        let start = Instant::now();
        let mut pacer = Pacer::new(TICK);
        pacer.keys(b"a", start);
        assert_eq!(pacer.tick(start + Duration::from_millis(95), || CHAFF_MIN).len(), 1);
        assert_eq!(pacer.due(), Some(start + Duration::from_millis(115)));
        // A quiet pacer has nothing due, and the next key starts a new grid.
        let mut quiet = Pacer::new(TICK);
        assert_eq!(quiet.due(), None);
        assert!(quiet.tick(start + Duration::from_secs(9), || CHAFF_MIN).is_empty());
        quiet.keys(b"", start);
        assert_eq!(quiet.due(), None);
    }

    #[test]
    fn the_chaff_time_stays_within_the_openssh_bounds() {
        for _ in 0..200 {
            let time = chaff_time();
            assert!(time >= CHAFF_MIN && time <= CHAFF_MIN + CHAFF_RANDOM, "{time:?}");
        }
    }
}
