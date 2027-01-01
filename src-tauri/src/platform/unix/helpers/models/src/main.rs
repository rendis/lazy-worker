//! The sandboxed Meetings helper runs Cohere Transcribe, the language detector and the voice models on the device.
//! The app hands it verified descriptors for the speech model, voice segmentation, voice
//! embedding, voice activity and the language detector. The final pass can add Conv-TasNet.
//!
//! - Only speech reaches the transcriber: the Silero VAD marks where a chunk is speech, and the rest of the
//!   chunk is silenced before anything reads it. A chunk with no speech is answered with no phrases at all.
//! - Requests come on the standard input and answers go on the standard output, in the frames of `meetings-wire`.
//!   Standard output is moved to a private descriptor first, so nothing a library prints can break a frame.
//! - Each request is decoded independently with the resident models. Audio and model scratch stay in process memory.
//!
//! - Started with the argument `faces`, the helper loads the face detector YuNet (`faces.rs`) from descriptor 3 and answers
//!   picture frames (`PIXELS`) with `Faces` only: the score and the place of each face, never a picture or a name.

extern crate tinyasr;

mod faces;
mod onnx;
mod separator;
mod speech;
mod words;

use meetings_wire::{
    decode_pixels, decode_request, read_frame, speaking, write_answer, Answer, Heard, Language, Request, Voice,
    FIRST_MODEL_FD, MODEL_FILES, PIXELS, REQUEST, SAMPLE_RATE, SEPARATOR_MODE, SPEECH_MODE,
};
use sherpa_onnx::{
    FastClusteringConfig, OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig, OfflineSpeakerDiarizationSegment,
    OfflineSpeakerSegmentationModelConfig, OfflineSpeakerSegmentationPyannoteModelConfig, SpeakerEmbeddingExtractor,
    SpeakerEmbeddingExtractorConfig, SileroVadModelConfig, VadModelConfig, VoiceActivityDetector,
};
use std::{
    fs::File,
    io::{self, BufReader},
    os::fd::FromRawFd,
    thread,
};

/// A voice must speak this long for its embedding to mean anything.
const MIN_VOICE_MS: u64 = 800;
/// The audio of one voice that goes to the embedding model. Longer speech adds time, not information.
const MAX_VOICE_SAMPLES: usize = 15 * SAMPLE_RATE as usize;
/// The speech of the person who enrolls their voice is measured in windows of this size, and the average is kept. A last
/// window under the minimum is dropped (a short stretch measures a voice badly).
const ENROLL_WINDOW: usize = 8 * SAMPLE_RATE as usize;
const ENROLL_MIN_WINDOW: usize = 3 * SAMPLE_RATE as usize;
/// Silero's settings: the threshold and window are the ones of the sherpa-onnx examples (window 512 at 16 kHz). A pause
/// of 0.3 s ends a stretch of speech, and a stretch under 0.15 s is a click.
const VAD_THRESHOLD: f32 = 0.5;
const VAD_WINDOW: i32 = 512;
const VAD_MIN_SILENCE: f32 = 0.3;
const VAD_MIN_SPEECH: f32 = 0.15;
/// The VAD may hold a whole chunk (30 s at most) while it listens.
const VAD_BUFFER_SECONDS: f32 = 35.0;
/// The audio kept around each stretch of speech, so no word is clipped. Silero reports a start that lags the first
/// sound of a soft word ("Buenos" lost its first syllable with 0.2 s), so more audio stays before than after.
const VAD_PAD_BEFORE: usize = SAMPLE_RATE as usize / 2;
const VAD_PAD_AFTER: usize = SAMPLE_RATE as usize * 3 / 10;

/// transcribe.cpp and sherpa-onnx read their models by name, and more than once. A descriptor opened as `/dev/fd/N` shares
/// its offset, so the second read would start where the first ended. Each model gets a name in the private temporary folder
/// of the sandbox and loses it as soon as the libraries have loaded it. The name is a clone of the file, which takes no time
/// and no space; a disk that cannot clone copies it.
#[cfg(target_os = "macos")]
struct Staged(std::path::PathBuf);

