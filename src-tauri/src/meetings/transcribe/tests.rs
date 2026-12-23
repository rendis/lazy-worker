//! The transcription of a recording with the fake model helper: ids, clock, speakers, voiceprints, the queue.

use super::*;
use crate::{
    meetings::vault::Meta,
    platform::{
        fake, Phrase, SpeechFiles, Voice, SAMPLE_RATE,
    },
};
use std::{path::PathBuf, time::Duration};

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
    Arc::new(|_| Ok(ModelFiles { speech: SpeechFiles::Whisper(crate::test_support::empty_file()), voice_segmentation: crate::test_support::empty_file(), voice_embedding: crate::test_support::empty_file(), voice_activity: crate::test_support::empty_file() }))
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
    let turns = move |heard_ms: u64| -> Vec<crate::platform::Turn> {
        (0..40u64).map(|k| crate::platform::Turn { start_ms: k * 5500, end_ms: k * 5500 + 3000, speaker: (k % 2) as u32 }).filter(|turn| turn.start_ms < heard_ms).collect()
    };
    let speakers = Arc::new(fake::Speakers::answering(turns));
    let refreshed = speakers.refreshed.clone();
    f.transcription.set_speakers(speakers, Arc::new(|| Ok(crate::platform::SpeakerModels { files: Vec::new() })));
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    for k in 0..12u64 {
        talk(&sink, Speaker::Others, k * 5500, 3.0, 2.5);
        if k == 7 {
            // 36 s of the channel: the first diarization runs before the rest of the meeting comes.
            until(|| !refreshed.lock().unwrap().is_empty());
        }
    }
    sink.send(Signal::Ended { at_ms: 12 * 5500 }).unwrap();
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
        talk(&sink, Speaker::Others, k * 5500, 3.0, 2.5);
    }
    sink.send(Signal::Ended { at_ms: 4 * 5500 }).unwrap();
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
        read(&incoming, &work, "m1", &capture, &pace, None, None);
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
    talk(&sink, Speaker::You, 0, 1.0, 2.5);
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
    talk(&sink, Speaker::You, 4000, 1.0, 2.5);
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
            observation: None, text: format!("Phrase {at}"), others: true, print: None, tentative: false, model: None,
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
    f.transcription.apply(&id, &mut ledger, &Refresh { generation: 1, turns: merged.clone() }, &events, false);
    let future = ledger.voice_of(9).unwrap();
    assert!(future != a && future != b, "a conflicting cluster must not claim either identity");
    assert_eq!(f.vault.read(&id).unwrap().segments, lines);
    let split = (0..4u32).map(|speaker| {
        let start_ms = u64::from(speaker) * 1000;
        Turn { speaker, start_ms, end_ms: start_ms + 1000 }
    }).collect();
    f.transcription.apply(&id, &mut ledger, &Refresh { generation: 2, turns: split }, &events, false);
    assert_eq!(f.vault.read(&id).unwrap().segments, lines);

    // A deliberate correction can still combine the two. The old model's labels must not undo it.
    naming.name(&id, &b, "Rosa").unwrap();
    lines[2].speaker = Some(a.clone());
    f.transcription.apply(&id, &mut ledger, &Refresh { generation: 3, turns: merged }, &events, false);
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
    let line = Segment { id: 1, start_ms: 0, end_ms: 1000, text: "Hello".into(), speaker: Some("v1".into()), tentative: false, model: None };
    f.vault.append_segment(&id, &line).unwrap();
    let mut voices = f.vault.voices(&id).unwrap();
    voices.names.insert("v1".into(), "Rosa".into());
    voices.known.insert("v1".into(), "from-library".into());
    f.vault.put_voices(&id, &voices).unwrap();
    let changed = f.vault.relabel_speakers(&id, |_| Some("v2".into())).unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].speaker.as_deref(), Some("v2"));
}

/// A ledger whose meeting channel was diarized: speaker 0 is voice "v1", heard as direction 0 in the sounds.
fn diarized_ledger() -> Ledger {
    let mut ledger = Ledger { diarized: true, ..Ledger::default() };
    ledger.voices.insert(0, None);
    let sure = Named { voice: ledger.voice_of(0), sure: true };
    let first = Heard { phrases: vec![phrase(0, 3000, "Uno de los puntos", Some(0))], voices: vec![voice(0, 0)] };
    let a = ledger.segments_named(Speaker::Others, &chunk(0, 4), first, &[sure]);
    assert_eq!(a[0].speaker.as_deref(), Some("v1"));
    assert!(!a[0].tentative);
    ledger
}

