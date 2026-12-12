//! The transcription of a recording with the fake model helper: ids, clock, speakers, voiceprints, the queue.

use super::*;
use crate::{
    meetings::vault::Meta,
    platform::{
        fake, Phrase, SpeechFiles, Voice, SAMPLE_RATE,
    },
};
use std::{fs::File, path::PathBuf, time::Duration};

pub(super) struct Folder(pub PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn phrase(start_ms: u64, end_ms: u64, text: &str, voice: Option<u32>) -> Phrase {
    Phrase { start_ms, end_ms, text: text.into(), language: Some("es".into()), voice }
}

fn voice(id: u32, direction: usize) -> Voice {
    let mut embedding = vec![0.0; 8];
    embedding[direction] = 1.0;
    Voice { id, speech_ms: 4000, embedding }
}

fn chunk(start_ms: u64, seconds: usize) -> Chunk {
    Chunk { start_ms, samples: vec![0.0; seconds * SAMPLE_RATE as usize] }
}

#[test]
fn a_segment_keeps_its_id_and_takes_the_meeting_clock() {
    let mut ledger = Ledger::default();
    let heard = Heard { phrases: vec![phrase(500, 2500, "Hola a todos", None), phrase(2600, 9000, "Empezamos con el primer punto", None)], voices: vec![] };
    let first = ledger.segments(Speaker::You, &chunk(60_000, 5), heard);
    assert_eq!(first.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!((first[0].start_ms, first[0].end_ms), (60_500, 62_500));
    // A phrase cannot end after its chunk (5 s), and the speaker is the person at the device.
    assert_eq!(first[1].end_ms, 65_000);
    assert!(first.iter().all(|s| s.speaker.as_deref() == Some(YOU)));
    // The next chunk goes on from the last id, whatever channel it came from.
    let more = ledger.segments(Speaker::Others, &chunk(70_000, 3), Heard { phrases: vec![phrase(0, 1000, "Buenos días a todos los presentes", None)], voices: vec![] });
    assert_eq!(more[0].id, 3);
}

#[test]
fn a_looping_model_and_empty_phrases_leave_one_segment() {
    let mut ledger = Ledger::default();
    let heard = Heard { phrases: vec![phrase(0, 900, "Gracias a todos por venir.", None), phrase(900, 1800, "Gracias a todos por venir.", None), phrase(1800, 2000, "  ", None), phrase(2000, 3000, "Ya empezamos con el orden del día.", None)], voices: vec![] };
    let segments = ledger.segments(Speaker::You, &chunk(0, 4), heard);
    assert_eq!(segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), vec!["Gracias a todos por venir.", "Ya empezamos con el orden del día."]);
    assert_eq!(segments.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 2]);
}

#[test]
fn the_voices_of_the_meeting_keep_their_name_from_one_chunk_to_the_next() {
    let mut ledger = Ledger::default();
    // In the chunk, the helper calls the first voice 0 and the second 1.
    let first = Heard { phrases: vec![phrase(0, 2000, "Uno de los puntos", Some(0)), phrase(2000, 4000, "Dos de los puntos", Some(1))], voices: vec![voice(0, 0), voice(1, 3)] };
    let a = ledger.segments(Speaker::Others, &chunk(0, 5), first);
    assert_eq!(a.iter().map(|s| s.speaker.clone().unwrap()).collect::<Vec<_>>(), vec!["v1", "v2"]);
    assert_eq!(ledger.new_voices, vec![0, 1]);
    // In the next chunk the numbers change, and the sounds do not.
    let second = Heard { phrases: vec![phrase(0, 2000, "Tres de los puntos", Some(0))], voices: vec![voice(0, 3)] };
    let b = ledger.segments(Speaker::Others, &chunk(5000, 3), second);
    assert_eq!(b[0].speaker.as_deref(), Some("v2"));
    // A phrase of a voice too short to measure belongs to who spoke last.
    let third = Heard { phrases: vec![phrase(0, 500, "Sí", Some(5))], voices: vec![Voice { id: 5, speech_ms: 300, embedding: vec![] }] };
    assert!(ledger.segments(Speaker::Others, &chunk(9000, 1), third).is_empty(), "a word alone waits for the next phrase");
    let c = ledger.flush();
    assert_eq!(c[0].speaker.as_deref(), Some("v2"));
}

#[test]
fn what_the_meeting_said_at_the_same_time_is_not_written_again_as_the_person() {
    let mut ledger = Ledger::default();
    let meeting = Heard { phrases: vec![phrase(0, 4000, "Mañana revisamos el presupuesto del trimestre", Some(0))], voices: vec![voice(0, 1)] };
    ledger.segments(Speaker::Others, &chunk(10_000, 5), meeting);
    // The microphone hears the speakers: the same words, a moment later, with a mistake or two.
    let echo = Heard { phrases: vec![phrase(100, 4100, "Mañana revisamos el presupuesto de trimestre.", None)], voices: vec![] };
    assert!(ledger.segments(Speaker::You, &chunk(10_100, 5), echo).is_empty());
    // The person answers with other words, or with one word that the meeting also used: both stay.
    let answer = Heard { phrases: vec![phrase(4200, 6000, "Perfecto, lo preparo yo", None), phrase(6000, 6500, "Presupuesto", None)], voices: vec![] };
    let mut kept = ledger.segments(Speaker::You, &chunk(10_000, 7), answer);
    kept.extend(ledger.flush());
    assert_eq!(kept.len(), 2);
    // The same words long after are the person's own.
    let later = Heard { phrases: vec![phrase(0, 4000, "Mañana revisamos el presupuesto del trimestre", None)], voices: vec![] };
    assert_eq!(ledger.segments(Speaker::You, &chunk(200_000, 5), later).len(), 1);
}