#[cfg(target_os = "macos")]
impl Staged {
    fn new(index: i32) -> io::Result<Self> {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let mut folder = [0u8; 1024];
        // SAFETY: fills the buffer with the user temporary folder, which inside the sandbox is the container's.
        let length = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, folder.as_mut_ptr().cast(), folder.len()) };
        if length == 0 || length > folder.len() {
            return Err(io::Error::other("no temporary folder"));
        }
        let folder = std::str::from_utf8(&folder[..length - 1]).map_err(io::Error::other)?;
        let path = std::path::Path::new(folder).join(format!("model-{}-{index}", std::process::id()));
        let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).map_err(io::Error::other)?;
        // SAFETY: the descriptor belongs to this process, and the name is a C string that outlives the call.
        if unsafe { libc::fclonefileat(FIRST_MODEL_FD + index, libc::AT_FDCWD, name.as_ptr(), 0) } == 0 {
            return Ok(Self(path));
        }
        let mut copy = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
        let staged = Self(path);
        // SAFETY: the descriptor belongs to this process and outlives the borrow; `ManuallyDrop` leaves it open.
        let source = std::mem::ManuallyDrop::new(unsafe { File::from_raw_fd(FIRST_MODEL_FD + index) });
        let mut buffer = vec![0u8; 1 << 20];
        let mut offset = 0u64;
        loop {
            use std::os::unix::fs::FileExt;
            let read = source.read_at(&mut buffer, offset)?;
            if read == 0 {
                break;
            }
            copy.write_all(&buffer[..read])?;
            offset += read as u64;
        }
        Ok(staged)
    }

    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

#[cfg(target_os = "macos")]
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// On Linux `/dev/fd/N` opens the file again, with an offset of its own, so the descriptor is read as it is.
#[cfg(not(target_os = "macos"))]
struct Staged(i32);

#[cfg(not(target_os = "macos"))]
impl Staged {
    fn new(index: i32) -> io::Result<Self> {
        Ok(Self(index))
    }

    fn path(&self) -> String {
        format!("/dev/fd/{}", FIRST_MODEL_FD + self.0)
    }
}

struct Engine {
    speech: Box<speech::Model>,
    diarizer: OfflineSpeakerDiarization,
    embedder: SpeakerEmbeddingExtractor,
    activity: VoiceActivityDetector,
    separator: Option<onnx::Session>,
}

/// YuNet and Conv-TasNet fit in 32 MiB and load directly from bytes.
fn onnx_model(index: i32, threads: i32) -> Result<onnx::Session, String> {
    use std::io::Read;
    let mut model = Vec::new();
    // SAFETY: this mode owns the verified descriptor the app supplied for this model.
    unsafe { File::from_raw_fd(FIRST_MODEL_FD + index) }.take(32 << 20).read_to_end(&mut model).map_err(|error| error.to_string())?;
    onnx::Session::load(&model, threads)
}