fn said(ledger: &mut Ledger, start_ms: u64, direction: usize, named: Named) -> Segment {
    let heard = Heard { phrases: vec![phrase(0, 3000, "Otra frase de la reunión", Some(0))], voices: vec![voice(0, direction)] };
    ledger.segments_named(Speaker::Others, &chunk(start_ms, 4), heard, &[named]).remove(0)
}

#[test]
fn a_distinct_voice_after_the_diarization_gets_a_new_id_at_once_and_asks_for_a_sooner_pass() {
    let mut ledger = diarized_ledger();
    // The helper's nearest speaker is v1, but the phrase sounds like nobody the diarization knows.
    let strange = said(&mut ledger, 5_000, 3, Named { voice: Some("v1".into()), sure: false });
    assert_eq!(strange.speaker.as_deref(), Some("v2"), "a voice of its own, not argmax");
    assert!(strange.tentative);
    assert!(std::mem::take(&mut ledger.novel), "the diarization is asked to look again");
    // The same new person a moment later keeps that id, and does not ask again.
    let again = said(&mut ledger, 10_000, 3, Named { voice: Some("v1".into()), sure: false });
    assert_eq!(again.speaker.as_deref(), Some("v2"));
    assert!(!ledger.novel);
}

#[test]
fn a_similar_voice_keeps_the_existing_id() {
    let mut ledger = diarized_ledger();
    let same = said(&mut ledger, 5_000, 0, Named { voice: Some("v1".into()), sure: true });
    assert_eq!((same.speaker.as_deref(), same.tentative), (Some("v1"), false));
    // The helper doubts it, but the sound is the print of v1: the voice stays, as a guess, and nobody is new.
    let doubted = said(&mut ledger, 10_000, 0, Named { voice: Some("v1".into()), sure: false });
    assert_eq!((doubted.speaker.as_deref(), doubted.tentative), (Some("v1"), true));
    // No answer from the helper: the nearest print above the floor, as a guess.
    let unanswered = said(&mut ledger, 15_000, 0, Named::default());
    assert_eq!((unanswered.speaker.as_deref(), unanswered.tentative), (Some("v1"), true));
    assert!(!ledger.novel);
}

#[test]
fn a_sound_too_short_to_be_a_person_is_not_a_new_voice() {
    let mut ledger = diarized_ledger();
    let heard = Heard { phrases: vec![phrase(0, 3000, "Otra frase de la reunión", Some(0))], voices: vec![Voice { speech_ms: voices::ENROLL_MS - 1, ..voice(0, 3) }] };
    let short = ledger.segments_named(Speaker::Others, &chunk(5_000, 4), heard, &[Named { voice: Some("v1".into()), sure: false }]).remove(0);
    assert_eq!((short.speaker.as_deref(), short.tentative), (Some("v1"), true));
    assert!(!ledger.novel);
}

#[test]
fn a_provisional_voice_becomes_the_diarized_speaker_and_keeps_its_id() {
    provisional_voice_is_diarized(12);
}

#[test]
fn a_provisional_phrase_that_no_final_turn_covers_takes_the_nearest_speaker() {
    // The final diarization leaves the last phrase of B out: it is no phantom person and no guess any more.
    provisional_voice_is_diarized(11);
}

