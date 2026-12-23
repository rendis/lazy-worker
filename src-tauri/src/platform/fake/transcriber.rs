use crate::platform::{
    transcriber::{Heard, Language, Listening, ModelFiles, SpeechFiles, Transcriber as Intent, Tuning, Voice},
    Code,
};
use std::{sync::{Arc, Mutex}, time::Duration};

type Answer = dyn Fn(&[f32], Language, bool) -> Heard + Send + Sync;

/// A transcriber that answers from a function of the chunk, and keeps what it was asked.
pub struct Transcriber {
    answer: Arc<Answer>,
    /// The length in samples, the language and the `voices` flag of every chunk, in order.
    pub heard: Arc<Mutex<Vec<(usize, Language, bool)>>>,
    /// The length in samples of every provisional reading, in order. They never reach `heard`.
    pub glimpsed: Arc<Mutex<Vec<usize>>>,
    /// The prompt of every chunk and every provisional reading, in order.
    pub prompts: Arc<Mutex<Vec<String>>>,
    /// The length in samples of every audio that was asked to enroll a voice.
    pub enrolled: Arc<Mutex<Vec<usize>>>,
    /// The speech model of every session that was opened (`whisper`, `parakeet` or `cohere`), in order.
    pub opened: Arc<Mutex<Vec<&'static str>>>,
    /// The speech model and the length in samples of every chunk, in order: which session heard what.
    pub heard_by: Arc<Mutex<Vec<(&'static str, usize)>>>,
    /// The tuning that each session was given, in order.
    pub tuned: Arc<Mutex<Vec<Tuning>>>,
    /// How long opening a session takes, as loading a model does.
    pub open_delay: Arc<Mutex<Duration>>,
    /// While true, every final reading fails, as a helper that crashed does.
    pub failing: Arc<std::sync::atomic::AtomicBool>,
}

impl Default for Transcriber {
    fn default() -> Self {
        Self::answering(|_, _, _| Heard::default())
    }
}

impl Transcriber {
    pub fn answering(answer: impl Fn(&[f32], Language, bool) -> Heard + Send + Sync + 'static) -> Self {
        Self { answer: Arc::new(answer), heard: Arc::default(), glimpsed: Arc::default(), prompts: Arc::default(), enrolled: Arc::default(), opened: Arc::default(), heard_by: Arc::default(), tuned: Arc::default(), open_delay: Arc::default(), failing: Arc::default() }
    }
}

impl Intent for Transcriber {
    fn open(&self, files: ModelFiles) -> Result<Box<dyn Listening>, Code> {
        std::thread::sleep(*self.open_delay.lock().unwrap());
        let model = match files.speech {
            SpeechFiles::Whisper(_) => "whisper",
            SpeechFiles::Parakeet { .. } => "parakeet",
            SpeechFiles::CohereNano { .. } => "cohere",
        };
        self.opened.lock().unwrap().push(model);
        Ok(Box::new(Session {
            answer: self.answer.clone(),
            heard: self.heard.clone(),
            glimpsed: self.glimpsed.clone(),
            prompts: self.prompts.clone(),
            enrolled: self.enrolled.clone(),
            model,
            heard_by: self.heard_by.clone(),
            tuned: self.tuned.clone(),
            failing: self.failing.clone(),
        }))
    }
}

struct Session {
    answer: Arc<Answer>,
    heard: Arc<Mutex<Vec<(usize, Language, bool)>>>,
    glimpsed: Arc<Mutex<Vec<usize>>>,
    prompts: Arc<Mutex<Vec<String>>>,
    enrolled: Arc<Mutex<Vec<usize>>>,
    model: &'static str,
    heard_by: Arc<Mutex<Vec<(&'static str, usize)>>>,
    tuned: Arc<Mutex<Vec<Tuning>>>,
    failing: Arc<std::sync::atomic::AtomicBool>,
}

impl Listening for Session {
    fn hear(&mut self, samples: &[f32], language: Language, voices: bool, prompt: &str) -> Result<Heard, Code> {
        if self.failing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("meetingsTranscribeFailed");
        }
        self.prompts.lock().unwrap().push(prompt.to_owned());
        self.heard.lock().unwrap().push((samples.len(), language, voices));
        self.heard_by.lock().unwrap().push((self.model, samples.len()));
        Ok((self.answer)(samples, language, voices))
    }

    /// The words of what the answer function says of the audio, marked with a trailing "…" so a test can tell a
    /// provisional text from a final one. No record in `heard`.
    fn hear_now(&mut self, samples: &[f32], language: Language, prompt: &str) -> Result<String, Code> {
        self.prompts.lock().unwrap().push(prompt.to_owned());
        self.glimpsed.lock().unwrap().push(samples.len());
        let heard = (self.answer)(samples, language, false);
        let words = heard.phrases.iter().map(|phrase| phrase.text.as_str()).collect::<Vec<_>>().join(" ");
        Ok(if words.is_empty() { words } else { format!("{words}…") })
    }

    fn tune(&mut self, tuning: Tuning) {
        self.tuned.lock().unwrap().push(tuning);
    }

    /// The first voice that the answer function finds in the audio, as the measure of the person who enrolls.
    fn enroll(&mut self, samples: &[f32]) -> Result<Voice, Code> {
        self.enrolled.lock().unwrap().push(samples.len());
        (self.answer)(samples, Language::Auto, true).voices.into_iter().next().ok_or("meetingsTranscribeFailed")
    }
}
