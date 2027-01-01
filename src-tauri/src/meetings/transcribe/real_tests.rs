//! The real helper on public synthetic clips from `poc/meetings/p1-models/audio`. Missing clips or voice models
//! skip the fixture. Missing speech files use the app's pinned download in the lab cache.
//! Run with `npm run test:models -- --nocapture` to read the numbers.

use super::{
    tests::{meeting, Folder},
    *,
};
use crate::{
    meetings::{
        model::ModelKind,
        models::{items, Item, ModelStore, VOICE_ACTIVITY, VOICE_EMBEDDING, VOICE_SEGMENTATION},
        settings::SpokenLanguage,
    },
    platform::{fake, SAMPLE_RATE},
};
use std::{os::unix::fs::symlink, path::Path, path::PathBuf, time::Duration, time::Instant};

/// Public test data is pinned independently of the model files.
pub(super) fn fixture(cache: &Path, name: &str) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    use std::fs;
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

const CACHE: [(&Item, &str); 3] = [
    (&VOICE_SEGMENTATION, "p8/sherpa-onnx-pyannote-segmentation-3-0/model.onnx"),
    (&VOICE_EMBEDDING, "embeddings/wespeaker_en_voxceleb_resnet34_LM.global-mean.onnx"),
    (&VOICE_ACTIVITY, "p8/silero_vad.onnx"),
];

pub(super) fn models(folder: &Path) -> Option<Arc<ModelStore>> {
    if !audio().join("smoke-mix.wav").is_file() {
        eprintln!("skipped: the test clips are not in {}", audio().display());
        return None;
    }
    cached(folder)
}

pub(super) fn link_model(folder: &Path, item: &Item, from: PathBuf) {
    let to = folder.join(item.file);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    symlink(from.canonicalize().expect("cached model"), to).expect("link cached model");
}

pub(super) fn link_lab(folder: &Path, base: &Path, models: &[&Item]) {
    ModelStore::new(base.to_owned()).prepare_lab(models).expect("verified lab model download");
    for item in models {
        link_model(folder, item, base.join(item.file));
    }
}

/// Reuse the installed voice models and the app's verified speech download for custom audio too.
pub(crate) fn cached(folder: &Path) -> Option<Arc<ModelStore>> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let cache = home.join(".cache/lazy-worker-poc");
    let apps = home.join("Library/Application Support");
    let preferred = std::env::var_os("LW_SPEECH_MODELS").map(PathBuf::from);
    let roots = ["com.rendis.lazyworker.dev", "com.rendis.lazyworker.preview", "com.rendis.lazyworker"]
        .map(|app| apps.join(app).join("models"));
    let find = |item: &Item| {
        preferred.iter().chain(&roots).map(|base| base.join(item.file))
            .find(|path| path.metadata().is_ok_and(|meta| meta.len() == item.size))
    };
    for (item, source) in CACHE {
        let from = find(item).unwrap_or_else(|| cache.join("models").join(source));
        if !from.metadata().is_ok_and(|meta| meta.len() == item.size) {
            eprintln!("skipped: missing voice model {}", from.display());
            return None;
        }
        link_model(folder, item, from);
    }
    let mut missing = Vec::new();
    for &item in items(ModelKind::Transcription) {
        if let Some(from) = find(item) {
            link_model(folder, item, from);
        } else {
            missing.push(item);
        }
    }
    if !missing.is_empty() {
        link_lab(folder, &cache.join("voice-tests/speech"), &missing);
    }
    Some(ModelStore::new(folder.to_owned()))
}

fn audio() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../poc/meetings/p1-models/audio")
}

pub(super) fn clip(name: &str) -> (Vec<f32>, String) {
    let audio = audio();
    (fake::wav_samples(&std::fs::read(audio.join(format!("{name}.wav"))).unwrap()), std::fs::read_to_string(audio.join(format!("{name}.txt"))).unwrap())
}

fn words(text: &str) -> Vec<String> {
    let kept: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' }).collect();
    kept.split_whitespace().map(str::to_owned).collect()
}