/// Person A, then B whose live phrases are provisional; the diarization finds B's turns up to (not including) `b_until`.
fn provisional_voice_is_diarized(b_until: u64) {
    let f = fixture(
        |samples, _, _| {
            // The first half of the meeting is person A (direction 0), the second person B (direction 3); a tone's
            // amplitude says which.
            let direction = if samples.iter().fold(0.0f32, |peak, x| peak.max(x.abs())) > 0.2 { 3 } else { 0 };
            Heard { phrases: vec![phrase(0, 1500, "una frase de la reunión", Some(0))], voices: vec![voice(0, direction)] }
        },
        null_files(),
    );
    // Live, the diarization only knows A (one speaker); the final pass finds B as speaker 1. B sounds like nobody the
    // first one knows.
    let turns = move |heard_ms: u64| -> Vec<crate::platform::Turn> {
        let mut turns: Vec<crate::platform::Turn> = (0..8u64).map(|k| crate::platform::Turn { start_ms: k * 5500, end_ms: k * 5500 + 3000, speaker: 0 }).collect();
        if heard_ms > 48_000 {
            turns.extend((8..b_until).map(|k| crate::platform::Turn { start_ms: k * 5500, end_ms: k * 5500 + 3000, speaker: 1 }));
        }
        turns
    };
    let speakers = Arc::new(fake::Speakers::answering(turns).scoring(|start, _| if start >= 41_000 { 0.3 } else { 0.9 }));
    let refreshed = speakers.refreshed.clone();
    f.transcription.set_speakers(speakers, Arc::new(|| Ok(crate::platform::SpeakerModels { files: Vec::new() })));
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    let loud = |start_ms: u64| {
        let step = SAMPLE_RATE as usize / 50;
        for i in 0..150u64 {
            let samples = (0..step).map(|n| 0.3 * ((i as usize * step + n) as f32 * 0.21).sin()).collect();
            sink.send(Signal::Audio(Frame { speaker: Speaker::Others, start_ms: start_ms + i * 20, samples })).unwrap();
        }
        for i in 150..275u64 {
            sink.send(Signal::Audio(Frame { speaker: Speaker::Others, start_ms: start_ms + i * 20, samples: vec![0.0; step] })).unwrap();
        }
    };
    for k in 0..8u64 {
        talk(&sink, Speaker::Others, k * 5500, 3.0, 2.5);
        if k == 7 {
            until(|| !refreshed.lock().unwrap().is_empty());
        }
    }
    for k in 8..12u64 {
        loud(k * 5500);
    }
    // The live phrases of B are provisional, with an id of their own.
    until(|| f.vault.read(&id).unwrap().segments.len() >= 12);
    let live = f.vault.read(&id).unwrap().segments;
    let strangers: Vec<&Segment> = live.iter().filter(|s| s.start_ms >= 41_000).collect();
    assert!(!strangers.is_empty() && strangers.iter().all(|s| s.tentative), "B is a guess until the diarization looks again: {live:?}");
    let provisional = strangers[0].speaker.clone().unwrap();
    assert!(strangers.iter().all(|s| s.speaker.as_deref() == Some(provisional.as_str())), "one new person, one id");
    assert_ne!(Some(provisional.as_str()), live[0].speaker.as_deref());
    sink.send(Signal::Ended { at_ms: 12 * 5500 }).unwrap();
    wait_done(&f);
    let mut done = f.vault.read(&id).unwrap().segments;
    done.sort_by_key(|s| s.start_ms);
    assert!(done.iter().all(|s| !s.tentative), "the final diarization confirms everything: {done:?}");
    assert!(done.iter().filter(|s| s.start_ms >= 41_000).all(|s| s.speaker.as_deref() == Some(provisional.as_str())), "B keeps the id it had: {done:?}");
    assert!(done.iter().filter(|s| s.start_ms < 41_000).all(|s| s.speaker.as_deref() == done[0].speaker.as_deref()), "{done:?}");
}

/// Files for either speech model, chosen from the settings of the recording, as the app's `open_for` does.
fn both_models() -> Files {
    Arc::new(|settings| {
        let none = || crate::test_support::empty_file();
        let speech = match settings.transcription_engine {
            TranscriptionEngine::Whisper => SpeechFiles::Whisper(none()),
            TranscriptionEngine::Parakeet => SpeechFiles::Parakeet { encoder: none(), decoder: none(), joiner: none(), tokens: none() },
            TranscriptionEngine::CohereNano => SpeechFiles::CohereNano { weights: none(), tokenizer: none(), alignment: none(), whisper: None },
        };
        Ok(ModelFiles { speech, voice_segmentation: none(), voice_embedding: none(), voice_activity: none() })
    })
}

