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
    Phrase { start_ms, end_ms, text: text.into(), language: Some("es".into()), voice, words: Vec::new() }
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
    Arc::new(|| {
        let empty = crate::test_support::empty_file;
        let speech = SpeechFiles { model: empty(), language: empty() };
        Ok(ModelFiles { speech, separator: None, voice_segmentation: empty(), voice_embedding: empty(), voice_activity: empty() })
    })
}

pub(super) fn meeting(vault: &Vault) -> String {
    vault
        .create_meeting(Meta { title: "t".into(), started_at: 0, seconds: 0, app: None, folder: None, tags: vec![], people: vec![], waiting: false, summary_only: false, title_auto: false, ..Meta::default() })
        .unwrap()
}

/// 20 ms frames of a tone for `seconds`, starting at `start_ms`, then `quiet` seconds of silence.
fn talk(sink: &Sink, speaker: Speaker, start_ms: u64, seconds: f32, quiet: f32) {
    talk_on(sink, speaker, start_ms, seconds, quiet, false);
}

/// The same, on a microphone that hears only the person when `personal`.
fn talk_on(sink: &Sink, speaker: Speaker, start_ms: u64, seconds: f32, quiet: f32, personal: bool) {
    let step = SAMPLE_RATE as usize / 50;
    let total = ((seconds + quiet) * 50.0) as usize;
    for i in 0..total {
        let loud = (i as f32) < seconds * 50.0;
        let samples = (0..step).map(|n| if loud { 0.14 * ((i * step + n) as f32 * 0.21).sin() } else { 0.0 }).collect();
        sink.send(Signal::Audio(Frame { speaker, start_ms: start_ms + i as u64 * 20, personal, samples })).unwrap();
    }
}

fn wait_done(f: &Fixture) {
    wait_until("the transcription did not end", || {
        f.events.lock().unwrap().iter().any(|event| matches!(event, Event::State { state: "done" | "incomplete", .. }))
    });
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
    f.transcription.set_settings(Arc::new(|| Settings { spoken_language: super::super::settings::SpokenLanguage::Pair, spoken_pair: ["pt".into(), "it".into()], ..Settings::default() }));
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 1.0, 1.5);
    sink.send(Signal::Ended { at_ms: 3000 }).unwrap();
    wait_done(&f);
    assert_eq!(f.transcriber.heard.lock().unwrap().iter().map(|(_, language, _)| *language).collect::<Vec<_>>(), vec![Language::Pair(*b"pt", *b"it")]);
}

