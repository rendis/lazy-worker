//! Paired attribution on the same four-speaker AMI excerpt. Compare the same correctly recognized reference words in
//! both runs, before and after the app's final speaker pass. No live refresh scheduling or audio capture is involved.

use super::super::{
    speakers::Refresh, tests::meeting, words, Chunk, Events, Ledger, Segment, Settings, Speaker,
    Transcription, Vault, Warn,
};
use super::{add_models, chunks, fixture, models, Folder, ModelStore, TranscriptionEngine};
use crate::{
    meetings::{models::SPEAKERS, settings::SpokenLanguage},
    platform::{self, fake, Turn, SAMPLE_RATE},
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

// All four speakers have multiple turns and over 100 annotated words in this fixed excerpt.
const START_S: usize = 660;
const END_S: usize = 900;
const SPEAKER_COUNT: usize = 4;
// An app phrase timestamps a span, not its individual words. Allow a small boundary margin in either direction.
const MATCH_MARGIN_MS: u64 = 500;

#[derive(Deserialize)]
struct AmiTurn {
    speaker: String,
    words: Vec<(String, f64, f64)>,
}

struct Reference {
    word: String,
    midpoint_ms: u64,
    speaker: usize,
}

#[test]
#[ignore = "runs the real speech and voice models on a pinned public AMI excerpt"]
fn compare_ami_speaker_attribution_whisper_and_cohere() {
    let folder = Folder(crate::test_support::fresh_path("lw-ami-attribution-models"));
    let store =
        models(&folder.0).expect("the existing Whisper and voice model cache and smoke fixtures");
    add_models(&folder.0).expect("set LW_MEETING_TEST_COHERE to the verified Nano cache");
    let cache = std::env::var_os("P1_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").expect("home directory"))
                .join(".cache/lazy-worker-poc/data")
        });
    let audio = fake::wav_samples(&fixture(&cache, "en-ami.wav"));
    let audio = &audio[START_S * SAMPLE_RATE as usize..END_S * SAMPLE_RATE as usize];
    let reference = reference(&fixture(&cache, "en-ami.turns.json"));
    assert!((0..SPEAKER_COUNT).all(|speaker| reference.iter().any(|word| word.speaker == speaker)));

    let shared_chunks = chunks(audio);
    let turns = final_turns(&store, &folder.0, audio);
    let (whisper_live, whisper_final) = transcribe(
        &store,
        TranscriptionEngine::Whisper,
        &shared_chunks,
        turns.as_deref(),
    );
    let (cohere_live, cohere_final) = transcribe(
        &store,
        TranscriptionEngine::CohereNano,
        &shared_chunks,
        turns.as_deref(),
    );
    let whisper_matches = align(&reference, &whisper_live);
    let cohere_matches = align(&reference, &cohere_live);
    let paired: Vec<_> = whisper_matches
        .iter()
        .zip(&cohere_matches)
        .map(|(w, c)| w.is_some() && c.is_some())
        .collect();
    let common = paired.iter().filter(|pair| **pair).count();
    assert!(common > 0, "no common correct words to score");
    let mut per_speaker = [0; SPEAKER_COUNT];
    for (word, keep) in reference.iter().zip(&paired) {
        per_speaker[word.speaker] += usize::from(*keep);
    }
    eprintln!(
        "AMI ES2004a {START_S}–{END_S}s, {} chunks, {} reference words, {} aligned Whisper, {} aligned Nano, {common} common",
        shared_chunks.len(), reference.len(), whisper_matches.iter().flatten().count(), cohere_matches.iter().flatten().count(),
    );
    eprintln!("Common words per AMI speaker A/B/C/D: {per_speaker:?}");
    for (engine, matches, live, final_segments) in [
        ("Whisper", &whisper_matches, &whisper_live, &whisper_final),
        ("Cohere Nano", &cohere_matches, &cohere_live, &cohere_final),
    ] {
        assert_eq!(live.len(), final_segments.len());
        assert!(
            live.iter()
                .zip(final_segments)
                .all(|(live, final_segment)| {
                    (live.id, live.start_ms, live.end_ms, &live.text)
                        == (
                            final_segment.id,
                            final_segment.start_ms,
                            final_segment.end_ms,
                            &final_segment.text,
                        )
                }),
            "the speaker pass must not change the text or its timing"
        );
        report(engine, "original", &reference, matches, &paired, live);
        report(
            engine,
            "final",
            &reference,
            matches,
            &paired,
            final_segments,
        );
    }
    assert!(
        per_speaker.iter().all(|count| *count > 0),
        "at least one AMI speaker has no comparable words"
    );
}