fn load(mode: Option<&str>) -> Result<Engine, &'static str> {
    fn failed<E>(_: E) -> &'static str {
        "meetingsModelLoadFailed"
    }
    let separator = match mode {
        Some(SPEECH_MODE) => None,
        Some(SEPARATOR_MODE) => {
            let threads = (thread::available_parallelism().map_or(2, usize::from) / 2).clamp(1, 4);
            Some(onnx_model(MODEL_FILES as i32, threads as i32).map_err(failed)?)
        }
        _ => return Err("meetingsModelLoadFailed"),
    };
    let speech = speech::Model::load().ok_or("meetingsModelLoadFailed")?;
    let segmentation = Staged::new(1).map_err(failed)?;
    let embedding_file = Staged::new(2).map_err(failed)?;
    let activity_file = Staged::new(3).map_err(failed)?;
    let embedding = SpeakerEmbeddingExtractorConfig { model: Some(embedding_file.path()), num_threads: 2, debug: false, provider: Some("cpu".into()) };
    let diarizer = OfflineSpeakerDiarization::create(&OfflineSpeakerDiarizationConfig {
        segmentation: OfflineSpeakerSegmentationModelConfig {
            pyannote: OfflineSpeakerSegmentationPyannoteModelConfig { model: Some(segmentation.path()), ..Default::default() },
            num_threads: 2,
            debug: false,
            provider: Some("cpu".into()),
        },
        embedding: embedding.clone(),
        clustering: FastClusteringConfig::default(),
        min_duration_on: 0.3,
        min_duration_off: 0.5,
    })
    .ok_or("meetingsModelLoadFailed")?;
    let embedder = SpeakerEmbeddingExtractor::create(&embedding).ok_or("meetingsModelLoadFailed")?;
    let activity = VoiceActivityDetector::create(
        &VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(activity_file.path()),
                threshold: VAD_THRESHOLD,
                min_silence_duration: VAD_MIN_SILENCE,
                min_speech_duration: VAD_MIN_SPEECH,
                window_size: VAD_WINDOW,
                max_speech_duration: meetings_wire::MAX_CHUNK_SECONDS as f32,
            },
            sample_rate: SAMPLE_RATE as i32,
            num_threads: 1,
            provider: Some("cpu".into()),
            ..Default::default()
        },
        VAD_BUFFER_SECONDS,
    )
    .ok_or("meetingsModelLoadFailed")?;
    Ok(Engine { speech, diarizer, embedder, activity, separator })
}

fn embed(embedder: &SpeakerEmbeddingExtractor, audio: &[f32]) -> Vec<f32> {
    let Some(stream) = embedder.create_stream() else { return Vec::new() };
    stream.accept_waveform(SAMPLE_RATE as i32, audio);
    stream.input_finished();
    if embedder.is_ready(&stream) { embedder.compute(&stream).unwrap_or_default() } else { Vec::new() }
}