/// Word error rate: the edit distance of the words over the words of the reference.
pub(super) fn wer(reference: &str, heard: &str) -> f64 {
    let (r, h) = (words(reference), words(heard));
    let mut row: Vec<usize> = (0..=h.len()).collect();
    for i in 1..=r.len() {
        let mut diagonal = row[0];
        row[0] = i;
        for j in 1..=h.len() {
            let up = row[j];
            row[j] = (row[j] + 1).min(row[j - 1] + 1).min(diagonal + usize::from(r[i - 1] != h[j - 1]));
            diagonal = up;
        }
    }
    row[h.len()] as f64 / r.len() as f64
}

#[test]
fn the_wer_counts_what_it_should() {
    assert_eq!(wer("Hola, mundo feliz", "hola mundo feliz"), 0.0);
    assert!((wer("uno dos tres cuatro", "uno tres cuatro cinco") - 0.5).abs() < 1e-9);
}

fn silence(seconds: f32) -> Vec<f32> {
    vec![0.0; (seconds * SAMPLE_RATE as f32) as usize]
}

struct Played {
    /// When the audio started to flow, and the events with their time.
    started: Instant,
    timed: Vec<(Instant, Event)>,
    segments: Vec<Segment>,
    /// The time the helper took, over the length of the audio, from "ready" to "done".
    rtf: f64,
    events: Vec<Event>,
}

/// Plays the clips on the two channels at once, as one recording, through the whole path: chunker, real helper, voices, vault.
fn record(store: &Arc<ModelStore>, language: SpokenLanguage, you: &[f32], others: &[f32]) -> Played {
    record_paced(store, language, you, others, false)
}

/// With `realtime` the audio flows at the speed of speech (20 ms per frame), as a call does, so the provisional text can be timed.
fn record_paced(store: &Arc<ModelStore>, language: SpokenLanguage, you: &[f32], others: &[f32], realtime: bool) -> Played {
    let folder = Folder(crate::test_support::fresh_path("lw-transcribe-real"));
    // Only the helper is real. The vault key lives in the fake secret store: a test never reaches the login Keychain.
    let system = crate::platform::fake::system();
    let vault = Arc::new(Vault::new(folder.0.join("meetings"), system.secrets, system.verification, system.session_activity));
    vault.unlock(false).unwrap();
    let transcription = Transcription::with_models(crate::platform::system().transcriber, vault.clone(), store.clone());
    transcription.set_settings(Arc::new(move || Settings { spoken_language: language, ..Settings::default() }));
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    transcription.set_events(Arc::new(move |event| sink.lock().unwrap().push((Instant::now(), event))));
    let warnings = Arc::new(Mutex::new(Vec::new()));
    let log = warnings.clone();
    transcription.set_warning(Arc::new(move |code| log.lock().unwrap().push(code)));
    let id = meeting(&vault);
    let stream = (transcription.consumer())(&id, Arc::default()).unwrap();
    let started = Instant::now();
    let step = SAMPLE_RATE as usize / 50;
    let frames = you.len().max(others.len()).div_ceil(step);
    for i in 0..frames {
        if realtime {
            let due = started + Duration::from_millis(i as u64 * 20);
            thread::sleep(due.saturating_duration_since(Instant::now()));
        }
        for (speaker, audio) in [(Speaker::You, you), (Speaker::Others, others)] {
            let part = audio.get(i * step..((i + 1) * step).min(audio.len())).unwrap_or(&[]);
            if !part.is_empty() {
                stream.send(Signal::Audio(Frame { speaker, start_ms: i as u64 * 20, personal: false, samples: part.to_vec() })).unwrap();
            }
        }
    }
    stream.send(Signal::Ended { at_ms: frames as u64 * 20 }).unwrap();
    let waited = Instant::now();
    while !events.lock().unwrap().iter().any(|(_, event)| matches!(event, Event::State { state: "done", .. })) {
        assert!(waited.elapsed() < Duration::from_secs(600), "the transcription did not end");
        thread::sleep(Duration::from_millis(50));
    }
    assert!(warnings.lock().unwrap().is_empty(), "warnings: {:?}", warnings.lock().unwrap());
    let events = events.lock().unwrap().clone();
    let at = |wanted: &str| events.iter().find_map(|(at, event)| matches!(event, Event::State { state, .. } if *state == wanted).then_some(*at)).unwrap();
    let seconds = you.len().max(others.len()) as f64 / SAMPLE_RATE as f64;
    let rtf = at("done").duration_since(at("ready")).as_secs_f64() / seconds;
    Played { started, timed: events.clone(), segments: vault.read(&id).unwrap().segments, rtf, events: events.into_iter().map(|(_, event)| event).collect() }
}

