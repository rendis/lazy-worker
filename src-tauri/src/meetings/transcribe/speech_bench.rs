//! The speech benchmark: the same audio through the real helper under different decoder and chunker settings, with the
//! word error rate (WER) overall and on the words that people notice (short words, greetings, names), and the real-time
//! factor (RTF). Dev only: it is an ignored test, nothing here ships, and no default of a meeting depends on it.
//!
//! Run it with `npm run test:speech` (see `scripts/speech.mjs`), which makes the synthetic material when there is none.
//! Input: a folder (`LW_SPEECH_DIR`) of 16 kHz mono wav files, each with the reference text beside it:
//! - `name.wav` + `name.txt`: one channel.
//! - `name.you.wav` and/or `name.others.wav` + `name.txt`: the two channels of one call (what `LW_KEEP_SPEECH_AUDIO=1`
//!   keeps), each cut on its own as a meeting does; the reference is the whole call in time order.
//!
//! Settings, all by environment so no default changes:
//! - `LW_SPEECH_CONFIGS`: configurations to run, comma separated, default all. A configuration is `A` (the final text of a
//!   live chunk as the app writes it now: chunks of 10–28 s, beam search of 5 with the temperature fallback) or letters
//!   joined by `+`: `O` the chunks and decoding of 1.0.0-beta.43 (cut at a pause of 600 ms, soft 12 s, hard 25 s; greedy),
//!   `B` longer chunks (pause 1100 ms, soft 20 s), `C` the previous text (last 200 characters of the same channel) as the
//!   initial prompt, `D` beam search of 5, `H` greedy decoding (`best_of` 5) with the fallback, `K` beam search of 3 (the
//!   two steps down of `Pacing`), `E` the language decided per stretch (the majority of a stretch of speech without a long
//!   pause, offline) instead of per chunk, `F` the names as the initial prompt, `G` Cohere Nano instead of Whisper, `R` the
//!   end-of-meeting pass (WhisperX's cut and merge into windows of up to 30 s, `chunker::Merger`). `best` combines the
//!   letters that lowered the WER alone. Example: `A,O,F,R+F`.
//! - `LW_SPEECH_NAMES`: the names of the call, comma separated: the prompt of `F` and the names of the focus list.
//! - `LW_SPEECH_MODELS`: a folder with the app's models layout (default: the preview app's, then the cache of the proofs
//!   of concept). The files are linked, never opened for writing, so the benchmark cannot damage them.
//! - `LW_SPEECH_OUT`: a file where the table is also written (tab separated).

use super::{
    chunker::{Chunk, Chunker, Merger, Rules},
    tests::Folder,
};
use crate::{
    meetings::models::{ModelStore, COHERE_ALIGNMENT, COHERE_TOKENIZER, COHERE_WEIGHTS, PARAKEET_DECODER, PARAKEET_ENCODER, PARAKEET_JOINER, PARAKEET_TOKENS, SPEECH, VOICE_ACTIVITY, VOICE_EMBEDDING, VOICE_SEGMENTATION},
    meetings::settings::TranscriptionEngine,
    platform::{Language, Listening, Tuning, SAMPLE_RATE},
};
use std::{
    collections::{HashMap, HashSet},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    time::Instant,
};

/// A pause longer than this ends a stretch of speech (for the language of `E`).
const STRETCH_GAP_MS: u64 = 4000;
/// How much of the previous text `C` hands on.
const CONTEXT_CHARS: usize = 200;
/// Words of every language that mean a greeting or a farewell.
const GREETINGS: &[&str] = &[
    "hola", "buenas", "buenos", "dias", "tardes", "noches", "gracias", "adios", "chao", "saludos", "bienvenidos", "bienvenidas", "bienvenido", "hasta", "luego", "hello", "hi", "hey", "morning", "afternoon", "evening", "bye", "thanks",
    "welcome",
];

#[derive(Clone, Debug)]
struct Config {
    name: String,
    rules: Rules,
    tuning: Tuning,
    context: bool,
    names: bool,
    stretch_language: bool,
    engine: TranscriptionEngine,
    /// The end-of-meeting pass: utterances merged into windows of up to 30 s.
    merged: bool,
}

