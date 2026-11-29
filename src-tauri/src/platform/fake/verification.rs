use crate::platform::{self, Code};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Mutex,
};

/// A verification whose answer the test sets. It says yes by default and counts the prompts.
pub struct Verification {
    pub answer: Mutex<Result<(), Code>>,
    pub asked: AtomicUsize,
}

impl Default for Verification {
    fn default() -> Self {
        Self { answer: Mutex::new(Ok(())), asked: AtomicUsize::new(0) }
    }
}

impl platform::UserVerification for Verification {
    fn verify(&self, _reason: &str) -> Result<(), Code> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        *self.answer.lock().unwrap()
    }
}