#[test]
fn the_microphone_is_never_a_voice_of_the_meeting() {
    let mut ledger = Ledger::default();
    let heard = Heard { phrases: vec![phrase(0, 1000, "Hola a todos los presentes", Some(0))], voices: vec![voice(0, 1)] };
    let segments = ledger.segments(Speaker::You, &chunk(0, 2), heard);
    assert_eq!(segments[0].speaker.as_deref(), Some(YOU));
    assert_eq!(ledger.book.voices().count(), 0);
}

struct Fixture {
    transcription: Arc<Transcription>,
    vault: Arc<Vault>,
    transcriber: Arc<fake::Transcriber>,
    events: Arc<Mutex<Vec<Event>>>,
    warnings: Arc<Mutex<Vec<Code>>>,
    _folder: Folder,
}

fn fixture(answer: impl Fn(&[f32], Language, bool) -> Heard + Send + Sync + 'static, files: Files) -> Fixture {
    let folder = Folder(crate::test_support::fresh_path("lw-transcribe"));
    let system = fake::system();
    let vault = Arc::new(Vault::new(folder.0.join("meetings"), system.secrets, system.verification, system.session_activity));
    vault.unlock(false).unwrap();
    let transcriber = Arc::new(fake::Transcriber::answering(answer));
    let transcription = Transcription::new(transcriber.clone(), vault.clone(), files);
    let events = Arc::new(Mutex::new(Vec::new()));
    let warnings = Arc::new(Mutex::new(Vec::new()));
    let (sink, log) = (events.clone(), warnings.clone());
    transcription.set_events(Arc::new(move |event| sink.lock().unwrap().push(event)));
    transcription.set_warning(Arc::new(move |code| log.lock().unwrap().push(code)));
    Fixture { transcription, vault, transcriber, events, warnings, _folder: folder }
}

fn null_files() -> Files {
    Arc::new(|_| Ok(ModelFiles { speech: SpeechFiles::Whisper(File::open("/dev/null").unwrap()), voice_segmentation: File::open("/dev/null").unwrap(), voice_embedding: File::open("/dev/null").unwrap(), voice_activity: File::open("/dev/null").unwrap() }))
}

pub(super) fn meeting(vault: &Vault) -> String {
    vault
        .create_meeting(Meta { title: "t".into(), started_at: 0, seconds: 0, app: None, folder: None, tags: vec![], people: vec![], waiting: false, summary_only: false, title_auto: false, ..Meta::default() })
        .unwrap()
}

/// 20 ms frames of a tone for `seconds`, starting at `start_ms`, then `quiet` seconds of silence.
fn talk(sink: &Sink, speaker: Speaker, start_ms: u64, seconds: f32, quiet: f32) {
    let step = SAMPLE_RATE as usize / 50;
    let total = ((seconds + quiet) * 50.0) as usize;
    for i in 0..total {
        let loud = (i as f32) < seconds * 50.0;
        let samples = (0..step).map(|n| if loud { 0.14 * ((i * step + n) as f32 * 0.21).sin() } else { 0.0 }).collect();
        sink.send(Signal::Audio(Frame { speaker, start_ms: start_ms + i as u64 * 20, samples })).unwrap();
    }
}