fn wait_until(what: &str, ready: impl Fn() -> bool) {
    for _ in 0..500 {
        if ready() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("{what}");
}

#[test]
fn the_speech_model_changes_mid_recording_and_no_audio_is_lost_or_heard_twice() {
    let counter = Arc::new(AtomicUsize::new(0));
    let turn = counter.clone();
    let f = fixture(
        move |_, _, _| Heard { phrases: vec![phrase(0, 900, &format!("Frase número {} del grupo", turn.fetch_add(1, Ordering::SeqCst) + 1), None)], voices: vec![] },
        both_models(),
    );
    f.transcription.set_settings(Arc::new(|| Settings { transcription_engine: TranscriptionEngine::Whisper, ..Settings::default() }));
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    // The first phrase is written by Whisper.
    talk(&sink, Speaker::You, 0, 1.5, 2.5);
    wait_until("the first chunk was not heard", || f.transcriber.heard_by.lock().unwrap().len() == 1);
    assert_eq!(f.transcription.engine_of(&id), Some(TranscriptionEngine::Whisper));
    // The model changes, and loading takes a while. Audio keeps coming meanwhile.
    *f.transcriber.open_delay.lock().unwrap() = Duration::from_millis(600);
    f.transcription.switch(&id, TranscriptionEngine::CohereNano).unwrap();
    assert_eq!(f.transcription.engine_of(&id), Some(TranscriptionEngine::CohereNano));
    thread::sleep(Duration::from_millis(100));
    for round in 1..=3u64 {
        talk(&sink, Speaker::You, round * 4000, 1.5, 2.5);
    }
    sink.send(Signal::Ended { at_ms: 20_000 }).unwrap();
    wait_done(&f);

    // Two sessions, Whisper first. Every chunk was heard once: the first by Whisper, the three that came while the new
    // model loaded, all of them, by Cohere Nano, in order.
    assert_eq!(*f.transcriber.opened.lock().unwrap(), vec!["whisper", "cohere"]);
    let by = f.transcriber.heard_by.lock().unwrap().clone();
    assert_eq!(by.iter().map(|(model, _)| *model).collect::<Vec<_>>(), vec!["whisper", "cohere", "cohere", "cohere"]);
    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.segments.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
    // Each chunk was written once and in order (the quick readings of a phrase in progress also count, so the numbers may skip).
    let numbers: Vec<usize> = read.segments.iter().map(|s| s.text.split_whitespace().nth(2).unwrap().parse().unwrap()).collect();
    assert!(numbers.windows(2).all(|pair| pair[0] < pair[1]), "{numbers:?}");
    assert_eq!(read.segments.iter().map(|s| s.model.as_deref().unwrap()).collect::<Vec<_>>(), vec!["whisper-large-v3-turbo", "cohere-nano", "cohere-nano", "cohere-nano"]);
    assert!(read.losses.is_empty(), "{:?}", read.losses);
    assert!(f.warnings.lock().unwrap().is_empty());
    let states: Vec<&str> = f.events.lock().unwrap().iter().filter_map(|e| if let Event::State { state, .. } = e { Some(*state) } else { None }).collect();
    assert_eq!(states, vec!["loading", "ready", "loading", "ready", "done"]);
    // The recording is over: nothing keeps its model.
    assert_eq!(f.transcription.engine_of(&id), None);
    assert_eq!(f.transcription.switch(&id, TranscriptionEngine::Whisper), Err("meetingNoRecording"));
}

#[test]
fn a_meeting_on_hold_lets_its_model_go_and_loads_it_again_when_it_goes_on() {
    let f = fixture(|_, _, _| Heard { phrases: vec![phrase(0, 900, "Una frase del grupo", None)], voices: vec![] }, both_models());
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 1.5, 0.0);
    sink.send(Signal::Paused { at_ms: 1500 }).unwrap();
    sink.send(Signal::Held).unwrap();
    // What was said before the wait is whole, and nothing loads while it lasts.
    wait_until("the last phrase was not written", || f.vault.read(&id).unwrap().segments.len() == 1);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(f.transcriber.opened.lock().unwrap().len(), 1);
    // Another meeting is written meanwhile, from its start to its end.
    let other = meeting(&f.vault);
    let its = (f.transcription.consumer())(&other, Arc::default()).unwrap();
    talk(&its, Speaker::You, 0, 1.5, 1.5);
    its.send(Signal::Ended { at_ms: 3000 }).unwrap();
    wait_done(&f);
    assert_eq!(f.vault.read(&other).unwrap().segments.len(), 1);

    sink.send(Signal::Resumed { at_ms: 60_000 }).unwrap();
    talk(&sink, Speaker::You, 60_000, 1.5, 1.5);
    sink.send(Signal::Ended { at_ms: 63_000 }).unwrap();
    wait_until("the meeting did not end", || !f.vault.read(&id).unwrap().transcribing && f.vault.read(&id).unwrap().segments.len() == 2);
    let read = f.vault.read(&id).unwrap();
    assert!(read.segments[1].start_ms >= 59_500, "the clock went on during the wait");
    assert!(read.losses.is_empty(), "{:?}", read.losses);
    assert_eq!(f.transcriber.opened.lock().unwrap().len(), 3);
}

