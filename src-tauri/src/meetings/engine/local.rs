//! The local engine: Gemma 4 E4B on this device, through `platform::LanguageModel` (a sandboxed helper with no network).
//! Its reasoning is off (the helper uses the model's raw chat format with no thought channel). The model is 8 GB, so the
//! session is opened when work comes and closed after `IDLE` with none.

use super::{Prompt, Tokens, Writer, LOCAL_BUDGET, NO_LOCAL_MODEL, TOO_LONG};
use crate::{
    meetings::models::ModelStore,
    platform::{Code, LanguageModel, Writing},
};
use std::{
    sync::{Arc, Mutex, Weak},
    thread,
    time::{Duration, Instant},
};

/// How long the model stays loaded with no work. A running summary comes every few minutes, so this keeps it loaded
/// between two passes of live formatting and frees the memory between summaries.
const IDLE: Duration = Duration::from_secs(180);
const WATCH: Duration = Duration::from_secs(15);

pub struct Local {
    model: Arc<dyn LanguageModel>,
    store: Arc<ModelStore>,
    session: Mutex<Option<(Box<dyn Writing>, Instant)>>,
}

impl Local {
    pub fn new(model: Arc<dyn LanguageModel>, store: Arc<ModelStore>) -> Arc<Self> {
        let local = Arc::new(Self { model, store, session: Mutex::new(None) });
        let weak: Weak<Self> = Arc::downgrade(&local);
        thread::Builder::new()
            .name("meetings-local-idle".into())
            .spawn(move || {
                while let Some(local) = weak.upgrade() {
                    local.close_if_idle();
                    drop(local);
                    thread::sleep(WATCH);
                }
            })
            .ok();
        local
    }

    fn close_if_idle(&self) {
        let mut session = self.session.lock().unwrap();
        if session.as_ref().is_some_and(|(_, used)| used.elapsed() >= IDLE) {
            *session = None;
        }
    }
}

impl Writer for Arc<Local> {
    fn counted(&self, prompt: &Prompt) -> Result<(String, Tokens), Code> {
        let mut session = self.session.lock().unwrap();
        if session.is_none() {
            let file = self.store.open_local().map_err(|code| if code == crate::meetings::models::MISSING { NO_LOCAL_MODEL } else { code })?;
            *session = Some((self.model.open(file)?, Instant::now()));
        }
        let (writing, used) = session.as_mut().expect("the session was opened above");
        let result = writing.complete(&prompt.local_parts(), prompt.max_tokens);
        *used = Instant::now();
        match result {
            Ok(done) => Ok((done.text, Tokens::of(u64::from(done.prompt_tokens), u64::from(done.output_tokens), 0))),
            Err(code) => {
                // A helper that failed may be gone or stuck: the next call starts a new one.
                *session = None;
                Err(if code == TOO_LONG { TOO_LONG } else { code })
            }
        }
    }

    fn budget(&self) -> usize {
        LOCAL_BUDGET
    }
}