fn text(segments: &[Segment]) -> String {
    segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ")
}

#[test]
#[ignore = "runs the real models, alone: npm run test:models"]
fn the_real_helper_writes_down_a_mixed_clip_and_tells_two_voices_apart() {
    let folder = Folder(crate::test_support::temp_root().join(format!("lw-models-real-{}", std::process::id())));
    let Some(store) = models(&folder.0) else { return };
    // The first open checks the hashes through the model descriptors.
    let started = Instant::now();
    store.open().expect("the cached models pass the pinned hashes");
    eprintln!("hash check of the model files: {:.1} s", started.elapsed().as_secs_f64());

    // 1. The microphone: Spanish then English in one clip, with the model choosing for each chunk.
    let (mix, mix_text) = clip("smoke-mix");
    let played = record(&store, SpokenLanguage::Auto, &[silence(1.0), mix.clone(), silence(2.0)].concat(), &[]);
    let error = wer(&mix_text, &text(&played.segments));
    eprintln!("MIX (microphone, auto): {} s of audio, {} segments, WER {:.1} %, RTF {:.3}\n  {}", mix.len() / 16_000, played.segments.len(), error * 100.0, played.rtf, text(&played.segments));
    assert!(error < 0.2, "WER {error}");
    assert!(played.segments.iter().all(|s| s.speaker.as_deref() == Some(YOU)));
    assert!(played.segments.windows(2).all(|pair| pair[0].start_ms <= pair[1].start_ms && pair[0].id < pair[1].id));

    // 2. The meeting: an English voice, then a Spanish one, in the mixed setting, with the voices told apart.
    let ((english, english_text), (spanish, spanish_text)) = (clip("smoke-en"), clip("smoke-es"));
    let others = [silence(1.0), english.clone(), silence(2.5), spanish, silence(2.0)].concat();
    let played = record(&store, SpokenLanguage::Auto, &[], &others);
    let error = wer(&format!("{english_text} {spanish_text}"), &text(&played.segments));
    let speakers: Vec<&str> = played.segments.iter().map(|s| s.speaker.as_deref().unwrap_or("none")).collect();
    eprintln!(
        "MEETING (two voices, mixed): {} s of audio, {} segments, WER {:.1} %, RTF {:.3}\n  speakers {speakers:?}\n  {}",
        others.len() / 16_000,
        played.segments.len(),
        error * 100.0,
        played.rtf,
        text(&played.segments)
    );
    for segment in &played.segments {
        eprintln!("  #{} {}-{} ms {:?}: {}", segment.id, segment.start_ms, segment.end_ms, segment.speaker, segment.text.chars().take(40).collect::<String>());
    }
    assert!(error < 0.2, "WER {error}");
    // The English half and the Spanish half have different voices.
    let boundary = 1000 + english.len() as u64 * 1000 / 16_000 + 1000;
    let name = |first: bool| {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for segment in played.segments.iter().filter(|s| (s.start_ms < boundary) == first) {
            *counts.entry(segment.speaker.as_deref().unwrap_or("none")).or_default() += 1;
        }
        counts.into_iter().max_by_key(|(_, n)| *n).map(|(who, _)| who.to_owned()).unwrap()
    };
    let (first, second) = (name(true), name(false));
    assert_ne!(first, second, "two voices, {speakers:?}");
    assert!(first.starts_with('v') && second.starts_with('v'));
    assert!(played.events.iter().any(|event| matches!(event, Event::Segments { .. })));
}

/// Noise as a room makes it (a fan, a street): loud enough that an energy gate calls it voiced.
fn noise(seconds: f32, amplitude: f32) -> Vec<f32> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    (0..(seconds * SAMPLE_RATE as f32) as usize)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ((state >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 2.0 * amplitude
        })
        .collect()
}