#[test]
fn models_that_are_not_there_tell_the_person_and_the_recording_goes_on() {
    let f = fixture(|_, _, _| Heard::default(), Arc::new(|| Err("meetingsModelsMissing")));
    let id = meeting(&f.vault);
    let losses: Arc<Losses> = Arc::default();
    let sink = (f.transcription.consumer())(&id, losses.clone()).unwrap();
    // More chunks than the queue holds, and the writer drains what comes. It gets the time to do it: on a slow machine its thread
    // starts late, and a queue that fills up is another story (`stalled_or_disconnected_work_queues_count_final_speech_only`).
    for round in 0..WAITING + 5 {
        talk(&sink, Speaker::You, round as u64 * 4000, 1.0, 1.5);
        if round % 8 == 7 {
            wait_until("the writer did not drain the queue", || losses.snapshot().len() >= round);
        }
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

/// The voice of the person sounds like someone else (a headset, a cold). Anarlog: `headset_hears_only_its_wearer_however_
/// diarization_splits_the_voice`.
#[test]
fn a_headset_hears_only_its_wearer_however_the_voice_sounds() {
    let f = fixture(
        |_, _, voices| Heard { phrases: vec![phrase(0, 4500, "Hablo yo con otra voz hoy", voices.then_some(0))], voices: if voices { vec![sounding(0, 0.1, 6000)] } else { vec![] } },
        null_files(),
    );
    f.vault.put_owner_voice(&voice(0, 2).embedding).unwrap();
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    // With the headset on, then on the open microphone, then with the headset again.
    talk_on(&sink, Speaker::You, 0, 5.0, 3.0, true);
    talk_on(&sink, Speaker::You, 8000, 5.0, 2.5, false);
    // It comes on again before the next words: a chunk keeps a little of what comes before them.
    talk_on(&sink, Speaker::You, 15_500, 0.0, 0.5, true);
    talk_on(&sink, Speaker::You, 16_000, 5.0, 3.0, true);
    sink.send(Signal::Ended { at_ms: 24_000 }).unwrap();
    wait_done(&f);
    let segments = f.vault.read(&id).unwrap().segments;
    assert_eq!(segments.iter().map(|s| s.speaker.as_deref().unwrap()).collect::<Vec<_>>(), vec![YOU, "v1", YOU]);
    assert_eq!(f.transcriber.heard.lock().unwrap().iter().map(|(_, _, voices)| *voices).collect::<Vec<_>>(), vec![false, true, false], "a headset needs no measure");
}

#[test]
fn a_chunk_is_personal_only_when_all_of_it_is() {
    let mut personal = Personal::default();
    assert!(!personal.over(0, 1000), "nothing was heard yet");
    for (at, only) in [(0, false), (1000, true), (1100, true), (5000, false), (9000, true)] {
        personal.hear(at, only);
    }
    assert!(!personal.over(0, 1000) && !personal.over(900, 2000), "the headset came in the middle");
    assert!(personal.over(1000, 5000) && personal.over(2000, 3000));
    assert!(!personal.over(4000, 5100), "the headset went in the middle");
    assert!(!personal.over(6000, 7000) && personal.over(9500, 60_000));
}

#[test]
fn each_channel_is_a_source_of_its_own() {
    let f = fixture(|_, _, _| Heard::default(), null_files());
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 3.0, 1.5);
    talk(&sink, Speaker::Others, 5000, 3.0, 1.5);
    sink.send(Signal::Ended { at_ms: 10_000 }).unwrap();
    wait_done(&f);
    assert_eq!(*f.transcriber.sources.lock().unwrap(), vec![0, 1]);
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

fn listen_for_names(f: &Fixture) -> Arc<Naming> {
    let naming = Naming::new(f.vault.clone());
    f.transcription.set_naming(naming.clone());
    let (heard, log) = (naming.clone(), f.events.clone());
    f.transcription.set_events(Arc::new(move |event| {
        heard.heard(&event);
        log.lock().unwrap().push(event);
    }));
    naming
}

/// A device without the speaker models keeps the voices of the transcriber, as before.
#[test]
fn without_the_speaker_models_the_voices_of_the_transcriber_decide() {
    let f = fixture(|_, _, _| Heard { phrases: vec![phrase(0, 1500, "una frase de la reunión", Some(0))], voices: vec![voice(0, 2)] }, null_files());
    f.transcription.set_speakers(Arc::new(fake::Speakers::default()), Arc::new(|| Err("meetingsModelsMissing")));
    let id = meeting(&f.vault);
    let naming = listen_for_names(&f);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    for k in 0..4u64 {
        naming.sighted(&id, k * 5500 + 700, "Rosa", "teams");
        talk(&sink, Speaker::Others, k * 5500, 3.0, 2.5);
    }
    wait_until("missing models must not delay a proposal until stop", || !f.vault.voices(&id).unwrap().proposals.is_empty());
    sink.send(Signal::Ended { at_ms: 4 * 5500 }).unwrap();
    until(|| f.events.lock().unwrap().iter().any(|event| matches!(event, Event::State { state: "done", .. })));
    let labels: std::collections::BTreeSet<String> = f.vault.read(&id).unwrap().segments.iter().filter_map(|s| s.speaker.clone()).collect();
    assert_eq!(labels.into_iter().collect::<Vec<_>>(), vec!["v1"]);
    assert!(f.warnings.lock().unwrap().is_empty(), "missing speaker models are no warning");
}

#[test]
fn quick_readings_rest_while_the_device_has_no_time_to_spare() {
    let pace = Pace { losses: Arc::default(), waiting: AtomicUsize::new(0), rest_until: AtomicU64::new(0), since: Instant::now(), personal: Mutex::default() };
    pace.heard(20_000, 9_000);
    assert!(pace.ready(), "fast enough for two people at once");
    pace.heard(20_000, 11_000);
    assert!(!pace.ready());
    assert!(pace.rest_until.load(Ordering::Acquire) >= 40_000);
}

#[test]
fn words_of_japanese_are_counted_without_spaces() {
    assert_eq!(words("Hola, ¿qué tal?"), ["hola", "qué", "tal"]);
    assert_eq!(words("会議を、Teamsで"), ["会議", "議を", "teams", "で"]);
    assert!(words("。、 …").is_empty());
}

#[test]
fn the_microphone_of_a_room_tells_the_person_from_someone_else() {
    let sound = |x: f32, y: f32| { let mut print = vec![0.; 4]; (print[0], print[1]) = (x, y); print };
    let mut personal = Personal::default();
    personal.hear(0, false);
    personal.hear(10_000, true);
    let pass = Pass { language: Language::Es, enrolled: vec![voices::Enrolled { id: YOU.into(), embedding: sound(1., 0.) }], personal };
    let measured = |embedding, speech_ms| [Voice { id: 7, embedding, speech_ms }];
    let said = phrase(1000, 6000, "Algo que se oye bajito.", Some(7));
    assert_eq!(pass.mine(&said, &measured(sound(1., 0.1), 5000)), Some(true));
    assert_eq!(pass.mine(&said, &measured(sound(0., 1.), 5000)), Some(false));
    assert_eq!(pass.mine(&said, &measured(sound(0., 1.), 1000)), None, "too short to say that it is someone else");
    assert_eq!(pass.mine(&said, &[]), None);
    assert_eq!(pass.mine(&phrase(11_000, 12_000, "Con auriculares.", None), &[]), Some(true));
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
        let pace = Pace { losses: Arc::default(), waiting: AtomicUsize::new(0), rest_until: AtomicU64::new(0), since: Instant::now(), personal: Mutex::default() };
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
        fn hear(&mut self, _: &[f32], _: Language, _: u32, _: bool) -> Result<Heard, Code> { Err("meetingsTranscribeFailed") }
        fn hear_now(&mut self, _: &[f32], _: Language, _: u32) -> Result<String, Code> { Err("meetingsTranscribeFailed") }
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
        Arc::new(move || {
            if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err("meetingsModelLoadFailed");
            }
            gate.lock().unwrap().recv_timeout(crate::test_support::WAIT_BOUND).unwrap();
            null_files()()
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
            observation: None, text: format!("Phrase {at}"), others: true, print: None, tentative: false,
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

/// A meeting whose lines, of a second each, speak as `voices` say, with the ledger that wrote them.
fn spoken(f: &Fixture, naming: &Arc<Naming>, voices: &[usize]) -> (String, Ledger, Vec<String>) {
    let id = meeting(&f.vault);
    f.transcription.set_naming(naming.clone());
    let mut ledger = Ledger::default();
    let ids: Vec<String> = (0..=*voices.iter().max().unwrap()).map(|_| ledger.book.fresh_id()).collect();
    say(f, &id, &mut ledger, &voices.iter().map(|voice| ids[*voice].clone()).collect::<Vec<_>>());
    (id, ledger, ids)
}

/// More lines of a second each, after the ones there are.
fn say(f: &Fixture, id: &str, ledger: &mut Ledger, voices: &[String]) {
    let from = ledger.written.len() as u64;
    let drafts = voices.iter().enumerate().map(|(at, voice)| {
        let start_ms = (from + at as u64) * 1000;
        Draft {
            start_ms, end_ms: start_ms + 1000, live: Some(voice.clone()), speaker: Some(voice.clone()),
            observation: None, text: format!("Line {start_ms}"), others: true, print: None, tentative: false,
        }
    }).collect();
    for line in ledger.number(drafts) {
        f.vault.append_segment(id, &line).unwrap();
    }
}

/// A diarization that gives each second of the meeting to one speaker.
fn diarized(generation: u64, speakers: &[u32]) -> Refresh {
    use crate::platform::Turn;
    let turns = speakers.iter().enumerate().map(|(at, speaker)| Turn { start_ms: at as u64 * 1000, end_ms: at as u64 * 1000 + 1000, speaker: *speaker }).collect();
    Refresh { generation, turns }
}

fn who_speaks(f: &Fixture, id: &str) -> Vec<String> {
    f.vault.read(id).unwrap().segments.into_iter().map(|line| line.speaker.unwrap()).collect()
}

/// Two brief replies are already on screen when the name is proposed. The first pass may have grouped them together.
/// A later, perfect diarization isolates what the app does with the name from the acoustic model's mistakes.
#[derive(Debug, Serialize)]
pub(super) struct Replies {
    pub proposed_lines: usize,
    pub confirmed: bool,
    pub final_voices: usize,
    pub host_named: bool,
    pub other_lines_named: usize,
    pub saved_samples: usize,
    pub mixed_sample: bool,
}

pub(super) fn short_replies(initial: [u32; 3], confirm: bool, host: &str, observe: impl FnOnce(&Naming, &str)) -> Replies {
    let f = fixture(|_, _, _| Heard::default(), null_files());
    let id = meeting(&f.vault);
    let naming = Naming::new(f.vault.clone());
    f.transcription.set_naming(naming.clone());
    let heard = naming.clone();
    let events: Events = Arc::new(move |event| heard.heard(&event));
    let warn: Warn = Arc::new(|code| panic!("saving a reply: {code}"));
    let mut ledger = Ledger::default();
    let heard = Heard {
        phrases: vec![
            phrase(0, 9000, "Which of the two boats should we take across the lake today?", Some(0)),
            phrase(9000, 10000, "The blue one.", Some(1)),
            phrase(10000, 11000, "Agreed.", Some(2)),
        ],
        voices: [9000, 1000, 1000].into_iter().enumerate().map(|(i, speech_ms)| Voice { speech_ms, ..voice(i as u32, i) }).collect(),
    };
    let mut lines = ledger.segments(Speaker::Others, &chunk(0, 11), heard);
    lines.extend(ledger.flush());
    f.transcription.keep(&id, &mut ledger, lines, &events, &warn);
    let mut first = [initial[0]; 11];
    first[9..].copy_from_slice(&initial[1..]);
    f.transcription.apply(&id, &mut ledger, &diarized(1, &first), &events, false);
    observe(&naming, &id);
    let before = f.vault.read(&id).unwrap();
    let main = before.segments[0].speaker.as_ref().unwrap();
    let proposal = before.voices.proposals.get(main);
    assert!(before.voices.names.is_empty());
    let proposed_lines = before.segments.iter().filter(|line| proposal.is_some() && line.speaker.as_ref() == Some(main)).count();
    if let Some(proposal) = proposal.filter(|_| confirm) {
        naming.name(&id, main, &proposal.name).unwrap();
        assert!(naming.confirmed(&id).contains(main));
    }
    f.transcription.apply(&id, &mut ledger, &diarized(2, &[2, 2, 2, 2, 2, 2, 2, 2, 2, 0, 1]), &events, true);
    events(Event::State { meeting: id.clone(), state: "done" });
    let voices = f.vault.voices(&id).unwrap();
    let lines = who_speaks(&f, &id);
    assert_eq!(lines.len(), 3);
    let visible = |voice: &str| {
        let voice = voices.resolve(voice);
        voices.names.get(voice).or_else(|| voices.proposals.get(voice).map(|p| &p.name)).is_some_and(|name| name == host)
    };
    let saved = f.vault.voiceprints(None).unwrap();
    assert!(confirm || saved.is_empty(), "a suggestion must never enroll a voice");
    Replies {
        proposed_lines,
        confirmed: voices.confirmed(&lines[0]),
        final_voices: lines.iter().map(|id| voices.resolve(id)).collect::<HashSet<_>>().len(),
        host_named: visible(&lines[0]),
        other_lines_named: lines[1..].iter().filter(|id| visible(id)).count(),
        saved_samples: saved.iter().map(|print| print.samples.len()).sum(),
        // The three synthetic speaker vectors are orthogonal. Only the first belongs to the named person.
        mixed_sample: saved.iter().flat_map(|print| &print.samples).any(|sample| sample.embedding[1..].iter().any(|x| *x != 0.0)),
    }
}

#[test]
fn a_pending_suggestion_follows_its_speaker_when_three_already_mixed_lines_split() {
    let check = short_replies([0; 3], false, "Rosa", |naming, id| {
        for at in [500, 4500, 8500] {
            naming.sighted(id, at, "Rosa", "zoom");
        }
    });
    assert!(check.host_named && !check.confirmed);
    assert_eq!(check.final_voices, 3);
    assert_eq!(check.other_lines_named, 0);
    assert_eq!(check.saved_samples, 0);
    assert!(!check.mixed_sample);
}

#[test]
fn cross_talk_between_two_distinct_voices_cannot_hide_their_disagreement() {
    let overlap = unit(&[1., 1.]).unwrap();
    let (a, b): (&[f32], &[f32]) = (&[1., 0.], &[0., 1.]);
    for prints in [[&overlap[..], a, b], [a, b, &overlap], [b, &overlap, a]] {
        let sounds = prints.into_iter().map(|sound| (0, sound)).chain([(1, a), (1, a)]);
        assert_eq!(mixed_voices(sounds), HashSet::from([0]));
    }
}

#[test]
fn similar_sounding_people_in_ordered_turns_still_need_a_positive_voice_match() {
    let host: &[f32] = &[1., 0.];
    let guest: &[f32] = &[0.6, 0.8];
    let host_again: &[f32] = &[0.96, 0.28];
    // Neither speaker must prove they are a stranger to avoid sharing a name.
    assert_eq!(mixed_voices([(0, host), (0, guest), (1, host), (1, host_again)].into_iter()), HashSet::from([0]));
}

#[test]
fn a_stop_cannot_offer_a_window_name_before_the_first_separation() {
    // Same text, clock and three tile sightings. Only the helper's answer changes.
    for clean in [false, true] {
        let f = fixture(|_, _, _| Heard {
            phrases: vec![phrase(0, 10_000, "Which boat shall we take today?", Some(0))],
            voices: vec![Voice { speech_ms: 10_000, ..voice(0, 0) }],
        }, null_files());
        let speakers = Arc::new(fake::Speakers::answering(move |end_ms| {
            if clean { vec![Turn { start_ms: 0, end_ms, speaker: 0 }] } else { Vec::new() }
        }));
        let refreshed = speakers.refreshed.clone();
        f.transcription.set_speakers(speakers, Arc::new(|| Ok(crate::platform::SpeakerModels { files: Vec::new() })));
        let id = meeting(&f.vault);
        let naming = listen_for_names(&f);
        // Accept even a transient proposal, just as a click during the final drain would.
        let listener = Arc::downgrade(&naming);
        let offers = Arc::new(Mutex::new(Vec::new()));
        let seen = offers.clone();
        naming.set_events(Arc::new(move |crate::meetings::naming::Event::Voices { meeting, voices }| {
            if let Some((voice, proposal)) = voices.proposals.first_key_value() {
                seen.lock().unwrap().push(!refreshed.lock().unwrap().is_empty());
                listener.upgrade().unwrap().name(&meeting, voice, &proposal.name).unwrap();
            }
        }));
        let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
        for at in [1000, 5000, 9000] {
            naming.sighted(&id, at, "Rosa", "teams");
        }
        talk(&sink, Speaker::Others, 0, 10.0, 0.0);
        sink.send(Signal::Ended { at_ms: 10_000 }).unwrap();
        wait_done(&f);
        let read = f.vault.read(&id).unwrap();
        assert_eq!(read.segments.len(), 1);
        assert_eq!(*offers.lock().unwrap(), vec![true; usize::from(clean)]);
        assert!(read.voices.proposals.is_empty());
        assert_eq!(read.voices.names.len(), usize::from(clean));
        assert_eq!(f.vault.voiceprints(None).unwrap().len(), usize::from(clean));
        if !clean {
            assert!(f.vault.voiceprints(Some(&id)).unwrap().iter().all(|p| p.speech_ms == 0 && p.embedding.is_empty()));
        }
    }
}

#[test]
fn no_clean_speech_holds_back_window_names_and_prints_until_a_speaker_returns() {
    let f = fixture(|_, _, _| Heard::default(), null_files());
    let naming = Naming::new(f.vault.clone());
    let (id, mut ledger, ids) = spoken(&f, &naming, &[0; 9]);
    for line in ledger.written.values_mut() {
        let (start, end) = line.others.unwrap();
        line.print = Some(Measurement { source: (start, 0), sound: voice(0, 0).embedding, ms: end - start });
    }
    let heard = naming.clone();
    let events: Events = Arc::new(move |event| heard.heard(&event));
    let original = f.vault.read(&id).unwrap().segments;
    events(Event::Segments { meeting: id.clone(), segments: original.clone() });
    for at in [500, 4500, 8500] {
        naming.sighted(&id, at, "Rosa", "teams");
    }
    assert!(f.vault.voices(&id).unwrap().proposals.contains_key(&ids[0]));
    f.transcription.apply(&id, &mut ledger, &diarized(1, &[]), &events, false);
    assert_eq!(f.vault.read(&id).unwrap().segments, original);
    assert!(f.vault.voices(&id).unwrap().proposals.is_empty());
    let prints = f.vault.voiceprints(Some(&id)).unwrap();
    assert!(prints.iter().all(|p| p.speech_ms == 0 && p.embedding.is_empty()));

    f.transcription.apply(&id, &mut ledger, &diarized(2, &[0; 9]), &events, true);
    let voices = f.vault.voices(&id).unwrap();
    assert_eq!(voices.proposals[&ids[0]].name, "Rosa");
    assert_eq!(f.vault.voiceprints(Some(&id)).unwrap()[0].speech_ms, 9000);
}

#[test]
fn a_track_pass_that_fails_gives_the_names_and_prints_of_the_mix_back() {
    let mut f = fixture(|_, _, _| Heard { phrases: vec![phrase(0, 900, "The whole mix again", None)], voices: vec![] }, null_files());
    let naming = Naming::new(f.vault.clone());
    let (id, mut ledger, ids) = spoken(&f, &naming, &[0, 0, 0, 1, 1, 1, 0, 0, 0]);
    for line in ledger.written.values_mut() {
        let (start, end) = line.others.unwrap();
        line.print = Some(Measurement { source: (start, 0), sound: voice(0, usize::from((3000..6000).contains(&start))).embedding, ms: end - start });
    }
    let heard = naming.clone();
    let events: Events = Arc::new(move |event| heard.heard(&event));
    events(Event::Segments { meeting: id.clone(), segments: f.vault.read(&id).unwrap().segments });
    ledger.by_track = true;
    let last = diarized(1, &[0, 0, 0, 1, 1, 1, 0, 0, 0]);
    f.transcription.apply(&id, &mut ledger, &last, &events, true);
    for at in [500, 1500, 7500] {
        naming.sighted(&id, at, "Rosa", "teams");
    }
    assert!(f.vault.voices(&id).unwrap().proposals.is_empty(), "the names wait for the tracks");
    assert!(f.vault.voiceprints(Some(&id)).unwrap().iter().all(|print| print.speech_ms == 0));

    // The helper that separates the voices fails, so the pass reads the original audio.
    let folder = Folder(crate::test_support::fresh_path("lw-no-separation"));
    let store = audio::AudioStore::open(folder.0.join("audio"));
    let recording = store.begin(&id).unwrap();
    for at in 0..90 {
        recording.frame(Speaker::Others, at * 100, &[0.1; 1600]);
    }
    drop(recording);
    let recorded = store.finish(&id).unwrap_or_else(|_| panic!("the audio is there"));
    Arc::get_mut(&mut f.transcription).unwrap().overlap = Some((Arc::new(|| true), Arc::new(|| Err("meetingsTranscribeFailed"))));
    let since = f.vault.transcript_epoch(&id);
    f.transcription.hear_again(&id, None, &Pass { language: Language::Es, enrolled: Vec::new(), personal: Personal::default() }, &recorded, &mut ledger, Some(&last.turns), &events, since).unwrap();
    assert!(!ledger.by_track);
    assert_eq!(f.vault.voices(&id).unwrap().proposals[&ids[0]].name, "Rosa");
    assert!(f.vault.voiceprints(Some(&id)).unwrap().iter().any(|print| print.id == ids[0] && print.speech_ms == 6000));
}

#[test]
fn a_mixed_voice_waits_for_a_split_before_offering_a_name() {
    let check = short_replies([0; 3], true, "Rosa", |naming, id| {
        for at in [500, 4500, 8500] {
            naming.sighted(id, at, "Rosa", "zoom");
        }
    });
    assert_eq!(check.proposed_lines, 0);
    assert!(!check.confirmed && check.host_named);
    assert_eq!((check.final_voices, check.other_lines_named, check.saved_samples), (3, 0, 0));
}

#[test]
fn an_accepted_window_name_stays_with_the_sighted_lines_even_when_somebody_else_spoke_longer() {
    let f = fixture(|_, _, _| Heard::default(), null_files());
    let naming = Naming::new(f.vault.clone());
    let (id, mut ledger, ids) = spoken(&f, &naming, &[0; 10]);
    naming.heard(&Event::Segments { meeting: id.clone(), segments: f.vault.read(&id).unwrap().segments });
    for at in [500, 4500, 8500] {
        naming.sighted(&id, at, "Rosa", "teams");
    }
    let proposal = f.vault.voices(&id).unwrap().proposals[&ids[0]].clone();
    naming.name(&id, &ids[0], &proposal.name).unwrap();
    let events = f.transcription.events.lock().unwrap().clone();
    f.transcription.apply(&id, &mut ledger, &diarized(1, &[2, 0, 0, 0, 2, 0, 0, 0, 2, 1]), &events, true);
    let now = who_speaks(&f, &id);
    assert_eq!(now.iter().collect::<HashSet<_>>().len(), 3);
    for (i, voice) in now.iter().enumerate() {
        assert_eq!(voice == &ids[0], matches!(i, 0 | 4 | 8));
    }
}

#[test]
fn a_late_reply_under_an_accepted_suggestion_cannot_teach_the_wrong_voice() {
    let f = fixture(|_, _, _| Heard::default(), null_files());
    let naming = Naming::new(f.vault.clone());
    let (id, mut ledger, ids) = spoken(&f, &naming, &[0; 9]);
    for line in ledger.written.values_mut() {
        let (start, end) = line.others.unwrap();
        line.print = Some(Measurement { source: (start, 0), sound: voice(0, 0).embedding, ms: end - start });
    }
    let heard = naming.clone();
    let events: Events = Arc::new(move |event| heard.heard(&event));
    events(Event::Segments { meeting: id.clone(), segments: f.vault.read(&id).unwrap().segments });
    f.transcription.apply(&id, &mut ledger, &diarized(1, &[0; 9]), &events, false);
    for at in [500, 4500, 8500] {
        naming.sighted(&id, at, "Rosa", "teams");
    }
    let proposal = f.vault.voices(&id).unwrap().proposals[&ids[0]].clone();
    naming.name(&id, &ids[0], &proposal.name).unwrap();
    assert_eq!(f.vault.voiceprints(None).unwrap().len(), 1);
    ledger.confirm(naming.confirmed(&id));
    say(&f, &id, &mut ledger, &ids);
    ledger.written.get_mut(&10).unwrap().print = Some(Measurement { source: (9000, 1), sound: voice(1, 1).embedding, ms: 1000 });
    f.transcription.apply(&id, &mut ledger, &diarized(2, &[0; 10]), &events, true);
    events(Event::State { meeting: id.clone(), state: "done" });

    let lines = who_speaks(&f, &id);
    assert_ne!(lines[9], ids[0]);
    assert!(f.vault.voices(&id).unwrap().confirmed(&ids[0]));
    // Only three witnessed seconds remain, too few to enroll the host again.
    assert!(f.vault.voiceprints(None).unwrap().is_empty());
    Naming::new(f.vault.clone()).name(&id, &lines[9], "Luis").unwrap();
    assert!(f.vault.voiceprints(None).unwrap().is_empty());
}

#[test]
fn a_person_with_a_name_never_keeps_the_lines_of_the_people_who_join_later() {
    let f = fixture(|_, _, _| Heard::default(), null_files());
    let naming = Naming::new(f.vault.clone());
    let (id, mut ledger, ids) = spoken(&f, &naming, &[0, 0, 0]);
    let events = f.transcription.events.lock().unwrap().clone();
    let rosa = ids[0].clone();
    naming.name(&id, &rosa, "Rosa").unwrap();
    f.transcription.apply(&id, &mut ledger, &diarized(1, &[0, 0, 0]), &events, false);
    // Two more people talk, more than she does, and until the next diarizations each line goes to the one speaker known.
    say(&f, &id, &mut ledger, &vec![rosa.clone(); 9]);
    f.transcription.apply(&id, &mut ledger, &diarized(2, &[0; 12]), &events, false);
    assert_eq!(who_speaks(&f, &id), vec![rosa.clone(); 12]);
    // The diarization tells them apart: she keeps her own lines, and the rest are two new voices.
    f.transcription.apply(&id, &mut ledger, &diarized(3, &[2, 2, 2, 0, 0, 0, 0, 0, 2, 1, 1, 1]), &events, false);
    let now = who_speaks(&f, &id);
    assert!(now[..3].iter().chain(&now[8..9]).all(|voice| *voice == rosa), "{now:?}");
    assert!(now[3..8].iter().all(|voice| *voice == now[3]) && now[9..].iter().all(|voice| *voice == now[9]), "{now:?}");
    assert!(now[3] != rosa && now[9] != rosa && now[3] != now[9], "{now:?}");
    assert_eq!(ledger.voice_of(2), Some(rosa));
}

#[test]
fn the_lines_written_after_a_name_was_confirmed_never_say_who_that_person_is() {
    let f = fixture(|_, _, _| Heard::default(), null_files());
    let naming = Naming::new(f.vault.clone());
    let (id, mut ledger, ids) = spoken(&f, &naming, &[0, 0]);
    let events = f.transcription.events.lock().unwrap().clone();
    let rosa = ids[0].clone();
    naming.name(&id, &rosa, "Rosa").unwrap();
    // Before the next diarization somebody else talks for longer, and the app still knows one voice.
    ledger.confirm(naming.confirmed(&id));
    say(&f, &id, &mut ledger, &vec![rosa.clone(); 6]);
    ledger.confirm(naming.confirmed(&id));
    f.transcription.apply(&id, &mut ledger, &diarized(1, &[0, 0, 1, 1, 1, 1, 1, 1]), &events, false);
    let now = who_speaks(&f, &id);
    assert!(now[..2].iter().all(|voice| *voice == rosa) && now[2..].iter().all(|voice| *voice != rosa), "{now:?}");
}

#[test]
fn two_people_who_say_the_same_word_have_a_line_each_and_a_loop_has_one() {
    let mut ledger = diarized_ledger();
    let words = "Hola a todos ustedes";
    let heard = |voices: [u32; 2]| Heard { phrases: vec![phrase(0, 1000, words, Some(voices[0])), phrase(1000, 2000, words, Some(voices[1]))], voices: vec![] };
    assert_eq!(ledger.segments(Speaker::Others, &chunk(0, 2), heard([0, 1])).len(), 2);
    assert_eq!(ledger.segments(Speaker::Others, &chunk(10_000, 2), heard([0, 0])).len(), 1);
}

#[test]
fn one_line_heard_wrong_does_not_make_two_people_with_a_name_one() {
    let f = fixture(|_, _, _| Heard::default(), null_files());
    let naming = Naming::new(f.vault.clone());
    // The fourth line went to the first voice, though the second person said it.
    let (id, mut ledger, ids) = spoken(&f, &naming, &[0, 0, 0, 0, 1, 1, 1]);
    let events = f.transcription.events.lock().unwrap().clone();
    naming.name(&id, &ids[0], "Rosa").unwrap();
    naming.name(&id, &ids[1], "Luis").unwrap();
    f.transcription.apply(&id, &mut ledger, &diarized(1, &[0, 0, 0, 1, 1, 1, 1]), &events, false);
    assert_eq!((ledger.voice_of(0), ledger.voice_of(1)), (Some(ids[0].clone()), Some(ids[1].clone())));
    let (rosa, luis) = (&ids[0], &ids[1]);
    assert_eq!(who_speaks(&f, &id).iter().collect::<Vec<_>>(), [rosa, rosa, rosa, luis, luis, luis, luis]);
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
    let changed = f.vault.relabel_speakers(&id, |_, named| (!named).then(|| "v2".into())).unwrap();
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
            sink.send(Signal::Audio(Frame { speaker: Speaker::Others, start_ms: start_ms + i * 20, personal: false, samples })).unwrap();
        }
        for i in 150..275u64 {
            sink.send(Signal::Audio(Frame { speaker: Speaker::Others, start_ms: start_ms + i * 20, personal: false, samples: vec![0.0; step] })).unwrap();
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

fn wait_until(what: &str, ready: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !ready() {
        assert!(started.elapsed() < crate::test_support::WAIT_BOUND, "{what}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_model_reloads_after_hold_and_no_audio_is_lost_or_heard_twice() {
    let counter = Arc::new(AtomicUsize::new(0));
    let turn = counter.clone();
    let f = fixture(
        move |_, _, _| Heard { phrases: vec![phrase(0, 900, &format!("Frase número {} del grupo", turn.fetch_add(1, Ordering::SeqCst) + 1), None)], voices: vec![] },
        null_files(),
    );
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 1.5, 2.5);
    wait_until("the first chunk was not heard", || f.transcriber.heard_by.lock().unwrap().len() == 1);
    // Reopening the helper takes time. Audio keeps coming meanwhile.
    *f.transcriber.open_delay.lock().unwrap() = Duration::from_millis(600);
    sink.send(Signal::Paused { at_ms: 4000 }).unwrap();
    sink.send(Signal::Held).unwrap();
    sink.send(Signal::Resumed { at_ms: 4000 }).unwrap();
    for round in 1..=3u64 {
        talk(&sink, Speaker::You, round * 4000, 1.5, 2.5);
    }
    sink.send(Signal::Ended { at_ms: 20_000 }).unwrap();
    wait_done(&f);

    assert_eq!(*f.transcriber.opened.lock().unwrap(), vec!["cohere"; 2]);
    let by = f.transcriber.heard_by.lock().unwrap().clone();
    assert_eq!(by.iter().map(|(model, _)| *model).collect::<Vec<_>>(), vec!["cohere"; 4]);
    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.segments.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
    // Each chunk was written once and in order (the quick readings of a phrase in progress also count, so the numbers may skip).
    let numbers: Vec<usize> = read.segments.iter().map(|s| s.text.split_whitespace().nth(2).unwrap().parse().unwrap()).collect();
    assert!(numbers.windows(2).all(|pair| pair[0] < pair[1]), "{numbers:?}");
    assert_eq!(read.segments.iter().map(|s| s.model.as_deref().unwrap()).collect::<Vec<_>>(), vec![TRANSCRIPTION_MODEL; 4]);
    assert!(read.losses.is_empty(), "{:?}", read.losses);
    assert!(f.warnings.lock().unwrap().is_empty());
    let states: Vec<&str> = f.events.lock().unwrap().iter().filter_map(|e| if let Event::State { state, .. } = e { Some(*state) } else { None }).collect();
    assert_eq!(states, vec!["loading", "ready", "loading", "ready", "done"]);
}

#[test]
fn a_meeting_on_hold_lets_its_model_go_and_loads_it_again_when_it_goes_on() {
    let f = fixture(|_, _, _| Heard { phrases: vec![phrase(0, 900, "Una frase del grupo", None)], voices: vec![] }, null_files());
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
fn a_missing_pack_does_not_disrupt_a_session_that_already_loaded_it() {
    let calls = AtomicUsize::new(0);
    let files: Files = Arc::new(move || {
        if calls.fetch_add(1, Ordering::SeqCst) > 0 {
            return Err("meetingsModelsMissing");
        }
        null_files()()
    });
    let f = fixture(|_, _, _| Heard { phrases: vec![phrase(0, 900, "Una frase del grupo", None)], voices: vec![] }, files);
    let id = meeting(&f.vault);
    let sink = (f.transcription.consumer())(&id, Arc::default()).unwrap();
    talk(&sink, Speaker::You, 0, 1.5, 2.5);
    wait_until("the first chunk was not heard", || f.transcriber.heard_by.lock().unwrap().len() == 1);
    assert_eq!(f.transcription.check_files(), Err("meetingsModelsMissing"));
    talk(&sink, Speaker::You, 5000, 1.5, 2.5);
    sink.send(Signal::Ended { at_ms: 9000 }).unwrap();
    wait_done(&f);
    assert!(f.warnings.lock().unwrap().is_empty());
    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.segments.len(), 2);
    assert!(read.segments.iter().all(|s| s.model.as_deref() == Some(TRANSCRIPTION_MODEL)));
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
    until(|| Arc::strong_count(&f.transcriber.heard_by) == 2);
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
fn silence_does_not_reach_the_decoder_but_a_quiet_answer_does() {
    let mut chunks = Chunker::default();
    assert!(chunks.push(0, &[0.0; 16_000]).is_empty());
    assert!(chunks.flush().is_none());
    assert!(chunks.push(1000, &[0.01; 8_000]).is_empty());
    assert!(chunks.flush().is_some());
}

#[test]
fn a_decoder_split_does_not_lengthen_a_measurement_or_teach_it_to_two_channels() {
    let mut ledger = Ledger::default();
    let sample = Voice { speech_ms: 2_300, ..voice(0, 0) };
    let phrases = vec![phrase(0, 6000, "first three words", Some(0)), phrase(6000, 9000, "second three words", Some(0))];
    let lines = ledger.segments(Speaker::Others, &chunk(0, 10), Heard { phrases, voices: vec![sample] });
    assert_eq!(lines.len(), 2);
    let id = lines[0].speaker.as_ref().unwrap();
    assert_eq!(ledger.prints()[id].1, 2300);
    ledger.written.get_mut(&lines[1].id).unwrap().label = Some("v99".into());
    assert!(ledger.prints().is_empty());
    ledger.diarized = true;
    assert!(ledger.sounding().iter().all(|(_, sound, ms)| *ms == 0 && sound.is_empty()));
}
