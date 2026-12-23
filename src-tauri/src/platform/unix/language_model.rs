//! The Unix adapter of `LanguageModel`: the search helper (`src/platform/unix/helpers/llm`), a program of its own that runs confined, with no
//! network, and talks in the bounded frames of `meetings-wire` (`llm`, `helper_link`).

use crate::platform::{
    language_model::{Embedding, LanguageModel},
    Code,
};
use super::helper_link::{Link, Program, Protocol};
use meetings_wire::llm::{read_answer, write_request, LlmAnswer, LlmRequest, MAX_EMBED_TEXTS};
use std::{fs::File, sync::Arc, time::Duration};

pub const FAILED: Code = "meetingsEngineFailed";
/// The model loads in a second, more when the disk is cold.
const LOAD_WAIT: Duration = Duration::from_secs(180);
/// A batch of texts to embed takes a second at most. A helper that takes longer is stuck.
const EMBED_WAIT: Duration = Duration::from_secs(120);

pub fn adapter() -> Arc<dyn LanguageModel> {
    Arc::new(Helper)
}

const PROGRAM: Program = Program { name: "meetings-llm", built: option_env!("MEETINGS_LLM_HELPER") };

struct Helper;

impl LanguageModel for Helper {
    fn open_embedding(&self, model: File) -> Result<Box<dyn Embedding>, Code> {
        let protocol = Protocol {
            parse: |payload| read_answer(payload).ok(),
            ready: |answer| if let LlmAnswer::Ready { sandboxed } = answer { Some(*sandboxed) } else { None },
            quit: frame(&LlmRequest::Quit).unwrap_or_default(),
        };
        Ok(Box::new(Session { link: Link::open(&PROGRAM, Some("embed"), &[&model], LOAD_WAIT, protocol)? }))
    }
}

struct Session {
    link: Link<LlmAnswer>,
}

/// One request as the frame that goes down the pipe.
fn frame(request: &LlmRequest) -> Result<Vec<u8>, Code> {
    let mut bytes = Vec::new();
    write_request(&mut bytes, request).map_err(|_| FAILED)?;
    Ok(bytes)
}

impl Embedding for Session {
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, Code> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let mut vectors = Vec::with_capacity(texts.len());
        for chunk in texts.chunks(MAX_EMBED_TEXTS) {
            match self.link.ask(frame(&LlmRequest::Embed { texts: chunk.to_vec() })?, EMBED_WAIT) {
                Some(LlmAnswer::Embedded { dim, vectors: flat }) if flat.len() == dim as usize * chunk.len() => {
                    vectors.extend(flat.chunks(dim as usize).map(<[f32]>::to_vec));
                }
                _ => return Err(FAILED),
            }
        }
        Ok(vectors)
    }
}