fn wait_done(f: &Fixture) {
    for _ in 0..500 {
        if f.events.lock().unwrap().iter().any(|event| matches!(event, Event::State { state: "done" | "incomplete", .. })) {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("the transcription did not end");
}

#[test]
fn a_recording_becomes_segments_in_the_vault_and_events_for_the_live_view() {
    // The fake hears one phrase per chunk, and a voice for the chunks of the meeting.
    let f = fixture(
        |samples, _, voices| Heard {
            phrases: vec![phrase(0, (samples.len() as u64 * 1000 / 16_000).min(1500), if voices { "Otros hablan" } else { "Yo hablo" }, voices.then_some(0))],
            voices: if voices { vec![voice(0, 2)] } else { vec![] },
        },
        null_files(),
    );
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 1000, 2.0, 1.5);
    talk(&sink, Speaker::Others, 1000, 3.0, 1.5);
    sink.send(Signal::Ended { at_ms: 7000 }).unwrap();
    wait_done(&f);

    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.segments.len(), 2);
    let ids: Vec<u64> = read.segments.iter().map(|s| s.id).collect();
    assert!(ids == vec![1, 2] || ids == vec![2, 1], "{ids:?}");
    let you = read.segments.iter().find(|s| s.speaker.as_deref() == Some(YOU)).unwrap();
    assert_eq!(you.text, "Yo hablo");
    assert!((600..=1100).contains(&you.start_ms), "{}", you.start_ms);
    assert!(read.segments.iter().any(|s| s.speaker.as_deref() == Some("v1") && s.text == "Otros hablan"));
    // The voice of the meeting has its voiceprint in the vault, and nothing else does.
    let prints = f.vault.voiceprints(Some(&id)).unwrap();
    assert_eq!(prints.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["v1"]);
    // The live view heard the same segments, with the same ids, between "ready" and "done".
    let events = f.events.lock().unwrap().clone();
    let heard: Vec<Segment> = events.iter().filter_map(|e| if let Event::Segments { segments, .. } = e { Some(segments.clone()) } else { None }).flatten().collect();
    assert_eq!(heard, read.segments.iter().map(|s| heard.iter().find(|h| h.id == s.id).cloned().unwrap()).collect::<Vec<_>>());
    assert_eq!(heard.len(), 2);
    let states: Vec<&str> = events.iter().filter_map(|e| if let Event::State { state, .. } = e { Some(*state) } else { None }).collect();
    assert_eq!(states, vec!["loading", "ready", "done"]);
    // The chunks went to the helper: voices asked for the meeting only, in the language of the setting (auto).
    let asked = f.transcriber.heard.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    assert!(asked.iter().all(|(_, language, _)| *language == Language::Auto));
    assert_eq!(asked.iter().filter(|(_, _, voices)| *voices).count(), 1);
}

#[test]
fn the_language_of_the_setting_reaches_the_model() {
    let f = fixture(|_, _, _| Heard::default(), null_files());
    f.transcription.set_settings(Arc::new(|| Settings { spoken_language: super::super::settings::SpokenLanguage::Pair, spoken_pair: ["pt".into(), "fr".into()], ..Settings::default() }));
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 1.0, 1.5);
    sink.send(Signal::Ended { at_ms: 3000 }).unwrap();
    wait_done(&f);
    assert_eq!(f.transcriber.heard.lock().unwrap().iter().map(|(_, language, _)| *language).collect::<Vec<_>>(), vec![Language::Pair(*b"pt", *b"fr")]);
}

#[test]
fn models_that_are_not_there_tell_the_person_and_the_recording_goes_on() {
    let f = fixture(|_, _, _| Heard::default(), Arc::new(|_| Err("meetingsModelsMissing")));
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    // More chunks than the queue holds: the reader never blocks, and the writer drains what comes.
    for round in 0..(WAITING + 5) as u64 {
        talk(&sink, Speaker::You, round * 4000, 1.0, 1.5);
    }
    sink.send(Signal::Ended { at_ms: 1_000_000 }).unwrap();
    wait_done(&f);
    assert_eq!(*f.warnings.lock().unwrap(), vec!["meetingsModelsMissing"]);
    assert!(f.vault.read(&id).unwrap().segments.is_empty());
    let states: Vec<&str> = f.events.lock().unwrap().iter().filter_map(|e| if let Event::State { state, .. } = e { Some(*state) } else { None }).collect();
    assert_eq!(states, vec!["loading", "unavailable", "incomplete"]);
    assert!(!f.transcription.interrupted(&id));
    let spans = f.vault.read(&id).unwrap().losses;
    assert_eq!(spans.len(), WAITING + 5);
    assert!(spans.iter().all(|span| span.reason == Reason::Model && span.end_ms > span.start_ms));
}

#[test]
fn a_pause_of_the_recording_ends_the_chunk_in_progress() {
    let f = fixture(|_, _, _| Heard { phrases: vec![phrase(0, 500, "Palabra", None)], voices: vec![] }, null_files());
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    // Speech that goes on when the person pauses: without the flush it would wait for a pause in the audio.
    talk(&sink, Speaker::You, 0, 2.0, 0.0);
    sink.send(Signal::Paused { at_ms: 2000 }).unwrap();
    sink.send(Signal::Resumed { at_ms: 30_000 }).unwrap();
    talk(&sink, Speaker::You, 30_000, 2.0, 0.0);
    sink.send(Signal::Ended { at_ms: 32_000 }).unwrap();
    wait_done(&f);
    let segments = f.vault.read(&id).unwrap().segments;
    assert_eq!(segments.len(), 2);
    assert!(segments[0].start_ms < 2000 && segments[1].start_ms >= 29_500, "{:?}", segments.iter().map(|s| s.start_ms).collect::<Vec<_>>());
}