/// The voice that speaks most while a word or a phrase is said, given who spoke the word before (`speaking`), or the nearest
/// one when nobody does.
fn voice_of(turns: &[OfflineSpeakerDiarizationSegment], start_ms: u64, end_ms: u64, before: Option<u32>) -> Option<u32> {
    let ms = |seconds: f32| (seconds.max(0.0) * 1000.0) as u64;
    if let Some(voice) = speaking(turns.iter().map(|turn| (ms(turn.start), ms(turn.end), turn.speaker as u32)), start_ms, end_ms, before) {
        return Some(voice);
    }
    let (start, end) = (start_ms as f32 / 1000.0, end_ms as f32 / 1000.0);
    let middle = (start + end) / 2.0;
    turns
        .iter()
        .map(|turn| {
            let distance = if middle < turn.start { turn.start - middle } else { (middle - turn.end).max(0.0) };
            (turn, distance)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(turn, _)| turn.speaker as u32)
}

/// The speech of a chunk: from the first stretch that the VAD finds to the last, with a little around them, and everything
/// between the stretches that is not speech silenced, so noise does not reach the recognizer.
/// Also where that part starts in the chunk, in samples. None when the chunk holds no speech.
fn speech_only(activity: &VoiceActivityDetector, samples: &[f32]) -> Option<(Vec<f32>, usize)> {
    let spans = speech_spans(activity, samples);
    let (first, last) = (spans.iter().map(|span| span.0).min()?, spans.iter().map(|span| span.1).max()?);
    let mut kept = vec![0.0; last - first];
    for (from, to) in spans {
        kept[from - first..to - first].copy_from_slice(&samples[from..to]);
    }
    Some((kept, first))
}

/// Where the VAD finds speech: (start, end) in samples, each with its padding.
fn speech_spans(activity: &VoiceActivityDetector, samples: &[f32]) -> Vec<(usize, usize)> {
    activity.reset();
    for block in samples.chunks(VAD_WINDOW as usize * 16) {
        activity.accept_waveform(block);
    }
    activity.flush();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    while let Some(segment) = activity.front() {
        let start = segment.start().max(0) as usize;
        let end = (start + segment.samples().len()).min(samples.len());
        spans.push((start.saturating_sub(VAD_PAD_BEFORE).min(samples.len()), (end + VAD_PAD_AFTER).min(samples.len())));
        activity.pop();
    }
    activity.reset();
    spans
}

/// The voice of the person who read to the microphone: only the speech (the VAD cuts the silences out), in windows of
/// `ENROLL_WINDOW` samples, each measured by the embedding model, and the average of them as one unit vector. A last
/// window under `ENROLL_MIN_WINDOW` is dropped. `speech_ms` is how much speech there was, which the app checks. None when
/// there was none or the model gave nothing.
fn enroll(engine: &Engine, samples: &[f32]) -> Option<Voice> {
    let mut spans = speech_spans(&engine.activity, samples);
    spans.sort_unstable();
    // The padding of two stretches can overlap: each sample counts once.
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (from, to) in spans {
        match merged.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    let speech: Vec<f32> = merged.iter().flat_map(|(from, to)| samples[*from..*to].iter().copied()).collect();
    if speech.is_empty() {
        return None;
    }
    let mut windows: Vec<&[f32]> = speech.chunks(ENROLL_WINDOW).collect();
    if windows.len() > 1 && windows.last().is_some_and(|last| last.len() < ENROLL_MIN_WINDOW) {
        windows.pop();
    }
    let mut sum: Vec<f32> = Vec::new();
    for window in windows {
        let embedding = embed(&engine.embedder, window);
        let length = embedding.iter().map(|x| x * x).sum::<f32>().sqrt();
        if embedding.is_empty() || length < 1e-6 || embedding.iter().any(|x| !x.is_finite()) {
            continue;
        }
        sum.resize(embedding.len(), 0.0);
        sum.iter_mut().zip(&embedding).for_each(|(total, x)| *total += x / length);
    }
    let length = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
    (length > 1e-6).then(|| Voice { id: 0, speech_ms: speech.len() as u64 * 1000 / u64::from(SAMPLE_RATE), embedding: sum.iter().map(|x| x / length).collect() })
}

fn handle(engine: &mut Engine, language: Language, source: u32, voices: bool, samples: Vec<f32>, provisional: bool) -> Result<Heard, &'static str> {
    if !language.supported() { return Err("meetingsTranscribeFailed") }
    let Some((samples, offset)) = speech_only(&engine.activity, &samples) else { return Ok(Heard::default()) };
    let Engine { speech, diarizer, embedder, .. } = engine;
    let (transcript, separated) = thread::scope(|scope| {
        let voices_job = voices.then(|| scope.spawn(|| separate(&EngineRef { diarizer, embedder }, &samples)));
        let transcript = speech.recognize(language, source, &samples, provisional);
        (transcript, voices_job.and_then(|job| job.join().ok()))
    });
    let (turns, voices) = separated.unwrap_or_default();
    let voice = |start, end, before| voice_of(&turns, start, end, before);
    let mut phrases = transcript.ok_or("meetingsTranscribeFailed")?.phrases(samples.len(), (VAD_MIN_SILENCE * 1000.0) as u64, voice);
    let offset_ms = offset as u64 * 1000 / u64::from(SAMPLE_RATE);
    // The times so far count from the speech. The answer counts from the start of the chunk.
    for phrase in &mut phrases {
        phrase.start_ms += offset_ms;
        phrase.end_ms += offset_ms;
        for word in &mut phrase.words {
            word.start_ms += offset_ms;
            word.end_ms += offset_ms;
        }
    }
    Ok(Heard { phrases, voices })
}

struct EngineRef<'a> {
    diarizer: &'a OfflineSpeakerDiarization,
    embedder: &'a SpeakerEmbeddingExtractor,
}