#[test]
#[ignore = "runs the real models, alone: npm run test:models"]
fn the_real_helper_hears_no_words_in_noise_and_keeps_the_times_of_speech() {
    let folder = Folder(crate::test_support::temp_root().join(format!("lw-vad-real-{}", std::process::id())));
    let Some(store) = models(&folder.0) else { return };
    let mut session = crate::platform::system().transcriber.open(store.open().unwrap()).expect("the helper starts");
    let language = crate::platform::Language::Auto;
    let (english, _) = clip("smoke-en");
    let speech = &english[..8 * SAMPLE_RATE as usize];

    // 1. Noise alone, a chunk as long as the chunker makes it. A gate on energy sends this to the model.
    let started = Instant::now();
    let heard = session.hear(&noise(25.0, 0.08), language, 1, true).unwrap();
    eprintln!(
        "NOISE 25 s (amplitude 0.08): {} phrases {:?}, {} voices, {:.2} s",
        heard.phrases.len(),
        heard.phrases.iter().map(|p| &p.text).collect::<Vec<_>>(),
        heard.voices.len(),
        started.elapsed().as_secs_f64()
    );
    assert!(heard.phrases.is_empty(), "words in noise: {:?}", heard.phrases);

    // 2. Speech between silence and noise, twice (the detector starts again for each chunk): the times are the chunk's.
    let lead = 3.0;
    let chunk = [silence(lead), speech.to_vec(), noise(6.0, 0.08)].concat();
    for round in 1..=2 {
        let heard = session.hear(&chunk, language, 1, true).unwrap();
        let spoken: Vec<_> = heard.phrases.iter().map(|p| (p.start_ms, p.end_ms, p.text.chars().take(30).collect::<String>())).collect();
        eprintln!("SPEECH after 3 s of silence, then 6 s of noise, round {round}: {spoken:?}");
        assert!(!heard.phrases.is_empty());
        let (first, last) = (heard.phrases.first().unwrap(), heard.phrases.last().unwrap());
        assert!(first.start_ms >= 2_000, "the times are of the chunk: {first:?}");
        assert!(last.end_ms <= (lead + 8.0 + 3.0) as u64 * 1000, "nothing was written down from the noise: {last:?}");
    }
}

/// The provisional text, timed: how long after a phrase starts its words show, how long a quick reading takes for a window of
/// each length (the real-time factor of the sliding window), and that the final text still wins. Run with `--nocapture`.
// A speed budget measures the time of this Mac, so it runs alone (`npm run test:models`): beside a thousand other tests
// it measures their load, not the helper.
#[test]
#[ignore = "a speed budget of the real models, alone: npm run test:models"]
fn the_real_helper_shows_provisional_text_within_a_few_seconds_and_stays_inside_its_budget() {
    let folder = Folder(crate::test_support::temp_root().join(format!("lw-partial-real-{}", std::process::id())));
    let Some(store) = models(&folder.0) else { return };
    store.open().expect("the cached models pass the pinned hashes");
    let (english, english_text) = clip("smoke-en");

    // 1. One quick reading for windows of 2, 4, 8 seconds, twice each (the first one warms the graph up).
    let mut session = crate::platform::system().transcriber.open(store.open().unwrap()).expect("the helper starts");
    let language = crate::platform::Language::Auto;
    session.hear(&english[..3 * SAMPLE_RATE as usize], language, 1, false).unwrap();
    for seconds in [2usize, 4, 8] {
        let window = &english[..(seconds * SAMPLE_RATE as usize).min(english.len())];
        let mut best = f64::MAX;
        let mut text = String::new();
        for _ in 0..2 {
            let started = Instant::now();
            text = session.hear_now(window, language, 1).unwrap();
            best = best.min(started.elapsed().as_secs_f64());
        }
        eprintln!("QUICK READING of {seconds} s: {best:.2} s (RTF {:.2}) -> {text}", best / seconds as f64);
        assert!(!text.is_empty(), "words in {seconds} s of speech");
        assert!(best < seconds as f64 + 1.0, "a quick reading of {seconds} s took {best:.2} s");
    }
    drop(session);

    // 2. A phrase said in real time, through the whole path: the first provisional text, and the final one after it.
    let lead = 1.0f64;
    let others = [silence(lead as f32), english.clone(), silence(2.5)].concat();
    let played = record_paced(&store, SpokenLanguage::Auto, &[], &others, true);
    let partials: Vec<(f64, String)> = played
        .timed
        .iter()
        .filter_map(|(at, event)| if let Event::Partial { text, .. } = event { Some((at.duration_since(played.started).as_secs_f64(), text.clone())) } else { None })
        .collect();
    let first = partials.iter().find(|(_, text)| !text.is_empty()).expect("provisional text appeared");
    let final_at = played
        .timed
        .iter()
        .find_map(|(at, event)| matches!(event, Event::Segments { .. }).then(|| at.duration_since(played.started).as_secs_f64()))
        .expect("final text appeared");
    let spoken = english.len() as f64 / SAMPLE_RATE as f64;
    eprintln!(
        "LIVE: speech starts at {lead:.1} s and lasts {spoken:.1} s. First provisional text at {:.2} s (latency {:.2} s). {} provisional updates. Final text at {final_at:.2} s (the pause after the speech ends at {:.1} s).",
        first.0,
        first.0 - lead,
        partials.iter().filter(|(_, text)| !text.is_empty()).count(),
        lead + spoken + 0.6
    );
    for (at, text) in partials.iter().filter(|(_, text)| !text.is_empty()).take(6) {
        eprintln!("  {at:5.2} s  {}", text.chars().take(90).collect::<String>());
    }
    assert!(first.0 - lead < 3.5, "the first words came {:.2} s after the phrase began", first.0 - lead);
    assert!(partials.last().is_some_and(|(_, text)| text.is_empty()), "the provisional text is cleared at the end");
    // The vault holds the final text only, and it is as good as before (provisional readings changed nothing in the model's state).
    let error = wer(&english_text, &text(&played.segments));
    eprintln!("LIVE final WER {:.1} %", error * 100.0);
    assert!(error < 0.2, "WER {error}");
}

