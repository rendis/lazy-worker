//! The model helper of Meetings. It runs Whisper (whisper.cpp, Metal) and the voice models (sherpa-onnx) for the app,
//! inside the App Sandbox with no network (`sandbox.entitlements`). Proven by `poc/meetings/p4-helper`.
//!
//! - The models arrive as open descriptors 3 (Whisper), 4 (voice segmentation) and 5 (voice embedding). The helper
//!   opens no file by name; a path of the form `/dev/fd/N` is how the libraries read a descriptor.
//! - Requests come on the standard input and answers go on the standard output, in the frames of `meetings-wire`.
//!   Standard output is moved to a private descriptor first, so nothing a library prints can break a frame.
//! - The audio of a request lives in memory for that request only. The helper keeps nothing between requests but the
//!   loaded models, and writes nothing to the disk.
//!
//! Local engines for later stages (the summary engine of S5) do not belong in this binary: llama.cpp and whisper.cpp
//! each carry their own copy of ggml, and two copies in one program clash. They are their own helpers over the same
//! `meetings-wire` frames.

use meetings_wire::{
    check_answer, decode_request, read_frame, write_answer, Answer, Heard, Language, Phrase, Request, Voice, FIRST_MODEL_FD,
    REQUEST, SAMPLE_RATE,
};
use sherpa_onnx::{
    FastClusteringConfig, OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig, OfflineSpeakerDiarizationSegment,
    OfflineSpeakerSegmentationModelConfig, OfflineSpeakerSegmentationPyannoteModelConfig, SpeakerEmbeddingExtractor,
    SpeakerEmbeddingExtractorConfig,
};
use std::{
    fs::File,
    io::{self, BufReader},
    os::fd::FromRawFd,
    thread,
};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

/// Whisper wants at least a second of audio; a shorter chunk is padded with silence.
const MIN_SAMPLES: usize = SAMPLE_RATE as usize + 1600;
/// A voice must speak this long for its embedding to mean anything.
const MIN_VOICE_MS: u64 = 800;
/// The audio of one voice that goes to the embedding model. Longer speech adds time, not information.
const MAX_VOICE_SAMPLES: usize = 15 * SAMPLE_RATE as usize;
/// A phrase that the model itself calls non-speech above this probability is dropped.
const NO_SPEECH: f32 = 0.7;
const WHISPER_THREADS: usize = 4;

fn fd_path(index: i32) -> String {
    format!("/dev/fd/{}", FIRST_MODEL_FD + index)
}

/// sherpa-onnx reads its models by name, and reads the embedding model twice (once to learn its kind). A descriptor
/// opened as `/dev/fd/N` shares its offset, so the second read would start at the end. The two voice models are small,
/// public files: each is copied from its descriptor into the private temporary folder of the sandbox, read by name,
/// and removed as soon as the libraries have loaded it. Whisper reads its descriptor once and needs no copy.
struct Staged(std::path::PathBuf);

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

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct Engine {
    whisper: WhisperState,
    diarizer: OfflineSpeakerDiarization,
    embedder: SpeakerEmbeddingExtractor,
}

fn load() -> Result<Engine, &'static str> {
    fn failed<E>(_: E) -> &'static str {
        "meetingsModelLoadFailed"
    }
    let mut parameters = WhisperContextParameters::default();
    parameters.flash_attn(true);
    // The state keeps the context alive, and both are freed with the engine: ggml aborts a program that exits with a
    // context still open.
    let whisper = WhisperContext::new_with_params(&fd_path(0), parameters).map_err(failed)?.create_state().map_err(failed)?;

    let (segmentation, embedding_file) = (Staged::new(1).map_err(failed)?, Staged::new(2).map_err(failed)?);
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
    Ok(Engine { whisper, diarizer, embedder })
}

/// The language that Whisper should decode, or none to let it decide for the chunk.
fn language_for(state: &mut WhisperState, language: Language, samples: &[f32]) -> Option<&'static str> {
    match language {
        Language::Auto => None,
        Language::Es => Some("es"),
        Language::En => Some("en"),
        // Spanish and English only: whichever the model finds more likely for this chunk.
        Language::Mixed => {
            state.pcm_to_mel(samples, WHISPER_THREADS).ok()?;
            let (_, probabilities) = state.lang_detect(0, WHISPER_THREADS).ok()?;
            let probability = |code| whisper_rs::get_lang_id(code).and_then(|id| probabilities.get(id as usize)).copied().unwrap_or(0.0);
            Some(if probability("es") >= probability("en") { "es" } else { "en" })
        }
    }
}