#[test]
fn a_model_that_cannot_load_leaves_the_recording_with_the_one_it_had() {
    let calls = Arc::new(AtomicUsize::new(0));
    let opened = calls.clone();
    let none = || crate::test_support::empty_file();
    let files: Files = Arc::new(move |settings| {
        if settings.transcription_engine == TranscriptionEngine::CohereNano {
            opened.fetch_add(1, Ordering::SeqCst);
            return Err("meetingsModelsMissing");
        }
        Ok(ModelFiles { speech: SpeechFiles::Whisper(none()), voice_segmentation: none(), voice_embedding: none(), voice_activity: none() })
    });
    let f = fixture(|_, _, _| Heard { phrases: vec![phrase(0, 900, "Una frase del grupo", None)], voices: vec![] }, files);
    f.transcription.set_settings(Arc::new(|| Settings { transcription_engine: TranscriptionEngine::Whisper, ..Settings::default() }));
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 1.5, 2.5);
    wait_until("the first chunk was not heard", || f.transcriber.heard_by.lock().unwrap().len() == 1);
    f.transcription.switch(&id, TranscriptionEngine::CohereNano).unwrap();
    wait_until("the change was not tried", || calls.load(Ordering::SeqCst) == 1);
    wait_until("the old model did not come back", || f.transcriber.opened.lock().unwrap().len() == 2);
    talk(&sink, Speaker::You, 5000, 1.5, 2.5);
    sink.send(Signal::Ended { at_ms: 9000 }).unwrap();
    wait_done(&f);
    assert_eq!(*f.warnings.lock().unwrap(), vec!["meetingsModelsMissing"]);
    assert!(f.transcriber.heard_by.lock().unwrap().iter().all(|(model, _)| *model == "whisper"));
    assert!(f.vault.read(&id).unwrap().segments.iter().all(|s| s.model.as_deref() == Some("whisper-large-v3-turbo")));
}

#[test]
fn a_segment_reads_and_writes_as_before_when_it_has_no_model() {
    let old = r#"{"id":4,"startMs":10,"endMs":20,"speaker":"v1","text":"hola"}"#;
    let line: Segment = serde_json::from_str(old).unwrap();
    assert_eq!(line.model, None);
    // Nothing new is written for a line with no model, so the last stable release reads exactly what it did.
    assert_eq!(serde_json::to_string(&line).unwrap(), old);
    let marked = Segment { model: Some("cohere-nano".into()), ..line };
    let text = serde_json::to_string(&marked).unwrap();
    assert!(text.contains(r#""model":"cohere-nano""#));
    assert_eq!(serde_json::from_str::<Segment>(&text).unwrap(), marked);
}

/// The fixture with the audio of each recording kept for the end-of-meeting pass, and the vault telling it of deleted
/// meetings, as `Meetings::keep_audio_in` wires them.
fn with_audio(f: &Fixture) -> Arc<audio::AudioStore> {
    let store = audio::AudioStore::open(f._folder.0.join("meeting-audio"));
    f.transcription.set_audio(store.clone());
    let transcription = Arc::downgrade(&f.transcription);
    f.vault.set_forget(Arc::new(move |meeting| {
        if let Some(transcription) = transcription.upgrade() {
            transcription.forget_audio(meeting);
        }
    }));
    store
}

// The fake also answers previews. A delayed preview can include the pre-roll, 3 s of speech and nearly
// 2 s of silence. Only a window longer than a whole turn is unambiguously part of the end pass.
const LIVE_TURN_MS: u64 = 5500;

/// Live, a chunk is one phrase "en vivo"; the end pass hears windows of many seconds and answers one phrase
/// for each 5.5 s turn in them ("final").
fn live_and_pass(samples: &[f32], _: Language, _: bool) -> Heard {
    let ms = audio_ms(samples);
    if ms <= LIVE_TURN_MS {
        return Heard { phrases: vec![phrase(0, ms.min(3000), "una frase dicha en vivo por la persona", None)], voices: vec![] };
    }
    let phrases = (0..ms.div_ceil(LIVE_TURN_MS)).map(|k| phrase(k * LIVE_TURN_MS, (k * LIVE_TURN_MS + 3000).min(ms), &format!("la frase final número {k} de esta ventana"), None)).collect();
    Heard { phrases, voices: vec![] }
}

fn four_turns(f: &Fixture, id: &str) -> Sink {
    let sink = (f.transcription.consumer())(id, Arc::default()).unwrap();
    for k in 0..4u64 {
        talk(&sink, Speaker::You, k * 5500, 3.0, 2.5);
    }
    // Every live chunk is written before the recording ends.
    until(|| f.vault.read(id).unwrap().segments.len() == 4);
    sink
}

fn states(f: &Fixture) -> Vec<&'static str> {
    f.events.lock().unwrap().iter().filter_map(|event| if let Event::State { state, .. } = event { Some(*state) } else { None }).collect()
}

#[test]
fn the_end_pass_replaces_the_live_text_keeps_the_ids_and_deletes_the_audio() {
    let f = fixture(live_and_pass, null_files());
    let store = with_audio(&f);
    let id = meeting(&f.vault);
    let sink = four_turns(&f, &id);
    assert!(store.holds(&id), "the audio waits for the pass while the meeting runs");
    assert_eq!(store.files(), 1);
    sink.send(Signal::Ended { at_ms: 4 * 5500 }).unwrap();
    wait_done(&f);
    let doc = f.vault.read(&id).unwrap();
    assert_eq!(doc.segments.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 2, 3, 4], "the new lines keep the ids of the live lines under them");
    assert!(doc.segments.iter().all(|s| s.text.starts_with("la frase final") && s.speaker.as_deref() == Some(YOU)), "{:?}", doc.segments);
    assert!(!doc.improving && !doc.improve_failed && !doc.transcribing);
    let events = f.events.lock().unwrap();
    let replaced = events.iter().find_map(|event| if let Event::Replaced { segments, .. } = event { Some(segments.clone()) } else { None }).expect("the views hear of the new transcript");
    assert_eq!(replaced.len(), 4);
    drop(events);
    assert_eq!(states(&f).iter().rev().take(2).copied().collect::<Vec<_>>(), vec!["done", "improving"]);
    // The pass reads with its own pacing, from beam 5.
    assert!(f.transcriber.tuned.lock().unwrap().iter().all(|tuning| tuning.beam == Tuning::FINAL.beam));
    assert!(!store.holds(&id));
    assert_eq!(store.files(), 0, "no audio is left once the meeting is processed");
}