#[test]
fn short_phrases_never_come_out_one_word_to_a_line() {
    let mut ledger = Ledger::default();
    // The model cut one sentence into words, and a short answer follows from another person.
    let heard = Heard {
        phrases: vec![phrase(0, 400, "Bueno", Some(0)), phrase(400, 800, "entonces", Some(0)), phrase(800, 2400, "empecemos con el presupuesto", Some(0)), phrase(2500, 2900, "Sí", Some(1))],
        voices: vec![voice(0, 0), voice(1, 3)],
    };
    let out = ledger.segments(Speaker::Others, &chunk(0, 3), heard);
    assert_eq!(out.iter().map(|s| (s.speaker.as_deref().unwrap(), s.text.as_str(), s.start_ms)).collect::<Vec<_>>(), vec![("v1", "Bueno entonces empecemos con el presupuesto", 0)]);
    assert_eq!(out[0].end_ms, 2400);
    // The short answer waits. The same person goes on in the next chunk: it joins that phrase.
    let next = Heard { phrases: vec![phrase(0, 1500, "claro que sí", Some(0))], voices: vec![voice(0, 3)] };
    let more = ledger.segments(Speaker::Others, &chunk(3000, 2), next);
    assert_eq!(more.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), vec!["Sí claro que sí"]);
    assert_eq!(more[0].start_ms, 2500);
    assert!(ledger.flush().is_empty());
    // A phrase that waits too long goes alone: nobody spoke after it.
    let alone = Heard { phrases: vec![phrase(0, 500, "Gracias", Some(0))], voices: vec![voice(0, 0)] };
    assert!(ledger.segments(Speaker::Others, &chunk(20_000, 1), alone).is_empty());
    assert!(ledger.release(23_000).is_empty());
    assert_eq!(ledger.release(25_000).iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), vec!["Gracias"]);
}

#[test]
fn the_final_pass_gives_a_person_who_was_split_live_one_label() {
    // The helper hears the same person under two sounds that are far apart, and then sounds between them. The live
    // book made two voices; the final transcript has one.
    let f = fixture(
        |samples, _, _| {
            let n = (samples.len() / 16_000) as u64;
            // The sound depends on the length of the chunk, which the test sets: 2 s, 3 s -> two sounds; 4 s -> in between.
            let angle = match n { 2 => 0.0f32, 3 => 1.1, _ => 0.55 };
            let mut embedding = vec![0.0; 8];
            embedding[0] = angle.cos();
            embedding[1] = angle.sin();
            Heard { phrases: vec![phrase(0, 1500, "esta es una frase de prueba", Some(0))], voices: vec![Voice { id: 0, speech_ms: 4000, embedding }] }
        },
        null_files(),
    );
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    let mut at = 0;
    for seconds in [2.0, 3.0, 2.0, 3.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0] {
        talk(&sink, Speaker::Others, at, seconds, 1.5);
        at += (seconds * 1000.0) as u64 + 1500;
    }
    sink.send(Signal::Ended { at_ms: at }).unwrap();
    wait_done(&f);
    let labels: std::collections::BTreeSet<String> = f.vault.read(&id).unwrap().segments.iter().filter_map(|s| s.speaker.clone()).collect();
    assert_eq!(labels.into_iter().collect::<Vec<_>>(), vec!["v1"], "one person, one label");
    let prints = f.vault.voiceprints(Some(&id)).unwrap();
    assert!(prints.iter().any(|p| p.id == "v1"));
}

#[test]
fn provisional_text_reaches_the_views_and_never_the_vault() {
    let f = fixture(|_, _, _| Heard { phrases: vec![phrase(0, 1500, "Yo hablo ahora mismo", None)], voices: vec![] }, null_files());
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 1000, 4.0, 1.5);
    sink.send(Signal::Ended { at_ms: 7000 }).unwrap();
    wait_done(&f);
    let events = f.events.lock().unwrap().clone();
    let partials: Vec<(&str, &str, u64)> = events.iter().filter_map(|e| if let Event::Partial { channel, text, since_ms, .. } = e { Some((*channel, text.as_str(), *since_ms)) } else { None }).collect();
    assert!(partials.iter().any(|(channel, text, since)| *channel == "you" && *text == "Yo hablo ahora mismo…" && (600..=1100).contains(since)), "{partials:?}");
    // The final segments replace it: the last word of the channel is a clear, and it comes after the segments.
    assert_eq!(partials.last().map(|(channel, text, _)| (*channel, *text)), Some(("you", "")));
    let at = |wanted: &dyn Fn(&Event) -> bool| events.iter().rposition(wanted).unwrap();
    assert!(at(&|e| matches!(e, Event::Segments { .. })) < at(&|e| matches!(e, Event::Partial { text, .. } if text.is_empty())));
    // The vault holds the final text only, and the helper's provisional readings are not chunks.
    let segments = f.vault.read(&id).unwrap().segments;
    assert_eq!(segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), vec!["Yo hablo ahora mismo"]);
    assert!(!f.transcriber.glimpsed.lock().unwrap().is_empty());
    assert_eq!(f.transcriber.heard.lock().unwrap().len(), 1);
    // A provisional text names no voice for the person: it is `you`.
    assert!(events.iter().all(|e| !matches!(e, Event::Partial { channel: "you", speaker: Some(s), .. } if s != YOU)));
}

