//! The frames of the model helper (`src/platform/macos/llm/helper`), over the same `write_frame` and `read_frame`: it
//! embeds text for the search and reads pictures of shared screens. It gets one model file as descriptor 3
//! (`FIRST_MODEL_FD`). Kind `REQUEST` carries the JSON of `LlmRequest`, kind `ANSWER` the JSON of `LlmAnswer`.

use super::{bad, decode_pixels, encode_pixels, read_frame, write_frame, ANSWER, MAX_FRAME, PIXELS, REQUEST};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

/// The most texts one `Embed` request may carry, the longest of them (bytes), and the widest vector an answer may hold.
pub const MAX_EMBED_TEXTS: usize = 32;
pub const MAX_EMBED_TEXT: usize = 16 * 1024;
pub const MAX_EMBED_DIM: usize = 4096;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum LlmRequest {
    /// Makes one vector for each text, with the model of an embedding session (the helper started for it). A text is
    /// plain text: it is tokenized with special tokens off.
    Embed { texts: Vec<String> },
    /// What a picture of a meeting window shows, asked of a vision helper (the one started for pictures). It travels as a
    /// `PIXELS` frame, never as JSON: `rgb` is `width * height` pixels of three bytes.
    #[serde(skip)]
    Look { width: u32, height: u32, rgb: Vec<u8> },
    /// The helper ends.
    Quit,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "camelCase")]
pub enum LlmAnswer {
    /// The model is loaded. `sandboxed` says that the helper tried to open a network socket and the system refused.
    Ready { sandboxed: bool },
    /// The vectors of an `Embed` request, one after the other: `vectors` holds `dim` numbers for each text, each vector of length 1.
    Embedded { dim: u32, vectors: Vec<f32> },
    /// The answer to a `Look`, already read and checked by the helper. `rect` is `[x, y, width, height]` as fractions
    /// of the picture from its top left, inside `0..=1`, and only for shared content.
    Seen { shared: bool, people: bool, rect: Option<[f32; 4]> },
    /// A request failed. `code` is a message key of the webview.
    Failed { code: String },
}

pub fn write_request(writer: &mut impl Write, request: &LlmRequest) -> io::Result<()> {
    write_frame(writer, REQUEST, &serde_json::to_vec(request).map_err(|_| bad("request"))?)
}

/// Writes a `Look` request: a picture frame.
pub fn write_look(writer: &mut impl Write, width: u32, height: u32, rgb: &[u8]) -> io::Result<()> {
    write_frame(writer, PIXELS, &encode_pixels(width, height, rgb)?)
}

pub fn write_answer(writer: &mut impl Write, answer: &LlmAnswer) -> io::Result<()> {
    write_frame(writer, ANSWER, &serde_json::to_vec(answer).map_err(|_| bad("answer"))?)
}

/// Reads one request. `Ok(None)` at the end of the input. Anything that is not a well formed request is an error.
pub fn read_request(reader: &mut impl Read) -> io::Result<Option<LlmRequest>> {
    let Some((kind, payload)) = read_frame(reader)? else { return Ok(None) };
    if kind == PIXELS {
        let (width, height, rgb) = decode_pixels(&payload)?;
        return Ok(Some(LlmRequest::Look { width, height, rgb: rgb.to_vec() }));
    }
    if kind != REQUEST {
        return Err(bad("request"));
    }
    let request: LlmRequest = serde_json::from_slice(&payload).map_err(|_| bad("request"))?;
    if let LlmRequest::Embed { texts } = &request {
        let size: usize = texts.iter().map(String::len).sum();
        if texts.is_empty() || texts.len() > MAX_EMBED_TEXTS || size > MAX_FRAME || texts.iter().any(|text| text.len() > MAX_EMBED_TEXT) {
            return Err(bad("request"));
        }
    }
    Ok(Some(request))
}