impl Config {
    /// `A`, or letters joined by `+`.
    fn parse(name: &str) -> Option<Self> {
        let mut config = Self {
            name: name.to_owned(),
            rules: Rules::default(),
            tuning: Tuning::FINAL,
            context: false,
            names: false,
            stretch_language: false,
            engine: TranscriptionEngine::default(),
            merged: false,
        };
        for letter in name.split('+') {
            match letter {
                "A" => {}
                "B" => config.rules = Rules { pause_ms: 1100, soft_ms: 20_000, soft_pause_ms: 600, hard_ms: 25_000 },
                "C" => config.context = true,
                "D" => config.tuning = Tuning { beam: 5 },
                "H" => config.tuning = Tuning { beam: 1 },
                "K" => config.tuning = Tuning { beam: 3 },
                "O" => {
                    config.rules = Rules::UTTERANCE_CHUNKS;
                    config.tuning = Tuning::default();
                }
                "R" => config.merged = true,
                "E" => config.stretch_language = true,
                "F" => config.names = true,
                "G" => config.engine = TranscriptionEngine::CohereNano,
                "P" => config.engine = TranscriptionEngine::Parakeet,
                "W" => config.engine = TranscriptionEngine::Whisper,
                _ => return None,
            }
        }
        Some(config)
    }
}

/// One call to measure: its channels of audio and the reference.
struct Sample {
    channels: Vec<(&'static str, Vec<f32>)>,
    reference: String,
}

fn samples(folder: &Path) -> Vec<Sample> {
    let mut found: Vec<Sample> = Vec::new();
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".txt").map(str::to_owned))
        .collect();
    names.sort();
    for name in names {
        let read = |suffix: &str| std::fs::read(folder.join(format!("{name}{suffix}.wav"))).ok().map(|bytes| crate::platform::fake::wav_samples(&bytes));
        let mut channels = Vec::new();
        if let Some(audio) = read("") {
            channels.push(("others", audio));
        }
        if let Some(audio) = read(".you") {
            channels.push(("you", audio));
        }
        if let Some(audio) = read(".others") {
            channels.push(("others", audio));
        }
        if channels.is_empty() {
            continue;
        }
        let reference = std::fs::read_to_string(folder.join(format!("{name}.txt"))).unwrap_or_default();
        found.push(Sample { channels, reference });
    }
    found
}

/// A folder of links to the model files, so the real files are only ever read.
fn models(folder: &Path) -> Option<std::sync::Arc<ModelStore>> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let candidates: Vec<PathBuf> = std::env::var_os("LW_SPEECH_MODELS")
        .map(PathBuf::from)
        .into_iter()
        .chain([home.join("Library/Application Support/com.rendis.lazyworker.preview/models"), home.join("Library/Application Support/com.rendis.lazyworker/models")])
        .collect();
    let mut linked = HashSet::new();
    for root in candidates {
        for item in [&SPEECH, &COHERE_WEIGHTS, &COHERE_TOKENIZER, &COHERE_ALIGNMENT, &PARAKEET_ENCODER, &PARAKEET_DECODER, &PARAKEET_JOINER, &PARAKEET_TOKENS, &VOICE_SEGMENTATION, &VOICE_EMBEDDING, &VOICE_ACTIVITY] {
            let from = root.join(item.file);
            // An app of another version may have another file under this name.
            if linked.contains(item.file) || !from.metadata().is_ok_and(|meta| meta.len() == item.size) {
                continue;
            }
            let to = folder.join(item.file);
            std::fs::create_dir_all(to.parent()?).ok()?;
            symlink(from, to).ok()?;
            linked.insert(item.file);
        }
    }
    // The poc cache has Whisper and the voice models of an older layout.
    for (item, cached) in super::real_tests::CACHE {
        let from = home.join(".cache/lazy-worker-poc/models").join(cached);
        if linked.contains(item.file) || !from.metadata().is_ok_and(|meta| meta.len() == item.size) {
            continue;
        }
        let to = folder.join(item.file);
        std::fs::create_dir_all(to.parent()?).ok()?;
        symlink(from, to).ok()?;
        linked.insert(item.file);
    }
    let speech = if TranscriptionEngine::default() == TranscriptionEngine::Parakeet { &PARAKEET_ENCODER } else { &SPEECH };
    let required = [speech.file, VOICE_SEGMENTATION.file, VOICE_EMBEDDING.file, VOICE_ACTIVITY.file];
    if !required.iter().all(|file| linked.contains(file)) {
        eprintln!("skipped: the speech and voice models are not in LW_SPEECH_MODELS or in the preview app's folder");
        return None;
    }
    Some(ModelStore::new(folder.to_owned()))
}

