//! The link between the app and one of its model helpers: the helper's standard input and output, with the limits that
//! keep a stuck helper from stalling the app.
//!
//! A request can be 1.9 MB and a pipe holds 64 KiB, so writing it waits until the helper reads. A helper that hung
//! (a stalled GPU, a stopped process) never reads, and a write on the calling thread would never return. So a thread of
//! its own writes the frames, and the caller waits for the answer for a limited time. When the time passes, or the
//! writer is still busy with the last request, the helper is killed: the blocked write ends with a broken pipe and the
//! session is spent. The caller opens a new one.

use meetings_wire::{read_frame, ANSWER};
use std::{
    io::{BufReader, Write},
    process::{Child, ChildStdin},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// How long a helper gets to end after its quit frame before it is killed.
const END_WAIT: Duration = Duration::from_secs(2);

pub struct Link<A> {
    /// Frames, already encoded, for the writer thread. None once the link ends.
    requests: Option<mpsc::SyncSender<Vec<u8>>>,
    answers: mpsc::Receiver<A>,
    child: Child,
    spent: bool,
}

impl<A: Send + 'static> Link<A> {
    /// Takes the pipes of `child` (started with both piped). `parse` reads the payload of an answer frame, and an answer that
    /// does not parse ends the link.
    pub fn new(mut child: Child, parse: fn(&[u8]) -> Option<A>) -> Result<Self, Child> {
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else { return Err(child) };
        let (requests, queued) = mpsc::sync_channel::<Vec<u8>>(1);
        thread::spawn(move || {
            let mut pipe: ChildStdin = stdin;
            // The end of the queue (the link ends) closes the pipe, which is how the helper learns to end.
            while let Ok(frame) = queued.recv() {
                if pipe.write_all(&frame).and_then(|()| pipe.flush()).is_err() {
                    return;
                }
            }
        });
        let (sender, answers) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some((kind, payload))) = read_frame(&mut reader) {
                let Some(answer) = (kind == ANSWER).then(|| parse(&payload)).flatten() else { return };
                if sender.send(answer).is_err() {
                    return;
                }
            }
        });
        Ok(Self { requests: Some(requests), answers, child, spent: false })
    }

    /// The first answer of a helper that loads its models, which takes `wait` at most. A helper that is silent is killed.
    pub fn first(&mut self, wait: Duration) -> Option<A> {
        match self.answers.recv_timeout(wait) {
            Ok(answer) => Some(answer),
            Err(_) => {
                self.kill();
                None
            }
        }
    }

    /// Sends one request frame and waits `wait` for its answer. None when the helper does not answer in time, ends, or
    /// still holds the last request: the helper is then killed and the link is spent.
    pub fn ask(&mut self, frame: Vec<u8>, wait: Duration) -> Option<A> {
        if self.spent {
            return None;
        }
        // A writer that still holds the last frame means the helper stopped reading it.
        if self.requests.as_ref()?.try_send(frame).is_err() {
            self.kill();
            return None;
        }
        match self.answers.recv_timeout(wait) {
            Ok(answer) => Some(answer),
            Err(_) => {
                self.kill();
                None
            }
        }
    }

    fn kill(&mut self) {
        self.spent = true;
        self.requests = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Asks the helper to end with `quit`, and kills it when it does not end in time. Its models and audio go with it.
    pub fn stop(&mut self, quit: Vec<u8>) {
        if self.spent {
            return;
        }
        if let Some(requests) = self.requests.take() {
            let _ = requests.try_send(quit);
            // Dropping the queue ends the writer thread once it has written the quit frame.
        }
        let started = Instant::now();
        while started.elapsed() < END_WAIT {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                self.spent = true;
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        self.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meetings_wire::write_frame;
    use std::process::Stdio;

    fn start(program: &str, args: &[&str]) -> Link<Vec<u8>> {
        let mut command = crate::spawn::command(program);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        Link::new(command.spawn().unwrap(), |payload| Some(payload.to_vec())).unwrap_or_else(|_| panic!("no pipes"))
    }

    fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, kind, payload).unwrap();
        bytes
    }

    #[test]
    fn a_helper_that_answers_gets_its_answer_and_ends_when_asked() {
        // `cat` gives each frame back, so a frame of the answer kind is its own answer.
        let mut link = start("/bin/cat", &[]);
        assert_eq!(link.ask(frame(ANSWER, b"one"), Duration::from_secs(5)), Some(b"one".to_vec()));
        assert_eq!(link.ask(frame(ANSWER, b"two"), Duration::from_secs(5)), Some(b"two".to_vec()));
        link.stop(frame(1, b"quit"));
        assert!(link.spent, "it ended");
    }

    #[test]
    fn a_helper_that_never_reads_cannot_block_the_caller() {
        // `sleep` never reads its input: a request of 2 MB fills the pipe and the write waits for ever.
        let mut link = start("/bin/sleep", &["600"]);
        let started = Instant::now();
        assert_eq!(link.ask(frame(1, &vec![0u8; 2 << 20]), Duration::from_millis(400)), None);
        assert!(started.elapsed() < Duration::from_secs(5), "the call returned after its wait: {:?}", started.elapsed());
        assert!(matches!(link.child.try_wait(), Ok(Some(_))), "the helper was killed");
        // The link is spent: a next request fails at once, and stopping it is harmless.
        let started = Instant::now();
        assert_eq!(link.ask(frame(1, b"x"), Duration::from_secs(60)), None);
        assert!(started.elapsed() < Duration::from_secs(1));
        link.stop(frame(1, b"quit"));
    }

    #[test]
    fn a_second_request_while_the_writer_is_stuck_kills_the_helper_at_once() {
        let mut link = start("/bin/sleep", &["600"]);
        // Fills the pipe and the queue without waiting for an answer.
        let requests = link.requests.clone().unwrap();
        requests.send(vec![0u8; 2 << 20]).unwrap();
        requests.send(vec![0u8; 1024]).unwrap();
        let started = Instant::now();
        assert_eq!(link.ask(frame(1, b"x"), Duration::from_secs(60)), None);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(link.spent);
    }

    #[test]
    fn a_helper_that_is_silent_at_the_start_is_killed() {
        let mut link = start("/bin/sleep", &["600"]);
        assert_eq!(link.first(Duration::from_millis(200)), None);
        assert!(matches!(link.child.try_wait(), Ok(Some(_))));
    }
}