#[test]
fn a_failed_end_pass_keeps_the_live_text_says_so_and_deletes_the_audio() {
    let f = fixture(live_and_pass, null_files());
    let store = with_audio(&f);
    let id = meeting(&f.vault);
    let sink = four_turns(&f, &id);
    f.transcriber.failing.store(true, Ordering::SeqCst);
    sink.send(Signal::Ended { at_ms: 4 * 5500 }).unwrap();
    wait_done(&f);
    let doc = f.vault.read(&id).unwrap();
    assert_eq!(doc.segments.len(), 4);
    assert!(doc.segments.iter().all(|s| s.text == "una frase dicha en vivo por la persona"));
    assert!(doc.improve_failed && !doc.improving);
    assert!(!f.events.lock().unwrap().iter().any(|event| matches!(event, Event::Replaced { .. })));
    assert_eq!(store.files(), 0);
}

#[test]
fn deleting_a_meeting_deletes_its_audio_at_once() {
    let f = fixture(live_and_pass, null_files());
    let store = with_audio(&f);
    let id = meeting(&f.vault);
    let sink = four_turns(&f, &id);
    assert_eq!(store.files(), 1);
    f.vault.delete(&id).unwrap();
    assert!(!store.holds(&id));
    assert_eq!(store.files(), 0, "the audio of a deleted meeting goes before the recording ends");
    // Audio that still comes is dropped, and the end of the recording finds nothing to read again.
    talk(&sink, Speaker::You, 30_000, 3.0, 2.5);
    sink.send(Signal::Ended { at_ms: 36_000 }).unwrap();
    wait_done(&f);
    assert_eq!(store.files(), 0);
}

#[test]
fn the_beam_steps_down_only_on_sustained_slowness_after_a_warm_up_and_never_up_again() {
    let mut pacing = Pacing::default();
    assert_eq!(pacing.tuning(), Tuning::FINAL);
    // The first measured chunk is a cold start (kernels, beams): however slow, it does not count.
    assert!(!pacing.heard(20_000, 40_000));
    // Short chunks say nothing; chunks read in a third of their time keep the beam.
    assert!(!pacing.heard(2_000, 10_000));
    for _ in 0..10 {
        assert!(!pacing.heard(20_000, 6_000));
    }
    // One hard chunk (music, a long fallback), even a very slow one, is not sustained slowness.
    assert!(!pacing.heard(20_000, 60_000));
    for _ in 0..3 {
        assert!(!pacing.heard(20_000, 4_000));
    }
    // Two slow chunks out of three are not either.
    for rtf in [16_000, 4_000, 16_000, 4_000] {
        assert!(!pacing.heard(20_000, rtf));
    }
    assert_eq!(pacing.beam, 5);
    // Sustained: 5, then 3 (after a warm-up chunk and three slow ones at the new width), then greedy, and no lower.
    let mut steps = Vec::new();
    for _ in 0..40 {
        if pacing.heard(20_000, 16_000) {
            steps.push(pacing.beam);
        }
    }
    assert_eq!(steps, vec![3, 1]);
    // Fast again: it stays where it is for the rest of the recording.
    for _ in 0..10 {
        pacing.heard(20_000, 2_000);
    }
    assert_eq!(pacing.beam, 1);
    // The end pass paces itself from beam 5, and keeps it while it reads faster than real time.
    let mut pass = Pacing::pass();
    assert_eq!(pass.tuning(), Tuning::FINAL);
    for _ in 0..10 {
        assert!(!pass.heard(30_000, 24_000));
    }
    assert_eq!(pass.beam, 5);
}

