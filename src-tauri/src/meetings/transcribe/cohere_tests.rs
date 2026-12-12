//! Tests of both local transcribers on the same public recordings and identical cuts per pair.

use super::{
    chunker::{Chunk, Chunker},
    real_tests::{clip, models, wer},
    tests::Folder,
};

#[path = "cohere_tests/attribution.rs"]
mod attribution;
use crate::{
    meetings::{
        models::{ModelStore, COHERE_ALIGNMENT, COHERE_TOKENIZER, COHERE_WEIGHTS},
        settings::TranscriptionEngine,
    },
    platform::{fake, Language, SAMPLE_RATE},
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

pub(super) fn add_models(folder: &Path) -> Option<()> {
    let Some(cache) = std::env::var_os("LW_MEETING_TEST_COHERE").map(PathBuf::from) else {
        eprintln!(
            "skipped: point LW_MEETING_TEST_COHERE at a folder with the three Cohere model files"
        );
        return None;
    };
    for item in [&COHERE_WEIGHTS, &COHERE_TOKENIZER, &COHERE_ALIGNMENT] {
        let from = cache.join(item.file);
        assert!(from.is_file(), "missing model {}", from.display());
        let to = folder.join(item.file);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::hard_link(from, to)
            .expect("the Cohere model cache and the test folder must share a filesystem");
    }
    Some(())
}

#[test]
#[ignore = "runs the real models, alone: npm run test:models"]
fn cohere_nano_and_whisper_read_the_same_english_spanish_and_mixed_speech() {
    let folder = Folder(crate::test_support::fresh_path("lw-models-cohere"));
    let Some(store) = models(&folder.0) else {
        return;
    };
    if add_models(&folder.0).is_none() {
        return;
    }
    for engine in [
        TranscriptionEngine::Whisper,
        TranscriptionEngine::CohereNano,
    ] {
        for (code, language) in [
            ("en", Language::En),
            ("es", Language::Es),
            ("mix", Language::Auto),
        ] {
            let (samples, reference) = clip(&format!("smoke-{code}"));
            let (error, speed) = read(
                &store,
                engine,
                language,
                &samples,
                &reference,
                &chunks(&samples),
            );
            eprintln!(
                "{engine:?}, {code}: WER {:.1}%, RTF {speed:.3}",
                error * 100.0
            );
            assert!(
                error < 0.2,
                "{engine:?}, {code}: WER {:.1}%, RTF {speed:.3}",
                error * 100.0
            );
        }
    }
}

#[test]
#[ignore = "compares real model WER and speed on pinned AMI and VoxPopuli speech"]
fn compare_local_transcribers_on_public_meeting_speech() {
    let folder = Folder(crate::test_support::fresh_path("lw-models-cohere-corpus"));
    let Some(store) = models(&folder.0) else {
        return;
    };
    if add_models(&folder.0).is_none() {
        return;
    }
    let cache = std::env::var_os("P1_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").expect("home dir"))
                .join(".cache/lazy-worker-poc/data")
        });
    for (name, language) in [
        ("en-ami", Language::En),
        ("es-voxpopuli", Language::Es),
        ("mix", Language::Auto),
    ] {
        let samples = fake::wav_samples(&fixture(&cache, &format!("{name}.wav")));
        let reference = String::from_utf8(fixture(&cache, &format!("{name}.txt"))).unwrap();
        for (cut, blocks) in [
            ("current", chunks(&samples)),
            ("pauses", pause_chunks(&samples)),
        ] {
            for engine in [
                TranscriptionEngine::Whisper,
                TranscriptionEngine::CohereNano,
            ] {
                let (error, speed) = read(&store, engine, language, &samples, &reference, &blocks);
                eprintln!(
                    "{name}, {engine:?}, {cut}: WER {:.1}%, RTF {speed:.3}",
                    error * 100.0
                );
            }
        }
    }
}

fn fixture(cache: &Path, name: &str) -> Vec<u8> {
    let lock: serde_json::Value =
        serde_json::from_str(include_str!("../../../../poc/meetings/p1-models/data.lock")).unwrap();
    let pin = lock["built"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["file"] == name)
        .expect("fixture in data.lock");
    let data = fs::read(cache.join(name)).unwrap_or_else(|error| {
        panic!(
            "read pinned speech fixture {name} in {}: {error}",
            cache.display()
        )
    });
    assert_eq!(Some(data.len() as u64), pin["size"].as_u64(), "{name} size");
    assert_eq!(
        format!("{:x}", Sha256::digest(&data)),
        pin["sha256"].as_str().unwrap(),
        "{name} SHA-256"
    );
    data
}