// ---- Words and errors ----

fn fold(c: char) -> char {
    match c {
        'á' | 'à' | 'ä' => 'a',
        'é' | 'è' | 'ë' => 'e',
        'í' | 'ì' | 'ï' => 'i',
        'ó' | 'ò' | 'ö' => 'o',
        'ú' | 'ù' | 'ü' => 'u',
        _ => c,
    }
}

/// The words of a text as the benchmark compares them: lower case, no marks, accents folded (a missing accent is not a
/// misheard word), `ñ` kept.
fn words(text: &str) -> Vec<String> {
    let kept: String = text.to_lowercase().chars().map(fold).map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' }).collect();
    kept.split_whitespace().map(str::to_owned).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Verdict {
    Right,
    Wrong,
    Missing,
}

/// The edit distance of the words and what became of each word of the reference.
fn align(reference: &[String], heard: &[String]) -> (usize, Vec<Verdict>) {
    let (n, m) = (reference.len(), heard.len());
    let mut cost = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in cost.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, first) in cost[0].iter_mut().enumerate() {
        *first = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let same = usize::from(reference[i - 1] != heard[j - 1]);
            cost[i][j] = (cost[i - 1][j] + 1).min(cost[i][j - 1] + 1).min(cost[i - 1][j - 1] + same);
        }
    }
    let mut verdicts = vec![Verdict::Missing; n];
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && cost[i][j] == cost[i - 1][j - 1] + usize::from(reference[i - 1] != heard[j - 1]) {
            verdicts[i - 1] = if reference[i - 1] == heard[j - 1] { Verdict::Right } else { Verdict::Wrong };
            i -= 1;
            j -= 1;
        } else if i > 0 && cost[i][j] == cost[i - 1][j] + 1 {
            verdicts[i - 1] = Verdict::Missing;
            i -= 1;
        } else {
            j -= 1;
        }
    }
    (cost[n][m], verdicts)
}

#[derive(Default, Clone)]
struct Tally {
    words: usize,
    errors: usize,
}

impl Tally {
    fn add(&mut self, right: bool) {
        self.words += 1;
        self.errors += usize::from(!right);
    }

    fn percent(&self) -> String {
        if self.words == 0 {
            "-".to_owned()
        } else {
            format!("{:.1}", self.errors as f64 * 100.0 / self.words as f64)
        }
    }
}

#[derive(Default)]
struct Score {
    distance: usize,
    words: usize,
    short: Tally,
    greetings: Tally,
    names: Tally,
    audio_seconds: f64,
    model_seconds: f64,
    chunks: usize,
    chunk_seconds: f64,
    loops: usize,
}

impl Score {
    fn wer(&self) -> f64 {
        self.distance as f64 * 100.0 / self.words.max(1) as f64
    }

    fn rtf(&self) -> f64 {
        self.model_seconds / self.audio_seconds.max(1e-9)
    }
}

fn judge(score: &mut Score, reference: &str, heard: &str, names: &HashSet<String>) {
    let (reference, heard) = (words(reference), words(heard));
    let (distance, verdicts) = align(&reference, &heard);
    score.distance += distance;
    score.words += reference.len();
    for (word, verdict) in reference.iter().zip(verdicts) {
        let right = verdict == Verdict::Right;
        if word.chars().count() <= 3 {
            score.short.add(right);
        }
        if GREETINGS.contains(&word.as_str()) {
            score.greetings.add(right);
        }
        if names.contains(word) {
            score.names.add(right);
        }
    }
}

