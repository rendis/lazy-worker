//! The frames of the speakers helper (pyannote segmentation, WeSpeaker embeddings, PLDA and VBx: FluidAudio in
//! `src/platform/macos/speakers/helper`, speakrs in `src/platform/linux/speakers/helper`), over the same `write_frame` and
//! `read_frame`. The helper gets the files of its models as descriptors 3 and up, in the order of `MODEL_FILES` or
//! `SPEAKRS_FILES`. Kind `REQUEST` carries
//! `[json length: u32][json of SpeakersRequest][f32 little endian samples]`, as the model helper's requests do; kind
//! `ANSWER` the JSON of `SpeakersAnswer`.
//!
//! The helper hears the meeting channel as one continuous stream and keeps it in its own memory for the session. A
//! `Refresh` diarizes everything heard so far; a `Who` names the speakers of new stretches against the last refresh.

use super::{bad, split_request, write_frame, ANSWER, MAX_SAMPLES, REQUEST};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};

/// The files of the models of FluidAudio, by their path inside the models folder, in the order of their descriptors.
pub const MODEL_FILES: [&str; 21] = [
    "Segmentation.mlmodelc/coremldata.bin",
    "Segmentation.mlmodelc/metadata.json",
    "Segmentation.mlmodelc/model.mil",
    "Segmentation.mlmodelc/weights/weight.bin",
    "Segmentation.mlmodelc/analytics/coremldata.bin",
    "FBank.mlmodelc/coremldata.bin",
    "FBank.mlmodelc/metadata.json",
    "FBank.mlmodelc/model.mil",
    "FBank.mlmodelc/weights/weight.bin",
    "FBank.mlmodelc/analytics/coremldata.bin",
    "Embedding.mlmodelc/coremldata.bin",
    "Embedding.mlmodelc/metadata.json",
    "Embedding.mlmodelc/model.mil",
    "Embedding.mlmodelc/weights/weight.bin",
    "Embedding.mlmodelc/analytics/coremldata.bin",
    "PldaRho.mlmodelc/coremldata.bin",
    "PldaRho.mlmodelc/metadata.json",
    "PldaRho.mlmodelc/model.mil",
    "PldaRho.mlmodelc/weights/weight.bin",
    "PldaRho.mlmodelc/analytics/coremldata.bin",
    "plda-parameters.json",
];
/// The files of the models of speakrs, by the names it opens them with, in the order of their descriptors.
pub const SPEAKRS_FILES: [&str; 9] = [
    "segmentation-3.0.safetensors",
    "wespeaker-multimask-tail.safetensors",
    "wespeaker-voxceleb-resnet34.min_num_samples.txt",
    "plda_mean1.npy",
    "plda_mean2.npy",
    "plda_lda.npy",
    "plda_mu.npy",
    "plda_tr.npy",
    "plda_psi.npy",
];
/// The most speakers an answer may name.
pub const MAX_SPEAKERS: u32 = 64;
/// The most turns a refresh may answer: about one each second of a four-hour meeting.
pub const MAX_TURNS: usize = 16_384;
/// The most stretches one `Who` may ask about.
pub const MAX_SPANS: usize = 512;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum SpeakersRequest {
    /// The next audio of the stream, 16 kHz mono (the samples follow the JSON). The answer is `Kept`.
    Listen,
    /// Diarizes everything heard so far. The answer is `Turns`.
    Refresh,
    /// The speaker of each stretch `[start_ms, end_ms]` of the stream, among those of the last refresh. The answer is
    /// `Speakers`.
    Who { spans: Vec<[u64; 2]> },
    /// The helper ends.
    Quit,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "camelCase")]
pub enum SpeakersAnswer {
    /// The models are loaded. `sandboxed` says that the helper tried to open a network socket and the system refused.
    Ready { sandboxed: bool },
    /// The audio was kept. `heard_ms` is how much the stream holds now.
    #[serde(rename_all = "camelCase")]
    Kept { heard_ms: u64 },
    /// Who spoke when: `[start_ms, end_ms, speaker]`, speakers numbered from 0 for this refresh only.
    Turns { turns: Vec<[u64; 3]> },
    /// For each stretch of a `Who`, its speaker in the last refresh, or none, and how alike the stretch sounds to that
    /// speaker (cosine similarity of raw WeSpeaker embeddings). An older helper sends no `scores`.
    Speakers {
        speakers: Vec<Option<u32>>,
        #[serde(default)]
        scores: Vec<Option<f32>>,
    },
    /// A request failed. `code` is a message key of the webview.
    Failed { code: String },
}

pub fn encode_speakers_request(request: &SpeakersRequest, samples: &[f32]) -> io::Result<Vec<u8>> {
    if samples.len() > MAX_SAMPLES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "chunk too long"));
    }
    if matches!(request, SpeakersRequest::Who { spans } if spans.len() > MAX_SPANS) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "too many spans"));
    }
    let json = serde_json::to_vec(request).map_err(|_| bad("request"))?;
    let mut bytes = Vec::with_capacity(4 + json.len() + samples.len() * 4);
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&json);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    Ok(bytes)
}

