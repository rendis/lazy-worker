//! What the app and a model helper (`src/platform/unix/helpers/models`) say to each other. Both sides link this crate, so the
//! bytes cannot drift apart. Later helpers (the local engine of S5) reuse the frames.
//!
//! The helper has no network, no socket and no file name it may open. It reads requests from its standard input and
//! writes answers to its standard output, and the model files arrive as open descriptors (`FIRST_MODEL_FD` and up).
//!
//! A frame is `[kind: u8][length: u32 little endian][payload]`, at most `MAX_FRAME` bytes. The length is checked
//! before anything is allocated, so a broken peer cannot make either side take memory.
//! - Kind `REQUEST`, to the helper: `[json length: u32][json of Request][f32 little endian samples]`.
//! - Kind `ANSWER`, from the helper: the JSON of `Answer`, or a zero byte and two equal tracks of little-endian f32.
//!
//! A frame of another kind, or one that does not parse, ends the session: the stream cannot be trusted past it.

use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

pub mod language;
pub mod llm;
pub mod speakers;

pub const SAMPLE_RATE: u32 = 16_000;
/// The longest chunk of audio a request may hold.
pub const MAX_CHUNK_SECONDS: usize = 30;
pub const MAX_SAMPLES: usize = MAX_CHUNK_SECONDS * SAMPLE_RATE as usize;
/// The end pass uses at least 300 ms to measure a voice or separate a pair.
const MIN_PAIR_SAMPLES: usize = SAMPLE_RATE as usize * 3 / 10;
/// 30 s of `f32` is 1.9 MB. Both separated tracks fit in one answer.
pub const MAX_FRAME: usize = 4 << 20;
/// The most phrases and voices one answer may hold.
pub const MAX_PHRASES: usize = 512;
/// The most words one phrase may hold. 30 s of the fastest speech is a few hundred.
pub const MAX_WORDS: usize = 1024;
pub const MAX_VOICES: usize = 16;
/// The most face scores one answer may hold.
pub const MAX_FACES: usize = 256;
/// The size of a speaker embedding. The helper checks the model against it.
pub const MAX_EMBEDDING: usize = 1024;

pub const REQUEST: u8 = 1;
pub const ANSWER: u8 = 2;
/// Kind of a request that carries a picture (`encode_pixels`): the face detector of the model helper.
pub const PIXELS: u8 = 3;
/// The most pixels a picture of a request may hold. Three bytes each, so it fits one frame.
pub const MAX_IMAGE_PIXELS: usize = 1_300_000;

/// Cohere Transcribe, segmentation, speaker embedding, voice activity and the language detector.
pub const FIRST_MODEL_FD: i32 = 3;
pub const MODEL_FILES: usize = 5;
pub const SPEECH_MODE: &str = "speech";
/// The final pass appends Conv-TasNet after the speech and voice models.
pub const SEPARATOR_MODE: &str = "speech-with-separator";
/// The languages that Cohere Transcribe 2.0 writes.
pub const LANGUAGES: [&str; 14] = ["ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh"];

/// The languages that a meeting may be in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    /// Spanish and English. The meeting keeps the one it started in until the other wins clearly (`language::Guard`).
    #[default]
    Auto,
    Es,
    En,
    /// Two languages that the user chose.
    Pair(language::Code, language::Code),
}

impl Language {
    /// The speech model writes every requested language, including both sides of a pair.
    pub fn supported(self) -> bool {
        match self {
            Self::Auto | Self::Es | Self::En => true,
            Self::Pair(a, b) => [a, b].iter().all(|code| std::str::from_utf8(code).is_ok_and(|code| LANGUAGES.contains(&code))),
        }
    }

