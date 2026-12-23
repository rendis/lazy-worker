//! The face detector of shared screens on a thread of its own. It loads the model (YuNet, in a helper of its own) when the
//! first picture comes, keeps it while pictures come, and lets it go after `IDLE` without one and when the gate drops.

use super::transcriber::{open_faces, Faces};
use crate::platform::meeting_screen::{Event, Message, Picture, ScreenModels};
use meetings_wire::Face;
use std::{
    sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    thread,
    time::{Duration, Instant},
};

const IDLE: Duration = Duration::from_secs(120);
/// After the model fails to load, the next try waits this long, and the pictures in between have no answer.
const RETRY_LOAD: Duration = Duration::from_secs(60);
/// Pictures that wait. One is asked at a time, so a longer queue only means the caller lost count.
const JOBS: usize = 4;

/// Makes the message for the caller from a picture and its faces, or none when the detector could not look.
type Then = Box<dyn FnOnce(Picture, Option<Vec<Face>>) -> Message + Send>;

struct Job {
    picture: Picture,
    then: Then,
}

/// Without a model every picture has no answer.
pub struct FaceGate {
    jobs: Option<SyncSender<Job>>,
    out: SyncSender<Message>,
}

impl FaceGate {
    pub fn new(models: Option<ScreenModels>, out: SyncSender<Message>) -> Self {
        let jobs = models.and_then(|models| {
            let (jobs, queue) = sync_channel(JOBS);
            let out = out.clone();
            thread::Builder::new().name("meeting-vision".into()).spawn(move || run(&models, &queue, &out)).ok().map(|_| jobs)
        });
        Self { jobs, out }
    }

    /// Looks for the faces of a picture. A full queue is no answer. `false` when the caller is gone.
    pub fn look(&self, picture: Picture, then: impl FnOnce(Picture, Option<Vec<Face>>) -> Message + Send + 'static) -> bool {
        let job = Job { picture, then: Box::new(then) };
        let sent = match &self.jobs {
            Some(jobs) => jobs.try_send(job),
            None => Err(TrySendError::Disconnected(job)),
        };
        let Err(TrySendError::Full(job) | TrySendError::Disconnected(job)) = sent else { return true };
        self.out.send((job.then)(job.picture, None)).is_ok()
    }
}

/// The answer to `Command::Screen`.
pub fn scores(picture: Picture, faces: Option<Vec<Face>>) -> Message {
    let scores = faces.map(|faces| faces.iter().map(|face| face.score).collect());
    Message::Event(Event::Faces { frame: picture.frame, scores })
}

fn run(models: &ScreenModels, queue: &Receiver<Job>, out: &SyncSender<Message>) {
    let mut detector: Option<Faces> = None;
    let mut failed: Option<Instant> = None;
    loop {
        let job = match queue.recv_timeout(IDLE) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                detector = None;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if detector.is_none() && failed.is_none_or(|at| at.elapsed() >= RETRY_LOAD) {
            detector = open_faces(&models.faces).ok();
            failed = detector.is_none().then(Instant::now);
        }
        let faces = detector.as_mut().and_then(|detector| scan(detector, &job.picture));
        if faces.is_none() {
            detector = None;
        }
        if out.send((job.then)(job.picture, faces)).is_err() {
            return;
        }
    }
}

fn scan(detector: &mut Faces, picture: &Picture) -> Option<Vec<Face>> {
    detector.scan(picture.width, picture.height, &rgb(picture)?).ok()
}

/// Red, green, blue from a picture of red, green, blue, alpha, when it is inside the limit of the helpers.
fn rgb(picture: &Picture) -> Option<Vec<u8>> {
    let pixels = u64::from(picture.width) * u64::from(picture.height);
    (pixels > 0 && pixels <= meetings_wire::MAX_IMAGE_PIXELS as u64).then(|| picture.rgba.chunks_exact(4).flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect())
}

#[cfg(test)]
mod real_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_inside_the_limit_loses_its_alpha() {
        assert_eq!(rgb(&Picture { frame: 1, width: 1, height: 1, rgba: vec![10, 20, 30, 255] }), Some(vec![10, 20, 30]));
        assert_eq!(rgb(&Picture { frame: 1, width: 2000, height: 2000, rgba: vec![0; 2000 * 2000 * 4] }), None, "over the limit of the helpers");
    }

    #[test]
    fn without_a_model_a_picture_has_no_answer() {
        let (out, messages) = sync_channel(1);
        let gate = FaceGate::new(None, out);
        assert!(gate.look(Picture { frame: 7, width: 1, height: 1, rgba: vec![0; 4] }, scores));
        assert_eq!(messages.recv(), Ok(Message::Event(Event::Faces { frame: 7, scores: None })));
    }
}