// ---- The run ----

/// A text that loops (the same word four times in a row) or repeats the one before is not context for the next chunk.
fn looping(text: &str, before: &str) -> bool {
    let spoken = words(text);
    (!text.is_empty() && text == before) || spoken.windows(4).any(|w| w.iter().all(|word| *word == w[0]))
}

/// The last `CONTEXT_CHARS` characters of a text, from the start of a word, as a prompt.
fn tail(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let from = chars.len().saturating_sub(CONTEXT_CHARS);
    let cut: String = chars[from..].iter().collect();
    let cut = if from > 0 { cut.split_once(' ').map_or(cut.as_str(), |(_, rest)| rest).to_owned() } else { cut };
    cut.trim().to_owned()
}

/// A prompt as the helper takes it: under its limit, at a character boundary.
fn fit(prompt: &str) -> String {
    let mut end = prompt.len().min(meetings_wire::MAX_PROMPT);
    while !prompt.is_char_boundary(end) {
        end -= 1;
    }
    prompt[..end].to_owned()
}

struct Piece {
    start_ms: u64,
    text: String,
    language: Option<String>,
    seconds: f64,
}

/// One channel through the chunker and the model, as the writer of a meeting does it (no voices, no joining).
fn run_channel(session: &mut dyn Listening, config: &Config, audio: &[f32], language: Language, names: &str, forced: Option<&[(u64, Language)]>, score: &mut Score) -> Vec<Piece> {
    let step = SAMPLE_RATE as usize / 50;
    let mut chunks: Vec<Chunk> = Vec::new();
    if config.merged {
        let mut merger = Merger::default();
        for (at, frame) in audio.chunks(step).enumerate() {
            chunks.extend(merger.push(at as u64 * 20, frame));
        }
        chunks.extend(merger.flush());
    } else {
        let mut chunker = Chunker::with(config.rules);
        for (at, frame) in audio.chunks(step).enumerate() {
            chunks.extend(chunker.push(at as u64 * 20, frame));
        }
        chunks.extend(chunker.flush());
    }
    let mut pieces: Vec<Piece> = Vec::new();
    // What the channel said lately, for `C`: cleared by a pause of half a minute and by a text that loops.
    let mut recent = String::new();
    let mut last_end = 0u64;
    for chunk in chunks {
        let seconds = chunk.samples.len() as f64 / f64::from(SAMPLE_RATE);
        let before = pieces.last().map(|piece| piece.text.clone()).unwrap_or_default();
        if chunk.start_ms.saturating_sub(last_end) > 30_000 {
            recent.clear();
        }
        let mut prompt = if config.names { names.to_owned() } else { String::new() };
        if config.context && !recent.is_empty() {
            let context = tail(&recent);
            prompt = if prompt.is_empty() { context } else { format!("{prompt}. {context}") };
        }
        let prompt = fit(&prompt);
        let language = forced.and_then(|stretches| stretches.iter().rev().find(|(start, _)| *start <= chunk.start_ms).map(|(_, language)| *language)).unwrap_or(language);
        let started = Instant::now();
        let heard = session.hear(&chunk.samples, language, false, &prompt).expect("the helper answers");
        score.model_seconds += started.elapsed().as_secs_f64();
        score.chunks += 1;
        score.chunk_seconds += seconds;
        let text = heard.phrases.iter().map(|phrase| phrase.text.trim()).filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ");
        if looping(&text, &before) {
            score.loops += 1;
            recent.clear();
        } else if !text.is_empty() {
            recent.push(' ');
            recent.push_str(&text);
        }
        last_end = chunk.start_ms + (seconds * 1000.0) as u64;
        let language_code = heard.phrases.first().and_then(|phrase| phrase.language.clone());
        pieces.push(Piece { start_ms: chunk.start_ms, text, language: language_code, seconds });
    }
    pieces
}

