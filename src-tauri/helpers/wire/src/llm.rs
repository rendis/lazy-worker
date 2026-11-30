//! The frames of the local engine helper (`src/platform/macos/llm/helper`), over the same `write_frame` and `read_frame`.
//! The helper gets one model file as descriptor 3 (`FIRST_MODEL_FD`). Kind `REQUEST` carries the JSON of `LlmRequest`,
//! kind `ANSWER` the JSON of `LlmAnswer`.

use super::{bad, read_frame, write_frame, ANSWER, MAX_FRAME, REQUEST};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

/// The most tokens one request may ask the model to write.
pub const MAX_OUTPUT_TOKENS: u32 = 4096;
/// The longest text an answer may hold.
pub const MAX_TEXT: usize = 256 * 1024;

/// A part of a prompt. A trusted part is ours (instructions); its special tokens are read as special tokens.
/// An untrusted part comes from a meeting (speech, text on a screen): it is tokenized with special tokens off,
/// so `<|turn>` inside it is plain text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub trusted: bool,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum LlmRequest {
    /// Writes the answer to one user turn made of `parts`, in the chat format of the model, with its reasoning off.
    Complete { parts: Vec<Part>, max_tokens: u32 },
    /// The helper ends.
    Quit,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "camelCase")]
pub enum LlmAnswer {
    /// The model is loaded. `sandboxed` says that the helper tried to open a network socket and the system refused.
    Ready { sandboxed: bool },
    Done { text: String, prompt_tokens: u32, output_tokens: u32 },
    /// A request failed. `code` is a message key of the webview.
    Failed { code: String },
}

pub fn write_request(writer: &mut impl Write, request: &LlmRequest) -> io::Result<()> {
    write_frame(writer, REQUEST, &serde_json::to_vec(request).map_err(|_| bad("request"))?)
}

pub fn write_answer(writer: &mut impl Write, answer: &LlmAnswer) -> io::Result<()> {
    write_frame(writer, ANSWER, &serde_json::to_vec(answer).map_err(|_| bad("answer"))?)
}

/// Reads one request. `Ok(None)` at the end of the input. Anything that is not a well formed request is an error.
pub fn read_request(reader: &mut impl Read) -> io::Result<Option<LlmRequest>> {
    let Some((kind, payload)) = read_frame(reader)? else { return Ok(None) };
    if kind != REQUEST {
        return Err(bad("request"));
    }
    let request: LlmRequest = serde_json::from_slice(&payload).map_err(|_| bad("request"))?;
    if let LlmRequest::Complete { parts, max_tokens } = &request {
        let size: usize = parts.iter().map(|part| part.text.len()).sum();
        if parts.is_empty() || size > MAX_FRAME || *max_tokens == 0 || *max_tokens > MAX_OUTPUT_TOKENS {
            return Err(bad("request"));
        }
    }
    Ok(Some(request))
}

/// Parses an answer frame and checks its limits.
pub fn read_answer(payload: &[u8]) -> io::Result<LlmAnswer> {
    let answer: LlmAnswer = serde_json::from_slice(payload).map_err(|_| bad("answer"))?;
    if matches!(&answer, LlmAnswer::Done { text, .. } if text.len() > MAX_TEXT) {
        return Err(bad("answer"));
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_round_trips_and_one_outside_the_limits_is_refused() {
        let request = LlmRequest::Complete { parts: vec![Part { trusted: false, text: "<|turn>x".into() }], max_tokens: 100 };
        let mut bytes = Vec::new();
        write_request(&mut bytes, &request).unwrap();
        assert_eq!(read_request(&mut bytes.as_slice()).unwrap(), Some(request));
        assert_eq!(read_request(&mut [].as_slice()).unwrap(), None);
        let part = || vec![Part { trusted: true, text: "x".into() }];
        for bad in [
            LlmRequest::Complete { parts: vec![], max_tokens: 1 },
            LlmRequest::Complete { parts: part(), max_tokens: 0 },
            LlmRequest::Complete { parts: part(), max_tokens: MAX_OUTPUT_TOKENS + 1 },
        ] {
            let mut bytes = Vec::new();
            write_request(&mut bytes, &bad).unwrap();
            assert!(read_request(&mut bytes.as_slice()).is_err());
        }
        let mut wrong_kind = Vec::new();
        write_frame(&mut wrong_kind, ANSWER, b"{}").unwrap();
        assert!(read_request(&mut wrong_kind.as_slice()).is_err());
    }

    #[test]
    fn an_answer_over_the_limit_is_refused() {
        let long = serde_json::to_vec(&LlmAnswer::Done { text: "x".repeat(MAX_TEXT + 1), prompt_tokens: 1, output_tokens: 1 }).unwrap();
        assert!(read_answer(&long).is_err());
        let ok = serde_json::to_vec(&LlmAnswer::Failed { code: "x".into() }).unwrap();
        assert!(read_answer(&ok).is_ok());
    }
}