    /// The codes of the allowed languages.
    pub fn allowed(self) -> Vec<String> {
        let codes = match self {
            Self::Auto => vec!["es".to_owned(), "en".to_owned()],
            Self::Es => vec!["es".to_owned()],
            Self::En => vec!["en".to_owned()],
            Self::Pair(a, b) => vec![language::code_str(&a).to_owned(), language::code_str(&b).to_owned()],
        };
        let mut unique: Vec<String> = Vec::new();
        for code in codes {
            if !unique.contains(&code) {
                unique.push(code);
            }
        }
        unique
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Request {
    /// Writes down one chunk of 16 kHz mono audio (the samples follow the JSON). With `voices`, the helper also
    /// separates the speakers of the chunk. `source` is who the audio comes from (a channel, or a track of one voice): each
    /// keeps a language of its own, so a person never takes the language of the one who spoke before.
    Transcribe { language: Language, source: u32, voices: bool },
    /// A quick reading of the open chunk. It never changes the language of its source.
    Provisional { language: Language, source: u32 },
    /// Measures the voice of the person from audio of their microphone alone (the audio follows the JSON): the answer is
    /// `Heard` with no phrases and one voice, whose embedding is the average over its speech and whose `speech_ms` is how
    /// much speech it holds. The app asks for a retry when that is too little.
    Enroll,
    /// Two tracks of the same length as the mixture. Neither has a speaker assigned yet.
    Separate,
    /// A single WeSpeaker measurement of the entire clip, without a speech gate.
    Embedding,
    /// The helper ends.
    Quit,
}

/// One thing that was said, with times counted from the start of the chunk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Phrase {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// The language that the model heard (`es`, `en`), when it says.
    pub language: Option<String>,
    /// The voice of the chunk that says it (`Voice::id`). None when the chunk has no voices.
    pub voice: Option<u32>,
    /// When each word was said, in order. Empty when the model does not say, or the words are not those of the text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Word>,
}

/// One word of a phrase, with times counted as those of the phrase.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Word {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// A letter or a mark of a script with no spaces between its words: kana, Han, and the marks and wide forms used with them.
pub fn unspaced(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}')
}

/// Two texts that follow each other as one: with a space between them, except in a script that has none.
pub fn sew(first: &str, next: &str) -> String {
    let together = first.chars().next_back().zip(next.chars().next()).is_some_and(|(a, b)| unspaced(a) && unspaced(b));
    format!("{first}{}{next}", if together { "" } else { " " })
}

impl Phrase {
    /// Cuts the phrase where the voice of its words changes, and where the silence between two words lasts `pause` ms. The
    /// text stays as the model wrote it: a word that has no time goes with the one before it. `voice` says who speaks from
    /// one moment to another, given who spoke the word before. The first and the last part keep the ends of the phrase, which
    /// the model knows better than those of a word. A phrase with no words stays whole.
    pub fn split(self, pause: Option<u64>, voice: impl Fn(u64, u64, Option<u32>) -> Option<u32>) -> Vec<Phrase> {
        let mut byte = 0;
        let places: Option<Vec<usize>> = self
            .words
            .iter()
            .map(|word| {
                let at = byte + self.text.get(byte..)?.find(&word.text)?;
                byte = at + word.text.len();
                Some(at)
            })
            .collect();
        let Some(places) = places.filter(|places| !places.is_empty()) else {
            let voice = voice(self.start_ms, self.end_ms, None);
            return vec![Phrase { voice, words: Vec::new(), ..self }];
        };
        let Phrase { start_ms, end_ms, text, language, words, .. } = self;
        let mut phrases: Vec<Phrase> = Vec::new();
        let mut from = 0;
        for (word, at) in words.into_iter().zip(places) {
            let before = phrases.last().map(|phrase| (phrase.voice, phrase.end_ms));
            let speaker = voice(word.start_ms, word.end_ms, before.and_then(|(voice, _)| voice));
            match phrases.last_mut() {
                Some(last) if last.voice == speaker && pause.is_none_or(|pause| word.start_ms.saturating_sub(last.end_ms) < pause) => {
                    last.end_ms = last.end_ms.max(word.end_ms);
                    last.words.push(word);
                }
                last => {
                    if let Some(last) = last {
                        last.text = text[from..at].trim().to_owned();
                        from = at;
                    }
                    phrases.push(Phrase { start_ms: word.start_ms, end_ms: word.end_ms, text: String::new(), language: language.clone(), voice: speaker, words: vec![word] });
                }
            }
        }
        if let Some(last) = phrases.last_mut() {
            last.text = text[from..].trim().to_owned();
            last.end_ms = end_ms;
        }
        if let Some(first) = phrases.first_mut() {
            first.start_ms = start_ms;
        }
        phrases
    }
}