/// Parses a request frame and checks its limits.
pub fn read_speakers_request(payload: &[u8]) -> io::Result<(SpeakersRequest, Vec<f32>)> {
    let (request, samples) = split_request(payload)?;
    let ok = match &request {
        SpeakersRequest::Who { spans } => spans.len() <= MAX_SPANS && spans.iter().all(|[start, end]| start < end),
        SpeakersRequest::Listen | SpeakersRequest::Refresh | SpeakersRequest::Quit => true,
    };
    if ok && samples.iter().all(|sample| sample.is_finite()) { Ok((request, samples)) } else { Err(bad("request")) }
}

pub fn write_speakers_request(writer: &mut impl Write, request: &SpeakersRequest, samples: &[f32]) -> io::Result<()> {
    write_frame(writer, REQUEST, &encode_speakers_request(request, samples)?)
}

/// Parses an answer frame and checks its limits.
pub fn read_speakers_answer(payload: &[u8]) -> io::Result<SpeakersAnswer> {
    let answer: SpeakersAnswer = serde_json::from_slice(payload).map_err(|_| bad("answer"))?;
    let ok = match &answer {
        SpeakersAnswer::Turns { turns } => turns.len() <= MAX_TURNS && turns.iter().all(|[start, end, speaker]| start <= end && *speaker < u64::from(MAX_SPEAKERS)),
        SpeakersAnswer::Speakers { speakers, scores } => {
            speakers.len() <= MAX_SPANS && speakers.iter().flatten().all(|speaker| *speaker < MAX_SPEAKERS) && (scores.is_empty() || scores.len() == speakers.len())
        }
        SpeakersAnswer::Failed { code } => code.len() <= 64,
        SpeakersAnswer::Ready { .. } | SpeakersAnswer::Kept { .. } => true,
    };
    if ok { Ok(answer) } else { Err(bad("answer")) }
}

/// Writes an answer: the side of the helper.
pub fn write_speakers_answer(writer: &mut impl Write, answer: &SpeakersAnswer) -> io::Result<()> {
    write_frame(writer, ANSWER, &serde_json::to_vec(answer).map_err(|_| bad("answer"))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read_frame;

    #[test]
    fn a_listen_request_carries_its_audio_after_the_json() {
        let bytes = encode_speakers_request(&SpeakersRequest::Listen, &[0.5, -1.0]).unwrap();
        let length = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        assert_eq!(&bytes[4..4 + length], br#"{"op":"listen"}"#);
        assert_eq!(bytes.len(), 4 + length + 8);
        assert_eq!(read_speakers_request(&bytes).unwrap(), (SpeakersRequest::Listen, vec![0.5, -1.0]));
        assert!(read_speakers_request(&encode_speakers_request(&SpeakersRequest::Listen, &[f32::NAN]).unwrap()).is_err());
        assert!(read_speakers_request(&encode_speakers_request(&SpeakersRequest::Who { spans: vec![[4, 4]] }, &[]).unwrap()).is_err());
        assert!(encode_speakers_request(&SpeakersRequest::Listen, &vec![0.0; MAX_SAMPLES + 1]).is_err());
        assert!(encode_speakers_request(&SpeakersRequest::Who { spans: vec![[0, 1]; MAX_SPANS + 1] }, &[]).is_err());
    }

    #[test]
    fn answers_round_trip_and_are_bounded() {
        let mut frame = Vec::new();
        write_speakers_answer(&mut frame, &SpeakersAnswer::Turns { turns: vec![[0, 1500, 0], [1500, 4000, 1]] }).unwrap();
        let (_, payload) = read_frame(&mut frame.as_slice()).unwrap().unwrap();
        assert_eq!(read_speakers_answer(&payload).unwrap(), SpeakersAnswer::Turns { turns: vec![[0, 1500, 0], [1500, 4000, 1]] });
        assert!(read_speakers_answer(br#"{"answer":"turns","turns":[[10,5,0]]}"#).is_err());
        assert!(read_speakers_answer(br#"{"answer":"speakers","speakers":[0,null,99]}"#).is_err());
        assert_eq!(read_speakers_answer(br#"{"answer":"speakers","speakers":[0,null]}"#).unwrap(), SpeakersAnswer::Speakers { speakers: vec![Some(0), None], scores: Vec::new() });
        assert_eq!(
            read_speakers_answer(br#"{"answer":"speakers","speakers":[0,null],"scores":[0.8,null]}"#).unwrap(),
            SpeakersAnswer::Speakers { speakers: vec![Some(0), None], scores: vec![Some(0.8), None] }
        );
        assert_eq!(read_speakers_answer(br#"{"answer":"kept","heardMs":2000}"#).unwrap(), SpeakersAnswer::Kept { heard_ms: 2000 });
    }
}