fn read(
    store: &ModelStore,
    engine: TranscriptionEngine,
    language: Language,
    samples: &[f32],
    reference: &str,
    blocks: &[Chunk],
) -> (f64, f64) {
    let files = store
        .open_for(engine, language)
        .expect("the models pass their pinned hashes");
    let mut session = crate::platform::system()
        .transcriber
        .open(files)
        .expect("the sandboxed model helper starts");
    assert!(session
        .hear(&vec![0.0; SAMPLE_RATE as usize], language, true, "")
        .unwrap()
        .phrases
        .is_empty());
    let mut text = Vec::new();
    let mut languages = std::collections::HashSet::new();
    let mut latencies = Vec::with_capacity(blocks.len());
    let allowed = language.allowed();
    for chunk in blocks {
        let started = Instant::now();
        let heard = session
            .hear(&chunk.samples, language, false, "")
            .expect("the helper reads the chunk");
        latencies.push(started.elapsed());
        let clip_ms = chunk.samples.len() as u64 * 1000 / u64::from(SAMPLE_RATE);
        for phrase in heard.phrases {
            assert!(
                phrase.start_ms <= phrase.end_ms,
                "a phrase ends before it starts"
            );
            if engine == TranscriptionEngine::CohereNano {
                assert!(
                    phrase.end_ms <= clip_ms,
                    "a Cohere phrase is outside its audio"
                );
            }
            let said = phrase
                .language
                .expect("the model reports the languages the guard chose");
            assert!(
                allowed.contains(&said),
                "a phrase uses a language outside the selected set"
            );
            languages.insert(said);
            text.push(phrase.text);
        }
    }
    assert!(!text.is_empty(), "speech must produce a transcript");
    assert_eq!(
        languages.len(),
        allowed.len(),
        "the model read the fixture in every expected language"
    );
    // Time at the recognition boundary only, excluding model loading, audio accumulation and the final voice pass.
    latencies.sort_unstable();
    let seconds: f64 = latencies
        .iter()
        .map(|duration| duration.as_secs_f64())
        .sum();
    let percentile = |p: usize| latencies[(latencies.len() * p).div_ceil(100) - 1].as_millis();
    eprintln!(
        "{} blocks, ASR p50 {} ms, p95 {} ms",
        blocks.len(),
        percentile(50),
        percentile(95)
    );
    (
        wer(reference, &text.join(" ")),
        seconds / (samples.len() as f64 / f64::from(SAMPLE_RATE)),
    )
}

fn chunks(samples: &[f32]) -> Vec<Chunk> {
    let mut audio = Chunker::default();
    let step = SAMPLE_RATE as usize / 50;
    let mut chunks = Vec::new();
    for (i, frame) in samples.chunks(step).enumerate() {
        chunks.extend(audio.push(i as u64 * 20, frame));
    }
    chunks.extend(audio.flush());
    chunks
}

/// Offline comparison inspired by the pause policy in Bouliw/earshot at c7d463cd.
/// Use the app's 20 ms frames and the very same Silero + recognizer path in both arms.
/// No decoder backpressure here. This policy is never selected for a live recording.
fn pause_chunks(samples: &[f32]) -> Vec<Chunk> {
    let rate = SAMPLE_RATE as usize;
    let step = rate / 50;
    let voiced = |slice: &[f32]| energy(slice) > 0.004_f32.powi(2) * slice.len() as f32;
    let (mut start, mut silence, mut speech) = (0, 0, false);
    let mut blocks = Vec::new();
    for (i, frame) in samples.chunks(step).enumerate() {
        if voiced(frame) {
            speech = true;
            silence = 0;
        } else {
            silence += frame.len();
        }
        let end = i * step + frame.len();
        let elapsed = end - start;
        if !speech && elapsed > rate * 2 {
            start = end;
            silence = 0;
            continue;
        }
        let paused = elapsed > 3 * rate && silence >= rate * 6 / 10;
        if !speech || (!paused && elapsed <= 25 * rate && end != samples.len()) {
            continue;
        }
        let mut cut = end;
        if elapsed > 25 * rate && silence < rate * 3 / 10 && end < samples.len() {
            let span = rate / 10;
            let from = end - 5 * rate;
            let (quiet, _) = samples[from..end]
                .chunks_exact(span)
                .enumerate()
                .map(|(index, part)| (index, energy(part)))
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .unwrap();
            cut = from + quiet * span + span / 2;
        }
        blocks.push(Chunk {
            start_ms: (start * 1000 / rate) as u64,
            samples: samples[start..cut].to_vec(),
        });
        start = cut;
        speech = voiced(&samples[start..end]);
        silence = 0;
    }
    blocks
}

fn energy(samples: &[f32]) -> f32 {
    samples.iter().map(|value| value * value).sum()
}

#[test]
fn alternate_cuts_keep_all_the_speech_through_a_pause_and_a_forced_cut() {
    let rate = SAMPLE_RATE as usize;
    let mut audio = vec![0.1; rate * 35];
    audio[4 * rate..5 * rate].fill(0.0);
    audio[26 * rate..27 * rate].fill(0.001);
    let split = pause_chunks(&audio);
    assert_eq!(split.len(), 3);
    assert_eq!(split[1].start_ms, 4600);
    assert!((26_000..27_000).contains(&split[2].start_ms));
    assert!(split.into_iter().flat_map(|block| block.samples).eq(audio));
    assert!(pause_chunks(&vec![0.0; rate * 10]).is_empty());
}