#[test]
fn a_phrase_with_no_words_shows_and_leaves_no_provisional_text() {
    // The model finds no words in the chunk (noise): nothing is shown, nothing is stored.
    let f = fixture(|_, _, _| Heard::default(), null_files());
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 3.0, 1.5);
    sink.send(Signal::Ended { at_ms: 5000 }).unwrap();
    wait_done(&f);
    assert!(f.events.lock().unwrap().iter().all(|e| !matches!(e, Event::Partial { text, .. } if !text.is_empty())));
    assert!(f.vault.read(&id).unwrap().segments.is_empty());
}

fn enrolled(direction: usize) -> Vec<voices::Enrolled> {
    vec![voices::Enrolled { id: YOU.into(), embedding: voice(0, direction).embedding }]
}

#[test]
fn a_sound_that_matches_the_enrolled_voice_is_you_on_any_channel_and_the_others_keep_their_voices() {
    // The person's print points at 2. On the microphone of a room, voice 0 sounds like them, voice 1 is someone else.
    let mut ledger = Ledger { enrolled: enrolled(2), ..Ledger::default() };
    let room = Heard {
        phrases: vec![phrase(0, 2000, "Empiezo yo con el primer punto", Some(0)), phrase(2000, 4000, "Yo soy otra persona de la sala", Some(1))],
        voices: vec![voice(0, 2), voice(1, 5)],
    };
    let said = ledger.segments(Speaker::You, &chunk(0, 5), room);
    assert_eq!(said.iter().map(|s| s.speaker.clone().unwrap()).collect::<Vec<_>>(), vec![YOU, "v1"]);
    // On the channel of the meeting, the same print is still "you", and another sound is another voice.
    let meeting = Heard { phrases: vec![phrase(0, 2000, "Hablo por el altavoz del equipo", Some(0)), phrase(2000, 4000, "Habla otra persona en la llamada", Some(1))], voices: vec![voice(0, 2), voice(1, 6)] };
    let heard = ledger.segments(Speaker::Others, &chunk(10_000, 5), meeting);
    assert_eq!(heard.iter().map(|s| s.speaker.clone().unwrap()).collect::<Vec<_>>(), vec![YOU, "v2"]);
    // A voice of the microphone that was too short to measure is the person, and the book kept only the others.
    let short = Heard { phrases: vec![phrase(0, 500, "Sí claro que sí", Some(3))], voices: vec![Voice { id: 3, speech_ms: 300, embedding: vec![] }] };
    assert_eq!(ledger.segments(Speaker::You, &chunk(20_000, 1), short)[0].speaker.as_deref(), Some(YOU));
    assert_eq!(ledger.book.voices().map(|voice| voice.id.clone()).collect::<Vec<_>>(), vec!["v1", "v2"]);
}

#[test]
fn without_an_enrolled_voice_the_microphone_is_you_and_is_not_measured() {
    let f = fixture(|_, _, voices| Heard { phrases: vec![phrase(0, 1500, "Yo hablo sin voz guardada", voices.then_some(0))], voices: if voices { vec![voice(0, 2)] } else { vec![] } }, null_files());
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 2.0, 1.5);
    sink.send(Signal::Ended { at_ms: 4000 }).unwrap();
    wait_done(&f);
    assert_eq!(f.transcriber.heard.lock().unwrap().iter().map(|(_, _, voices)| *voices).collect::<Vec<_>>(), vec![false]);
    assert_eq!(f.vault.read(&id).unwrap().segments[0].speaker.as_deref(), Some(YOU));
}

#[test]
fn with_an_enrolled_voice_the_microphone_is_measured_and_the_vault_print_is_the_one_that_labels() {
    let f = fixture(|_, _, voices| Heard { phrases: vec![phrase(0, 1500, "Hablo yo desde la sala", voices.then_some(0))], voices: if voices { vec![voice(0, 2)] } else { vec![] } }, null_files());
    f.vault.put_owner_voice(&voice(0, 2).embedding).unwrap();
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 2.0, 1.5);
    sink.send(Signal::Ended { at_ms: 4000 }).unwrap();
    wait_done(&f);
    assert_eq!(f.transcriber.heard.lock().unwrap().iter().map(|(_, _, voices)| *voices).collect::<Vec<_>>(), vec![true], "the microphone is measured now");
    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.segments[0].speaker.as_deref(), Some(YOU));
    assert!(f.vault.voiceprints(Some(&id)).unwrap().is_empty(), "the person's own voice is not a voice of the meeting");
}

#[test]
fn the_words_of_the_person_reach_the_speech_model_and_an_empty_list_gives_no_prompt() {
    let words = fixture(|_, _, _| Heard::default(), null_files());
    words.vault.put_glossary(&["Laura".to_owned(), "Kubernetes".to_owned()]).unwrap();
    let id = meeting(&words.vault);
    let sink = (words.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 3.0, 1.5);
    sink.send(Signal::Ended { at_ms: 5000 }).unwrap();
    wait_done(&words);
    let prompts = words.transcriber.prompts.lock().unwrap().clone();
    assert!(!prompts.is_empty() && prompts.iter().all(|prompt| prompt == "Laura, Kubernetes"), "{prompts:?}");

    let none = fixture(|_, _, _| Heard::default(), null_files());
    let id = meeting(&none.vault);
    let sink = (none.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 3.0, 1.5);
    sink.send(Signal::Ended { at_ms: 5000 }).unwrap();
    wait_done(&none);
    let prompts = none.transcriber.prompts.lock().unwrap().clone();
    assert!(!prompts.is_empty() && prompts.iter().all(String::is_empty), "{prompts:?}");
}