/// Live and pass answers as `live_and_pass`, and every window of the end pass (longer than a live chunk) waits while `hold`
/// is on. `windows` counts the windows that the pass started.
fn holding_pass(hold: &Arc<std::sync::atomic::AtomicBool>, windows: &Arc<AtomicUsize>) -> impl Fn(&[f32], Language, bool) -> Heard + Send + Sync + 'static {
    let (hold, windows) = (hold.clone(), windows.clone());
    move |samples, language, voices| {
        if audio_ms(samples) > LIVE_TURN_MS {
            windows.fetch_add(1, Ordering::SeqCst);
            let started = std::time::Instant::now();
            while hold.load(Ordering::SeqCst) && started.elapsed() < crate::test_support::WAIT_BOUND {
                thread::sleep(Duration::from_millis(5));
            }
        }
        live_and_pass(samples, language, voices)
    }
}

#[test]
fn keeping_only_the_summary_during_the_end_pass_wins_and_nothing_comes_back() {
    let (hold, windows) = (Arc::new(std::sync::atomic::AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
    let f = fixture(holding_pass(&hold, &windows), null_files());
    let store = with_audio(&f);
    let id = meeting(&f.vault);
    // The meeting channel speaks: the pass reads it last, after it opened the file for the last time.
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    for k in 0..4u64 {
        talk(&sink, Speaker::Others, k * 5500, 3.0, 2.5);
    }
    until(|| f.vault.read(&id).unwrap().segments.len() == 4);
    sink.send(Signal::Ended { at_ms: 4 * 5500 }).unwrap();
    until(|| windows.load(Ordering::SeqCst) == 1);
    // The person keeps only the summary while the pass reads its last window.
    f.vault.keep_only_summary(&id).unwrap();
    assert_eq!(store.files(), 0, "the audio goes at once");
    hold.store(false, Ordering::SeqCst);
    wait_done(&f);
    let doc = f.vault.read(&id).unwrap();
    assert!(doc.summary_only && doc.segments.is_empty(), "{:?}", doc.segments);
    assert!(!doc.improving && !doc.improve_failed);
    assert!(!f.events.lock().unwrap().iter().any(|event| matches!(event, Event::Replaced { .. })), "the views never hear of lines that are gone");
    assert_eq!(store.files(), 0);
}

#[test]
fn an_end_pass_lets_its_helper_go_while_another_recording_runs_and_goes_on_after_it() {
    let (hold, windows) = (Arc::new(std::sync::atomic::AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
    let f = fixture(holding_pass(&hold, &windows), null_files());
    with_audio(&f);
    // The first meeting: 44 s of speech, two windows for the pass.
    let first = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&first, Arc::default()).unwrap();
    for k in 0..8u64 {
        talk(&sink, Speaker::You, k * 5500, 3.0, 2.5);
    }
    until(|| f.vault.read(&first).unwrap().segments.len() == 8);
    sink.send(Signal::Ended { at_ms: 8 * 5500 }).unwrap();
    until(|| windows.load(Ordering::SeqCst) == 1);
    // The next meeting starts while the pass reads its first window.
    let second = meeting(&f.vault);
    let next = (f.transcription.consumer())(&second, Arc::default()).unwrap();
    hold.store(false, Ordering::SeqCst);
    talk(&next, Speaker::You, 0, 3.0, 2.5);
    until(|| f.vault.read(&second).unwrap().segments.len() == 1);
    // The fake and each open session hold one reference. Wait for the first session to drop
    // while the second is still live, even if its writer ran ahead of the end pass.
    until(|| Arc::strong_count(&f.transcriber.tuned) == 2);
    assert_eq!(windows.load(Ordering::SeqCst), 1, "the pass waits for the recording before its next window");
    assert_eq!(f.transcriber.opened.lock().unwrap().len(), 2, "one helper per recording, none for the waiting pass");
    next.send(Signal::Ended { at_ms: 5500 }).unwrap();
    until(|| f.events.lock().unwrap().iter().filter(|event| matches!(event, Event::State { state: "done", .. })).count() == 2);
    // The pass opened a helper again and read the rest.
    assert!(f.transcriber.opened.lock().unwrap().len() >= 3);
    assert!(windows.load(Ordering::SeqCst) >= 2);
    let doc = f.vault.read(&first).unwrap();
    assert!(!doc.improve_failed && doc.segments.iter().all(|s| s.text.starts_with("la frase final")), "{:?}", doc.segments);
}

#[test]
fn end_passes_run_first_in_first_out_and_a_waiting_one_stops_when_its_meeting_goes() {
    let turns = Arc::new(Turns::default());
    let running = turns.line_up();
    assert!(turns.first(&running));
    // Three passes line up while one runs, in the order their recordings ended.
    let order = Arc::new(Mutex::new(Vec::new()));
    let waiting: Vec<_> = (0..3)
        .map(|n| {
            let (turns, order, turn) = (turns.clone(), order.clone(), turns.line_up());
            thread::spawn(move || {
                // Each starts to wait in reverse order: the queue, not the timing, decides.
                thread::sleep(Duration::from_millis(30 * (3 - n)));
                assert!(turns.wait_first(&turn, || false));
                order.lock().unwrap().push(n);
                thread::sleep(Duration::from_millis(20));
            })
        })
        .collect();
    // A fourth one stops as soon as its meeting lets its transcript go, without waiting for the others.
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopped = {
        let (turns, gone, turn) = (turns.clone(), gone.clone(), turns.line_up());
        thread::spawn(move || turns.wait_first(&turn, || gone.load(Ordering::SeqCst)))
    };
    thread::sleep(Duration::from_millis(150));
    gone.store(true, Ordering::SeqCst);
    let started = std::time::Instant::now();
    assert!(!stopped.join().unwrap());
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(order.lock().unwrap().is_empty(), "none ran while the first one held its turn");
    drop(running);
    for waiter in waiting {
        waiter.join().unwrap();
    }
    assert_eq!(*order.lock().unwrap(), vec![0, 1, 2]);
    assert!(turns.queue.lock().unwrap().is_empty());
}

#[test]
fn the_end_pass_never_keeps_the_vault_from_locking_and_a_lock_stops_it_with_its_audio() {
    let (hold, windows) = (Arc::new(std::sync::atomic::AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
    let f = fixture(holding_pass(&hold, &windows), null_files());
    let store = with_audio(&f);
    let id = meeting(&f.vault);
    let sink = four_turns(&f, &id);
    assert!(f.vault.busy(), "the recording holds the vault open");
    sink.send(Signal::Ended { at_ms: 4 * 5500 }).unwrap();
    until(|| windows.load(Ordering::SeqCst) == 1);
    // The pass reads: the vault may lock (screen locked, idle), as `Vault::tick` would.
    assert!(!f.vault.busy(), "the pass holds no lock on the vault");
    f.vault.lock_if_idle().unwrap();
    hold.store(false, Ordering::SeqCst);
    wait_done(&f);
    assert_eq!(store.files(), 0, "the audio goes with the pass");
    assert!(f.warnings.lock().unwrap().is_empty(), "a locked vault is no failure to tell");
    assert!(!f.events.lock().unwrap().iter().any(|event| matches!(event, Event::Replaced { .. })));
    // Open again: the meeting reads as its live text, whole.
    f.vault.unlock(false).unwrap();
    let doc = f.vault.read(&id).unwrap();
    assert!(doc.improve_failed && !doc.improving && !doc.transcribing && doc.losses.is_empty());
    assert!(doc.segments.len() == 4 && doc.segments.iter().all(|s| s.text == "una frase dicha en vivo por la persona"));
}

#[test]
fn a_segment_is_silence_only_when_the_model_says_no_speech_and_is_unsure_of_its_words() {
    use meetings_wire::no_speech;
    // OpenAI's transcribe.py and whisper.cpp: no_speech_prob > 0.6 AND avg_logprob < -1.
    assert!(no_speech(0.9, -1.5));
    // Sure of its words: speech, however likely silence looked (a quiet "sí").
    assert!(!no_speech(0.9, -0.4));
    // Unsure of its words but not silence: speech (the fallback already tried hotter decodes).
    assert!(!no_speech(0.3, -1.5));
    // The bounds are strict, as in the references.
    assert!(!no_speech(0.6, -1.5));
    assert!(!no_speech(0.9, -1.0));
}
