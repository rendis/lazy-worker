//! Known voices with the real model and real people: the Spanish speakers of the VoxPopuli test split (CC0), each heard on
//! different days through the codec of a call. `poc/meetings/p1-models/data.py voices` writes the audio. It guards what the
//! fake voices cannot: that the model file and the numbers of `known` belong together. The model file that lacks
//! the normalization of its input fails here: one known person in ten kept the name.
//! `cargo test --manifest-path src-tauri/Cargo.toml naming::real_tests -- --ignored --nocapture`

use super::known;
use crate::{meetings::settings::Settings, platform::fake};
use std::{collections::BTreeMap, path::PathBuf};

/// The people already known, and the voices of a meeting: half of them known, half strangers.
const SAVED: usize = 10;
const VOICES: usize = 4;
const MEETINGS: usize = 3_000;

/// A small deterministic generator, so a failure is the same every time.
struct Dice(u64);

impl Dice {
    /// `count` different numbers below `bound`.
    fn pick(&mut self, count: usize, bound: usize) -> Vec<usize> {
        let mut all: Vec<usize> = (0..bound).collect();
        for at in 0..count {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            all.swap(at, at + (self.0 >> 33) as usize % (bound - at));
        }
        all.truncate(count);
        all
    }
}

#[test]
#[ignore = "real models and public speech (npm run test:models)"]
fn real_people_take_their_own_name_or_none() {
    let data = std::env::var_os("P1_DATA").map_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".cache/lazy-worker-poc/data"), PathBuf::from);
    let Ok(files) = std::fs::read_dir(data.join("voices")) else {
        eprintln!("skipped: no {} (poc/meetings/p1-models/data.py voices)", data.join("voices").display());
        return;
    };
    let folder = crate::test_support::fresh_path("lw-known-real");
    let Some(store) = crate::meetings::transcribe::real_tests::cached(&folder) else { return };
    let settings = Settings::default();
    let mut session = crate::platform::system().transcriber.open(store.open_for(settings.transcription_engine, settings.language()).unwrap()).unwrap();
    let mut people: BTreeMap<String, Vec<Vec<f32>>> = BTreeMap::new();
    let mut paths: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for path in files.map(|file| file.unwrap().path()) {
        paths.entry(path.file_name().unwrap().to_str().unwrap().split('.').next().unwrap().to_owned()).or_default().push(path);
    }
    // The first and the last day of each person are enough, and 15 s of each.
    let two = paths.into_iter().flat_map(|(speaker, mut days)| {
        days.sort();
        days.drain(1..days.len().max(2) - 1);
        days.into_iter().map(move |path| (speaker.clone(), path))
    });
    for (speaker, path) in two {
        let mut samples = fake::wav_samples(&std::fs::read(&path).unwrap());
        samples.truncate(15 * crate::platform::SAMPLE_RATE as usize);
        let voice = session.enroll(&samples).unwrap_or_else(|code| panic!("{code}: {} ({} samples)", path.display(), samples.len()));
        if voice.speech_ms >= super::KNOWN_AFTER_MS {
            people.entry(speaker).or_default().push(known::normalized(&voice.embedding).unwrap());
        }
    }
    drop(session);
    let _ = std::fs::remove_dir_all(folder);
    let days: Vec<&Vec<Vec<f32>>> = people.values().collect();
    let again: Vec<usize> = (0..days.len()).filter(|at| days[*at].len() > 1).collect();
    assert!(days.len() > 80 && again.len() > SAVED, "{} people, {} on several days", days.len(), again.len());

    let (mut right, mut wrong, mut unnamed, mut strangers_named) = (0, 0, 0, 0);
    let mut dice = Dice(7);
    for _ in 0..MEETINGS {
        // The ones who are known and speak again are heard on another day than the one they were saved from.
        let back: Vec<usize> = dice.pick(VOICES / 2, again.len()).into_iter().map(|at| again[at]).collect();
        let rest: Vec<usize> = (0..days.len()).filter(|at| !back.contains(at)).collect();
        let others: Vec<usize> = dice.pick(SAVED, rest.len()).into_iter().map(|at| rest[at]).collect();
        let (absent, strangers) = others.split_at(SAVED - VOICES / 2);
        let saved: Vec<Vec<Vec<f32>>> = back.iter().chain(absent).map(|at| vec![days[*at][0].clone()]).collect();
        let voices: Vec<Vec<f32>> = back.iter().chain(strangers).map(|at| days[*at].last().unwrap().clone()).collect();
        for (voice, person) in known::pair(&voices, &saved).into_iter().enumerate() {
            match (voice < back.len(), person) {
                (true, Some(person)) if person == voice => right += 1,
                (true, Some(_)) => wrong += 1,
                (true, None) => unnamed += 1,
                (false, person) => strangers_named += usize::from(person.is_some()),
            }
        }
    }
    let of = (MEETINGS * VOICES / 2) as f64 / 100.0;
    eprintln!(
        "KNOWN {} people ({} on several days), {SAVED} saved: own name {:.1} %, another's {:.2} %, none {:.1} %; strangers with a name {:.2} %",
        days.len(), again.len(), right as f64 / of, wrong as f64 / of, unnamed as f64 / of, strangers_named as f64 / of
    );
    assert!(right as f64 / of > 85.0, "known people keep no name");
    assert!((wrong as f64 / of) < 0.5, "a person took another's name");
    assert!((strangers_named as f64 / of) < 2.0, "strangers took a name");
}