/// A voice whose cosine similarity to the print (direction 2) is `likeness`, measured over `speech_ms`.
fn sounding(id: u32, likeness: f32, speech_ms: u64) -> Voice {
    let mut embedding = vec![0.0; 8];
    embedding[2] = likeness;
    embedding[5] = (1.0 - likeness * likeness).sqrt();
    Voice { id, speech_ms, embedding }
}

#[test]
fn on_the_microphone_the_person_is_you_unless_a_long_voice_is_clearly_someone_else() {
    let mut ledger = Ledger { enrolled: enrolled(2), ..Ledger::default() };
    // The person's own voice on another microphone: outside the clustering threshold (about 0.75), still the person.
    let other_input = Heard { phrases: vec![phrase(0, 2000, "Hablo yo con otro micrófono", Some(0))], voices: vec![sounding(0, 0.6, 6000)] };
    assert_eq!(ledger.segments(Speaker::You, &chunk(0, 5), other_input)[0].speaker.as_deref(), Some(YOU));
    // A voice far from the print but heard only briefly is not enough to call it someone else.
    let brief = Heard { phrases: vec![phrase(0, 2000, "Una frase corta de alguien", Some(1))], voices: vec![sounding(1, 0.1, 2000)] };
    assert_eq!(ledger.segments(Speaker::You, &chunk(10_000, 5), brief)[0].speaker.as_deref(), Some(YOU));
    // A long voice far from the print is another person in the room.
    let room = Heard { phrases: vec![phrase(0, 2000, "Yo soy otra persona en la sala", Some(2))], voices: vec![sounding(2, 0.1, 6000)] };
    assert_eq!(ledger.segments(Speaker::You, &chunk(20_000, 5), room)[0].speaker.as_deref(), Some("v1"));
    assert_eq!(ledger.book.voices().count(), 1, "the person's voice never became a voice of the meeting");
    // The meeting channel keeps the clustering threshold: a sound at 0.6 there is someone in the call.
    let call = Heard { phrases: vec![phrase(0, 2000, "Alguien habla en la llamada", Some(3))], voices: vec![sounding(3, 0.6, 6000)] };
    assert_ne!(ledger.segments(Speaker::Others, &chunk(30_000, 5), call)[0].speaker.as_deref(), Some(YOU));
}