/// Parses an answer frame and checks its limits.
pub fn read_answer(payload: &[u8]) -> io::Result<LlmAnswer> {
    let answer: LlmAnswer = serde_json::from_slice(payload).map_err(|_| bad("answer"))?;
    if let LlmAnswer::Embedded { dim, vectors } = &answer {
        let dim = *dim as usize;
        if dim == 0 || dim > MAX_EMBED_DIM || vectors.is_empty() || vectors.len() > dim * MAX_EMBED_TEXTS || vectors.len() % dim != 0 {
            return Err(bad("answer"));
        }
    }
    if let LlmAnswer::Seen { rect: Some(rect), .. } = &answer {
        let [x, y, w, h] = *rect;
        if !rect.iter().all(|n| n.is_finite()) || x < 0.0 || y < 0.0 || w <= 0.0 || h <= 0.0 || x + w > 1.0001 || y + h > 1.0001 {
            return Err(bad("answer"));
        }
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_round_trips_and_a_frame_of_another_kind_is_refused() {
        let request = LlmRequest::Embed { texts: vec!["<|turn>x".into()] };
        let mut bytes = Vec::new();
        write_request(&mut bytes, &request).unwrap();
        assert_eq!(read_request(&mut bytes.as_slice()).unwrap(), Some(request));
        assert_eq!(read_request(&mut [].as_slice()).unwrap(), None);
        let mut wrong_kind = Vec::new();
        write_frame(&mut wrong_kind, ANSWER, b"{}").unwrap();
        assert!(read_request(&mut wrong_kind.as_slice()).is_err());
    }

    #[test]
    fn an_embed_request_and_its_answer_are_bounded() {
        let ask = |texts: Vec<String>| {
            let mut bytes = Vec::new();
            write_request(&mut bytes, &LlmRequest::Embed { texts }).unwrap();
            read_request(&mut bytes.as_slice())
        };
        assert!(ask(vec!["hola".into()]).is_ok());
        assert!(ask(vec![]).is_err());
        assert!(ask(vec!["x".into(); MAX_EMBED_TEXTS + 1]).is_err());
        assert!(ask(vec!["x".repeat(MAX_EMBED_TEXT + 1)]).is_err());
        let answer = |dim: u32, count: usize| read_answer(&serde_json::to_vec(&LlmAnswer::Embedded { dim, vectors: vec![0.5; count] }).unwrap());
        assert!(answer(4, 8).is_ok());
        assert!(answer(0, 8).is_err());
        assert!(answer(4, 7).is_err(), "not a whole number of vectors");
        assert!(answer(4, 0).is_err());
        assert!(answer(4, 4 * MAX_EMBED_TEXTS + 4).is_err());
        assert!(answer(MAX_EMBED_DIM as u32 + 1, MAX_EMBED_DIM + 1).is_err());
    }

    #[test]
    fn a_look_travels_as_a_picture_and_its_answer_stays_inside_the_picture() {
        let mut bytes = Vec::new();
        write_look(&mut bytes, 2, 1, &[1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(read_request(&mut bytes.as_slice()).unwrap(), Some(LlmRequest::Look { width: 2, height: 1, rgb: vec![1, 2, 3, 4, 5, 6] }));
        assert!(write_look(&mut Vec::new(), 2, 1, &[1]).is_err());
        let seen = |rect| read_answer(&serde_json::to_vec(&LlmAnswer::Seen { shared: true, people: false, rect }).unwrap());
        assert!(seen(Some([0.1, 0.2, 0.5, 0.5])).is_ok());
        assert!(seen(None).is_ok());
        assert!(seen(Some([0.6, 0.2, 0.5, 0.5])).is_err());
        assert!(seen(Some([0.1, 0.2, 0.0, 0.5])).is_err());
        assert!(seen(Some([-0.1, 0.2, 0.5, 0.5])).is_err());
    }

    #[test]
    fn a_failure_reads_back() {
        let ok = serde_json::to_vec(&LlmAnswer::Failed { code: "x".into() }).unwrap();
        assert!(read_answer(&ok).is_ok());
    }
}