/// The language of each stretch of speech, from the languages that a first pass heard, weighted by their length: a stretch
/// is a run of chunks with no pause of `STRETCH_GAP_MS` between them. Where the stretch starts, from there on.
fn stretches(pieces: &[Piece]) -> Vec<(u64, Language)> {
    let mut out = Vec::new();
    let mut run: Vec<&Piece> = Vec::new();
    let close = |run: &mut Vec<&Piece>, out: &mut Vec<(u64, Language)>| {
        if let Some(first) = run.first() {
            let mut weight: HashMap<&str, f64> = HashMap::new();
            for piece in run.iter() {
                if let Some(code) = piece.language.as_deref() {
                    *weight.entry(code).or_default() += piece.seconds;
                }
            }
            let best = weight.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(code, _)| code);
            let language = match best {
                Some("es") => Language::Es,
                Some("en") => Language::En,
                _ => Language::Auto,
            };
            out.push((first.start_ms, language));
        }
        run.clear();
    };
    let mut end = 0u64;
    for piece in pieces {
        if !run.is_empty() && piece.start_ms > end + STRETCH_GAP_MS {
            close(&mut run, &mut out);
        }
        end = piece.start_ms + (piece.seconds * 1000.0) as u64;
        run.push(piece);
    }
    close(&mut run, &mut out);
    out
}

struct Outcome {
    name: String,
    score: Score,
}

fn run_config(sessions: &mut HashMap<TranscriptionEngine, Box<dyn Listening>>, config: &Config, all: &[Sample], language: Language, names: &[String], focus: &HashSet<String>) -> Outcome {
    let session = sessions.get_mut(&config.engine).expect("the session of the engine is open");
    session.tune(config.tuning);
    let prompt = names.join(", ");
    let mut score = Score::default();
    for sample in all {
        let mut heard: Vec<(u64, String)> = Vec::new();
        for (_, audio) in &sample.channels {
            score.audio_seconds += audio.len() as f64 / f64::from(SAMPLE_RATE);
            let forced = config.stretch_language.then(|| {
                // The first pass is the app's own setting on this channel: its languages are what the stretches vote on.
                let mut first = Score::default();
                stretches(&run_channel(session.as_mut(), &Config { stretch_language: false, ..config.clone() }, audio, language, &prompt, None, &mut first))
            });
            let pieces = run_channel(session.as_mut(), config, audio, language, &prompt, forced.as_deref(), &mut score);
            heard.extend(pieces.into_iter().map(|piece| (piece.start_ms, piece.text)));
        }
        heard.sort_by_key(|(start, _)| *start);
        let text = heard.into_iter().map(|(_, text)| text).collect::<Vec<_>>().join(" ");
        judge(&mut score, &sample.reference, &text, focus);
    }
    // The first pass of `E` is a measurement of its own, not part of the time that the configuration needs.
    Outcome { name: config.name.clone(), score }
}

fn table(outcomes: &[Outcome]) -> String {
    let mut out = String::from("config\tWER %\tshort %\tgreet %\tnames %\tRTF\tchunks\tavg chunk s\tloops\tfocus words (short/greet/names)\n");
    for Outcome { name, score } in outcomes {
        out.push_str(&format!(
            "{name}\t{:.1}\t{}\t{}\t{}\t{:.3}\t{}\t{:.1}\t{}\t{}/{}/{}\n",
            score.wer(),
            score.short.percent(),
            score.greetings.percent(),
            score.names.percent(),
            score.rtf(),
            score.chunks,
            score.chunk_seconds / score.chunks.max(1) as f64,
            score.loops,
            score.short.words,
            score.greetings.words,
            score.names.words
        ));
    }
    out
}

#[test]
fn the_wer_and_the_focus_words_count_what_they_should() {
    let names: HashSet<String> = ["jimmy".to_owned()].into();
    let mut score = Score::default();
    judge(&mut score, "Hola, Jimmy. ¿Sí o no? Está bien", "hola yimi si no esta bien", &names);
    // Reference words: hola jimmy si o no esta bien. Heard: hola yimi si no esta bien: "jimmy" is wrong, "o" is missing.
    assert_eq!((score.words, score.distance), (7, 2));
    assert_eq!((score.greetings.words, score.greetings.errors), (1, 0));
    assert_eq!((score.names.words, score.names.errors), (1, 1));
    // Short words: si, o, no.
    assert_eq!((score.short.words, score.short.errors), (3, 1));
    assert_eq!(tail("uno dos tres cuatro").as_str(), "uno dos tres cuatro");
    assert!(looping("no no no no", "") && looping("hola", "hola") && !looping("sí sí claro", ""));
}