/// Run the video fixture as a call with the two real voice clips. The clock is in the
/// injected timestamps. Throttle delivery in short bursts so a replay cannot flood capture.
/// LW_MEETING_TEST_HOUR=1 extends the same call to an hour of audio, accelerated.
pub(crate) fn record_video(script: Vec<crate::platform::meeting_screen::Message>, answers: crate::meetings::screens::tests::Answers, expected: crate::platform::meeting_screen::Picture) {
    use crate::meetings::{screens::tests::{check_video, wait_for}, settings::Retention};
    use crate::platform::Route;

    let folder = Folder(crate::test_support::fresh_path("lw-video-call"));
    let store = models(&folder.0).expect("the local transcription models");
    let minutes = if std::env::var("LW_MEETING_TEST_HOUR").as_deref() == Ok("1") { 60 } else { 1 };
    let ((es, es_text), (en, en_text)) = (clip("smoke-es"), clip("smoke-en"));
    let track = |start: usize, speech: &[f32]| {
        let mut minute = silence(60.0);
        let offset = start * SAMPLE_RATE as usize;
        minute[offset..offset + speech.len()].copy_from_slice(speech);
        minute.repeat(minutes)
    };
    // Overlap the last few seconds of the microphone with the start of the meeting audio.
    let route = Route { headphones: true, ..Route::default() };
    let audio = Arc::new(fake::MeetingAudio::replay(&track(1, &es), &track(23, &en), route, 20, 1_000_000_000));
    audio.hold.store(true, Ordering::SeqCst);
    // Start both tracks with the shared screen while the model is still loading.
    audio.pass.store(200, Ordering::SeqCst);
    let (notify, states) = std::sync::mpsc::channel();
    let written_ms = Arc::new(AtomicU64::new(0));
    let progress = written_ms.clone();
    let f = check_video(script, answers, expected, audio.clone(), |recorder, vault| {
        let transcription = Transcription::with_models(crate::platform::system().transcriber, vault, store);
        transcription.set_settings(Arc::new(move || Settings { spoken_language: SpokenLanguage::Auto, ..Settings::default() }));
        transcription.set_events(Arc::new(move |event| {
            match event {
                Event::State { state, .. } => {
                    let _ = notify.send(state);
                }
                Event::Segments { segments, .. } => {
                    for segment in segments {
                        progress.fetch_max(segment.end_ms, Ordering::SeqCst);
                    }
                }
                Event::Partial { .. } | Event::Replaced { .. } => {}
            }
        }));
        recorder.set_consumer(transcription.consumer());
    });
    let next = || states.recv_timeout(crate::test_support::WAIT_BOUND).expect("a transcription state");
    assert_eq!(next(), "loading");
    assert_eq!(next(), "ready");
    f.vault.put_notes(&f.meeting, "Check the document").unwrap();
    f.vault.edit_meta(&f.meeting, |meta| meta.favorite = true).unwrap();
    let started = Instant::now();
    // Release half a second from both tracks at once. A slow machine can take longer.
    wait_for("the first two seconds", || audio.pass.load(Ordering::SeqCst) == 0);
    for half_seconds in 5..=120 * minutes {
        audio.pass.store(50, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(50));
        wait_for("both channels", || audio.pass.load(Ordering::SeqCst) == 0);
        // Let the transcriber reach the second speaker before injecting the next minute.
        // This tests continuity at scale, not a machine-dependent speed target.
        if minutes > 1 && half_seconds % 120 == 0 {
            let minute = half_seconds / 120;
            wait_for("the second speaker", || written_ms.load(Ordering::SeqCst) >= minute as u64 * 60_000 - 30_000);
            eprintln!("replayed {minute}/{minutes} minutes in {:?}", started.elapsed());
        }
    }
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
    assert_eq!(next(), "done");
    let call = f.vault.read(&f.meeting).unwrap();
    assert!(call.losses.is_empty());
    assert_eq!(call.pictures.len(), 1);
    assert!(call.item.favorite && call.item.started_at > 0);
    assert!(!call.segments.is_empty());
    eprintln!("video call: {minutes} min, {} segments in {:?}", call.segments.len(), started.elapsed());
    // Bound edit distance to one minute, even for the long replay.
    for minute in 0..minutes as u64 {
        for (local, reference) in [(true, &es_text), (false, &en_text)] {
            let utterances: Vec<_> = call.segments.iter()
                .filter(|s| s.start_ms / 60_000 == minute && (s.speaker.as_deref() == Some(YOU)) == local)
                .map(|s| s.text.as_str()).collect();
            let error = wer(reference, &utterances.join(" "));
            eprintln!("minute {minute}, microphone={local}: WER {:.1} %", error * 100.0);
            assert!(error < 0.2, "words missing or on the wrong channel");
        }
    }

    // An old meeting must wait for its summary before the vault can rotate its key.
    let due = call.item.started_at + call.item.seconds + 7 * 86_400;
    assert!(!f.vault.expire(Retention::Days7, due));
    let mut segments = call.segments;
    segments.sort_by_key(|s| (s.start_ms, s.id));
    let summary = meeting_summary(&segments);
    f.vault.put_summary(&f.meeting, f.vault.stand(&f.meeting), &summary).unwrap();
    assert!(!f.vault.expire(Retention::Days7, due - 1));
    wait_for("retention after the writer releases the vault", || f.vault.expire(Retention::Days7, due));
    f.vault.lock();
    assert!(f.vault.read(&f.meeting).is_err());
    f.vault.unlock(false).unwrap();
    let kept = f.vault.read(&f.meeting).unwrap();
    assert!(kept.summary_only && kept.item.favorite && kept.segments.is_empty() && kept.pictures.is_empty());
    assert_eq!(kept.summary.as_ref(), Some(&summary));
    assert_eq!(kept.notes, "Check the document");
    assert!(f.vault.picture(&f.meeting, 1).is_err());
}

/// The summary of the recorded speech: through the real engine of the environment (`engine::real_tests::real_engine`), with
/// the context windows, citation checks and task validation of the final meeting document; without one, a summary that
/// cites the first line, as the retention check needs only a summary.
fn meeting_summary(segments: &[Segment]) -> serde_json::Value {
    use crate::meetings::{engine::real_tests::real_engine, settings::SummaryLanguage, summary::{self, prompt}};
    let Some(engine) = real_engine() else {
        return serde_json::json!({"decisions": [{"text": "the meeting happened", "sources": [segments[0].id]}]});
    };
    let style = prompt::Style { language: SummaryLanguage::Es, ..Default::default() };
    let summary = summary::final_summary(&engine, &style, segments, &Default::default(), &[], &|stage, part| {
        eprintln!("summary: {stage} {part:?}");
    }).expect("a structured meeting summary");
    assert!(summary.decisions.iter().chain(&summary.tasks).chain(&summary.questions).chain(&summary.key_points).any(|item| !item.sources.is_empty()), "the summary must cite the transcript");
    summary.to_value()
}