/// Waits until `done` is true, at most `WAIT_BOUND`.
fn until(done: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !done() {
        assert!(started.elapsed() < crate::test_support::WAIT_BOUND, "waited too long");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Two people who sound alike to the voices of one chunk, taking turns: the diarization of the meeting tells them
/// apart, live after its first run and in the final transcript.
#[test]
fn the_diarization_of_the_meeting_tells_apart_voices_that_one_chunk_cannot() {
    let f = fixture(|_, _, _| Heard { phrases: vec![phrase(0, 1500, "una frase de la reunión", Some(0))], voices: vec![voice(0, 2)] }, null_files());
    // Turn k runs from k * 4.5 s for 3 s, by person k % 2.
    let turns = |heard_ms: u64| -> Vec<crate::platform::Turn> {
        (0..40u64).map(|k| crate::platform::Turn { start_ms: k * 4500, end_ms: k * 4500 + 3000, speaker: (k % 2) as u32 }).filter(|turn| turn.start_ms < heard_ms).collect()
    };
    let speakers = Arc::new(fake::Speakers::answering(turns));
    let refreshed = speakers.refreshed.clone();
    f.transcription.set_speakers(speakers, Arc::new(|| Ok(crate::platform::SpeakerModels { files: Vec::new() })));
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    for k in 0..12u64 {
        talk(&sink, Speaker::Others, k * 4500, 3.0, 1.5);
        if k == 7 {
            // 36 s of the channel: the first diarization runs before the rest of the meeting comes.
            until(|| !refreshed.lock().unwrap().is_empty());
        }
    }
    sink.send(Signal::Ended { at_ms: 12 * 4500 }).unwrap();
    until(|| f.events.lock().unwrap().iter().any(|event| matches!(event, Event::State { state: "done", .. })));
    let mut segments = f.vault.read(&id).unwrap().segments;
    segments.sort_by_key(|s| s.start_ms);
    assert_eq!(segments.len(), 12);
    let label = |k: usize| segments[k].speaker.clone().unwrap();
    for k in 0..12 {
        assert_eq!(label(k), label(k % 2), "phrase {k} is said by person {}", k % 2);
    }
    assert_ne!(label(0), label(1), "two people, two voices");
    assert!(refreshed.lock().unwrap().len() >= 2, "a live run and the final one: {:?}", refreshed.lock().unwrap());
    let prints = f.vault.voiceprints(Some(&id)).unwrap();
    assert!(prints.iter().any(|p| p.id == label(0)) && prints.iter().any(|p| p.id == label(1)));
}

/// A device without the speaker models keeps the voices of the transcriber, as before.
#[test]
fn without_the_speaker_models_the_voices_of_the_transcriber_decide() {
    let f = fixture(|_, _, _| Heard { phrases: vec![phrase(0, 1500, "una frase de la reunión", Some(0))], voices: vec![voice(0, 2)] }, null_files());
    f.transcription.set_speakers(Arc::new(fake::Speakers::default()), Arc::new(|| Err("meetingsModelsMissing")));
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    for k in 0..4u64 {
        talk(&sink, Speaker::Others, k * 4500, 3.0, 1.5);
    }
    sink.send(Signal::Ended { at_ms: 4 * 4500 }).unwrap();
    until(|| f.events.lock().unwrap().iter().any(|event| matches!(event, Event::State { state: "done", .. })));
    let labels: std::collections::BTreeSet<String> = f.vault.read(&id).unwrap().segments.iter().filter_map(|s| s.speaker.clone()).collect();
    assert_eq!(labels.into_iter().collect::<Vec<_>>(), vec!["v1"]);
    assert!(f.warnings.lock().unwrap().is_empty(), "missing speaker models are no warning");
}

#[test]
fn stalled_or_disconnected_work_queues_count_final_speech_only() {
    for disconnected in [false, true] {
        let (sink, incoming) = sync_channel(QUEUE);
        let (work, jobs) = sync_channel(0);
        let _reader = (!disconnected).then_some(jobs);
        let events = Arc::new(Mutex::new(Vec::new()));
        let log = events.clone();
        let capture: Events = Arc::new(move |event| log.lock().unwrap().push(event));
        let pace = Pace { losses: Arc::default(), waiting: AtomicUsize::new(0), rest_until: AtomicU64::new(0), since: Instant::now() };
        talk(&sink, Speaker::You, 0, 1.5, 1.0);
        talk(&sink, Speaker::Others, 5000, 1.5, 1.0);
        drop(sink);
        read(&incoming, &work, "m1", &capture, &pace, None);
        let losses = pace.losses.snapshot();
        assert_eq!(losses.len(), 2);
        assert!(losses.iter().all(|loss| loss.reason == Reason::Queue && loss.end_ms > loss.start_ms));
        assert!(losses[0].end_ms < losses[1].start_ms);
        assert_eq!(events.lock().unwrap().as_slice(), [Event::State { meeting: "m1".into(), state: "behind" }]);
    }
}

#[test]
fn a_single_dropped_final_is_partial_even_when_the_helper_recovers() {
    struct FirstFailure(AtomicUsize);
    impl Transcriber for FirstFailure {
        fn open(&self, files: ModelFiles) -> Result<Box<dyn Listening>, Code> {
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                return Ok(Box::new(Fail));
            }
            fake::Transcriber::answering(|_, _, _| Heard { phrases: vec![phrase(0, 900, "Words after recovery.", None)], voices: vec![] }).open(files)
        }
    }
    struct Fail;
    impl Listening for Fail {
        fn hear(&mut self, _: &[f32], _: Language, _: bool, _: &str) -> Result<Heard, Code> { Err("meetingsTranscribeFailed") }
        fn hear_now(&mut self, _: &[f32], _: Language, _: &str) -> Result<String, Code> { Err("meetingsTranscribeFailed") }
        fn enroll(&mut self, _: &[f32]) -> Result<Voice, Code> { unreachable!() }
    }
    let mut f = fixture(|_, _, _| Heard::default(), null_files());
    Arc::get_mut(&mut f.transcription).unwrap().transcriber = Arc::new(FirstFailure(AtomicUsize::new(0)));
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 1.0, 1.0);
    talk(&sink, Speaker::You, 4000, 1.0, 1.0);
    drop(sink);
    wait_done(&f);
    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.losses.len(), 1);
    assert_eq!(read.losses[0].reason, Reason::Model);
    assert!(read.losses[0].end_ms < 4000);
    assert_eq!(read.segments[0].text, "Words after recovery.");
    assert!(matches!(f.events.lock().unwrap().last(), Some(Event::State { state: "incomplete", .. })));
}