#[test]
fn the_stretch_takes_the_language_that_most_of_its_audio_was_in() {
    let piece = |start_ms: u64, language: &str, seconds: f64| Piece { start_ms, text: "x".into(), language: Some(language.into()), seconds };
    // A Spanish stretch with a short English chunk, then a long pause, then an English stretch.
    let pieces = [piece(0, "es", 6.0), piece(7000, "en", 1.0), piece(9000, "es", 3.0), piece(40_000, "en", 5.0)];
    assert_eq!(stretches(&pieces), vec![(0, Language::Es), (40_000, Language::En)]);
}

#[test]
#[ignore = "runs the real models on your audio, alone: npm run test:speech"]
fn the_speech_benchmark() {
    let Some(input) = std::env::var_os("LW_SPEECH_DIR").map(PathBuf::from) else {
        eprintln!("skipped: LW_SPEECH_DIR is not set (use npm run test:speech)");
        return;
    };
    let all = samples(&input);
    assert!(!all.is_empty(), "no name.wav with a name.txt in {}", input.display());
    let folder = Folder(crate::test_support::temp_root().join(format!("lw-speech-bench-{}", std::process::id())));
    let Some(store) = models(&folder.0) else { return };
    let names: Vec<String> = std::env::var("LW_SPEECH_NAMES").unwrap_or_default().split(',').map(|name| name.trim().to_owned()).filter(|name| !name.is_empty()).collect();
    let focus: HashSet<String> = names.iter().flat_map(|name| words(name)).collect();
    let language = match std::env::var("LW_SPEECH_LANG").as_deref() {
        Ok("es") => Language::Es,
        Ok("en") => Language::En,
        _ => Language::Auto,
    };
    let wanted = std::env::var("LW_SPEECH_CONFIGS").unwrap_or_else(|_| "A,B,C,D,E,F,G,best".into());
    let mut configs: Vec<Config> = Vec::new();
    let mut want_best = false;
    for name in wanted.split(',').map(str::trim).filter(|name| !name.is_empty()) {
        if name == "best" {
            want_best = true;
        } else {
            configs.push(Config::parse(name).unwrap_or_else(|| panic!("unknown configuration {name}")));
        }
    }
    if configs.iter().any(|config| config.name != "A") && !configs.iter().any(|config| config.name == "A") {
        configs.insert(0, Config::parse("A").unwrap());
    }
    // The sessions: one per engine that a configuration needs, opened once.
    let mut sessions: HashMap<TranscriptionEngine, Box<dyn Listening>> = HashMap::new();
    let mut outcomes: Vec<Outcome> = Vec::new();
    let engines: HashSet<TranscriptionEngine> = configs.iter().map(|config| config.engine).chain(std::iter::once(TranscriptionEngine::default())).collect();
    let mut skipped: HashSet<TranscriptionEngine> = HashSet::new();
    for engine in engines {
        match store.open_for(engine, language).and_then(|files| crate::platform::system().transcriber.open(files)) {
            Ok(session) => {
                sessions.insert(engine, session);
            }
            Err(code) => {
                eprintln!("skipped {engine:?}: {code}");
                skipped.insert(engine);
            }
        }
    }
    // The first reading of a session compiles the Metal kernels: it is not part of any configuration's time.
    for (engine, session) in sessions.iter_mut() {
        eprintln!("warming up {engine:?} ...");
        let mut ignored = Score::default();
        let warm = Config { engine: *engine, ..Config::parse("A").unwrap() };
        let _ = run_channel(session.as_mut(), &warm, &all[0].channels[0].1[..all[0].channels[0].1.len().min(20 * SAMPLE_RATE as usize)], language, "", None, &mut ignored);
    }
    let started = Instant::now();
    for config in &configs {
        if skipped.contains(&config.engine) {
            continue;
        }
        eprintln!("running {} ...", config.name);
        outcomes.push(run_config(&mut sessions, config, &all, language, &names, &focus));
    }
    if want_best {
        // The letters that lowered the WER of A by themselves, together.
        let base = outcomes.iter().find(|outcome| outcome.name == "A").map(|outcome| outcome.score.wer());
        let better: Vec<&str> = outcomes
            .iter()
            .filter(|outcome| outcome.name.len() == 1 && outcome.name != "A" && outcome.name != "G")
            .filter(|outcome| base.is_some_and(|base| outcome.score.wer() < base))
            .map(|outcome| outcome.name.as_str())
            .collect();
        if better.len() > 1 {
            let combo = Config::parse(&better.join("+")).unwrap();
            eprintln!("running best = {} ...", combo.name);
            let mut outcome = run_config(&mut sessions, &combo, &all, language, &names, &focus);
            outcome.name = format!("best ({})", combo.name);
            outcomes.push(outcome);
        } else {
            eprintln!("best: {} letter(s) lowered the WER alone, so there is nothing to combine", better.len());
        }
    }
    let report = table(&outcomes);
    eprintln!(
        "\nSPEECH BENCHMARK: {} sample(s), {:.0} s of audio, language {language:?}, names {names:?}, took {:.0} s\n{report}",
        all.len(),
        outcomes.first().map_or(0.0, |outcome| outcome.score.audio_seconds),
        started.elapsed().as_secs_f64()
    );
    if let Some(out) = std::env::var_os("LW_SPEECH_OUT") {
        std::fs::write(out, report).expect("the table is written");
    }
}