/// `[BLANK_AUDIO]`, `(music)` and the like are marks, not speech.
fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0u32;
    for c in text.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn write_down(state: &mut WhisperState, language: Language, samples: &[f32]) -> Result<Vec<Phrase>, &'static str> {
    let chosen = language_for(state, language, samples);
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some(chosen.unwrap_or("auto")));
    params.set_n_threads(WHISPER_THREADS as i32);
    // Each chunk stands alone: what came before is not context, so one wrong chunk cannot start a loop (p1).
    params.set_no_context(true);
    params.set_translate(false);
    params.set_suppress_blank(true);
    params.set_suppress_nst(true);
    params.set_no_speech_thold(0.6);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    state.full(params, samples).map_err(|_| "meetingsTranscribeFailed")?;
    let heard = whisper_rs::get_lang_str(state.full_lang_id_from_state()).map(str::to_owned);
    let mut phrases = Vec::new();
    for segment in state.as_iter() {
        let text = clean(&segment.to_str_lossy().map_err(|_| "meetingsTranscribeFailed")?);
        if text.is_empty() || segment.no_speech_probability() > NO_SPEECH {
            continue;
        }
        phrases.push(Phrase {
            start_ms: segment.start_timestamp().max(0) as u64 * 10,
            end_ms: segment.end_timestamp().max(0) as u64 * 10,
            text,
            language: chosen.map(str::to_owned).or_else(|| heard.clone()),
            voice: None,
        });
    }
    Ok(phrases)
}

fn embed(embedder: &SpeakerEmbeddingExtractor, audio: &[f32]) -> Vec<f32> {
    let Some(stream) = embedder.create_stream() else { return Vec::new() };
    stream.accept_waveform(SAMPLE_RATE as i32, audio);
    stream.input_finished();
    if embedder.is_ready(&stream) { embedder.compute(&stream).unwrap_or_default() } else { Vec::new() }
}

/// The voice that speaks most while a phrase is said, or the nearest one when none does.
fn voice_of(turns: &[OfflineSpeakerDiarizationSegment], start_ms: u64, end_ms: u64) -> Option<u32> {
    let (start, end) = (start_ms as f32 / 1000.0, end_ms as f32 / 1000.0);
    let middle = (start + end) / 2.0;
    turns
        .iter()
        .map(|turn| {
            let overlap = (end.min(turn.end) - start.max(turn.start)).max(0.0);
            let distance = if middle < turn.start { turn.start - middle } else { (middle - turn.end).max(0.0) };
            (turn, overlap, distance)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.2.total_cmp(&a.2)))
        .map(|(turn, _, _)| turn.speaker as u32)
}

fn handle(engine: &mut Engine, language: Language, voices: bool, mut samples: Vec<f32>) -> Result<Heard, &'static str> {
    let seconds = samples.len() as u64 * 1000 / u64::from(SAMPLE_RATE);
    if samples.len() < MIN_SAMPLES {
        samples.resize(MIN_SAMPLES, 0.0);
    }
    let Engine { whisper, diarizer, embedder } = engine;
    let (phrases, separated) = thread::scope(|scope| {
        // The voices run on the processor while Whisper runs on the GPU.
        let voices_job = scope.spawn(|| {
            let engine = EngineRef { diarizer, embedder };
            voices.then(|| separate(&engine, &samples))
        });
        let phrases = write_down(whisper, language, &samples);
        (phrases, voices_job.join().unwrap_or(None))
    });
    let mut phrases = phrases?;
    for phrase in &mut phrases {
        phrase.end_ms = phrase.end_ms.min(seconds.max(phrase.start_ms));
    }
    let (turns, voices) = separated.unwrap_or_default();
    if !turns.is_empty() {
        for phrase in &mut phrases {
            phrase.voice = voice_of(&turns, phrase.start_ms, phrase.end_ms);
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

/// Whether the system refuses this program a network socket, which the sandbox does.
fn sandboxed() -> bool {
    std::net::UdpSocket::bind(("127.0.0.1", 0)).is_err()
}

/// Gives the protocol a private copy of standard output and points descriptor 1 at nowhere.
fn take_output() -> File {
    // SAFETY: dup makes a new descriptor that this function owns; the others are plain calls on the standard ones.
    unsafe {
        let own = libc::dup(1);
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY);
        if null >= 0 {
            libc::dup2(null, 1);
            libc::close(null);
        }
        File::from_raw_fd(own)
    }
}

fn main() {
    let mut output = take_output();
    let mut input = BufReader::new(io::stdin().lock());
    let mut engine = match load() {
        Ok(engine) => engine,
        Err(code) => {
            let _ = write_answer(&mut output, &Answer::Failed { code: code.into() });
            return;
        }
    };
    if write_answer(&mut output, &Answer::Ready { sandboxed: sandboxed() }).is_err() {
        return;
    }
    // Any frame that breaks the rules, and the end of the input, end the helper.
    while let Ok(Some((kind, payload))) = read_frame(&mut input) {
        let Ok((request, samples)) = (kind == REQUEST).then(|| decode_request(&payload)).unwrap_or_else(|| Err(io::ErrorKind::InvalidData.into())) else {
            break;
        };
        let reply = match request {
            Request::Quit => break,
            Request::Transcribe { language, voices } => match handle(&mut engine, language, voices, samples) {
                Ok(heard) => Answer::Heard(heard),
                Err(code) => Answer::Failed { code: code.into() },
            },
        };
        if check_answer(&reply).is_err() || write_answer(&mut output, &reply).is_err() {
            break;
        }
    }
}
