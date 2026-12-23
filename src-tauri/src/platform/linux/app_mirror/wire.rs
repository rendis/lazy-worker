//! The wire of a mirror, the same on every system (`native/mirror/Wire.swift`): `[kind u8][length u32 BE][payload]` over
//! the standard input and output of the program. The other end is another device, so every length read is bounded.

use std::{
    fs::File,
    io::{self, Read, Write},
    os::fd::AsFd,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

/// What a frame carries. A kind that a later version added is dropped, so two versions still work together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Format = 1,
    Frame = 2,
    Geometry = 3,
    Info = 4,
    Pulse = 5,
    Moved = 6,
    Front = 7,
    Level = 8,
    Badge = 9,
    Input = 10,
    State = 11,
    Reason = 12,
    CloseAfter = 13,
}

const KINDS: [Kind; 13] = [
    Kind::Format,
    Kind::Frame,
    Kind::Geometry,
    Kind::Info,
    Kind::Pulse,
    Kind::Moved,
    Kind::Front,
    Kind::Level,
    Kind::Badge,
    Kind::Input,
    Kind::State,
    Kind::Reason,
    Kind::CloseAfter,
];

/// The most that one frame may carry. A picture of a whole screen is far below it.
pub const MAX_FRAME: usize = 8 << 20;
/// A radio with nothing to send sleeps, and the next packet waits for it, so each end sends one this often.
pub const PULSE: Duration = Duration::from_millis(8);

/// The next frame, or nothing when the other end left between two of them.
fn read(source: &mut impl Read) -> io::Result<Option<(u8, Vec<u8>)>> {
    let mut head = [0; 5];
    if source.read(&mut head[..1])? == 0 {
        return Ok(None);
    }
    source.read_exact(&mut head[1..])?;
    let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if length > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "a frame over the bound"));
    }
    let mut body = vec![0; length];
    source.read_exact(&mut body)?;
    Ok(Some((head[0], body)))
}

/// Reads every frame of standard input on this thread, until it ends.
pub fn listen(mut take: impl FnMut(Kind, Vec<u8>)) {
    let mut source = io::BufReader::with_capacity(1 << 16, io::stdin().lock());
    loop {
        match read(&mut source) {
            Ok(Some((kind, body))) => {
                if let Some(kind) = KINDS.into_iter().find(|known| *known as u8 == kind) {
                    take(kind, body);
                }
            }
            Ok(None) => return,
            Err(error) => return eprintln!("mirror: the input ended: {error}"),
        }
    }
}

/// The way out. Frames wait on a thread of their own, so nobody waits for a slow connection.
#[derive(Clone)]
pub struct Wire {
    queue: Sender<Vec<u8>>,
    waiting: Arc<AtomicUsize>,
}

impl Wire {
    /// Takes standard output for the frames alone: what a library or an app that this program opens prints goes nowhere.
    pub fn open() -> io::Result<Self> {
        let out = File::from(io::stdout().as_fd().try_clone_to_owned()?);
        let nowhere = File::options().write(true).open("/dev/null")?;
        // SAFETY: both are open descriptors, and the frames go to the copy made above.
        if unsafe { libc::dup2(std::os::fd::AsRawFd::as_raw_fd(&nowhere), libc::STDOUT_FILENO) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self::over(out))
    }

    fn over(mut out: impl Write + Send + 'static) -> Self {
        let (queue, frames): (Sender<Vec<u8>>, Receiver<Vec<u8>>) = mpsc::channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let left = waiting.clone();
        thread::spawn(move || {
            for frame in frames {
                // A closed pipe is the end of the mirror, which the input says too.
                let written = out.write_all(&frame);
                left.fetch_sub(frame.len(), Ordering::Relaxed);
                if written.is_err() {
                    return;
                }
            }
        });
        Self { queue, waiting }
    }

    /// Answers whether it goes: one over the bound does not.
    pub fn send(&self, kind: Kind, payload: &[u8]) -> bool {
        if payload.len() > MAX_FRAME {
            return false;
        }
        let mut frame = Vec::with_capacity(5 + payload.len());
        frame.push(kind as u8);
        frame.extend((payload.len() as u32).to_be_bytes());
        frame.extend(payload);
        self.waiting.fetch_add(frame.len(), Ordering::Relaxed);
        self.queue.send(frame).is_ok()
    }

    pub fn json(&self, kind: Kind, message: &serde_json::Value) {
        self.send(kind, message.to_string().as_bytes());
    }

    /// The bytes that wait: more than a moment's worth means that the other end is slower than the picture.
    pub fn waiting(&self) -> usize {
        self.waiting.load(Ordering::Relaxed)
    }

    /// Waits until everything went, or for `limit`: an end that stopped reading keeps nobody here.
    pub fn flush(&self, limit: Duration) {
        let until = Instant::now() + limit;
        while self.waiting() > 0 && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_read_back_and_its_length_is_bounded() {
        let mut bytes: &[u8] = &[10, 0, 0, 0, 2, b'h', b'i', 7, 0, 0, 0, 0];
        assert_eq!(read(&mut bytes).unwrap(), Some((10, b"hi".to_vec())));
        assert_eq!(read(&mut bytes).unwrap(), Some((7, Vec::new())), "one with nothing in it is whole");
        assert_eq!(read(&mut bytes).unwrap(), None);
        assert!(read(&mut &[2, 0xff, 0, 0, 0][..]).is_err(), "over the bound");
        assert!(read(&mut &[2, 0, 0, 0, 9, 1][..]).is_err(), "it ended inside");
    }

    #[test]
    fn what_waits_is_counted_until_it_is_written() {
        let (reader, writer) = io::pipe().unwrap();
        let wire = Wire::over(writer);
        assert!(wire.send(Kind::Badge, b"3"));
        assert!(!wire.send(Kind::Frame, &vec![0; MAX_FRAME + 1]));
        wire.flush(Duration::from_secs(5));
        assert_eq!(wire.waiting(), 0);
        let mut reader = reader;
        assert_eq!(read(&mut reader).unwrap(), Some((Kind::Badge as u8, b"3".to_vec())));
    }
}