fn reference(data: &[u8]) -> Vec<Reference> {
    let parsed: Vec<AmiTurn> = serde_json::from_slice(data).expect("AMI speaker turns");
    let mut reference = Vec::new();
    for turn in parsed {
        let speaker = ["A", "B", "C", "D"]
            .iter()
            .position(|id| *id == turn.speaker)
            .expect("known AMI speaker");
        for (text, start, end) in turn.words {
            let midpoint = (start + end) / 2.0;
            if (START_S as f64..END_S as f64).contains(&midpoint) {
                let midpoint_ms = ((midpoint - START_S as f64) * 1000.0).round() as u64;
                reference.extend(words(&text).into_iter().map(|word| Reference {
                    word,
                    midpoint_ms,
                    speaker,
                }));
            }
        }
    }
    reference.sort_by_key(|word| word.midpoint_ms);
    reference
}

fn final_turns(store: &ModelStore, folder: &Path, audio: &[f32]) -> Option<Vec<Turn>> {
    let Some(cache) = std::env::var_os("LW_MEETING_TEST_SPEAKERS").map(PathBuf::from) else {
        eprintln!("Final labels use the app's built-in pyannote/WeSpeaker fallback (set LW_MEETING_TEST_SPEAKERS for FluidAudio).");
        return None;
    };
    for item in SPEAKERS {
        let to = folder.join(item.file);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        let relative = item
            .file
            .strip_prefix("speakers/")
            .expect("speaker model path");
        fs::copy(cache.join(relative), to).unwrap_or_else(|error| {
            panic!("copy {} from the FluidAudio cache: {error}", item.file)
        });
    }
    let mut speaker = platform::system()
        .speakers
        .open(store.open_speakers().expect("verified FluidAudio files"))
        .expect("open the real FluidAudio helper");
    for block in audio.chunks(SAMPLE_RATE as usize) {
        speaker
            .listen(block)
            .expect("feed contiguous audio to FluidAudio");
    }
    let turns = speaker.diarize().expect("final FluidAudio diarization");
    assert!(!turns.is_empty(), "FluidAudio returned no turns");
    eprintln!("Final labels use the same FluidAudio turns for both recognizers.");
    Some(turns)
}

fn transcribe(
    store: &Arc<ModelStore>,
    engine: TranscriptionEngine,
    chunks: &[Chunk],
    turns: Option<&[Turn]>,
) -> (Vec<Segment>, Vec<Segment>) {
    let folder = Folder(crate::test_support::fresh_path("lw-ami-attribution-vault"));
    let system = fake::system();
    let vault = Arc::new(Vault::new(
        folder.0.join("meetings"),
        system.secrets,
        system.verification,
        system.session_activity,
    ));
    vault
        .unlock(false)
        .expect("unlock the test vault with its fake key store");
    let id = meeting(&vault);
    let files = store.clone();
    let transcription = Transcription::new(
        platform::system().transcriber,
        vault.clone(),
        Arc::new(move |settings| {
            files.open_for(settings.transcription_engine, settings.language())
        }),
    );
    let settings = Settings {
        spoken_language: SpokenLanguage::En,
        transcription_engine: engine,
        ..Settings::default()
    };
    let mut session = transcription
        .open(&settings)
        .expect("open the real transcriber");
    let events: Events = Arc::new(|_| {});
    let warn: Warn = Arc::new(|code| panic!("cannot save the test transcript: {code}"));
    let mut ledger = Ledger::default();
    // Run the same writer stages synchronously so speed does not decide which chunks are compared.
    for chunk in chunks {
        let due = ledger.release(chunk.start_ms);
        transcription.keep(&id, &mut ledger, due, &events, &warn);
        let heard = session
            .hear(&chunk.samples, platform::Language::En, true, "")
            .unwrap_or_else(|code| panic!("{engine:?} at {} ms: {code}", chunk.start_ms));
        let segments = ledger.segments(Speaker::Others, chunk, heard);
        transcription.keep(&id, &mut ledger, segments, &events, &warn);
    }
    let rest = ledger.flush();
    transcription.keep(&id, &mut ledger, rest, &events, &warn);
    let original = vault.read(&id).expect("original segments").segments;
    if let Some(turns) = turns {
        let refresh = Refresh {
            generation: 1,
            turns: turns.to_vec(),
        };
        transcription.apply(&id, &mut ledger, &refresh, &events, true);
    } else {
        transcription.finish(&id, &mut ledger, &events);
    }
    (original, vault.read(&id).expect("final segments").segments)
}