#[test]
fn a_retry_resumes_the_same_writer_for_new_speech_and_preserves_the_lost_range() {
    let attempts = AtomicUsize::new(0);
    let (resume, gate) = sync_channel(1);
    let gate = Mutex::new(gate);
    let f = fixture(
        |_, _, _| Heard { phrases: vec![phrase(0, 900, "Only after retry.", None)], voices: vec![] },
        Arc::new(move |settings| {
            if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err("meetingsModelLoadFailed");
            }
            gate.lock().unwrap().recv_timeout(crate::test_support::WAIT_BOUND).unwrap();
            null_files()(settings)
        }),
    );
    let id = meeting(&f.vault);
    let losses = Arc::new(Losses::default());
    let sink = (f.transcription.consumer())(&id, losses.clone()).unwrap();
    talk(&sink, Speaker::You, 0, 1.0, 1.0);
    until(|| losses.partial());
    assert!(f.vault.read(&id).unwrap().transcribing);
    // Reopening a view after the event recovers the status even while the retry is in flight.
    assert!(f.transcription.interrupted(&id));
    assert!(!f.transcription.interrupted("different"));
    assert_eq!(f.transcription.retry("different"), Err("meetingNoRecording"));
    f.transcription.retry(&id).unwrap();
    assert!(f.transcription.interrupted(&id));
    resume.send(()).unwrap();
    until(|| f.events.lock().unwrap().iter().any(|event| matches!(event, Event::State { state: "ready", .. })));
    assert!(!f.transcription.interrupted(&id));
    assert!(losses.partial());
    assert_eq!(f.transcription.retry(&id), Err("meetingNoRecording"));
    talk(&sink, Speaker::You, 4000, 1.0, 1.0);
    drop(sink);
    wait_done(&f);
    let doc = f.vault.read(&id).unwrap();
    assert!(!doc.transcribing);
    assert_eq!(doc.losses.len(), 1);
    assert_eq!(doc.losses[0].reason, Reason::Model);
    assert!(doc.losses[0].end_ms < 4000);
    assert_eq!(doc.segments.len(), 1);
    assert!(doc.segments[0].start_ms >= 4000);
    assert_eq!(doc.segments[0].text, "Only after retry.");
    assert!(matches!(f.events.lock().unwrap().last(), Some(Event::State { state: "incomplete", .. })));
}

#[test]
fn final_diarization_preserves_named_phrases_and_explicit_moves_across_merges_and_splits() {
    use crate::platform::Turn;
    let f = fixture(|_, _, _| Heard::default(), null_files());
    let id = meeting(&f.vault);
    let naming = Naming::new(f.vault.clone());
    f.transcription.set_naming(naming.clone());
    let mut ledger = Ledger::default();
    let a = ledger.book.fresh_id();
    let b = ledger.book.fresh_id();
    let c = ledger.book.fresh_id();
    let drafts = [a.clone(), a.clone(), b.clone(), c].into_iter().enumerate().map(|(at, voice)| {
        let start_ms = at as u64 * 1000;
        Draft {
            start_ms, end_ms: start_ms + 1000, live: Some(voice.clone()), speaker: Some(voice),
            observation: None, text: format!("Phrase {at}"), others: true, print: None,
        }
    }).collect();
    let mut lines = ledger.number(drafts);
    for line in &lines {
        f.vault.append_segment(&id, line).unwrap();
    }
    naming.name(&id, &a, "Rosa").unwrap();
    naming.name(&id, &b, "Luis").unwrap();
    // The stored phrase now differs from the label in the writer's ledger.
    lines[3].speaker = Some(YOU.to_owned());
    f.vault.append_segment(&id, &lines[3]).unwrap();
    let events = f.transcription.events.lock().unwrap().clone();
    let merged = vec![Turn { start_ms: 0, end_ms: 4000, speaker: 9 }];
    f.transcription.apply(&id, &mut ledger, &Refresh { generation: 1, turns: merged.clone() }, &events);
    let future = ledger.voice_of(9).unwrap();
    assert!(future != a && future != b, "a conflicting cluster must not claim either identity");
    assert_eq!(f.vault.read(&id).unwrap().segments, lines);
    let split = (0..4u32).map(|speaker| {
        let start_ms = u64::from(speaker) * 1000;
        Turn { speaker, start_ms, end_ms: start_ms + 1000 }
    }).collect();
    f.transcription.apply(&id, &mut ledger, &Refresh { generation: 2, turns: split }, &events);
    assert_eq!(f.vault.read(&id).unwrap().segments, lines);

    // A deliberate correction can still combine the two. The old model's labels must not undo it.
    naming.name(&id, &b, "Rosa").unwrap();
    lines[2].speaker = Some(a.clone());
    f.transcription.apply(&id, &mut ledger, &Refresh { generation: 3, turns: merged }, &events);
    assert_eq!(ledger.voice_of(9).as_deref(), Some(a.as_str()));
    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.segments, lines);
    assert_eq!(read.voices.names.len(), 1);
    assert_eq!(read.voices.names[&a], "Rosa");
}

#[test]
fn a_cross_meeting_guess_is_not_a_manual_assignment() {
    let f = fixture(|_, _, _| Heard::default(), null_files());
    let id = meeting(&f.vault);
    let line = Segment { id: 1, start_ms: 0, end_ms: 1000, text: "Hello".into(), speaker: Some("v1".into()) };
    f.vault.append_segment(&id, &line).unwrap();
    let mut voices = f.vault.voices(&id).unwrap();
    voices.names.insert("v1".into(), "Rosa".into());
    voices.known.insert("v1".into(), "from-library".into());
    f.vault.put_voices(&id, &voices).unwrap();
    let changed = f.vault.relabel_speakers(&id, |_| Some("v2".into())).unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].speaker.as_deref(), Some("v2"));
}