/// The voices of a chunk: who speaks when, and how each sounds.
fn separate(engine: &EngineRef, samples: &[f32]) -> (Vec<OfflineSpeakerDiarizationSegment>, Vec<Voice>) {
    let Some(result) = engine.diarizer.process(samples) else { return (Vec::new(), Vec::new()) };
    let turns = result.sort_by_start_time();
    let mut ids: Vec<i32> = turns.iter().map(|turn| turn.speaker).collect();
    ids.sort_unstable();
    ids.dedup();
    let voices = ids
        .into_iter()
        .map(|id| {
            let mut audio = Vec::new();
            let mut speech_ms = 0;
            for turn in turns.iter().filter(|turn| turn.speaker == id) {
                speech_ms += ((turn.end - turn.start).max(0.0) * 1000.0) as u64;
                let from = ((turn.start.max(0.0) * SAMPLE_RATE as f32) as usize).min(samples.len());
                let to = ((turn.end.max(0.0) * SAMPLE_RATE as f32) as usize).min(samples.len());
                audio.extend_from_slice(&samples[from..to]);
            }
            audio.truncate(MAX_VOICE_SAMPLES);
            let embedding = if speech_ms >= MIN_VOICE_MS { embed(engine.embedder, &audio) } else { Vec::new() };
            Voice { id: id as u32, speech_ms, embedding }
        })
        .collect();
    (turns, voices)
}

/// The face detector helper: one model, one kind of request.
fn faces_main(sandboxed: bool, mut output: File, mut input: BufReader<io::StdinLock<'_>>) {
    let mut detector = match onnx_model(0, 2) {
        Ok(detector) => detector,
        Err(_) => {
            let _ = write_answer(&mut output, &Answer::Failed { code: "meetingsModelLoadFailed".into() });
            return;
        }
    };
    if write_answer(&mut output, &Answer::Ready { sandboxed }).is_err() {
        return;
    }
    while let Ok(Some((kind, payload))) = read_frame(&mut input) {
        if kind != PIXELS {
            // A quit is the REQUEST kind; anything else that is not a picture ends the helper as well.
            break;
        }
        let Ok((width, height, rgb)) = decode_pixels(&payload) else { break };
        let reply = match faces::detect(&mut detector, rgb, width as usize, height as usize) {
            Ok(faces) => Answer::Faces { faces },
            Err(_) => Answer::Failed { code: "meetingsEngineFailed".into() },
        };
        if write_answer(&mut output, &reply).is_err() {
            break;
        }
    }
}

fn main() {
    let sandboxed = confined::enter(FIRST_MODEL_FD);
    let mut output = confined::take_output();
    let mut input = BufReader::new(io::stdin().lock());
    let mode = std::env::args().nth(1);
    if mode.as_deref() == Some("faces") {
        return faces_main(sandboxed, output, input);
    }
    let mut engine = match load(mode.as_deref()) {
        Ok(engine) => engine,
        Err(code) => {
            let _ = write_answer(&mut output, &Answer::Failed { code: code.into() });
            return;
        }
    };
    if write_answer(&mut output, &Answer::Ready { sandboxed }).is_err() {
        return;
    }
    // Any frame that breaks the rules, and the end of the input, end the helper.
    while let Ok(Some((kind, payload))) = read_frame(&mut input) {
        let decoded = if kind == REQUEST { decode_request(&payload) } else { Err(io::ErrorKind::InvalidData.into()) };
        let Ok((request, mut samples)) = decoded else {
            break;
        };
        let reply = match request {
            Request::Quit => break,
            Request::Transcribe { language, source, voices } => match handle(&mut engine, language, source, voices, samples, false) {
                Ok(heard) => Answer::Heard(heard),
                Err(code) => Answer::Failed { code: code.into() },
            },
            Request::Provisional { language, source } => match handle(&mut engine, language, source, false, samples, true) {
                Ok(heard) => Answer::Heard(heard),
                Err(code) => Answer::Failed { code: code.into() },
            },
            Request::Enroll => match enroll(&engine, &samples) {
                Some(voice) => Answer::Heard(Heard { phrases: Vec::new(), voices: vec![voice] }),
                None => Answer::Failed { code: "meetingsTranscribeFailed".into() },
            },
            Request::Separate | Request::Embedding => {
                let result = engine.separator.as_mut().and_then(|model| {
                    if request == Request::Separate {
                        separator::tracks(model, &mut samples).map(Answer::Separated)
                    } else {
                        separator::unit(embed(&engine.embedder, &samples)).map(|vector| Answer::Embedding { vector })
                    }
                });
                result.unwrap_or_else(|| Answer::Failed { code: "meetingsTranscribeFailed".into() })
            }
        };
        if write_answer(&mut output, &reply).is_err() {
            break;
        }
    }
}