/// Who speaks from one moment to another: the voice whose turns cover it most. A tie (both talk over each other) and a
/// moment that no turn covers stay with `before`, who spoke the word before, so one word never jumps between two people.
pub fn speaking<T: Copy + PartialEq>(turns: impl IntoIterator<Item = (u64, u64, T)>, start_ms: u64, end_ms: u64, before: Option<T>) -> Option<T> {
    // A word that the model gave no length is still said at a moment.
    let end_ms = end_ms.max(start_ms + 1);
    let mut covers: Vec<(T, u64)> = Vec::new();
    for (start, end, voice) in turns {
        let cover = end.min(end_ms).saturating_sub(start.max(start_ms));
        if cover == 0 {
            continue;
        }
        match covers.iter_mut().find(|(other, _)| *other == voice) {
            Some(entry) => entry.1 += cover,
            None => covers.push((voice, cover)),
        }
    }
    let Some(most) = covers.iter().map(|(_, cover)| *cover).max() else { return before };
    before.filter(|before| covers.contains(&(*before, most))).or_else(|| covers.iter().find(|(_, cover)| *cover == most).map(|(voice, _)| *voice))
}

/// One voice of a chunk and how it sounds, as the numbers of a speaker embedding.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Voice {
    /// A number for this chunk only. The same person has another one in the next chunk.
    pub id: u32,
    /// How long the voice speaks in the chunk.
    pub speech_ms: u64,
    /// Empty when the voice speaks too little to be measured.
    pub embedding: Vec<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Heard {
    pub phrases: Vec<Phrase>,
    pub voices: Vec<Voice>,
}

/// A face in a picture: how sure the detector is, `0.0..=1.0`, and where it is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Face {
    pub score: f32,
    /// Left, top, width and height as fractions of the picture. It may reach past the edges.
    pub place: [f32; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "camelCase")]
pub enum Answer {
    /// The models are loaded. `sandboxed` says that the helper tried to open a network socket and the system refused.
    Ready { sandboxed: bool },
    Heard(Heard),
    /// Only the binary encoding can carry a full pair inside the frame limit.
    #[serde(skip)]
    Separated([Vec<f32>; 2]),
    Embedding { vector: Vec<f32> },
    /// Each face found in a picture (`PIXELS` frame). Nothing of the picture leaves the helper.
    Faces { faces: Vec<Face> },
    /// A request failed. `code` is a message key of the webview.
    Failed { code: String },
}

pub fn write_frame(writer: &mut impl Write, kind: u8, payload: &[u8]) -> io::Result<()> {
    if payload.len() > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame too long"));
    }
    let mut header = [kind, 0, 0, 0, 0];
    header[1..].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    writer.write_all(&header)?;
    writer.write_all(payload)?;
    writer.flush()
}

/// Reads one frame. `Ok(None)` at the end of the input. A length over `MAX_FRAME` is an error.
pub fn read_frame(reader: &mut impl Read) -> io::Result<Option<(u8, Vec<u8>)>> {
    let mut header = [0u8; 5];
    match reader.read_exact(&mut header) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let length = u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize;
    if length > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too long"));
    }
    let mut payload = vec![0u8; length];
    reader.read_exact(&mut payload)?;
    Ok(Some((header[0], payload)))
}

pub(crate) fn bad(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

pub fn encode_request(request: &Request, samples: &[f32]) -> io::Result<Vec<u8>> {
    if samples.len() > MAX_SAMPLES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "chunk too long"));
    }
    check_pair_request(request, samples)?;
    let json = serde_json::to_vec(request).map_err(|_| bad("request"))?;
    let mut bytes = Vec::with_capacity(4 + json.len() + samples.len() * 4);
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&json);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    Ok(bytes)
}

