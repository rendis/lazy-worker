//! Compare the same correctly recognized AMI words before and after the final speaker pass.
//! Four speakers share a fixed excerpt. No live refresh scheduling or audio capture is involved.

use super::super::{
    attribution::{align, ami, optimum, Reference}, real_tests::link_model, speakers::Refresh, tests::meeting, Chunk, Events, Ledger, Segment, Speaker,
    Transcription, Vault, Warn,
};
use super::{chunks, fixture, models, Folder, ModelStore};
use crate::{
    meetings::models::SPEAKERS,
    platform::{self, fake, Turn, SAMPLE_RATE},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

// All four speakers have multiple turns and over 100 annotated words in this fixed excerpt.
const START_S: usize = 660;
const END_S: usize = 900;
const SPEAKER_COUNT: usize = 4;

#[test]
#[ignore = "runs the real speech and voice models on a pinned public AMI excerpt"]
fn compare_ami_speaker_attribution_before_and_after_the_final_pass() {
    let folder = Folder(crate::test_support::fresh_path("lw-ami-attribution-models"));
    let store = models(&folder.0).expect("the speech and voice model cache and smoke fixtures");
    let cache = std::env::var_os("P1_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").expect("home directory"))
                .join(".cache/lazy-worker-poc/data")
        });
    let audio = fake::wav_samples(&fixture(&cache, "en-ami.wav"));
    let audio = &audio[START_S * SAMPLE_RATE as usize..END_S * SAMPLE_RATE as usize];
    let reference = ami(&fixture(&cache, "en-ami.turns.json"), START_S, END_S);
    assert!((0..SPEAKER_COUNT).all(|speaker| reference.iter().any(|word| word.speaker == speaker)));

    let shared_chunks = chunks(audio);
    let turns = final_turns(&store, &folder.0, audio);
    let (live, final_segments) = transcribe(&store, &shared_chunks, turns.as_deref());
    let matches = align(&reference, &live);
    let mut per_speaker = [0; SPEAKER_COUNT];
    for (word, index) in reference.iter().zip(&matches) {
        per_speaker[word.speaker] += usize::from(index.is_some());
    }
    eprintln!(
        "AMI ES2004a {START_S}–{END_S}s, {} chunks, {} reference words, {} aligned",
        shared_chunks.len(), reference.len(), matches.iter().flatten().count(),
    );
    eprintln!("Aligned words per AMI speaker A/B/C/D: {per_speaker:?}");
    assert_eq!(live.len(), final_segments.len());
    assert!(
        live.iter()
            .zip(&final_segments)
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
    assert!(
        per_speaker.iter().all(|count| *count > 0),
        "at least one AMI speaker has no comparable words"
    );
    report("original", &reference, &matches, &live);
    report("final", &reference, &matches, &final_segments);
}

fn final_turns(store: &ModelStore, folder: &Path, audio: &[f32]) -> Option<Vec<Turn>> {
    let Some(cache) = std::env::var_os("LW_MEETING_TEST_SPEAKERS").map(PathBuf::from) else {
        eprintln!("Final labels use the app's built-in pyannote/WeSpeaker fallback (set LW_MEETING_TEST_SPEAKERS for FluidAudio).");
        return None;
    };
    for item in SPEAKERS {
        let relative = item
            .file
            .strip_prefix("speakers/")
            .expect("speaker model path");
        link_model(folder, item, cache.join(relative));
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
    Some(turns)
}

fn transcribe(
    store: &Arc<ModelStore>,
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
    let transcription = Transcription::with_models(platform::system().transcriber, vault.clone(), store.clone());
    let mut session = transcription.open()
        .expect("open the real transcriber");
    let events: Events = Arc::new(|_| {});
    let warn: Warn = Arc::new(|code| panic!("cannot save the test transcript: {code}"));
    let mut ledger = Ledger::default();
    // Run the same writer stages synchronously so speed does not decide which chunks are compared.
    for chunk in chunks {
        let due = ledger.release(chunk.start_ms);
        transcription.keep(&id, &mut ledger, due, &events, &warn);
        let heard = session
            .hear(&chunk.samples, platform::Language::En, 1, true)
            .unwrap_or_else(|code| panic!("The model at {} ms: {code}", chunk.start_ms));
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

fn report(
    stage: &str,
    reference: &[Reference],
    matches: &[Option<usize>],
    segments: &[Segment],
) {
    let mut labels = BTreeMap::new();
    let mut unassigned = 0;
    let mut total = 0;
    for (word, &index) in reference.iter().zip(matches) {
        let Some(index) = index else { continue };
        total += 1;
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
        "{stage}: wrong author {wrong}/{total} ({:.1}%), unassigned {unassigned}/{total} ({:.1}%), matched labels A/B/C/D {mapping:?}, extra labels A/B/C/D {splits:?}",
        wrong as f64 * 100.0 / total as f64, unassigned as f64 * 100.0 / total as f64,
    );
}