/// The whole path on the benchmark's audio, as a meeting runs it: the reader, the chunker, the real helper, the vault, the
/// sealed audio and the end-of-meeting pass. Prints the WER of the live text and of the text after the pass, the time of
/// the pass, and checks that no audio is left. `LW_SPEECH_DIR=<folder of the synthetic call> cargo test ... the_whole_path`.
#[test]
#[ignore = "runs the real models on your audio, alone"]
fn the_whole_path_writes_live_chunks_then_the_end_pass_and_keeps_no_audio() {
    use super::{audio::AudioStore, Event, Transcription};
    use crate::meetings::{capture::{Frame, Signal, Speaker}, settings::Settings, vault::{Segment, Vault}};
    use std::{
        collections::BTreeMap,
        sync::{Arc, Mutex},
        time::Duration,
    };
    let Some(input) = std::env::var_os("LW_SPEECH_DIR").map(PathBuf::from) else {
        eprintln!("skipped: LW_SPEECH_DIR is not set");
        return;
    };
    let all = samples(&input);
    let folder = Folder(crate::test_support::temp_root().join(format!("lw-speech-path-{}", std::process::id())));
    let Some(store) = models(&folder.0) else { return };
    let names: Vec<String> = std::env::var("LW_SPEECH_NAMES").unwrap_or_else(|_| "Hugo Luis,Jimmy,Petra".into()).split(',').map(|name| name.trim().to_owned()).collect();
    let focus: HashSet<String> = names.iter().flat_map(|name| words(name)).collect();
    let (mut live_score, mut final_score) = (Score::default(), Score::default());
    let mut pass_seconds = 0.0;
    for (n, sample) in all.iter().enumerate() {
        let system = crate::platform::fake::system();
        let vault = Arc::new(Vault::new(folder.0.join(format!("meetings-{n}")), system.secrets, system.verification, system.session_activity));
        vault.unlock(false).unwrap();
        vault.put_glossary(&names).unwrap();
        let files = store.clone();
        let transcription = Transcription::new(crate::platform::system().transcriber, vault.clone(), Arc::new(move |settings| files.open_for(settings.transcription_engine, settings.language())));
        transcription.set_settings(Arc::new(Settings::default));
        let kept = AudioStore::open(folder.0.join("meeting-audio"));
        transcription.set_audio(kept.clone());
        let events: Arc<Mutex<Vec<(Instant, Event)>>> = Arc::default();
        let sink = events.clone();
        transcription.set_events(Arc::new(move |event| sink.lock().unwrap().push((Instant::now(), event))));
        let id = super::tests::meeting(&vault);
        let stream = (transcription.consumer())(&id, Arc::default()).unwrap();
        let step = SAMPLE_RATE as usize / 50;
        let longest = sample.channels.iter().map(|(_, audio)| audio.len()).max().unwrap_or(0);
        for i in 0..longest.div_ceil(step) {
            for (channel, audio) in &sample.channels {
                let speaker = if *channel == "you" { Speaker::You } else { Speaker::Others };
                if let Some(part) = audio.get(i * step..((i + 1) * step).min(audio.len())).filter(|part| !part.is_empty()) {
                    stream.send(Signal::Audio(Frame { speaker, start_ms: i as u64 * 20, samples: part.to_vec() })).unwrap();
                }
            }
            // A little slower than nothing, so the writer reads chunks while the audio comes, as it does live.
            if i % 50 == 0 {
                std::thread::sleep(Duration::from_millis(40));
            }
        }
        assert!(kept.holds(&id), "the audio waits for the pass");
        stream.send(Signal::Ended { at_ms: longest.div_ceil(step) as u64 * 20 }).unwrap();
        let waited = Instant::now();
        while !events.lock().unwrap().iter().any(|(_, event)| matches!(event, Event::State { state: "done" | "incomplete", .. })) {
            assert!(waited.elapsed() < Duration::from_secs(900), "the transcription did not end");
            std::thread::sleep(Duration::from_millis(50));
        }
        let events = events.lock().unwrap().clone();
        let mut live: BTreeMap<u64, Segment> = BTreeMap::new();
        for (_, event) in &events {
            if let Event::Segments { segments, .. } = event {
                live.extend(segments.iter().map(|segment| (segment.id, segment.clone())));
            }
        }
        let at = |wanted: &str| events.iter().find_map(|(at, event)| matches!(event, Event::State { state, .. } if *state == wanted).then_some(*at));
        let replaced = events.iter().any(|(_, event)| matches!(event, Event::Replaced { .. }));
        let seconds = at("done").zip(at("improving")).map_or(0.0, |(done, improving)| done.duration_since(improving).as_secs_f64());
        pass_seconds += seconds;
        let as_text = |segments: &mut Vec<Segment>| {
            segments.sort_by_key(|segment| segment.start_ms);
            segments.iter().map(|segment| segment.text.as_str()).collect::<Vec<_>>().join(" ")
        };
        let live_text = as_text(&mut live.into_values().collect());
        let doc = vault.read(&id).unwrap();
        let final_text = as_text(&mut doc.segments.clone());
        for (score, text) in [(&mut live_score, &live_text), (&mut final_score, &final_text)] {
            score.audio_seconds += longest as f64 / f64::from(SAMPLE_RATE);
            judge(score, &sample.reference, text, &focus);
        }
        eprintln!("sample {n}: replaced={replaced} improve_failed={} pass {seconds:.1} s\n  live:  {live_text}\n  final: {final_text}", doc.improve_failed);
        assert!(replaced && !doc.improve_failed && !doc.improving, "the pass ran");
        assert!(!kept.holds(&id));
        assert_eq!(std::fs::read_dir(folder.0.join("meeting-audio")).map(|entries| entries.count()).unwrap_or(0), 0, "no audio is left once the meeting is processed");
    }
    eprintln!(
        "\nWHOLE PATH: {} sample(s), {:.0} s of audio\nlive:  WER {:.1} %, short {} %, names {} %\nfinal: WER {:.1} %, short {} %, names {} %\nend pass: {:.1} s, RTF {:.3}",
        all.len(),
        final_score.audio_seconds,
        live_score.wer(),
        live_score.short.percent(),
        live_score.names.percent(),
        final_score.wer(),
        final_score.short.percent(),
        final_score.names.percent(),
        pass_seconds,
        pass_seconds / final_score.audio_seconds.max(1e-9)
    );
}