/// The JSON of a request and the samples after it.
fn split_request<T: serde::de::DeserializeOwned>(payload: &[u8]) -> io::Result<(T, Vec<f32>)> {
    let length = payload.get(..4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(|| bad("request"))?;
    let json = payload.get(4..).and_then(|rest| rest.get(..length)).ok_or_else(|| bad("request"))?;
    let request = serde_json::from_slice(json).map_err(|_| bad("request"))?;
    let audio = &payload[4 + length..];
    if !audio.len().is_multiple_of(4) || audio.len() / 4 > MAX_SAMPLES {
        return Err(bad("audio"));
    }
    Ok((request, read_samples(audio)))
}

fn read_samples(audio: &[u8]) -> Vec<f32> {
    audio.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

pub fn decode_request(payload: &[u8]) -> io::Result<(Request, Vec<f32>)> {
    let (request, samples) = split_request(payload)?;
    check_pair_request(&request, &samples)?;
    Ok((request, samples))
}

fn check_pair_request(request: &Request, samples: &[f32]) -> io::Result<()> {
    if matches!(request, Request::Separate | Request::Embedding) && (samples.len() < MIN_PAIR_SAMPLES || samples.iter().any(|x| !x.is_finite())) {
        return Err(bad("pair audio"));
    }
    Ok(())
}

pub fn write_answer(writer: &mut impl Write, answer: &Answer) -> io::Result<()> {
    check_answer(answer)?;
    if let Answer::Separated(tracks) = answer {
        let mut bytes = Vec::with_capacity(1 + tracks[0].len() * 8);
        bytes.push(0);
        for sample in tracks.iter().flatten() {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        return write_frame(writer, ANSWER, &bytes);
    }
    write_frame(writer, ANSWER, &serde_json::to_vec(answer).map_err(|_| bad("answer"))?)
}

/// Parses an answer frame and checks its limits.
pub fn read_answer(payload: &[u8]) -> io::Result<Answer> {
    let answer = if let Some(audio) = payload.strip_prefix(&[0]) {
        if !audio.len().is_multiple_of(8) || !(MIN_PAIR_SAMPLES..=MAX_SAMPLES).contains(&(audio.len() / 8)) {
            return Err(bad("pair length"));
        }
        let (a, b) = audio.split_at(audio.len() / 2);
        Answer::Separated([a, b].map(read_samples))
    } else {
        serde_json::from_slice(payload).map_err(|_| bad("answer"))?
    };
    check_answer(&answer)?;
    Ok(answer)
}

/// The payload of a picture: `[width: u32][height: u32][red, green, blue for each pixel]`, little endian.
pub fn encode_pixels(width: u32, height: u32, rgb: &[u8]) -> io::Result<Vec<u8>> {
    if !pixels_fit(width, height, rgb.len()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "picture"));
    }
    let mut bytes = Vec::with_capacity(8 + rgb.len());
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(rgb);
    Ok(bytes)
}

/// Reads the payload of a picture. The size and the bytes must agree, and the picture must be inside the limit.
pub fn decode_pixels(payload: &[u8]) -> io::Result<(u32, u32, &[u8])> {
    let head = payload.get(..8).ok_or_else(|| bad("picture"))?;
    let width = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let height = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    let rgb = &payload[8..];
    if !pixels_fit(width, height, rgb.len()) {
        return Err(bad("picture"));
    }
    Ok((width, height, rgb))
}

fn pixels_fit(width: u32, height: u32, bytes: usize) -> bool {
    let count = u64::from(width) * u64::from(height);
    width > 0 && height > 0 && count <= MAX_IMAGE_PIXELS as u64 && bytes as u64 == count * 3
}

/// Checks the limits of an answer that came from the helper, so the app never keeps more than it expects.
pub fn check_answer(answer: &Answer) -> io::Result<()> {
    if let Answer::Separated([a, b]) = answer {
        if !(MIN_PAIR_SAMPLES..=MAX_SAMPLES).contains(&a.len()) || a.len() != b.len() || a.iter().chain(b).any(|x| !x.is_finite()) {
            return Err(bad("pair"));
        }
    }
    if let Answer::Embedding { vector } = answer {
        if vector.len() != 256 || !(0.999..=1.001).contains(&vector.iter().map(|x| x * x).sum::<f32>()) {
            return Err(bad("embedding"));
        }
    }
    if let Answer::Faces { faces } = answer {
        if faces.len() > MAX_FACES || faces.iter().any(|face| !face.score.is_finite() || face.place.iter().any(|side| !side.is_finite())) {
            return Err(bad("answer"));
        }
    }
    if let Answer::Heard(heard) = answer {
        let ok = heard.phrases.len() <= MAX_PHRASES
            && heard.voices.len() <= MAX_VOICES
            && heard.voices.iter().all(|voice| voice.embedding.len() <= MAX_EMBEDDING)
            && heard.phrases.iter().all(|phrase| phrase.text.len() <= 16 * 1024 && phrase.words.len() <= MAX_WORDS && phrase.words.iter().map(|word| word.text.len()).sum::<usize>() <= 16 * 1024);
        if !ok {
            return Err(bad("answer"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_of_a_pair_must_be_ones_the_model_writes() {
        assert!(Language::Auto.supported());
        for code in LANGUAGES {
            let code: language::Code = code.as_bytes().try_into().unwrap();
            assert!(Language::Pair(code, *b"es").supported());
            assert!(!Language::Pair(code, *b"ca").supported());
            assert!(!Language::Pair([0xff; 2], code).supported());
        }
    }

    fn said(text: &str, words: &[(&str, u64, u64)]) -> Phrase {
        let words: Vec<Word> = words.iter().map(|(text, start_ms, end_ms)| Word { text: (*text).into(), start_ms: *start_ms, end_ms: *end_ms }).collect();
        Phrase { start_ms: 0, end_ms: 2000, text: text.into(), language: Some("es".into()), voice: None, words }
    }

    #[test]
    fn a_phrase_that_two_people_say_is_cut_where_the_voice_changes_and_keeps_every_word() {
        let turns = [(0, 650, 0), (600, 2000, 1)];
        let phrase = said("Hola, uh mundo. Sí.", &[("Hola,", 100, 300), ("mundo.", 400, 640), ("Sí.", 660, 1100)]);
        let parts = phrase.split(None, |start, end, before| speaking(turns, start, end, before));
        let read: Vec<_> = parts.iter().map(|part| (part.text.as_str(), part.voice, part.start_ms, part.end_ms, part.words.len())).collect();
        assert_eq!(read, [("Hola, uh mundo.", Some(0), 0, 640, 2), ("Sí.", Some(1), 660, 2000, 1)]);
    }

    #[test]
    fn a_phrase_is_cut_at_a_pause_only_when_asked_and_stays_whole_without_times() {
        let words = [("Uno", 0, 200), ("dos", 900, 1000)];
        assert_eq!(said("Uno dos", &words).split(Some(300), |_, _, _| None).len(), 2);
        assert_eq!(said("Uno dos", &words).split(None, |_, _, _| None).len(), 1);
        for whole in [said("Uno dos", &[]), said("Uno dos", &[("tres", 0, 200)])] {
            let parts = whole.split(Some(300), |start, end, _| Some((end - start) as u32));
            assert_eq!((parts.len(), parts[0].text.as_str(), parts[0].voice), (1, "Uno dos", Some(2000)));
        }
    }

    #[test]
    fn a_word_that_two_people_cover_or_nobody_does_stays_with_who_was_speaking() {
        let turns = [(0, 1000, 'a'), (500, 2000, 'b')];
        assert_eq!(speaking(turns, 600, 900, Some('b')), Some('b'));
        assert_eq!(speaking(turns, 600, 900, None), Some('a'));
        assert_eq!(speaking(turns, 900, 1200, Some('a')), Some('b'), "most of it is the other's");
        assert_eq!(speaking(turns, 3000, 3100, Some('a')), Some('a'));
        assert_eq!(speaking(turns, 700, 700, Some('a')), Some('a'), "a word with no length");
    }

    #[test]
    fn a_request_round_trips_with_its_audio() {
        let request = Request::Transcribe { language: Language::Pair(*b"pt", *b"fr"), source: 7, voices: true };
        let bytes = encode_request(&request, &[0.0, 0.5, -1.0]).unwrap();
        assert_eq!(decode_request(&bytes).unwrap(), (request, vec![0.0, 0.5, -1.0]));
    }

    #[test]
    fn a_provisional_request_round_trips_with_its_audio() {
        let request = Request::Provisional { language: Language::Es, source: 1 };
        let bytes = encode_request(&request, &[0.25, -0.5]).unwrap();
        assert_eq!(decode_request(&bytes).unwrap(), (request, vec![0.25, -0.5]));
    }

    #[test]
    fn a_frame_round_trips_and_a_long_one_is_refused_before_it_is_read() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, ANSWER, b"{}").unwrap();
        assert_eq!(read_frame(&mut bytes.as_slice()).unwrap(), Some((ANSWER, b"{}".to_vec())));
        assert_eq!(read_frame(&mut [].as_slice()).unwrap(), None);
        // The header alone says 4 GiB. No body follows, and nothing is allocated for it.
        let huge = [REQUEST, 0xff, 0xff, 0xff, 0xff];
        assert!(read_frame(&mut huge.as_slice()).is_err());
        assert!(write_frame(&mut Vec::new(), ANSWER, &vec![0; MAX_FRAME + 1]).is_err());
        // A cut body is an error, not an end.
        let cut = [ANSWER, 4, 0, 0, 0, 1, 2];
        assert!(read_frame(&mut cut.as_slice()).is_err());
    }

    #[test]
    fn a_request_that_breaks_the_rules_is_refused() {
        assert!(decode_request(&[]).is_err());
        assert!(decode_request(&[9, 0, 0, 0, b'{']).is_err());
        let mut bytes = encode_request(&Request::Quit, &[]).unwrap();
        bytes.push(0);
        assert!(decode_request(&bytes).is_err(), "audio is whole samples");
        assert!(encode_request(&Request::Quit, &vec![0.0; MAX_SAMPLES + 1]).is_err());
        assert_eq!(decode_request(&encode_request(&Request::Enroll, &[0.5]).unwrap()).unwrap(), (Request::Enroll, vec![0.5]));
    }

    #[test]
    fn a_picture_round_trips_and_one_that_does_not_add_up_is_refused() {
        let bytes = encode_pixels(2, 1, &[1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(decode_pixels(&bytes).unwrap(), (2, 1, &[1u8, 2, 3, 4, 5, 6][..]));
        assert!(encode_pixels(2, 1, &[1, 2, 3]).is_err());
        assert!(decode_pixels(&bytes[..bytes.len() - 1]).is_err());
        assert!(decode_pixels(&[1, 0, 0]).is_err());
        assert!(encode_pixels(0, 1, &[]).is_err());
        let wide = MAX_IMAGE_PIXELS as u32 + 1;
        assert!(encode_pixels(wide, 1, &vec![0; wide as usize * 3]).is_err());
        let face = |score: f32, left: f32| Face { score, place: [left, 0.1, 0.2, 0.2] };
        assert!(check_answer(&Answer::Faces { faces: vec![face(0.5, 0.1), face(f32::NAN, 0.1)] }).is_err());
        assert!(check_answer(&Answer::Faces { faces: vec![face(0.5, f32::INFINITY)] }).is_err());
        assert!(check_answer(&Answer::Faces { faces: vec![face(0.5, 0.1); MAX_FACES + 1] }).is_err());
        assert!(check_answer(&Answer::Faces { faces: vec![face(0.5, 0.1), face(0.9, -0.1)] }).is_ok());
    }

    #[test]
    fn an_answer_over_the_limits_is_refused() {
        let voice = |embedding: usize| Voice { id: 0, speech_ms: 1, embedding: vec![0.0; embedding] };
        let heard = |voices: Vec<Voice>| Answer::Heard(Heard { phrases: vec![], voices });
        assert!(check_answer(&heard(vec![voice(192)])).is_ok());
        assert!(check_answer(&heard(vec![voice(MAX_EMBEDDING + 1)])).is_err());
        assert!(check_answer(&heard((0..=MAX_VOICES as u32).map(|_| voice(1)).collect())).is_err());
    }

    #[test]
    fn a_full_pair_fits_one_frame_and_a_cut_or_invalid_track_is_refused() {
        let mut frame = Vec::new();
        let answer = Answer::Separated([vec![0.1; MAX_SAMPLES], vec![-0.2; MAX_SAMPLES]]);
        write_answer(&mut frame, &answer).unwrap();
        let (kind, mut payload) = read_frame(&mut frame.as_slice()).unwrap().unwrap();
        assert_eq!(kind, ANSWER);
        assert_eq!(read_answer(&payload).unwrap(), answer);
        assert!(read_answer(&payload[..payload.len() - 4]).is_err());
        payload[1..5].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(read_answer(&payload).is_err());
        assert!(write_answer(&mut Vec::new(), &Answer::Separated([vec![0.0; MIN_PAIR_SAMPLES], vec![]])).is_err());
    }

    #[test]
    fn pair_requests_need_a_whole_clip_and_the_embedding_is_a_unit_vector() {
        for request in [Request::Separate, Request::Embedding] {
            let mut bytes = encode_request(&request, &vec![0.1; MIN_PAIR_SAMPLES]).unwrap();
            assert_eq!(decode_request(&bytes).unwrap().0, request);
            bytes.extend_from_slice(&f32::INFINITY.to_le_bytes());
            assert!(decode_request(&bytes).is_err());
            assert!(encode_request(&request, &vec![0.1; MIN_PAIR_SAMPLES - 1]).is_err());
        }
        let embedding = |vector| Answer::Embedding { vector };
        assert!(check_answer(&embedding(vec![1.0 / 16.0; 256])).is_ok());
        assert!(check_answer(&embedding(vec![1.0])).is_err());
        assert!(check_answer(&embedding(vec![0.0; 256])).is_err());
        assert!(check_answer(&embedding(vec![f32::NAN; 256])).is_err());
    }
}