fn align(reference: &[Reference], segments: &[Segment]) -> Vec<Option<usize>> {
    let hypothesis: Vec<_> = segments
        .iter()
        .enumerate()
        .flat_map(|(index, segment)| {
            words(&segment.text)
                .into_iter()
                .map(move |word| (word, index))
        })
        .collect();
    // Time-constrained longest common subsequence. With equally many matches, prefer the smaller total distance
    // outside the phrase spans. Neither the AMI label nor the app's label can influence this alignment.
    let width = hypothesis.len() + 1;
    let mut scores = vec![(0usize, 0i64); (reference.len() + 1) * width];
    let diagonal = |i: usize, j: usize, scores: &[(usize, i64)]| {
        let expected = &reference[i - 1];
        let (word, segment) = &hypothesis[j - 1];
        let phrase = &segments[*segment];
        let distance = phrase
            .start_ms
            .saturating_sub(expected.midpoint_ms)
            .max(expected.midpoint_ms.saturating_sub(phrase.end_ms));
        (expected.word == *word && distance <= MATCH_MARGIN_MS).then(|| {
            let (count, time) = scores[(i - 1) * width + j - 1];
            (count + 1, time - distance as i64)
        })
    };
    for i in 1..=reference.len() {
        for j in 1..=hypothesis.len() {
            let best = scores[(i - 1) * width + j].max(scores[i * width + j - 1]);
            scores[i * width + j] = diagonal(i, j, &scores).map_or(best, |score| best.max(score));
        }
    }
    let mut matched = vec![None; reference.len()];
    let (mut i, mut j) = (reference.len(), hypothesis.len());
    while i > 0 && j > 0 {
        let score = scores[i * width + j];
        if diagonal(i, j, &scores) == Some(score) {
            matched[i - 1] = Some(hypothesis[j - 1].1);
            i -= 1;
            j -= 1;
        } else if scores[(i - 1) * width + j] == score {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    matched
}

fn optimum<'a>(
    mapping: &BTreeMap<&'a str, [usize; SPEAKER_COUNT]>,
) -> (usize, [Option<&'a str>; SPEAKER_COUNT]) {
    // Exact one-to-one assignment. Each bit says a reference speaker already has one app label.
    // Reverse traversal ensures the same app label can be used only once. The sorted keys make ties reproducible.
    let mut best = [None; 1 << SPEAKER_COUNT];
    best[0] = Some((0usize, [None; SPEAKER_COUNT]));
    for (&label, weights) in mapping {
        for mask in (0..best.len()).rev() {
            let Some((score, assigned)) = best[mask] else {
                continue;
            };
            for (id, &weight) in weights.iter().enumerate() {
                let bit = 1 << id;
                if weight > 0 && mask & bit == 0 {
                    let next = &mut best[mask | bit];
                    let mut assigned = assigned;
                    assigned[id] = Some(label);
                    *next = (*next).max(Some((score + weight, assigned)));
                }
            }
        }
    }
    best.into_iter().flatten().max().unwrap()
}

fn report(
    engine: &str,
    stage: &str,
    reference: &[Reference],
    matches: &[Option<usize>],
    paired: &[bool],
    segments: &[Segment],
) {
    let mut labels = BTreeMap::new();
    let mut unassigned = 0;
    let mut total = 0;
    for ((word, index), common) in reference.iter().zip(matches).zip(paired) {
        if !*common {
            continue;
        }
        total += 1;
        let index = index.expect("common words have an alignment");
        if let Some(label) = segments[index].speaker.as_deref() {
            labels.entry(label).or_insert([0; SPEAKER_COUNT])[word.speaker] += 1;
        } else {
            unassigned += 1;
        }
    }
    let (correct, mapping) = optimum(&labels);
    let wrong = total - unassigned - correct;
    let splits: [usize; SPEAKER_COUNT] = std::array::from_fn(|speaker| {
        labels
            .values()
            .filter(|counts| counts[speaker] > 0)
            .count()
            .saturating_sub(1)
    });
    eprintln!(
        "{engine} {stage}: wrong author {wrong}/{total} ({:.1}%), unassigned {unassigned}/{total} ({:.1}%), matched labels A/B/C/D {mapping:?}, extra labels A/B/C/D {splits:?}",
        wrong as f64 * 100.0 / total as f64, unassigned as f64 * 100.0 / total as f64,
    );
}

#[test]
fn attribution_mapping_maximizes_correct_word_labels() {
    let counts = BTreeMap::from([
        ("v1", [10, 9, 0, 0]),
        ("v2", [8, 0, 0, 0]),
        ("v3", [0, 0, 3, 2]),
    ]);
    assert_eq!(
        optimum(&counts),
        (20, [Some("v2"), Some("v1"), Some("v3"), None])
    );
}
