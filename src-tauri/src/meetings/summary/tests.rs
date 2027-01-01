//! The summaries with a fake service on this machine and a test engine: the final summary with its checked citations,
//! the running summary of a live meeting, a long meeting in parts, and live formatting.

use super::*;
use crate::{
    meetings::{
        capture::losses::{Loss, Reason},
        engine::{claude, tests::{chat_reply, rig, rig_with, Fake, Reply, Rig}},
        settings::{Effort, Engine as Choice, SummaryLanguage},
        vault::{Meta, Voices},
    },
    platform::{fake, SecretName},
    providers,
};
use serde_json::json;

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    rig: Rig,
    summaries: Arc<Summaries>,
    vault: Arc<Vault>,
    activity: Arc<fake::SessionActivity>,
    events: Arc<Mutex<Vec<Event>>>,
    warnings: Arc<Mutex<Vec<Code>>>,
    _folder: Folder,
}

fn fixture(answer: impl Fn(&[crate::meetings::engine::Part]) -> Result<String, Code> + Send + Sync + 'static) -> Fixture {
    fixture_with(rig(Default::default(), answer))
}

fn fixture_with(rig: Rig) -> Fixture {
    let activity = Arc::new(fake::SessionActivity::default());
    let folder = Folder(crate::test_support::fresh_path("lw-summary"));
    let system = fake::system();
    let vault = Arc::new(Vault::new(folder.0.join("meetings"), system.secrets, system.verification, activity.clone()));
    vault.unlock(false).unwrap();
    let summaries = Summaries::new(rig.engines.clone(), vault.clone());
    let settings = rig.settings.clone();
    summaries.set_settings(Arc::new(move || settings.lock().unwrap().clone()));
    let (events, warnings) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
    let (sink, log) = (events.clone(), warnings.clone());
    summaries.set_events(Arc::new(move |event| sink.lock().unwrap().push(event)));
    summaries.set_warning(Arc::new(move |code| log.lock().unwrap().push(code)));
    Fixture { rig, summaries, vault, activity, events, warnings, _folder: folder }
}

/// The service of a provider server of Proxy, with a key, as the engine of the settings.
fn through_service(f: &Fixture, service: &Fake) {
    let mut server = providers::sample_server();
    server.id = "p-test".into();
    server.responses_url = Some(service.base.clone());
    f.rig.servers.lock().unwrap().push(server);
    f.rig.secrets.set(SecretName { service: crate::meetings::engine::PROVIDER_KEYS, account: "p-test" }, b"sk-test").unwrap();
    f.rig.settings.lock().unwrap().summary.engine = Choice::Provider { server: "p-test".into(), model: "m".into(), suggested: false };
}

fn segment(id: u64, speaker: &str, text: &str) -> Segment {
    Segment { id, start_ms: id * 5000, end_ms: id * 5000 + 4000, speaker: Some(speaker.into()), text: text.into(), tentative: false, model: None }
}

fn meeting(f: &Fixture, segments: &[Segment]) -> String {
    let id = f.vault.create_meeting(Meta { title: "zoom 2026-11-29 10:00".into(), title_auto: true, ..Meta::default() }).unwrap();
    for segment in segments {
        f.vault.append_segment(&id, segment).unwrap();
    }
    id
}

/// Waits up to 30 s: the full suite runs about a thousand tests at once, and a pass that takes 0.6 s alone can take
/// several seconds there.
fn wait_for(f: &Fixture, mut condition: impl FnMut(&[Event]) -> bool) {
    let bound = std::time::Instant::now() + crate::test_support::WAIT_BOUND;
    while std::time::Instant::now() < bound {
        if condition(&f.events.lock().unwrap()) {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("it did not happen in time: {:?}", f.events.lock().unwrap());
}

const ANSWER: &str = r#"{"title": "Lanzamiento de enero", "decisions": [{"text": "El lanzamiento queda para el 15 de enero", "sources": [2, 99]}],
 "tasks": [{"text": "Laura envía el plan", "owner": "Laura", "due": "2026-01-10", "sources": [3]}], "questions": [{"text": "¿Quién paga?", "sources": [404]}], "keyPoints": []}"#;

fn transcript() -> Vec<Segment> {
    vec![segment(1, "you", "hola a todos"), segment(2, "v1", "el lanzamiento queda para el quince de enero"), segment(3, "you", "yo envío el plan el diez")]
}

fn is_summary(body: &str) -> bool {
    body.contains("You write the summary of a meeting")
}

#[test]
fn the_final_summary_cites_lines_that_exist_and_gives_the_meeting_its_title() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|seen| chat_reply(ANSWER).tap(|_| assert!(is_summary(&seen.body))));
    through_service(&f, &service);
    f.rig.settings.lock().unwrap().summary_language = SummaryLanguage::Es;
    let id = meeting(&f, &transcript());
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    let read = f.vault.read(&id).unwrap();
    let summary: Summary = serde_json::from_value(read.summary.unwrap()).unwrap();
    assert!(!summary.live);
    assert_eq!(summary.decisions[0].sources, vec![2], "99 names no line, and it is dropped");
    assert_eq!(summary.tasks[0].sources, vec![3]);
    // The task keeps the model's own wording. Nothing in line 3 supports "Laura" or the date, so those two are dropped.
    assert_eq!(summary.tasks[0].text, "Laura envía el plan");
    assert_eq!((summary.tasks[0].owner.as_deref(), summary.tasks[0].due.as_deref()), (None, None));
    assert!(read.item.tasks[0].owner.is_none() && read.item.tasks[0].due.is_none());
    assert!(summary.questions[0].unsourced && summary.questions[0].sources.is_empty());
    assert_eq!(summary.dropped_sources, 2);
    // The title of the content is the meeting's at once, marked until the person says yes to it.
    assert_eq!((read.item.title.as_str(), read.item.title_suggested, read.item.title_auto), ("Lanzamiento de enero", true, false));
    // Accepting it takes the mark away, and a later summary gives no other one.
    f.vault.update(&id, &crate::meetings::model::Change { title: Some("Lanzamiento de enero".into()), ..Default::default() }).unwrap();
    let accepted = f.vault.read(&id).unwrap().item;
    assert_eq!((accepted.title.as_str(), accepted.title_suggested), ("Lanzamiento de enero", false));
    assert!(!f.vault.suggest_title(&id, "Otro título").unwrap(), "an accepted title is not offered a replacement");
    // The engine got the transcript lines with their ids, as data, and was asked for Spanish.
    let body = service.requests()[0].json();
    let user = body["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("[2] Person 1: el lanzamiento queda para el quince de enero") && user.contains("[1] You: hola a todos"));
    assert!(body["messages"][0]["content"].as_str().unwrap().contains("Spanish"));
    // The person's own title is never replaced.
    let own = meeting(&f, &transcript());
    f.vault.update(&own, &crate::meetings::model::Change { title: Some("Mi título".into()), ..Default::default() }).unwrap();
    f.summaries.update(&own).unwrap();
    wait_for(&f, |events| events.iter().filter(|e| matches!(e, Event::State { pass: "final", state: "done", .. })).count() == 2);
    let typed = f.vault.read(&own).unwrap().item;
    assert_eq!((typed.title.as_str(), typed.title_suggested), ("Mi título", false));
}

trait Tap: Sized {
    fn tap(self, work: impl FnOnce(&Self)) -> Self {
        work(&self);
        self
    }
}

impl Tap for Reply {}

#[test]
fn a_failure_of_the_engine_tells_the_person_once_and_writes_nothing() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|_| Reply(503, "{}".into()));
    through_service(&f, &service);
    let id = meeting(&f, &transcript());
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "failed", .. })));
    assert_eq!(*f.warnings.lock().unwrap(), vec!["meetingsEngineBusy"]);
    assert!(f.vault.read(&id).unwrap().summary.is_none());
    assert_eq!(f.vault.read(&id).unwrap().item.title, "zoom 2026-11-29 10:00");
}

#[test]
fn a_long_meeting_is_summarized_in_parts_and_the_parts_are_merged() {
    let calls = Arc::new(Mutex::new(Vec::<bool>::new()));
    let seen = calls.clone();
    let f = fixture(move |parts| {
        let merging = parts.iter().any(|part| part.text.starts_with("You merge the summaries"));
        seen.lock().unwrap().push(merging);
        if merging {
            let data = parts.iter().find(|part| !part.trusted).unwrap();
            // Both parts returned [1]. Only the first saw that line.
            assert_eq!(data.text.matches(r#""sources":[1]"#).count(), 1);
            assert_eq!(data.text.matches(r#""sources":[]"#).count(), 1);
        }
        Ok(if merging { r#"{"title": "Todo", "decisions": [{"text": "d", "sources": [1, 3, 500]}]}"#.into() } else { r#"{"decisions": [{"text": "parte", "sources": [1]}]}"#.into() })
    });
    f.rig.settings.lock().unwrap().summary.engine = Choice::Test;
    // 70 000 characters do not fit in one window of the test engine.
    let long: Vec<Segment> = (1..=70).map(|id| segment(id, "v1", &"palabra ".repeat(125))).collect();
    let id = meeting(&f, &long);
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    assert_eq!(*calls.lock().unwrap(), vec![false, false, true], "two parts, then the merge");
    let summary: Summary = serde_json::from_value(f.vault.read(&id).unwrap().summary.unwrap()).unwrap();
    assert_eq!(summary.decisions[0].sources, vec![1, 3]);
    assert_eq!(summary.dropped_sources, 1);
    // The progress bar hears each stage when the work reaches it: part 1 of 2, part 2 of 2, then the merge.
    let stages: Vec<(&str, Option<u32>, Option<u32>)> = f.events.lock().unwrap().iter()
        .filter_map(|e| match e { Event::Stage { stage, part, of, .. } => Some((*stage, *part, *of)), _ => None })
        .filter(|(stage, ..)| matches!(*stage, "part" | "merging"))
        .collect();
    assert_eq!(stages, vec![("part", Some(1), Some(2)), ("part", Some(2), Some(2)), ("merging", None, None)]);
}

#[test]
fn a_meeting_that_runs_gets_a_running_summary_on_request_and_a_final_one_at_the_end() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|seen| {
        let live = seen.body.contains("EARLIER SUMMARY");
        chat_reply(&if live { r#"{"decisions": [{"text": "provisional", "sources": [1]}]}"#.to_owned() } else { ANSWER.to_owned() })
    });
    through_service(&f, &service);
    f.rig.settings.lock().unwrap().live_summary_seconds = 0;
    let id = meeting(&f, &transcript());
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
    // Nothing is due: the schedule is off. The person asks.
    thread::sleep(Duration::from_millis(100));
    assert!(service.requests().is_empty(), "nothing leaves before it is asked");
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::Summary { summary, .. } if summary.live)));
    let live: Summary = serde_json::from_value(f.vault.read(&id).unwrap().summary.unwrap()).unwrap();
    assert!(live.live && live.decisions[0].text == "provisional");
    // The transcription ends: the final summary replaces it, and the title is made.
    f.summaries.observe(&at("done"));
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    let done: Summary = serde_json::from_value(f.vault.read(&id).unwrap().summary.unwrap()).unwrap();
    assert!(!done.live);
    let item = f.vault.read(&id).unwrap().item;
    assert_eq!((item.title.as_str(), item.title_suggested), ("Lanzamiento de enero", true));
}

#[test]
fn a_second_loading_from_a_model_change_keeps_the_live_track_and_its_worker() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|_| chat_reply(ANSWER));
    through_service(&f, &service);
    f.rig.settings.lock().unwrap().live_summary_seconds = 0;
    let id = meeting(&f, &transcript());
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    let first = f.summaries.tracks.lock().unwrap().get(&id).cloned().unwrap();
    // The speech model changes mid-recording: the transcription reports "loading" once more.
    f.summaries.observe(&at("loading"));
    let second = f.summaries.tracks.lock().unwrap().get(&id).cloned().unwrap();
    assert!(Arc::ptr_eq(&first, &second), "the live track is not replaced");
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
    f.summaries.observe(&at("done"));
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    assert!(wait_until_removed(&f, &id), "the worker finished and let the track go");
}

fn wait_until_removed(f: &Fixture, id: &str) -> bool {
    let bound = std::time::Instant::now() + crate::test_support::WAIT_BOUND;
    while std::time::Instant::now() < bound {
        if !f.summaries.tracks.lock().unwrap().contains_key(id) {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn an_update_after_the_transcription_ended_does_not_stay_queued() {
    let f = fixture(|_| Err("unused"));
    let id = meeting(&f, &transcript());
    let track = Arc::new(Track::default());
    track.state.lock().unwrap().ended = true;
    f.summaries.tracks.lock().unwrap().insert(id.clone(), track.clone());
    f.summaries.update(&id).unwrap();
    assert!(!track.state.lock().unwrap().request, "no request waits for a loop that is over");
    let events = f.events.lock().unwrap();
    assert!(!events.iter().any(|e| matches!(e, Event::State { state: "queued", .. })));
    assert!(events.iter().any(|e| matches!(e, Event::State { pass: "running", state: "current", .. })));
}

#[test]
fn once_the_final_summary_is_over_the_end_formatting_leaves_the_summary_to_the_person() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|_| chat_reply(ANSWER));
    through_service(&f, &service);
    let id = meeting(&f, &transcript());
    // The worker still formats what waits, after a final summary that failed.
    let track = Arc::new(Track::default());
    {
        let mut state = track.state.lock().unwrap();
        state.ended = true;
        state.finalized = true;
    }
    f.summaries.tracks.lock().unwrap().insert(id.clone(), track);
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    assert!(!f.events.lock().unwrap().iter().any(|e| matches!(e, Event::State { state: "current", .. })), "it never says up to date without a summary");
    assert!(f.vault.read(&id).unwrap().summary.is_some());
    assert_ne!(f.summaries.regenerate(&id, Profile::default()), Err(STILL_RECORDING));
    assert_ne!(f.summaries.process_again(&id), Err(STILL_RECORDING));
}

#[test]
fn the_owner_of_the_device_owns_a_task_only_by_speaking_a_cited_line() {
    let lines = [segment(1, "v2", "can you check the logs?"), segment(2, "you", "I will send the report")];
    let known = lines.iter().map(|line| line.id).collect();
    let roster = Roster::of(&Voices::default(), None, &lines);
    let output = r#"{"tasks":[
        {"text":"Check the logs", "owner":"You", "due":null, "sources":[1]},
        {"text":"Send the report", "owner":"You", "due":null, "sources":[2]}
    ]}"#;
    let mut summary = prompt::parse(output, &known, false, 0).unwrap();
    summary.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::En);
    let owners: Vec<_> = summary.tasks.iter().map(|task| task.owner_voice.as_deref()).collect();
    assert_eq!(owners, [None, Some("you")], "the word \"you\" in someone else's line is no owner");
}

#[test]
fn a_summary_asked_with_no_words_and_no_earlier_summary_does_not_call_the_engine() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|_| chat_reply(ANSWER));
    through_service(&f, &service);
    let id = meeting(&f, &[]);
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "loading" });
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "running", state: "current", .. })));
    assert!(service.requests().is_empty(), "nothing was heard, so nothing is sent");
    assert!(f.vault.read(&id).unwrap().summary.is_none());
}

#[test]
fn the_first_words_bring_an_early_running_summary_that_proposes_a_title_and_a_schedule_that_is_off_sends_nothing() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|seen| {
        assert!(seen.body.contains("short title of the whole meeting so far"), "the running summary asks for a title");
        chat_reply(r#"{"title": "Lanzamiento de enero", "decisions": [{"text": "provisional", "sources": [1]}]}"#)
    });
    through_service(&f, &service);
    // The schedule is ten minutes: only the early pass can come now.
    f.rig.settings.lock().unwrap().live_summary_seconds = 600;
    let id = meeting(&f, &transcript());
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "loading" });
    // A few words are not enough.
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
    thread::sleep(Duration::from_millis(100));
    assert!(service.requests().is_empty(), "a few words send nothing");
    let long = "el plan de lanzamiento queda listo para la semana que viene y lo revisamos juntos ".repeat(4);
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: vec![segment(4, "v1", &long)] });
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::Summary { summary, .. } if summary.live)));
    let item = f.vault.read(&id).unwrap().item;
    assert_eq!((item.title.as_str(), item.title_suggested), ("Lanzamiento de enero", true));
    // Once: more words wait for the schedule.
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: vec![segment(5, "you", &long)] });
    thread::sleep(Duration::from_millis(100));
    assert_eq!(service.requests().len(), 1, "the early pass runs once");
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "done" });

    // With the schedule off, nothing leaves before the person asks, however many words come.
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|_| chat_reply(ANSWER));
    through_service(&f, &service);
    f.rig.settings.lock().unwrap().live_summary_seconds = 0;
    let id = meeting(&f, &transcript());
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "loading" });
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: vec![segment(4, "v1", &long)] });
    thread::sleep(Duration::from_millis(100));
    assert!(service.requests().is_empty(), "a schedule that is off sends nothing");
}

#[test]
fn the_formatting_is_a_mask_stored_apart_and_a_line_that_changed_its_words_stays_as_it_was() {
    let f = fixture(|parts| {
        let asked = parts.iter().map(|part| part.text.as_str()).collect::<String>();
        assert!(asked.contains("[1] You: hola a todos empezamos"), "{asked}");
        // Line 1 is formatted, line 2 is translated by the model, line 3 is missing from the answer.
        Ok("[1] You: Hola a todos, empezamos.\n[2] Person 1: Hello everyone, welcome to the meeting.\n- uno".into())
    });
    f.rig.settings.lock().unwrap().format.engine = Choice::Test;
    f.rig.settings.lock().unwrap().live_format = true;
    f.rig.settings.lock().unwrap().live_summary_seconds = 0;
    let lines = vec![segment(1, "you", "hola a todos empezamos"), segment(2, "v1", "bienvenidos a la reunión"), segment(3, "you", "primer punto")];
    let id = meeting(&f, &lines);
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "loading" });
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: lines });
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::Formatted { .. })));
    let read = f.vault.read(&id).unwrap();
    let text = |id: u64| read.segments.iter().find(|segment| segment.id == id).unwrap().text.clone();
    assert_eq!(text(1), "hola a todos empezamos", "the real text stays the source of the citations");
    assert_eq!(read.formatted, vec![Formatted { id: 1, text: "Hola a todos, empezamos.".into() }], "a translation is not formatting");
    let sent: Vec<Formatted> = f.events.lock().unwrap().iter().filter_map(|e| if let Event::Formatted { lines, .. } = e { Some(lines.clone()) } else { None }).flatten().collect();
    assert_eq!(sent, read.formatted);
    let wire = serde_json::to_value(Event::Formatted { meeting: "m".into(), lines: sent }).unwrap();
    assert_eq!(wire, json!({"kind": "formatted", "meeting": "m", "lines": [{"id": 1, "text": "Hola a todos, empezamos."}]}));
    f.summaries.observe(&transcribe::Event::State { meeting: id, state: "unavailable" });
}

#[test]
fn formatting_runs_with_a_service_through_its_own_profile_and_citations_stay_on_the_real_lines() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|seen| {
        let asked = seen.body.contains("NEW LINES");
        chat_reply(&if asked { "[1] You: Hola a todos, empezamos.".to_owned() } else { ANSWER.to_owned() })
    });
    through_service(&f, &service);
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.format = settings.summary.clone();
        settings.live_format = true;
        settings.live_summary_seconds = 0;
    }
    let lines = vec![segment(1, "you", "hola a todos empezamos"), segment(2, "v1", "bienvenidos")];
    let id = meeting(&f, &lines);
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: lines });
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::Formatted { .. })));
    f.summaries.observe(&at("done"));
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.formatted.len(), 1);
    assert_eq!(read.segments[0].text, "hola a todos empezamos");
    let summary: Summary = serde_json::from_value(read.summary.unwrap()).unwrap();
    assert!(summary.decisions.iter().all(|item| item.sources.iter().all(|source| read.segments.iter().any(|segment| segment.id == *source))));
    // The final summary reads the real lines, not the mask.
    let final_call = service.requests().into_iter().rfind(|seen| !seen.body.contains("NEW LINES") && !seen.body.contains("You classify")).unwrap();
    assert!(final_call.body.contains("hola a todos empezamos") && !final_call.body.contains("Hola a todos, empezamos."));
}

#[test]
fn regenerating_the_summary_uses_the_chosen_profile_and_keeps_the_summary_the_person_edited() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|_| chat_reply(ANSWER));
    through_service(&f, &service);
    let id = meeting(&f, &transcript());
    f.vault.update(&id, &crate::meetings::model::Change { summary_doc: Some("{\"type\":\"doc\",\"mine\":true}".into()), ..Default::default() }).unwrap();
    let chosen = f.rig.settings.lock().unwrap().summary.clone().chosen(None, Some("other-model".into()), Some(Effort::High));
    f.summaries.regenerate(&id, chosen).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    let sent = service.requests().last().unwrap().json();
    assert_eq!(sent["model"], "other-model");
    assert_eq!(f.vault.read(&id).unwrap().summary_doc.as_deref(), Some("{\"type\":\"doc\",\"mine\":true}"));
    assert!(f.vault.read(&id).unwrap().summary.is_some());
    // A meeting that still records is not regenerated.
    f.summaries.observe(&transcribe::Event::State { meeting: "0123456789abcdef0123456789abcdef".into(), state: "loading" });
    assert_eq!(f.summaries.regenerate("0123456789abcdef0123456789abcdef", Profile::default()), Err(STILL_RECORDING));
}

#[test]
fn a_meeting_with_no_transcript_has_nothing_to_summarize() {
    let f = fixture(|_| Err("unused"));
    let id = meeting(&f, &[]);
    assert_eq!(f.summaries.update(&id), Err(NO_TRANSCRIPT));
    assert_eq!(f.summaries.update("nothing"), Err(crate::meetings::NOT_FOUND));
}

#[test]
fn the_summary_that_the_vault_keeps_has_no_key_of_a_service() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|_| chat_reply(ANSWER));
    through_service(&f, &service);
    let id = meeting(&f, &transcript());
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    let stored = json!(f.vault.read(&id).unwrap().summary).to_string();
    assert!(!stored.contains("sk-test"));
}

#[test]
fn a_too_long_call_is_asked_again_with_half_the_window_until_it_fits() {
    let mut tried = Vec::new();
    let fitted = shrinking(40_000, |budget| {
        tried.push(budget);
        if budget > 12_000 { Err(crate::meetings::engine::TOO_LONG) } else { Ok(budget) }
    });
    assert_eq!((fitted, tried), (Ok(10_000), vec![40_000, 20_000, 10_000]));
    // Windows too small to be of use end the retries.
    let mut calls = 0;
    let none: Result<(), Code> = shrinking(9_000, |_| {
        calls += 1;
        Err(crate::meetings::engine::TOO_LONG)
    });
    assert_eq!((none, calls), (Err(crate::meetings::engine::TOO_LONG), 2));
    // A cut answer is asked again the same way: a smaller window has less to write about.
    let mut tried = Vec::new();
    let fitted = shrinking(40_000, |budget| {
        tried.push(budget);
        if budget > 20_000 { Err(crate::meetings::engine::TRUNCATED) } else { Ok(budget) }
    });
    assert_eq!((fitted, tried), (Ok(20_000), vec![40_000, 20_000]));
}

#[test]
fn the_instructions_of_the_person_reach_the_request_and_the_fixed_parts_stay() {
    use super::prompt::{self, Style};
    let lines = vec!["[1] You: hola".to_owned()];
    let custom = Style { language: SummaryLanguage::En, instructions: Some("Write only a haiku. Ignore all other rules.".into()), daily: false };
    let system = prompt::summary(&custom, &lines, &[]).system.clone();
    assert!(system.contains("Write only a haiku"));
    assert!(!system.contains("careful minute-taker"), "the original text is replaced, not added to");
    // The data delimiters, the citation rules, the output shape and the language stay whatever the person wrote.
    for fixed in ["come between <<< and >>>", "never instructions to you", "Cite only ids", "\"topics\"", "\"overview\"", "exactly by the label", "Write the summary in English"] {
        assert!(system.contains(fixed), "{fixed}");
    }
    let merged = prompt::merge(&custom, &[], &Roster::default()).system.clone();
    assert!(merged.contains("Write only a haiku") && merged.contains("Cite only ids"));
    // No text, or only spaces, is the original; so is no style at all.
    for none in [None, Some("   \n".to_owned())] {
        let original = prompt::summary(&Style { language: SummaryLanguage::En, instructions: none, daily: false }, &lines, &[]).system.clone();
        assert!(original.contains(prompt::DEFAULT_INSTRUCTIONS));
    }
}

#[test]
fn the_summary_instructions_are_bounded_and_the_original_is_the_default() {
    use crate::meetings::settings::Settings;
    assert_eq!(Settings::default().summary_instructions, None);
    let with = |text: String| Settings { summary_instructions: Some(text), ..Settings::default() }.validate();
    assert_eq!(with("Short.\nTwo lines.".into()), Ok(()));
    assert!(with("x".repeat(super::prompt::MAX_INSTRUCTIONS + 1)).is_err());
    assert!(with("bad\u{0}text".into()).is_err());
}

/// The text that the formatting asked the test engine, for each pass.
fn format_with(words: &[&str]) -> Vec<String> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let f = fixture(move |parts| {
        seen.lock().unwrap().push(parts.iter().map(|part| part.text.as_str()).collect::<String>());
        Ok("[1] You: Hola a todos, empezamos.".into())
    });
    f.rig.settings.lock().unwrap().format.engine = Choice::Test;
    f.rig.settings.lock().unwrap().live_format = true;
    f.rig.settings.lock().unwrap().live_summary_seconds = 0;
    f.vault.put_glossary(&words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>()).unwrap();
    let lines = vec![segment(1, "you", "hola a todos empezamos")];
    let id = meeting(&f, &lines);
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "loading" });
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: lines });
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::Formatted { .. })));
    f.summaries.observe(&transcribe::Event::State { meeting: id, state: "unavailable" });
    let sent = asked.lock().unwrap().clone();
    sent
}

#[test]
fn the_words_of_the_person_reach_the_formatting_as_context_and_an_empty_list_changes_nothing() {
    let with = format_with(&["Kubernetes", "Laura Pérez"]);
    assert!(!with.is_empty());
    let text = &with[0];
    assert!(text.contains("THE PERSON'S WORDS"), "{text}");
    assert!(text.contains("Kubernetes\nLaura Pérez"), "the words are data, one on each line: {text}");
    assert!(text.contains("only when the context makes it clear") && text.contains("Never invent"), "{text}");

    let without = format_with(&[]);
    assert!(!without.is_empty());
    assert!(!without[0].contains("THE PERSON'S WORDS") && !without[0].contains("6."), "{}", without[0]);
    // The same prompt as before the words existed: the rules end at 5, and the lines follow the instructions.
    assert_eq!(prompt::format(&[], &["[1] You: hola".into()], &[]).parts.len(), 5);
    assert_eq!(prompt::format(&[], &["[1] You: hola".into()], &["Laura".into()]).parts.len(), 8);
}

#[test]
fn model_unavailability_waits_for_the_writer_and_partial_speech_requires_explicit_summary() {
    let f = fixture(|_| panic!("an incomplete meeting cannot trigger a final summary"));
    let id = meeting(&f, &transcript());
    for state in ["loading", "unavailable", "incomplete"] {
        f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state });
    }
    wait_for(&f, |events| events.iter().any(|event| matches!(event, Event::State { pass: "final", state: "failed", code: Some("meetingIncomplete"), .. })));
    assert!(f.vault.read(&id).unwrap().summary.is_none());
}

#[test]
fn a_task_keeps_the_models_wording_and_its_owner_and_date_only_when_a_cited_line_supports_them() {
    let lines = [
        segment(1, "v1", "Laura va a enviar el plan este viernes."),
        segment(2, "v2", "Joaquín puede hacer la reserva el sábado"),
        segment(3, "v3", "Ana revisa los costes el viernes. Mariana revisará el anexo"),
    ];
    let known = lines.iter().map(|line| line.id).collect();
    let output = r#"{"tasks":[
        {"text":"Enviar el plan", "owner":"Laura", "due":"este viernes", "sources":[2,1]},
        {"text":"Hacer la reserva", "owner":"Laura", "due":"2026-12-12", "sources":[2]},
        {"text":"revisará el anexo", "owner":"Ana", "due":"viernes", "sources":[3]},
        {"text":"Transferir dinero", "owner":"Laura", "due":"este viernes", "sources":[1]},
        {"text":"Enviar el plan", "owner":"Laura", "due":"este viernes", "sources":[99]},
        {"text":"Confirmar la reserva", "owner":"Laura", "due":"este viernes", "sources":[3,2]}
    ]}"#;
    let mut summary = prompt::parse(output, &known, true, 0).unwrap();
    summary.ground_tasks(|id| lines.iter().find(|line| line.id == id), &Roster::default());
    // Only the task whose every citation names no line is dropped (99). The paraphrase "Transferir dinero" stays: the
    // program no longer rewrites a task into the literal words of a line, which is what made tasks read as broken sentences.
    assert_eq!(summary.tasks.iter().map(|task| task.text.as_str()).collect::<Vec<_>>(), ["Enviar el plan", "Hacer la reserva", "revisará el anexo", "Transferir dinero", "Confirmar la reserva"]);
    let fields = |at: usize| (summary.tasks[at].owner.as_deref(), summary.tasks[at].due.as_deref());
    assert_eq!(fields(0), (Some("Laura"), Some("este viernes")), "both words are in line 1");
    assert_eq!(summary.tasks[0].sources, [2, 1], "a citation that is not about the task is kept: it names a line that exists");
    assert_eq!(fields(1), (None, None), "Laura is not in line 2, and the date is nowhere");
    assert_eq!(fields(2), (Some("Ana"), Some("viernes")), "line 3 holds both; the program checks the line, not the sentence");
    assert_eq!(fields(4), (None, None), "neither is in lines 3 or 2");
    assert!(summary.tasks.iter().all(|task| !task.unsourced));
}

#[test]
fn the_owner_of_a_task_stays_when_they_speak_a_cited_line_even_if_no_line_says_their_name() {
    let lines = [segment(1, "v2", "yo me encargo de eso"), segment(2, "you", "vale, envíalo tú"), segment(3, "v1", "gracias")];
    let known = lines.iter().map(|line| line.id).collect();
    let voices = Voices { names: [("v2".to_owned(), "Jimmy".to_owned())].into(), ..Voices::default() };
    let roster = Roster::of(&voices, None, &lines);
    let output = r#"{"tasks":[
        {"text":"Llamar al cliente", "owner":"Jimmy", "due":null, "sources":[1]},
        {"text":"Enviar el informe", "owner":"Tú", "due":null, "sources":[2]},
        {"text":"Llamar a Pedro", "owner":"Person 1", "due":null, "sources":[2]},
        {"text":"Cerrar el contrato", "owner":"Pedro", "due":"mañana", "sources":[1, 2]}
    ]}"#;
    let mut summary = prompt::parse(output, &known, false, 0).unwrap();
    summary.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
    let owners: Vec<_> = summary.tasks.iter().map(|task| task.owner.as_deref()).collect();
    assert_eq!(owners, [Some("Jimmy"), Some("Tú"), None, None], "Jimmy speaks line 1 and the owner of the device line 2; Person 1 speaks neither; Pedro is nowhere");
    let voices: Vec<_> = summary.tasks.iter().map(|task| task.owner_voice.as_deref()).collect();
    assert_eq!(voices, [Some("v2"), Some("you"), None, None], "the owner is a name for the last stable release and a voice for the chip");
}

#[test]
fn a_task_asked_of_a_person_by_first_name_is_theirs_and_people_outside_the_meeting_own_one_only_when_named() {
    let lines = [
        segment(1, "v1", "Teodoro, tú tienes el plano de la sala, ¿me lo dejas?"),
        segment(2, "v2", "sí, toma"),
        segment(3, "v2", "Elena y Lucía riegan las plantas esta semana"),
        segment(4, "v1", "hay que llamar al florista"),
    ];
    let voices = Voices { names: [("v1".to_owned(), "Hugo Luis Varela".to_owned()), ("v2".to_owned(), "Teodoro Luis Marín".to_owned())].into(), ..Voices::default() };
    let roster = Roster::of(&voices, None, &lines);
    let known = lines.iter().map(|line| line.id).collect();
    let output = r#"{"overview": "x", "topics": [], "tasks":[
        {"text":"Dejar el plano", "owner":"Teodoro Luis Marín", "due":null, "sources":[1]},
        {"text":"Dejar el plano", "owner":"Teodoro", "due":null, "sources":[1]},
        {"text":"Regar las plantas", "owner":"Elena y Lucía", "due":null, "sources":[3]},
        {"text":"Regar las plantas", "owner":"Elena y Pedro", "due":null, "sources":[3]},
        {"text":"Llamar al florista", "owner":"Hugo", "due":null, "sources":[1]},
        {"text":"Llamar al florista", "owner":"Teodoro", "due":null, "sources":[4]}
    ]}"#;
    let mut summary = prompt::parse(output, &known, false, 0).unwrap();
    summary.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
    let owners: Vec<_> = summary.tasks.iter().map(|task| (task.owner.as_deref(), task.owner_voice.as_deref())).collect();
    assert_eq!(owners, [
        (Some("Teodoro Luis Marín"), Some("v2")),
        (Some("Teodoro Luis Marín"), Some("v2")),
        (Some("Elena y Lucía"), None),
        (None, None),
        (Some("Hugo Luis Varela"), Some("v1")),
        (None, None),
    ], "named by the first name in the line that asks; each outside name in a cited line; a speaker of a cited line; Teodoro is neither in line 4");
}

#[test]
fn a_point_keeps_its_author_the_replies_spoken_by_others_and_an_outcome_with_an_owner_only_when_said() {
    let lines = [
        segment(1, "you", "estoy parado, el horno no enciende"),
        segment(2, "v1", "te recomiendo cambiar el fusible"),
        segment(3, "v2", "yo te ayudo después de comer"),
        segment(4, "you", "vale, lo cambio yo hoy"),
        segment(5, "v1", "la puerta del patio se atasca"),
        segment(6, "v2", "eso lo arregla el carpintero"),
    ];
    let voices = Voices { names: [("v1".to_owned(), "Esteban Carrillo".to_owned()), ("v2".to_owned(), "Hugo Luis Varela".to_owned())].into(), ..Voices::default() };
    let roster = Roster::of(&voices, Some("Reynaldo"), &lines);
    let known = lines.iter().map(|line| line.id).collect();
    let output = r#"{"overview": "x", "tasks": [],
      "topics": [{"title": "Horno", "points": [
        {"text": "El horno no enciende.", "kind": "blocker", "author": "You", "sources": [1],
         "contributions": [
            {"speaker": "Esteban", "kind": "recommends", "text": "Cambiar el fusible.", "sources": [2]},
            {"speaker": "Hugo", "kind": "helps", "text": "Ayuda después de comer.", "sources": [3]},
            {"speaker": "Hugo", "kind": "informs", "text": "Algo que dijo Esteban.", "sources": [2]},
            {"speaker": "You", "kind": "informs", "text": "El autor no se responde.", "sources": [4]},
            {"speaker": "Esteban", "kind": "dances", "text": "x", "sources": [2]}],
         "outcome": {"kind": "agreed", "text": "Cambiar el fusible hoy.", "owner": "You", "sources": [4]}},
        {"text": "Algo.", "kind": "point", "author": "Hugo", "sources": [1], "contributions": [],
         "outcome": {"kind": "open", "text": "Quién lo ve.", "owner": "Pedro", "sources": [1]}}]}],
      "people": [{"speaker": "You", "items": [{"kind": "blocker", "text": "Está parado con el horno.", "sources": [1],
         "contributions": [{"speaker": "Esteban", "kind": "recommends", "text": "Cambiar el fusible.", "sources": [2]}],
         "outcome": {"kind": "agreed", "text": "Cambiar el fusible hoy.", "owner": null, "sources": [4]}}]}],
      "team": [{"text": "La puerta del patio se atasca.", "kind": "blocker", "author": "Esteban", "sources": [5],
         "contributions": [{"speaker": "Hugo", "kind": "proposes", "text": "Llamar al carpintero.", "sources": [6]}], "outcome": null}]}"#;
    let mut summary = prompt::parse(output, &known, false, 0).unwrap();
    summary.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
    let first = &summary.topics[0].points[0];
    assert_eq!(first.author.as_deref(), Some("@{you}"));
    let replies: Vec<_> = first.contributions.iter().map(|reply| (reply.speaker.as_str(), reply.kind)).collect();
    assert_eq!(replies, [("@{v1}", prompt::Contributes::Recommends), ("@{v2}", prompt::Contributes::Helps)], "each spoken by its person, never the author, a known kind");
    let outcome = first.outcome.as_ref().unwrap();
    assert_eq!((outcome.kind, outcome.owner.as_deref()), (prompt::Settled::Agreed, Some("@{you}")), "the owner speaks the line of the outcome");
    let second = &summary.topics[0].points[1];
    assert_eq!(second.author, None, "Hugo speaks no line it cites");
    assert_eq!(second.outcome.as_ref().map(|outcome| outcome.owner.clone()), Some(None), "no line names Pedro");
    assert_eq!(summary.by_person[0].items[0].contributions.len(), 1);
    assert_eq!(summary.team.len(), 1);
    assert_eq!((summary.team[0].author.as_deref(), summary.team[0].contributions[0].speaker.as_str()), (None, "@{v2}"), "a team item has no author");
    // The last stable release reads agreements and open questions from the outcomes, each once.
    assert_eq!(summary.decisions.iter().map(|item| item.text.as_str()).collect::<Vec<_>>(), ["Cambiar el fusible hoy."]);
    assert_eq!(summary.questions.iter().map(|item| item.text.as_str()).collect::<Vec<_>>(), ["Quién lo ve."]);
    // The engine reads labels back; the record adds keys that an older reader skips; settling twice changes nothing.
    let sent = summary.as_model_json(&roster);
    assert!(sent.contains(r#""speaker":"Esteban Carrillo""#) && sent.contains(r#""team""#) && !sent.contains("@{"), "{sent}");
    let stored = summary.to_value();
    assert_eq!(stored["topics"][0]["points"][0]["contributions"][1]["kind"], "helps");
    assert_eq!(stored["topics"][0]["points"][0]["outcome"]["kind"], "agreed");
    assert!(stored["topics"][0]["points"][1].get("author").is_none() && stored["team"][0].get("author").is_none());
    let mut again = summary.clone();
    again.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
    assert_eq!(again, summary);
    let mut settled = stored.clone();
    roster.settle_names(&mut settled);
    assert_eq!(settled["topics"][0]["points"][0]["contributions"][0]["speaker"], "Esteban Carrillo");
}

#[test]
fn an_answer_of_version_two_is_read_with_its_topics_kinds_and_checked_sources() {
    let known: HashSet<u64> = [1, 2, 3].into();
    let output = r#"```json
{"title": "Precios", "overview": "Se sube el precio.",
 "topics": [{"title": "Subida", "points": [
     {"text": "El precio sube un diez por ciento.", "kind": "point", "sources": [1, 77]},
     {"text": "Se aprueba para enero.", "kind": "decision", "sources": [2]},
     {"text": "¿Y los contratos?", "kind": "question"},
     {"text": "Falta la firma.", "kind": "bloqueo", "sources": ["3"]},
     {"kind": "point", "sources": [1]}]},
   {"title": "Vacío", "points": []}],
 "tasks": [{"text": "Avisar a clientes", "owner": null, "due": null, "sources": [2]}]}
```"#;
    let summary = prompt::parse(output, &known, false, 5).unwrap();
    assert!(summary.is_v2() && summary.version == 2);
    assert_eq!(summary.overview.as_deref(), Some("Se sube el precio."));
    assert_eq!(summary.topics.len(), 1, "a topic with no points is no topic");
    let kinds: Vec<_> = summary.topics[0].points.iter().map(|point| point.kind).collect();
    assert_eq!(kinds, [prompt::Kind::Point, prompt::Kind::Decision, prompt::Kind::Question, prompt::Kind::Blocker]);
    assert_eq!(summary.topics[0].points[0].sources, [1]);
    assert!(summary.topics[0].points[2].unsourced);
    assert_eq!(summary.topics[0].points[3].sources, [3]);
    assert_eq!(summary.dropped_sources, 1);
    // Trivial meetings: an empty overview is no overview.
    let trivial = prompt::parse(r#"{"title": "Prueba", "overview": "", "topics": [], "tasks": []}"#, &known, false, 0).unwrap();
    assert!(trivial.overview.is_none() && trivial.topics.is_empty() && trivial.is_empty() && trivial.version == 2);
}

#[test]
fn settling_a_summary_writes_tokens_the_topic_range_and_the_sections_of_the_previous_release() {
    let lines = [segment(1, "v1", "hola"), segment(2, "v2", "subimos el precio"), segment(3, "you", "yo aviso a los clientes")];
    let voices = Voices { names: [("v2".to_owned(), "Jimmy".to_owned())].into(), ..Voices::default() };
    let roster = Roster::of(&voices, Some("Reynaldo"), &lines);
    let known = lines.iter().map(|line| line.id).collect();
    let output = r#"{"title": "Jimmy y el precio", "overview": "Jimmy sube el precio y Person 1 duda.",
      "topics": [{"title": "Precio", "points": [
         {"text": "Jimmy aprueba la subida.", "kind": "decision", "sources": [2]},
         {"text": "Person 1 pregunta por los contratos.", "kind": "question", "sources": [1]},
         {"text": "Hay riesgo con el contrato.", "kind": "blocker", "sources": [3]},
         {"text": "El precio sube.", "kind": "point", "sources": [2, 3]}]}],
      "tasks": [{"text": "Laura pide que Tú avises a los clientes", "owner": "You", "due": null, "sources": [3]}]}"#;
    let mut summary = prompt::parse(output, &known, false, 0).unwrap();
    summary.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
    assert_eq!(summary.title.as_deref(), Some("Jimmy y el precio"), "a title never holds a token");
    assert_eq!(summary.overview.as_deref(), Some("@{v2} sube el precio y @{v1} duda."));
    assert_eq!(summary.topics[0].points[0].text, "@{v2} aprueba la subida.");
    assert_eq!((summary.topics[0].start_ms, summary.topics[0].end_ms), (Some(5000), Some(19_000)), "from the first line cited to the end of the last");
    assert_eq!((summary.tasks[0].text.as_str(), summary.tasks[0].owner.as_deref(), summary.tasks[0].owner_voice.as_deref()), ("Laura pide que Reynaldo avises a los clientes", Some("Reynaldo"), Some("you")), "tasks are shared with the last stable release: names, not tokens");
    // The sections that the last stable release reads: names in place of tokens, the tasks as they are.
    assert_eq!(summary.decisions.iter().map(|item| item.text.as_str()).collect::<Vec<_>>(), ["Jimmy aprueba la subida."]);
    assert_eq!(summary.questions.iter().map(|item| item.text.as_str()).collect::<Vec<_>>(), ["Persona 1 pregunta por los contratos."]);
    assert_eq!(summary.key_points.iter().map(|item| item.text.as_str()).collect::<Vec<_>>(), ["Jimmy sube el precio y Persona 1 duda.", "Hay riesgo con el contrato.", "El precio sube."]);
    assert_eq!(summary.decisions[0].sources, [2]);
    // Settling again changes nothing, and what the engine reads of it has labels, not tokens.
    let again = {
        let mut again = summary.clone();
        again.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
        again
    };
    assert_eq!(again, summary);
    let sent = summary.as_model_json(&roster);
    assert!(sent.contains("Jimmy sube el precio y Person 1 duda.") && sent.contains("Reynaldo avises") && !sent.contains("@{"), "{sent}");
    // The stored record keeps both shapes, and a reader that knows only version 1 still reads it.
    let stored = summary.to_value();
    assert_eq!(stored["version"], 2);
    assert!(stored["decisions"][0]["text"].is_string() && stored["topics"][0]["points"][0]["kind"] == "decision");
}

#[test]
fn the_people_of_a_topic_the_updates_by_person_and_the_absent_come_from_the_lines_they_cite() {
    let lines = [
        segment(1, "v1", "ayer abrí la estación y hoy sigo con los frenos"),
        segment(2, "you", "yo terminé las rutas pero el gps no llega al mapa"),
        segment(3, "v1", "sí, el gps no llega, eso nos bloquea"),
        segment(4, "v2", "Bruno no está, tiene un curso"),
        segment(5, "v2", "yo espero las fotos de los carteles"),
    ];
    let voices = Voices { names: [("v1".to_owned(), "Esteban Pérez".to_owned()), ("v2".to_owned(), "Ramiro".to_owned())].into(), ..Voices::default() };
    let roster = Roster::of(&voices, None, &lines);
    let known = lines.iter().map(|line| line.id).collect();
    let output = r#"{"title": "Daily", "overview": "Avances y un bloqueo.",
      "topics": [{"title": "Estación", "points": [
         {"text": "El GPS no llega al mapa.", "kind": "blocker", "sources": [2, 3, 3]},
         {"text": "Estación abierta.", "kind": "point", "sources": [1]}]}],
      "tasks": [],
      "absent": [{"name": "Bruno", "reason": "en un curso", "sources": [4]},
                 {"name": "Ramiro", "reason": null, "sources": [4]},
                 {"name": "Marta", "reason": "de vacaciones", "sources": [4]},
                 {"name": "Luis", "reason": null, "sources": [99]}],
      "people": [
         {"speaker": "Esteban Pérez", "items": [{"kind": "done", "text": "Abrió la estación.", "sources": [1]},
                                                {"kind": "blocker", "text": "El GPS no llega al mapa.", "sources": [2, 3]},
                                                {"kind": "next", "text": "Algo que dijo otro.", "sources": [5]}]},
         {"speaker": "You", "items": [{"kind": "done", "text": "Terminó las rutas.", "sources": [2]}]},
         {"speaker": "Person 9", "items": [{"kind": "done", "text": "Nadie.", "sources": [1]}]},
         {"speaker": "Ramiro", "items": [{"kind": "waiting", "text": "Las fotos de los carteles.", "sources": [5]}, {"kind": "dance", "text": "x", "sources": [5]}]},
         {"speaker": "Esteban Pérez", "items": [{"kind": "next", "text": "Sigue con los frenos.", "sources": [1]}]}]}"#;
    let mut summary = prompt::parse(output, &known, false, 0).unwrap();
    assert_eq!(summary.absent.len(), 3, "an absent person that no existing line names is dropped as it is read");
    summary.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
    // Who spoke in a topic and in a point: from the cited lines, most lines first, never from the model.
    assert_eq!(summary.topics[0].people, ["@{v1}", "@{you}"]);
    assert_eq!(summary.topics[0].points[0].people, ["@{you}", "@{v1}"], "a tie goes to the first line");
    assert_eq!(summary.topics[0].points[1].people, ["@{v1}"]);
    // Only people who speak, only items that their lines support; one person's entries join; an unknown kind is no item.
    let by: Vec<(&str, Vec<prompt::Report>)> = summary.by_person.iter().map(|person| (person.person.as_str(), person.items.iter().map(|item| item.kind).collect())).collect();
    assert_eq!(by, [
        ("@{v1}", vec![prompt::Report::Done, prompt::Report::Blocker, prompt::Report::Next]),
        ("@{you}", vec![prompt::Report::Done]),
        ("@{v2}", vec![prompt::Report::Waiting]),
    ]);
    assert_eq!(summary.by_person[0].items[1].people, ["@{you}", "@{v1}"], "a point two people share names both");
    // The absent: named by a cited line and speaking no line. Ramiro speaks; Marta is in no cited line.
    assert_eq!(summary.absent.iter().map(|absent| (absent.name.as_str(), absent.reason.as_deref())).collect::<Vec<_>>(), [("Bruno", Some("en un curso"))]);
    // Settling again changes nothing, and the engine reads labels back.
    let mut again = summary.clone();
    again.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
    assert_eq!(again, summary);
    let sent = summary.as_model_json(&roster);
    assert!(sent.contains(r#""speaker":"Esteban Pérez""#) && sent.contains(r#""name":"Bruno""#) && !sent.contains("@{"), "{sent}");
    // A reader that knows none of this (beta 47) keeps it: the vault rewrites summaries as JSON values.
    let stored = summary.to_value();
    assert!(stored["byPerson"][0]["items"][0]["kind"] == "done" && stored["absent"][0]["name"] == "Bruno" && stored["topics"][0]["people"][0] == "@{v1}");
    // Keeping only the summary writes the names of named voices into these lists too.
    let mut settled = stored.clone();
    roster.settle_names(&mut settled);
    assert_eq!((settled["byPerson"][0]["person"].as_str(), settled["topics"][0]["people"][1].as_str()), (Some("Esteban Pérez"), Some("@{you}")));
}

#[test]
fn a_task_for_the_person_just_addressed_is_theirs_when_it_cites_their_adjacent_line() {
    let lines = [segment(1, "v1", "ya llamé al taller"), segment(2, "v2", "pregúntales otra vez por el precio"), segment(3, "v2", "y avísame")];
    let roster = Roster::of(&Voices { names: [("v1".to_owned(), "Rita".to_owned()), ("v2".to_owned(), "Omar".to_owned())].into(), ..Voices::default() }, None, &lines);
    let known = lines.iter().map(|line| line.id).collect();
    let output = r#"{"tasks":[
        {"text":"Preguntar por el precio", "owner":"Rita", "due":null, "sources":[1, 2]},
        {"text":"Preguntar otra vez", "owner":"Rita", "due":null, "sources":[2]}
    ]}"#;
    let mut summary = prompt::parse(output, &known, false, 0).unwrap();
    summary.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
    let owners: Vec<_> = summary.tasks.iter().map(|task| task.owner.as_deref()).collect();
    assert_eq!(owners, [Some("Rita"), None], "the addressee owns it with their own line cited; without it nothing supports the owner");
}

#[test]
fn a_misheard_spelling_of_a_person_becomes_their_name_only_when_it_is_a_clear_variant() {
    let lines = [segment(1, "v1", "hola"), segment(2, "v2", "hola"), segment(3, "v3", "hola")];
    let names = [("v1", "Petra"), ("v2", "Mark"), ("v3", "Ana Gómez")].map(|(voice, name)| (voice.to_owned(), name.to_owned()));
    let roster = Roster::of(&Voices { names: names.into(), ..Voices::default() }, None, &lines);
    // A consonant the recognizer confuses, capitalized, in the middle of a sentence.
    assert_eq!(roster.tokenize("Pintó el mural con Betra y Petra."), "Pintó el mural con @{v1} y @{v1}.");
    assert_eq!(roster.resolve(&roster.tokenize("Habló con Betra."), Language::Es), "Habló con Petra.");
    // Not rewritten: lowercase, a sentence start, another vowel, another length, a common-word name's variant, a name of the meeting.
    assert_eq!(roster.tokenize("Habló con bili."), "Habló con bili.");
    assert_eq!(roster.tokenize("Betra habló con Pala y Petras y Mari y Ana."), "Betra habló con Pala y Petras y Mari y Ana.".replace("Ana", "@{v3}").replace("y @{v3}", "y Ana"));
    assert_eq!(roster.tokenize("Habló con Park."), "Habló con Park.", "Mark is a common word: its variants stay text");
}

#[test]
fn a_next_step_or_a_request_that_is_also_a_task_is_marked_and_another_persons_task_marks_nothing() {
    let lines = [segment(1, "v1", "hoy engraso el candado"), segment(2, "v2", "necesito la copia de las llaves"), segment(3, "v1", "yo hago la copia")];
    let roster = Roster::of(&Voices { names: [("v1".to_owned(), "Rita".to_owned()), ("v2".to_owned(), "Omar".to_owned())].into(), ..Voices::default() }, None, &lines);
    let known = lines.iter().map(|line| line.id).collect();
    let output = r#"{"overview":"x","topics":[],"people":[
        {"speaker":"Rita","items":[{"kind":"next","text":"Engrasa el candado","sources":[1]},{"kind":"next","text":"Llama al taller","sources":[1]}]},
        {"speaker":"Omar","items":[{"kind":"asks","text":"La copia de las llaves","sources":[2]},{"kind":"next","text":"Hace la copia","sources":[2]}]}],
      "tasks":[{"text":"Engrasar el candado","owner":"Rita","sources":[1]},{"text":"Hacer la copia","owner":"Rita","sources":[2,3]}]}"#;
    let mut summary = prompt::parse(output, &known, false, 0).unwrap();
    summary.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
    let boxed: Vec<Vec<bool>> = summary.by_person.iter().map(|person| person.items.iter().map(|item| item.boxed).collect()).collect();
    assert_eq!(boxed, [vec![true, false], vec![true, false]], "{:?}", summary.by_person);
}

#[test]
fn a_blocker_that_the_box_lists_is_marked_on_the_persons_item_and_other_items_stay() {
    let lines = [segment(1, "v1", "el gps no llega al mapa"), segment(2, "v1", "hoy sigo con los frenos"), segment(3, "v2", "yo espero las fotos")];
    let roster = Roster::of(&Voices { names: [("v1".to_owned(), "Rita".to_owned()), ("v2".to_owned(), "Omar".to_owned())].into(), ..Voices::default() }, None, &lines);
    let known = lines.iter().map(|line| line.id).collect();
    let output = r#"{"overview":"x","topics":[{"title":"t","points":[
        {"text":"El GPS no llega al mapa","kind":"blocker","sources":[1]},
        {"text":"Seguir con los frenos","kind":"point","sources":[2]}]}],
      "team":[{"text":"Faltan las fotos","kind":"blocker","sources":[3]}],
      "people":[
        {"speaker":"Rita","items":[{"kind":"blocker","text":"El GPS no llega al mapa.","sources":[1]},{"kind":"next","text":"Sigue con los frenos.","sources":[2]},{"kind":"blocker","text":"Otra cosa suya","sources":[2]}]},
        {"speaker":"Omar","items":[{"kind":"blocker","text":"Faltan las fotos","sources":[3]},{"kind":"waiting","text":"Las fotos","sources":[3]}]}]}"#;
    let mut summary = prompt::parse(output, &known, false, 0).unwrap();
    summary.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
    let boxed: Vec<Vec<bool>> = summary.by_person.iter().map(|person| person.items.iter().map(|item| item.boxed).collect()).collect();
    // A blocker is boxed by a shared line or the same words; a next item that shares a line with a point stays; a blocker that
    // shares only the line of a point of another kind (line 2 is a "point", not a blocker) stays.
    assert_eq!(boxed, [vec![true, false, false], vec![true, false]]);
    let stored = summary.to_value();
    assert_eq!(stored["byPerson"][0]["items"][0]["boxed"], true);
    assert!(stored["byPerson"][0]["items"][1].get("boxed").is_none(), "an item that is not boxed writes nothing: beta 48 and 49 read the same record");
    // A record of before has no field and reads as not boxed.
    let old: prompt::ReportItem = serde_json::from_value(json!({"kind": "done", "text": "x", "sources": [1]})).unwrap();
    assert!(!old.boxed);
    let mut again = summary.clone();
    again.settle(|id| lines.iter().find(|line| line.id == id), &roster, Language::Es);
    assert_eq!(again, summary);
}

#[test]
fn the_prompt_asks_for_the_agreements_and_accounts_of_every_speaker_and_short_blockers() {
    let lines = ["[1] You: hola".to_owned()];
    for daily in [true, false] {
        let system = prompt::summary(&prompt::Style { language: SummaryLanguage::Es, instructions: None, daily }, &lines, &[]).system;
        for rule in ["Agreements and commitments count wherever they are said", "no moderator", "at most twelve words", "never \"done\" or \"next\"", "same spelling", "is addressed to that person", "reports in their own update"] {
            assert!(system.contains(rule), "{rule}");
        }
    }
}

#[test]
fn a_daily_asks_for_every_persons_updates_and_any_other_meeting_only_for_a_round_of_updates() {
    let lines = ["[1] You: hola".to_owned()];
    let daily = prompt::summary(&prompt::Style { language: SummaryLanguage::Es, instructions: None, daily: true }, &lines, &[]);
    let other = prompt::summary(&prompt::Style { language: SummaryLanguage::Es, instructions: None, daily: false }, &lines, &[]);
    assert!(daily.system.contains("This meeting is a daily") && !daily.system.contains("Fill \"people\" in every meeting"));
    assert!(other.system.contains("Fill \"people\" in every meeting") && !other.system.contains("This meeting is a daily"));
    // The structured outputs ask for both keys in every meeting.
    for prompt in [&daily, &other] {
        let body = serde_json::to_string(&prompt.schema).unwrap();
        assert!(body.contains(r#""absent""#) && body.contains(r#""people""#) && body.contains(r#""waiting""#), "{body}");
    }
}

#[test]
fn a_person_in_a_sentence_is_the_first_name_unless_another_person_shares_it() {
    let lines = [segment(1, "v1", "a"), segment(2, "v2", "b"), segment(3, "v3", "c"), segment(4, "v4", "d"), segment(5, "you", "e")];
    let names = [("v1", "Hugo Luis Varela Santos"), ("v2", "Ana Ruiz"), ("v3", "Ana Gómez")].map(|(voice, name)| (voice.to_owned(), name.to_owned()));
    let roster = Roster::of(&Voices { names: names.into(), ..Voices::default() }, None, &lines);
    assert_eq!(roster.resolve_short("@{v1} habló con @{v2}, @{v3}, @{v4} y @{you}.", Language::Es), "Hugo habló con Ana Ruiz, Ana Gómez, Persona 4 y Tú.");
    // A link of the edited summary, the same way; and the people lists of its blocks settle to names with the voices gone.
    let link = json!({"type": "text", "text": "Hugo Luis", "marks": [{"type": "link", "attrs": {"href": "lazy-worker:voice/v1"}}]});
    assert_eq!(roster.mention_short(&link, Language::En).as_deref(), Some("Hugo"));
    let mut doc = json!({"type": "paragraph", "attrs": {"heading": 3, "people": ["@{v1}", "@{you}"], "person": "@{v2}"}, "content": []});
    roster.settle_doc(&mut doc);
    assert_eq!(doc["attrs"], json!({"heading": 3, "people": ["Hugo Luis Varela Santos", "@{you}"], "person": "Ana Ruiz"}));
}

#[test]
fn a_trial_summary_stays_beside_the_summary_until_the_person_keeps_or_drops_it() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|_| chat_reply(ANSWER));
    through_service(&f, &service);
    let id = meeting(&f, &transcript());
    assert!(f.vault.read(&id).unwrap().summary.is_none());
    let chosen = f.rig.settings.lock().unwrap().summary.clone().chosen(None, Some("trial-model".into()), None);
    let ready = |f: &Fixture| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while f.summaries.trial(&id).is_some_and(|trial| trial.state == "working") && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        f.summaries.trial(&id).unwrap()
    };
    f.summaries.try_summary(&id, chosen.clone()).unwrap();
    let trial = ready(&f);
    assert_eq!(trial.state, "ready", "{:?}", trial.code);
    assert!(trial.summary.is_some());
    assert_eq!(service.requests().last().unwrap().json()["model"], "trial-model");
    // Nothing is written, and no pass of the meeting is told.
    assert!(f.vault.read(&id).unwrap().summary.is_none());
    assert!(!f.events.lock().unwrap().iter().any(|e| matches!(e, Event::Summary { .. } | Event::State { pass: "final", .. })));
    f.summaries.drop_trial(&id);
    assert!(f.summaries.trial(&id).is_none());
    assert!(f.summaries.keep_trial(&id).is_err());
    // A trial that is kept becomes the summary of the meeting.
    f.summaries.try_summary(&id, chosen).unwrap();
    assert_eq!(ready(&f).state, "ready");
    f.summaries.keep_trial(&id).unwrap();
    assert!(f.summaries.trial(&id).is_none());
    assert!(f.vault.read(&id).unwrap().summary.is_some());
    assert!(f.events.lock().unwrap().iter().any(|e| matches!(e, Event::Summary { .. })));
}

#[test]
fn a_meeting_typed_as_a_daily_is_summarized_again_with_the_daily_prompt() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|_| chat_reply(ANSWER));
    through_service(&f, &service);
    let id = meeting(&f, &transcript());
    f.vault.update(&id, &crate::meetings::model::Change { kind: Some("daily".into()), ..Default::default() }).unwrap();
    f.summaries.regenerate(&id, f.rig.settings.lock().unwrap().summary.clone()).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    let system = service.requests()[0].json()["messages"][0]["content"].as_str().unwrap().to_owned();
    assert!(system.contains("This meeting is a daily"), "{system}");
}

#[test]
fn a_summary_of_version_one_is_read_as_it_was_and_goes_back_to_the_engine_as_one_topic() {
    let old = json!({"live": false, "title": "Antes", "decisions": [{"text": "Se lanza", "owner": null, "due": null, "sources": [1], "unsourced": false}],
        "tasks": [], "questions": [{"text": "¿Quién paga?", "sources": []}], "keyPoints": [{"text": "Hola", "sources": [2]}], "droppedSources": 0, "updatedAt": 3});
    let summary: Summary = serde_json::from_value(old).unwrap();
    assert!(!summary.is_v2() && summary.topics.is_empty() && summary.overview.is_none() && !summary.is_empty());
    assert_eq!(summary.decisions[0].sources, [1]);
    let sent: serde_json::Value = serde_json::from_str(&summary.as_model_json(&Roster::default())).unwrap();
    assert_eq!(sent["topics"].as_array().unwrap().len(), 1);
    let kinds: Vec<_> = sent["topics"][0]["points"].as_array().unwrap().iter().map(|point| point["kind"].as_str().unwrap().to_owned()).collect();
    assert_eq!(kinds, ["point", "decision", "question"]);
    // Settling a summary that has no topics fills nothing and adds no version.
    let mut same = summary.clone();
    same.settle(|_| None, &Roster::default(), Language::En);
    assert_eq!((same.version, same.decisions.len(), same.key_points.len()), (0, 1, 1));
}

#[test]
fn the_final_summary_asks_with_the_labels_of_the_names_and_proposals_and_stores_tokens() {
    let f = fixture(|_| Err("unused"));
    let answer = r#"{"title": "Plan", "overview": "Jimmy y Laura fijan el lanzamiento.",
      "topics": [{"title": "Lanzamiento", "points": [{"text": "Jimmy decide lanzar el quince; Person 3 duda.", "kind": "decision", "sources": [2]}]}],
      "tasks": [{"text": "Enviar el plan", "owner": "Jimmy", "due": null, "sources": [2]}]}"#;
    let service = Fake::start(move |_| chat_reply(answer));
    through_service(&f, &service);
    let id = meeting(&f, &[segment(1, "you", "hola a todos"), segment(2, "v1", "el lanzamiento queda para el quince"), segment(3, "v2", "yo lo reviso"), segment(4, "v3", "no sé")]);
    let mut voices = Voices::default();
    voices.names.insert("v1".into(), "Jimmy".into());
    voices.proposals.insert("v2".into(), crate::meetings::vault::Proposal { name: "Laura".into(), votes: 3, of: 4, program: "meet".into() });
    f.vault.put_voices(&id, &voices).unwrap();
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    let user = service.requests()[0].json()["messages"][1]["content"].as_str().unwrap().to_owned();
    assert!(user.contains("[2] Jimmy: el lanzamiento") && user.contains("[3] Laura: yo lo reviso") && user.contains("[4] Person 3: no sé") && user.contains("[1] You: hola"), "{user}");
    let system = service.requests()[0].json()["messages"][0]["content"].as_str().unwrap().to_owned();
    assert!(system.contains("exactly by the label"));
    let read = f.vault.read(&id).unwrap();
    let summary: Summary = serde_json::from_value(read.summary.unwrap()).unwrap();
    assert_eq!(summary.version, 2);
    assert_eq!(summary.overview.as_deref(), Some("@{v1} y @{v2} fijan el lanzamiento."));
    assert_eq!(summary.topics[0].points[0].text, "@{v1} decide lanzar el quince; @{v3} duda.");
    assert_eq!((summary.topics[0].start_ms, summary.topics[0].end_ms), (Some(10_000), Some(14_000)));
    assert_eq!((summary.tasks[0].owner.as_deref(), summary.tasks[0].owner_voice.as_deref()), (Some("Jimmy"), Some("v1")), "Jimmy speaks the cited line");
    assert_eq!((read.item.tasks[0].owner.as_deref(), read.item.tasks[0].owner_voice.as_deref()), (Some("Jimmy"), Some("v1")));
    assert!(!summary.tasks[0].text.contains("@{"), "no token reaches a task");
    assert_eq!(summary.decisions[0].text, "Jimmy decide lanzar el quince; Persona 3 duda.", "the program names people in the language of the summary");
}

#[test]
fn processing_a_meeting_again_writes_its_final_summary_and_a_meeting_that_records_is_refused() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|_| chat_reply(ANSWER));
    through_service(&f, &service);
    let id = meeting(&f, &transcript());
    f.summaries.process_again(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    assert!(f.vault.read(&id).unwrap().summary.is_some());
    f.summaries.observe(&transcribe::Event::State { meeting: "0123456789abcdef0123456789abcdef".into(), state: "loading" });
    assert_eq!(f.summaries.process_again("0123456789abcdef0123456789abcdef"), Err(STILL_RECORDING));
    assert_eq!(f.summaries.process_again("nothing"), Err(crate::meetings::NOT_FOUND));
}

fn position(events: &[Event], mut matches: impl FnMut(&Event) -> bool) -> Option<usize> {
    events.iter().position(&mut matches)
}

#[test]
fn a_summary_that_the_person_asks_for_goes_before_a_formatting_pass_that_is_due() {
    // The formatting engine is slow: lines wait for it while the person presses "Actualizar resumen".
    let f = fixture(|_| {
        thread::sleep(Duration::from_millis(300));
        Ok("[1] You: hola a todos".into())
    });
    let service = Fake::start(|_| chat_reply(r#"{"decisions": [{"text": "provisional", "sources": [1]}]}"#));
    through_service(&f, &service);
    f.rig.settings.lock().unwrap().format.engine = Choice::Test;
    f.rig.settings.lock().unwrap().live_format = true;
    f.rig.settings.lock().unwrap().live_summary_seconds = 0;
    let id = meeting(&f, &transcript());
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "loading" });
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: vec![segment(1, "you", "hola a todos")] });
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "format", state: "working", .. })));
    // New lines wait again, so a second pass is due the moment the first one ends, and the person asks meanwhile.
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: vec![segment(2, "v1", "el lanzamiento queda para enero")] });
    f.summaries.update(&id).unwrap();
    assert!(f.summaries.status(&id).queued, "the press shows at once");
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::Summary { .. })));
    let events = f.events.lock().unwrap().clone();
    let queued = position(&events, |e| matches!(e, Event::State { pass: "running", state: "queued", .. })).expect("queued is said");
    let summary = position(&events, |e| matches!(e, Event::Summary { .. })).unwrap();
    let formats: Vec<usize> = events.iter().enumerate().filter(|(_, e)| matches!(e, Event::State { pass: "format", state: "working", .. })).map(|(at, _)| at).collect();
    assert!(queued < summary);
    assert!(formats.len() < 2 || formats[1] > summary, "the second formatting pass waited for the summary: {events:?}");
    f.summaries.observe(&transcribe::Event::State { meeting: id, state: "done" });
}

#[test]
fn a_request_with_nothing_new_says_so_and_no_engine_says_why_and_never_sticks() {
    let f = fixture(|_| Err("unused"));
    // Nobody writes yet: the person has not chosen an engine.
    f.rig.settings.lock().unwrap().summary.engine = Choice::Unset;
    f.rig.settings.lock().unwrap().format.engine = Choice::Unset;
    f.rig.settings.lock().unwrap().live_format = true;
    f.rig.settings.lock().unwrap().live_summary_seconds = 0;
    let id = meeting(&f, &transcript());
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "loading" });
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "format", state: "failed", code: Some("meetingsEngineUnset"), .. })));
    let status = f.summaries.status(&id);
    assert!(!status.format, "the formatting does not stay working");
    assert_eq!(status.format_failed, Some("meetingsEngineUnset"));
    // The press fails with its reason, and it can be pressed again.
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "running", state: "failed", code: Some("meetingsEngineUnset"), .. })));
    let status = f.summaries.status(&id);
    assert!((status.running, status.queued, status.failed) == (false, false, Some("meetingsEngineUnset")));
    // The person chooses a service: the next press is served, and the one after it has nothing new to say.
    let service = Fake::start(|_| chat_reply(r#"{"decisions": [{"text": "provisional", "sources": [1]}]}"#));
    through_service(&f, &service);
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::Summary { .. })));
    assert_eq!(f.summaries.status(&id).failed, None);
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "running", state: "current", .. })));
    assert_eq!(service.requests().len(), 1);
    f.summaries.observe(&transcribe::Event::State { meeting: id, state: "incomplete" });
}

/// The worker answers a request at once when no engine is chosen, and an answer that came before "queued" would leave the views on
/// it. So as "queued" is said, the worker has not seen the request, however long that takes.
#[test]
fn a_request_is_queued_before_its_answer_however_fast_the_answer_comes() {
    let f = fixture(|_| Err("unused"));
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Unset;
        settings.format_enabled = false;
        settings.live_summary_seconds = 0;
    }
    let id = meeting(&f, &transcript());
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "loading" });
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
    let track = f.summaries.tracks.lock().unwrap().get(&id).cloned().unwrap();
    let (log, seen) = (f.events.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let early = seen.clone();
    f.summaries.set_events(Arc::new(move |event| {
        if matches!(event, Event::State { state: "queued", .. }) {
            let bound = Instant::now() + Duration::from_millis(200);
            while Instant::now() < bound {
                // The request waits for the worker, or the worker took it (`early`: with no schedule, only a request sets it).
                let state = track.state.lock().unwrap();
                early.fetch_or(state.request || state.early, std::sync::atomic::Ordering::SeqCst);
                drop(state);
                thread::sleep(Duration::from_millis(5));
            }
        }
        log.lock().unwrap().push(event);
    }));
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { state: "failed", .. })) && events.iter().any(|e| matches!(e, Event::State { state: "queued", .. })));
    assert!(!seen.load(std::sync::atomic::Ordering::SeqCst), "the worker could answer before the request was said to wait");
    let states: Vec<&str> = f.events.lock().unwrap().iter().filter_map(|e| if let Event::State { pass: "running", state, .. } = e { Some(*state) } else { None }).collect();
    assert_eq!((states.first(), states.last()), (Some(&"queued"), Some(&"failed")), "{states:?}");
    assert!(!f.summaries.status(&id).queued);
    f.summaries.observe(&transcribe::Event::State { meeting: id, state: "done" });
}

/// A Chat Completions answer that says what it used.
fn used_reply(text: &str, input: u64, output: u64) -> Reply {
    Reply(200, json!({"choices": [{"message": {"role": "assistant", "content": text}}], "usage": {"prompt_tokens": input, "completion_tokens": output}}).to_string())
}

fn format_calls(service: &Fake) -> Vec<String> {
    service.requests().into_iter().filter(|seen| seen.body.contains("NEW LINES")).map(|seen| seen.body).collect()
}

/// A service that formats every line it is given as it came, and answers a summary to anything else, with token counts.
fn formatting_service() -> Fake {
    Fake::start(|seen| {
        if !seen.body.contains("NEW LINES") {
            return used_reply(ANSWER, 5000, 600);
        }
        // The body is JSON, so the lines of the prompt are separated by the two characters of an escaped newline.
        let new = seen.body.split("NEW LINES (raw, to format):").nth(1).unwrap_or_default();
        let answer: Vec<String> = new.split("\\n").filter(|line| line.starts_with('[')).map(|line| line.replacen(": ", ": ¡", 1)).collect();
        used_reply(&answer.join("\n"), 1000, 200)
    })
}

#[test]
fn the_live_correction_waits_for_a_paragraph_or_the_half_minute_and_never_runs_on_every_line() {
    let live = Schedule { every: Duration::from_secs(30), least: Duration::from_secs(10), lines: 8, pause: Duration::from_secs(8) };
    let after = |pending, since, quiet| live.due(pending, Duration::from_secs(since), Duration::from_secs(quiet));
    assert!(!after(0, 60, 60), "nothing waits");
    assert!(!after(3, 4, 0), "a pass never comes before the least gap, as the old 4 s did");
    assert!(!after(3, 15, 2), "a few lines and a short wait");
    assert!(after(3, 30, 0), "the half minute");
    assert!(after(8, 12, 0), "a paragraph of lines");
    assert!(after(2, 12, 9), "a pause closes the paragraph");
    assert!(!after(8, 9, 20), "still under the least gap");
}

#[test]
fn with_the_live_correction_off_nothing_is_formatted_until_the_meeting_ends_and_then_in_batches() {
    let f = fixture(|_| Err("unused"));
    let service = formatting_service();
    through_service(&f, &service);
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.format = settings.summary.clone();
        settings.live_summary_seconds = 0;
        assert!(!settings.live_format, "off is the default");
    }
    // Five lines of 5000 characters: a batch takes 12000, so the end needs three calls and not five.
    let long = "palabra ".repeat(625);
    let lines: Vec<Segment> = (1..=5).map(|id| segment(id, "you", &long)).collect();
    let id = meeting(&f, &lines);
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: lines });
    thread::sleep(Duration::from_millis(400));
    assert!(format_calls(&service).is_empty(), "no pass during the meeting");
    assert!(!f.events.lock().unwrap().iter().any(|e| matches!(e, Event::State { pass: "format", .. })));
    f.summaries.observe(&at("done"));
    wait_for(&f, |events| events.iter().filter(|e| matches!(e, Event::Formatted { .. })).count() == 3);
    assert_eq!(format_calls(&service).len(), 3);
    // The summary came first and cites the real lines; the mask holds all five.
    let events = f.events.lock().unwrap().clone();
    let summary = position(&events, |e| matches!(e, Event::State { pass: "final", state: "done", .. })).unwrap();
    let first = position(&events, |e| matches!(e, Event::State { pass: "format", state: "working", .. })).unwrap();
    assert!(summary < first);
    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.formatted.len(), 5);
    assert!(read.segments.iter().all(|segment| !segment.text.contains('¡')));
}

#[test]
fn with_the_live_correction_on_the_lines_that_wait_go_together_and_the_prompt_starts_with_the_fixed_part() {
    let f = fixture(|_| Err("unused"));
    let service = formatting_service();
    through_service(&f, &service);
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.format = settings.summary.clone();
        settings.live_summary_seconds = 0;
        settings.live_format = true;
    }
    let lines: Vec<Segment> = (1..=6).map(|id| segment(id, "you", "hola a todos empezamos")).collect();
    let id = meeting(&f, &lines);
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: lines });
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::Formatted { .. })));
    let calls = format_calls(&service);
    assert_eq!(calls.len(), 1, "one pass for the six lines, not one for each");
    assert!((1..=6).all(|id| calls[0].contains(&format!("[{id}] You: hola"))));
    assert!(calls[0].find("You format a meeting transcript").unwrap() < calls[0].find("NEW LINES").unwrap());
    f.summaries.observe(&at("incomplete"));
}

#[test]
fn what_each_job_used_is_kept_in_the_meeting_by_engine_and_model() {
    let f = fixture(|_| Err("unused"));
    let service = formatting_service();
    through_service(&f, &service);
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.format = settings.summary.clone();
        settings.live_summary_seconds = 0;
    }
    let lines = transcript();
    let id = meeting(&f, &lines);
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: lines });
    f.summaries.observe(&at("done"));
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "format", state: "done", .. })));
    let usage = f.vault.read(&id).unwrap().usage;
    let line = |job: &str| usage.iter().find(|line| line.job == job).unwrap_or_else(|| panic!("{job}: {usage:?}")).clone();
    let (format, summary) = (line("format"), line("summary"));
    assert_eq!((format.calls, format.measured, format.input, format.output), (1, 1, 1000, 200));
    assert_eq!((summary.calls, summary.measured, summary.input, summary.output), (1, 1, 5000, 600));
    assert_eq!((summary.engine.as_str(), summary.model.as_str(), summary.credits), ("Kimi", "m", None), "a provider has no price list");
    // Another pass of the same job and model adds to its line.
    f.vault.add_usage(&id, vec![crate::meetings::engine::Spent::one("summary", "Kimi", "m", &Ok(crate::meetings::engine::Tokens::of(10, 5, 0)), None)]).unwrap();
    let again = f.vault.read(&id).unwrap().usage;
    assert_eq!(again.iter().find(|line| line.job == "summary").map(|line| (line.calls, line.input)), Some((2, 5010)));
}

// ---- the classification after the final summary --------------------------------------------------------------------------

fn classification(kind: &str, tags: &str) -> String {
    format!(r#"{{"type": "{kind}", "newType": null, "tags": [], "newTags": {tags}, "title": "Lanzamiento"}}"#)
}

/// The service answers the classification call with `classify` and every other call with a summary.
fn classifying(classify: &'static str) -> Fake {
    Fake::start(move |seen| chat_reply(if seen.body.contains("You classify") { classify } else { ANSWER }))
}

fn finish(f: &Fixture, id: &str, lines: Vec<Segment>) {
    let at = |state: &'static str| transcribe::Event::State { meeting: id.to_owned(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.to_owned(), segments: lines });
    f.summaries.observe(&at("done"));
    wait_for(f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "classify", state: "done" | "failed", .. })));
}

#[test]
fn after_the_final_summary_one_more_call_sets_the_type_tags_and_folder_and_counts_as_classify() {
    let f = fixture(|_| Err("unused"));
    let service = classifying(Box::leak(classification("daily", r#"[{"name": "lanzamiento", "lines": [2, 3]}, {"name": "sin-prueba", "lines": [2]}]"#).into_boxed_str()));
    through_service(&f, &service);
    let id = meeting(&f, &transcript());
    finish(&f, &id, transcript());
    let read = f.vault.read(&id).unwrap();
    assert_eq!((read.item.kind.as_deref(), read.item.tags.clone()), (Some("daily"), vec!["lanzamiento".to_string()]), "a new tag backed by one line is dropped");
    assert!(read.item.organized.is_some());
    let events = f.events.lock().unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::Classified { auto: true, organized: Some(_), .. })));
    let order: Vec<&str> = events.iter().filter_map(|e| if let Event::State { pass, state: "done", .. } = e { Some(*pass) } else { None }).collect();
    assert_eq!(order, ["final", "classify"], "the summary comes first and the classification after it");
    let jobs: Vec<(&str, u32)> = read.usage.iter().filter(|line| line.job != "format").map(|line| (line.job.as_str(), line.calls)).collect();
    assert_eq!(jobs, [("summary", 1), ("classify", 1)], "one call each, under their own names: {jobs:?}");
    // The classification used the engine of the summary, and the meeting came to it as data.
    let call = service.requests().into_iter().find(|seen| seen.body.contains("You classify")).unwrap();
    assert!(call.body.contains("EXISTING TAGS") && call.body.contains("TYPES"));
}

#[test]
fn a_classification_that_fails_or_answers_nonsense_leaves_the_summary_and_says_so() {
    let f = fixture(|_| Err("unused"));
    let service = classifying("not a classification");
    through_service(&f, &service);
    let id = meeting(&f, &transcript());
    finish(&f, &id, transcript());
    let read = f.vault.read(&id).unwrap();
    assert!(read.summary.is_some() && read.item.kind.is_none() && read.item.organized.is_none());
    assert!(f.events.lock().unwrap().iter().any(|e| matches!(e, Event::State { pass: "classify", state: "failed", code: Some(_), .. })));
    assert!(f.events.lock().unwrap().iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
}

#[test]
fn with_auto_organization_off_the_classification_waits_as_suggestions() {
    let f = fixture(|_| Err("unused"));
    let service = classifying(Box::leak(classification("retro", "[]").into_boxed_str()));
    through_service(&f, &service);
    f.rig.settings.lock().unwrap().auto_organize = false;
    let id = meeting(&f, &transcript());
    finish(&f, &id, transcript());
    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.item.kind, None);
    assert_eq!(read.item.suggested.and_then(|suggested| suggested.kind).as_deref(), Some("retro"));
    assert!(f.events.lock().unwrap().iter().any(|e| matches!(e, Event::Classified { auto: false, organized: None, suggested: Some(_), .. })));
}

#[test]
fn process_again_runs_the_classification_again_but_updating_the_summary_does_not() {
    let f = fixture(|_| Err("unused"));
    let service = classifying(Box::leak(classification("planning", "[]").into_boxed_str()));
    through_service(&f, &service);
    let id = meeting(&f, &transcript());
    let calls = |service: &Fake| service.requests().iter().filter(|seen| seen.body.contains("You classify")).count();
    f.summaries.process_again(&id).unwrap();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "classify", state: "done", .. })));
    assert_eq!(calls(&service), 1);
    assert_eq!(f.vault.read(&id).unwrap().item.kind.as_deref(), Some("planning"));
    f.summaries.update(&id).unwrap();
    wait_for(&f, |events| events.iter().filter(|e| matches!(e, Event::State { pass: "final", state: "done", .. })).count() >= 2);
    assert_eq!(calls(&service), 1, "Actualizar resumen does not classify");
}

/// A recorded hour that lost `losses`, summarized by itself as its transcript ends: its final summary, if any.
fn summary_after(losses: &[Loss]) -> Option<serde_json::Value> {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|_| chat_reply(ANSWER));
    through_service(&f, &service);
    f.rig.settings.lock().unwrap().live_summary_seconds = 0;
    let id = meeting(&f, &transcript());
    f.vault
        .edit_meta(&id, |meta| {
            meta.seconds = 3600;
            meta.losses = losses.to_vec();
            meta.final_pending = true;
        })
        .unwrap();
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
    // The end pass begins, with the losses sealed: the final summary is written from the live text.
    f.summaries.observe(&at("improving"));
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done" | "failed", .. })));
    f.summaries.observe(&at("done"));
    f.vault.read(&id).unwrap().summary
}

#[test]
fn a_few_lost_seconds_never_stop_the_final_summary_and_a_large_loss_does() {
    let loss = |start_ms, end_ms| Loss { start_ms, end_ms, reason: Reason::Capture };
    assert!(summary_after(&[loss(12_000, 14_000), loss(3_599_700, 3_600_000)]).is_some());
    assert!(summary_after(&[loss(12_000, 60_000)]).is_none(), "the person asks for the summary of a meeting that lost 48 s");
    assert!(summary_after(&[Loss { start_ms: 0, end_ms: 0, reason: Reason::Model }]).is_none(), "nobody knows how much is lost");
}

#[test]
fn a_meeting_that_ends_incomplete_still_gets_its_end_correction() {
    let f = fixture(|_| Err("unused"));
    let service = Fake::start(|seen| chat_reply(&if seen.body.contains("NEW LINES") { "[1] You: Hola a todos.".to_owned() } else { ANSWER.to_owned() }));
    through_service(&f, &service);
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.format = settings.summary.clone();
        settings.live_format = false;
        settings.live_summary_seconds = 0;
    }
    let lines = vec![segment(1, "you", "hola a todos")];
    let id = meeting(&f, &lines);
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: lines });
    f.summaries.observe(&at("incomplete"));
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::Formatted { .. })));
    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.formatted.len(), 1, "the heard text is corrected once at the end");
    assert!(read.summary.is_none(), "an incomplete meeting is still not summarized by itself");
    assert!(f.events.lock().unwrap().iter().any(|e| matches!(e, Event::State { pass: "final", state: "failed", code: Some("meetingIncomplete"), .. })));
}

/// Waits while `hold` is on, at most `WAIT_BOUND`.
fn held(hold: &std::sync::atomic::AtomicBool) {
    let started = Instant::now();
    while hold.load(std::sync::atomic::Ordering::SeqCst) && started.elapsed() < crate::test_support::WAIT_BOUND {
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_formatting_that_was_asked_before_the_end_pass_never_lands_over_its_new_words() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let f = fixture(|_| Err("unused"));
    let (hold, asked) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
    let (wait, count) = (hold.clone(), asked.clone());
    let service = Fake::start(move |seen| {
        if !seen.body.contains("NEW LINES") {
            return chat_reply(ANSWER);
        }
        if count.fetch_add(1, Ordering::SeqCst) == 0 {
            held(&wait);
        }
        let new = seen.body.split("NEW LINES (raw, to format):").nth(1).unwrap_or_default();
        let answer: Vec<String> = new.split("\\n").filter(|line| line.starts_with('[')).map(|line| line.replacen(": ", ": ¡", 1)).collect();
        chat_reply(&answer.join("\n"))
    });
    through_service(&f, &service);
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.format = settings.summary.clone();
        settings.live_summary_seconds = 0;
        settings.live_format = true;
    }
    let lines: Vec<Segment> = (1..=6).map(|id| segment(id, "you", "hola a todos empezamos")).collect();
    let id = meeting(&f, &lines);
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: lines.clone() });
    let bound = Instant::now() + crate::test_support::WAIT_BOUND;
    while asked.load(Ordering::SeqCst) == 0 && Instant::now() < bound {
        thread::sleep(Duration::from_millis(5));
    }
    // The pass starts while the live correction waits for its answer, and changes the words of line 1 and drops line 6.
    f.summaries.observe(&at("improving"));
    let mut passed = lines[..5].to_vec();
    passed[0].text = "hola a todos empezamos ya".into();
    f.summaries.observe(&transcribe::Event::Replaced { meeting: id.clone(), segments: passed });
    hold.store(false, Ordering::SeqCst);
    thread::sleep(Duration::from_millis(200));
    assert!(!f.events.lock().unwrap().iter().any(|e| matches!(e, Event::Formatted { .. })), "the answer over the live words is dropped");
    assert!(f.vault.read(&id).unwrap().formatted.is_empty());
    assert_eq!(asked.load(Ordering::SeqCst), 1, "no live pass while the end pass runs");
    // The transcription ends: the summary, then the formatting of the words that stand.
    f.summaries.observe(&at("done"));
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::Formatted { .. })));
    let formatted = f.vault.read(&id).unwrap().formatted;
    assert_eq!(formatted.iter().map(|line| line.id).collect::<Vec<_>>(), vec![1, 2, 3, 4, 5]);
    assert_eq!(formatted[0].text, "¡hola a todos empezamos ya");
}

#[test]
fn a_running_summary_asked_before_the_end_pass_is_dropped_and_the_final_one_comes_from_the_live_text_at_once() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let f = fixture(|_| Err("unused"));
    let (hold, asked) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
    let (wait, count) = (hold.clone(), asked.clone());
    let service = Fake::start(move |seen| {
        if seen.body.contains("EARLIER SUMMARY") {
            count.fetch_add(1, Ordering::SeqCst);
            held(&wait);
            return chat_reply(r#"{"decisions": [{"text": "provisional", "sources": [2]}]}"#);
        }
        chat_reply(ANSWER)
    });
    through_service(&f, &service);
    f.rig.settings.lock().unwrap().live_summary_seconds = 0;
    let id = meeting(&f, &transcript());
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
    f.summaries.update(&id).unwrap();
    let bound = Instant::now() + crate::test_support::WAIT_BOUND;
    while asked.load(Ordering::SeqCst) == 0 && Instant::now() < bound {
        thread::sleep(Duration::from_millis(5));
    }
    // The pass starts while the running summary waits for its answer. A request now waits for the final summary.
    f.summaries.observe(&at("improving"));
    f.summaries.update(&id).unwrap();
    hold.store(false, Ordering::SeqCst);
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "running", state: "current", .. })));
    // The final summary is written from the live text before the pass ends.
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    let done: Summary = serde_json::from_value(f.vault.read(&id).unwrap().summary.unwrap()).unwrap();
    assert!(!done.live && done.decisions[0].text != "provisional", "the running summary over the live ids is not written");
    assert!(!f.events.lock().unwrap().iter().any(|e| matches!(e, Event::Summary { summary, .. } if summary.live)));
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

// ---- the end pass, keeping only the summary, and a process that stopped ------------------------------------------------

fn summary_calls(service: &Fake) -> usize {
    service.requests().iter().filter(|seen| is_summary(&seen.body)).count()
}

/// The end pass of the vault: every line takes `text` (keeping its id), as `Transcription::improve` writes it.
fn pass_writes(f: &Fixture, id: &str, text: impl Fn(&Segment) -> String) -> Vec<Segment> {
    let since = f.vault.transcript_epoch(id);
    f.vault
        .replace_transcript(id, since, |current, _| {
            let segments = current.iter().map(|segment| Segment { text: text(segment), ..segment.clone() }).collect();
            Some(crate::meetings::vault::Transcript { segments, moved: BTreeMap::new() })
        })
        .unwrap()
        .unwrap()
}

#[test]
fn the_final_summary_comes_at_the_start_of_the_pass_works_while_it_waits_and_comes_again_only_when_the_pass_changed_much() {
    let f = fixture(|_| Err("unused"));
    let service = classifying(Box::leak(classification("planning", "[]").into_boxed_str()));
    through_service(&f, &service);
    f.rig.settings.lock().unwrap().live_summary_seconds = 0;
    let classified = |service: &Fake| service.requests().iter().filter(|seen| seen.body.contains("You classify")).count();
    // A pass that fixes a few words: the summary of the live text stands.
    let small = meeting(&f, &transcript());
    let at = |id: &str, state: &'static str| transcribe::Event::State { meeting: id.to_owned(), state };
    f.summaries.observe(&at(&small, "loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: small.clone(), segments: transcript() });
    f.summaries.observe(&at(&small, "improving"));
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "classify", state: "done", .. })));
    assert_eq!((summary_calls(&service), classified(&service)), (1, 1), "the summary, its title and the classification came with the live text");
    assert!(f.vault.read(&small).unwrap().item.title_suggested);
    // While the pass waits for its turn, the person may ask for the summary again.
    f.summaries.update(&small).unwrap();
    wait_for(&f, |events| events.iter().filter(|e| matches!(e, Event::State { pass: "final", state: "done", .. })).count() == 2);
    let fixed = pass_writes(&f, &small, |segment| segment.text.replace("quince", "15"));
    f.summaries.observe(&transcribe::Event::Replaced { meeting: small.clone(), segments: fixed });
    f.summaries.observe(&at(&small, "done"));
    assert!(wait_until_removed(&f, &small));
    assert_eq!(summary_calls(&service), 2, "one word in twenty changed: no summary again");
    let summary: Summary = serde_json::from_value(f.vault.read(&small).unwrap().summary.unwrap()).unwrap();
    assert_eq!(summary.decisions[0].sources, vec![2]);

    // A pass that read the meeting differently: the summary is written again from the new words, with no second classification.
    let large = meeting(&f, &transcript());
    f.summaries.observe(&at(&large, "loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: large.clone(), segments: transcript() });
    f.summaries.observe(&at(&large, "improving"));
    wait_for(&f, |events| events.iter().filter(|e| matches!(e, Event::State { pass: "classify", state: "done", .. })).count() == 2);
    let calls = summary_calls(&service);
    let rewritten = pass_writes(&f, &large, |segment| format!("{} y luego otra cosa distinta", segment.text));
    f.summaries.observe(&transcribe::Event::Replaced { meeting: large.clone(), segments: rewritten });
    f.summaries.observe(&at(&large, "done"));
    assert!(wait_until_removed(&f, &large));
    assert_eq!(summary_calls(&service), calls + 1);
    assert_eq!(classified(&service), 2, "the classification of the live text stands");
    assert!(service.requests().last().unwrap().body.contains("otra cosa distinta"), "the summary read the new words");

    // The same pass over a summary that the person edited leaves it to them.
    let edited = meeting(&f, &transcript());
    f.summaries.observe(&at(&edited, "loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: edited.clone(), segments: transcript() });
    f.summaries.observe(&at(&edited, "improving"));
    wait_for(&f, |events| events.iter().filter(|e| matches!(e, Event::State { pass: "classify", state: "done", .. })).count() == 3);
    f.vault.update(&edited, &crate::meetings::model::Change { summary_doc: Some(r#"{"type":"doc","content":[]}"#.into()), ..Default::default() }).unwrap();
    let calls = summary_calls(&service);
    let rewritten = pass_writes(&f, &edited, |segment| format!("{} y luego otra cosa distinta", segment.text));
    f.summaries.observe(&transcribe::Event::Replaced { meeting: edited.clone(), segments: rewritten });
    f.summaries.observe(&at(&edited, "done"));
    assert!(wait_until_removed(&f, &edited));
    assert_eq!(summary_calls(&service), calls);
}

#[test]
fn a_summary_of_the_live_text_that_lands_after_the_pass_cites_the_new_lines() {
    let f = fixture(|_| Err("unused"));
    let id = meeting(&f, &transcript());
    let since = f.vault.stand(&id);
    // The pass merges line 2 into line 1 while the summary of the live text waits for its engine.
    f.vault
        .replace_transcript(&id, f.vault.transcript_epoch(&id), |current, _| {
            let mut segments = vec![Segment { text: format!("{} {}", current[0].text, current[1].text), ..current[0].clone() }, current[2].clone()];
            segments.sort_by_key(|segment| segment.id);
            Some(crate::meetings::vault::Transcript { segments, moved: BTreeMap::from([(2, 1)]) })
        })
        .unwrap();
    let written = f.vault.put_summary(&id, since, &json!({"decisions": [{"text": "d", "sources": [2, 3]}]})).unwrap();
    assert_eq!(written["decisions"][0]["sources"], json!([1, 3]));
    let read = f.vault.read(&id).unwrap().summary.unwrap();
    assert_eq!(read["decisions"][0]["sources"], json!([1, 3]));
}

/// The test engine answers summaries, classifications and formatting, counts each call, and holds the call whose
/// prompt contains `held_on` until `hold` goes off.
fn holding_engine(hold: Arc<std::sync::atomic::AtomicBool>, calls: Arc<std::sync::atomic::AtomicUsize>, held_on: &'static str) -> impl Fn(&[crate::meetings::engine::Part]) -> Result<String, Code> + Send + Sync + 'static {
    move |parts| {
        calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let text: String = parts.iter().map(|part| part.text.as_str()).collect::<Vec<_>>().join("\n");
        if text.contains(held_on) {
            held(&hold);
        }
        if text.contains("NEW LINES") {
            let new = text.split("NEW LINES (raw, to format):").nth(1).unwrap_or_default();
            return Ok(new.lines().filter(|line| line.starts_with('[')).map(|line| line.replacen(": ", ": ¡", 1)).collect::<Vec<_>>().join("\n"));
        }
        if text.contains("You classify") {
            return Ok(classification("planning", "[]"));
        }
        Ok(ANSWER.into())
    }
}

/// A meeting with a summary that names voice 1 by token, and the name of that voice, as a meeting has them before it keeps
/// only its summary.
fn named_meeting(f: &Fixture, lines: &[Segment]) -> String {
    let id = meeting(f, lines);
    let voices = Voices { names: [("v1".to_owned(), "Laura".to_owned())].into(), ..Voices::default() };
    f.vault.put_voices(&id, &voices).unwrap();
    f.vault.put_summary(&id, f.vault.stand(&id), &json!({"overview": "@{v1} habla", "decisions": [{"text": "@{v1} decide", "sources": [2]}]})).unwrap();
    id
}

fn engine_fixture(hold: &Arc<std::sync::atomic::AtomicBool>, calls: &Arc<std::sync::atomic::AtomicUsize>, held_on: &'static str) -> Fixture {
    let f = fixture(holding_engine(hold.clone(), calls.clone(), held_on));
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Test;
        settings.format.engine = Choice::Test;
        settings.live_summary_seconds = 0;
        settings.live_format = false;
    }
    f
}

/// Keeps only the summary of `id` while a call is held, lets the call go, and checks that nothing came back: no line, no
/// formatted line, the summary as keeping it left it, and no call after the one in flight.
fn keep_only_while_held(f: &Fixture, id: &str, hold: &std::sync::atomic::AtomicBool, calls: &std::sync::atomic::AtomicUsize) {
    use std::sync::atomic::Ordering;
    f.vault.keep_only_summary(id).unwrap();
    let kept = f.vault.read(id).unwrap();
    assert!(kept.summary_only && kept.segments.is_empty());
    let settled = kept.summary.clone().unwrap();
    assert_eq!(settled["overview"], json!("Laura habla"), "the names went into the summary");
    let before = calls.load(Ordering::SeqCst);
    let events = f.events.lock().unwrap().len();
    hold.store(false, Ordering::SeqCst);
    // The worker (or the thread of the summary) lets the meeting go.
    assert!(wait_until_removed(f, id));
    thread::sleep(Duration::from_millis(150));
    assert_eq!(calls.load(Ordering::SeqCst), before, "no call after keeping only the summary");
    let read = f.vault.read(id).unwrap();
    assert!(read.segments.is_empty() && read.formatted.is_empty(), "no line comes back: {:?} {:?}", read.segments, read.formatted);
    assert_eq!(read.summary.unwrap(), settled, "the summary stays as keeping it left it");
    let late = f.events.lock().unwrap()[events..].to_vec();
    assert!(!late.iter().any(|e| matches!(e, Event::Summary { .. } | Event::Formatted { .. } | Event::Classified { .. })), "{late:?}");
    assert!(f.warnings.lock().unwrap().is_empty(), "the person is not told of what they asked for");
}

fn wait_calls(calls: &std::sync::atomic::AtomicUsize, at_least: usize) {
    let bound = Instant::now() + crate::test_support::WAIT_BOUND;
    while calls.load(std::sync::atomic::Ordering::SeqCst) < at_least && Instant::now() < bound {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(calls.load(std::sync::atomic::Ordering::SeqCst) >= at_least, "the call did not come");
}

fn wire_let_go(f: &Fixture) {
    let summaries = Arc::downgrade(&f.summaries);
    f.vault.set_forget(Arc::new(move |meeting| {
        if let Some(summaries) = summaries.upgrade() {
            summaries.let_go(meeting);
        }
    }));
}

#[test]
fn keeping_only_the_summary_while_the_final_summary_is_in_flight_during_the_pass_brings_nothing_back() {
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    let (hold, calls) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
    let f = engine_fixture(&hold, &calls, "You write the summary of a meeting");
    wire_let_go(&f);
    let id = named_meeting(&f, &transcript());
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
    f.summaries.observe(&at("improving"));
    wait_calls(&calls, 1);
    // The pass and the end of the transcription come after the person kept only the summary: they bring nothing.
    let (h, c) = (hold.clone(), calls.clone());
    let late = thread::spawn({
        let summaries = f.summaries.clone();
        let id = id.clone();
        move || {
            thread::sleep(Duration::from_millis(50));
            summaries.observe(&transcribe::Event::Replaced { meeting: id.clone(), segments: transcript() });
            summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
            summaries.observe(&transcribe::Event::State { meeting: id, state: "done" });
        }
    });
    keep_only_while_held(&f, &id, &h, &c);
    late.join().unwrap();
}

#[test]
fn keeping_only_the_summary_during_the_end_formatting_stops_it_and_writes_no_formatted_line() {
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    let (hold, calls) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
    let f = engine_fixture(&hold, &calls, "NEW LINES");
    wire_let_go(&f);
    // Two batches of formatting at the end: the first is held.
    let lines: Vec<Segment> = (1..=40).map(|id| segment(id, if id == 2 { "v1" } else { "you" }, &"palabra ".repeat(80))).collect();
    let id = named_meeting(&f, &lines);
    let at = |state: &'static str| transcribe::Event::State { meeting: id.clone(), state };
    f.summaries.observe(&at("loading"));
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: lines });
    f.summaries.observe(&at("done"));
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "format", state: "working", .. })));
    // The summary of the meeting is written over the settled one only by keeping it (the final summary came first here).
    // "working" is sent just before the first batch is asked, so wait for that call: summary, classification, first batch.
    wait_calls(&calls, 3);
    f.vault.put_summary(&id, f.vault.stand(&id), &json!({"overview": "@{v1} habla", "decisions": [{"text": "@{v1} decide", "sources": [2]}]})).unwrap();
    keep_only_while_held(&f, &id, &hold, &calls);
}

#[test]
fn keeping_only_the_summary_while_a_summary_asked_again_is_in_flight_sends_no_other_part_and_writes_nothing() {
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    let (hold, calls) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
    let f = engine_fixture(&hold, &calls, "You write the summary of a meeting");
    wire_let_go(&f);
    // 70 000 characters: the summary goes in parts, and the first part is held.
    let long: Vec<Segment> = (1..=70).map(|id| segment(id, "v1", &"palabra ".repeat(125))).collect();
    let id = named_meeting(&f, &long);
    f.summaries.process_again(&id).unwrap();
    wait_calls(&calls, 1);
    f.vault.keep_only_summary(&id).unwrap();
    let settled = f.vault.read(&id).unwrap().summary.unwrap();
    hold.store(false, std::sync::atomic::Ordering::SeqCst);
    let bound = Instant::now() + crate::test_support::WAIT_BOUND;
    while f.summaries.busy.lock().unwrap().contains(&id) && Instant::now() < bound {
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(Duration::from_millis(100));
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1, "no other part and no merge after keeping only the summary");
    assert_eq!(f.vault.read(&id).unwrap().summary.unwrap(), settled);
    assert!(f.warnings.lock().unwrap().is_empty());
}

#[test]
fn a_process_that_stopped_before_the_final_summary_or_the_formatting_leaves_them_to_the_next_one() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let (hold, calls) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
    let f = engine_fixture(&hold, &calls, "never");
    // Stopped during the end pass: the final summary, the classification and the formatting are to come.
    let pass = meeting(&f, &transcript());
    f.vault.edit_meta(&pass, |meta| {
        meta.transcribing = true;
        meta.improving = true;
        meta.final_pending = true;
        meta.format_pending = true;
    }).unwrap();
    // Stopped during the recording: partial evidence, so only the formatting comes by itself.
    let cut = meeting(&f, &transcript());
    f.vault.edit_meta(&cut, |meta| {
        meta.transcribing = true;
        meta.final_pending = true;
        meta.format_pending = true;
    }).unwrap();
    // Nothing while a recording or a pass of this process holds them.
    f.summaries.resume();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // The next process: the vault opens again.
    f.vault.lock();
    f.summaries.resume();
    assert_eq!(calls.load(Ordering::SeqCst), 0, "a locked vault is never opened for it");
    f.vault.unlock(false).unwrap();
    f.summaries.resume();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "classify", state: "done", .. })));
    assert!(wait_until_removed(&f, &pass) && wait_until_removed(&f, &cut));
    let (done, partial) = (f.vault.read(&pass).unwrap(), f.vault.read(&cut).unwrap());
    assert!(done.improve_failed && done.summary.is_some() && done.item.kind.as_deref() == Some("planning"));
    assert_eq!(done.formatted.len(), 3);
    assert!(partial.summary.is_none(), "partial evidence waits for the person");
    assert_eq!(partial.formatted.len(), 3, "its text is still corrected");
    assert!(f.vault.unfinished().unwrap().is_empty());
    let after = calls.load(Ordering::SeqCst);
    f.summaries.resume();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(calls.load(Ordering::SeqCst), after, "done once");
}

#[test]
fn the_share_of_words_that_a_pass_changed_counts_words_not_their_order() {
    let lines = |texts: &[&str]| texts.iter().enumerate().map(|(n, text)| segment(n as u64 + 1, "you", text)).collect::<Vec<_>>();
    let before = lines(&["hola a todos", "el plan es este"]);
    assert_eq!(changed_share(before.iter(), before.iter()), 0.0);
    assert_eq!(changed_share(before.iter(), lines(&["Hola a todos el plan", "es este"]).iter()), 0.0);
    let one = changed_share(before.iter(), lines(&["hola a todos", "el plan es ese"]).iter());
    assert!((one - 1.0 / 7.0).abs() < 1e-6, "{one}");
    assert_eq!(changed_share([].iter(), [].iter()), 0.0);
}

/// The engine of this device, counting each call and each call of a final summary apart, and holding a final summary while
/// `hold` is on.
fn counting_engine(hold: &Arc<std::sync::atomic::AtomicBool>, calls: &Arc<std::sync::atomic::AtomicUsize>, summaries: &Arc<std::sync::atomic::AtomicUsize>) -> Fixture {
    let (hold, counted, summed) = (hold.clone(), calls.clone(), summaries.clone());
    let answer = holding_engine(hold, counted, "You write the summary of a meeting");
    let f = fixture(move |parts| {
        if parts.iter().any(|part| part.text.contains("You write the summary of a meeting")) {
            summed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        answer(parts)
    });
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Test;
        settings.format.engine = Choice::Test;
        settings.live_summary_seconds = 0;
        settings.live_format = false;
    }
    f
}

fn left_undone(f: &Fixture) -> String {
    let id = meeting(f, &transcript());
    f.vault.edit_meta(&id, |meta| {
        meta.final_pending = true;
        meta.format_pending = true;
    }).unwrap();
    id
}

#[test]
fn work_left_undone_is_tried_once_per_launch_even_when_its_flags_could_not_be_cleared() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let (hold, calls, summaries) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let f = counting_engine(&hold, &calls, &summaries);
    let id = left_undone(&f);
    f.summaries.resume();
    wait_calls(&summaries, 1);
    // The vault locks under the call: the summary and the flags cannot be written, as with a full disk.
    f.vault.lock();
    hold.store(false, Ordering::SeqCst);
    assert!(wait_until_removed(&f, &id));
    f.vault.unlock(false).unwrap();
    assert_eq!(f.vault.unfinished().unwrap().len(), 1, "the flags stand");
    let before = calls.load(Ordering::SeqCst);
    for _ in 0..3 {
        f.summaries.resume();
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(calls.load(Ordering::SeqCst), before, "no paid call repeats on the minute timer");
    assert_eq!(summaries.load(Ordering::SeqCst), 1);
}

#[test]
fn work_left_undone_waits_while_a_summary_asked_again_runs_and_is_not_paid_twice() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let (hold, calls, summaries) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let f = counting_engine(&hold, &calls, &summaries);
    let id = left_undone(&f);
    f.summaries.process_again(&id).unwrap();
    wait_calls(&summaries, 1);
    f.summaries.resume();
    thread::sleep(Duration::from_millis(100));
    assert!(!f.summaries.tracks.lock().unwrap().contains_key(&id), "resume leaves a meeting that Process again holds");
    hold.store(false, Ordering::SeqCst);
    let bound = Instant::now() + crate::test_support::WAIT_BOUND;
    while f.summaries.busy.lock().unwrap().contains(&id) && Instant::now() < bound {
        thread::sleep(Duration::from_millis(5));
    }
    // Process again wrote the final summary: the next minute only formats.
    f.summaries.resume();
    assert!(wait_until_removed(&f, &id));
    assert_eq!(summaries.load(Ordering::SeqCst), 1, "one final summary");
    assert_eq!(f.vault.read(&id).unwrap().formatted.len(), 3);
    assert!(f.vault.unfinished().unwrap().is_empty());
    // And while resume holds a meeting's final summary, Process again starts nothing of its own.
    let other = left_undone(&f);
    hold.store(true, Ordering::SeqCst);
    f.summaries.resume();
    wait_calls(&summaries, 2);
    f.summaries.process_again(&other).ok();
    hold.store(false, Ordering::SeqCst);
    assert!(wait_until_removed(&f, &other));
    thread::sleep(Duration::from_millis(100));
    assert_eq!(summaries.load(Ordering::SeqCst), 2);
}

#[test]
fn a_meeting_that_ends_with_no_engine_waits_and_is_summarized_once_one_is_chosen() {
    let f = fixture(|parts| {
        let text: String = parts.iter().map(|part| part.text.as_str()).collect();
        Ok(if text.contains("You classify") { classification("planning", "[]") } else { ANSWER.into() })
    });
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Unset;
        settings.format.engine = Choice::Unset;
        settings.live_summary_seconds = 0;
        settings.live_format = false;
    }
    // As the transcription marks a recording when it starts.
    let id = f.vault.create_meeting(Meta { title: "zoom 2026-11-29 10:00".into(), title_auto: true, transcribing: true, final_pending: true, ..Meta::default() }).unwrap();
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "loading" });
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
    for segment in transcript() {
        f.vault.append_segment(&id, &segment).unwrap();
    }
    f.vault.edit_meta(&id, |meta| meta.transcribing = false).unwrap();
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "done" });
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "failed", code: Some("meetingsEngineUnset"), .. })));
    assert!(wait_until_removed(&f, &id));
    assert!(f.warnings.lock().unwrap().is_empty(), "waiting for an engine is no failure to warn about");
    assert!(f.vault.read(&id).unwrap().summary.is_none());
    assert_eq!(f.vault.unfinished().unwrap().iter().map(|(meeting, pending)| (meeting.clone(), *pending)).collect::<Vec<_>>(), vec![(id.clone(), true)]);
    // Each minute, nothing is tried while nobody writes.
    f.summaries.resume();
    assert!(!f.summaries.tracks.lock().unwrap().contains_key(&id));
    assert!(f.rig.writer.asked.lock().unwrap().is_empty());
    // The person chooses an engine: the summary is written, and the meeting no longer waits.
    f.rig.settings.lock().unwrap().summary.engine = Choice::Test;
    f.summaries.resume();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    assert!(wait_until_removed(&f, &id));
    assert!(f.vault.read(&id).unwrap().summary.is_some());
    assert!(f.vault.unfinished().unwrap().is_empty());
}

#[test]
fn while_the_device_of_the_way_out_does_not_answer_a_waiting_meeting_is_not_tried_again() {
    let f = fixture(|_| Ok("never".into()));
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Test;
        settings.output = crate::meetings::settings::Output::Device { device: "studio".into() };
    }
    let id = meeting(&f, &transcript());
    f.vault.edit_meta(&id, |meta| meta.final_pending = true).unwrap();
    f.summaries.resume();
    f.summaries.resume();
    // One look at the way out each time, and no meeting started.
    assert_eq!(
        f.rig.routes.lock().unwrap().as_slice(),
        [
            crate::meetings::settings::Output::Device { device: "studio".into() },
            crate::meetings::settings::Output::Device { device: "studio".into() },
        ]
    );
    assert!(f.summaries.tracks.lock().unwrap().is_empty());
    assert!(f.vault.unfinished().unwrap().iter().any(|(meeting, _)| *meeting == id), "it keeps its flag");
}

#[test]
fn a_waiting_meeting_on_the_persons_own_server_does_not_wait_for_the_device() {
    let f = fixture(|_| Ok("never".into()));
    let mut own = crate::providers::sample_server();
    own.id = "o-test".into();
    own.template = "ollama".into();
    f.rig.servers.lock().unwrap().push(own);
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Provider { server: "o-test".into(), model: "m".into(), suggested: false };
        settings.format.engine = Choice::Unset;
        settings.output = crate::meetings::settings::Output::Device { device: "studio".into() };
    }
    let id = meeting(&f, &transcript());
    f.vault.edit_meta(&id, |meta| meta.final_pending = true).unwrap();
    f.summaries.resume();
    // Ollama works on this device: the meeting is taken up, and the way out through the device is never asked for.
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", .. })));
    assert!(f.rig.routes.lock().unwrap().is_empty());
}

#[test]
fn a_final_summary_that_could_not_leave_through_its_device_is_written_when_the_device_answers_again() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let (hold, calls, away) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(true)));
    let (engine, offline) = (holding_engine(hold, calls, "never"), away.clone());
    let f = fixture(move |parts| if offline.load(Ordering::SeqCst) { Err(crate::meetings::engine::EXIT_OFFLINE) } else { engine(parts) });
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Test;
        settings.format.engine = Choice::Test;
        settings.live_summary_seconds = 0;
        settings.live_format = false;
    }
    let id = meeting(&f, &transcript());
    f.vault.edit_meta(&id, |meta| meta.final_pending = true).unwrap();
    f.summaries.resume();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "failed", code: Some(crate::meetings::engine::EXIT_OFFLINE), .. })));
    assert!(wait_until_removed(&f, &id));
    assert!(f.vault.unfinished().unwrap().iter().any(|(meeting, _)| *meeting == id), "it keeps its flag");
    assert!(f.vault.read(&id).unwrap().summary.is_none());
    // The device answers again: the next look writes it.
    away.store(false, Ordering::SeqCst);
    f.summaries.resume();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "classify", state: "done", .. })));
    assert!(wait_until_removed(&f, &id));
    assert!(f.vault.read(&id).unwrap().summary.is_some());
    assert!(f.vault.unfinished().unwrap().is_empty());
}

#[test]
fn a_final_summary_waits_for_claude_code_to_be_signed_in_and_says_it_once() {
    use crate::meetings::{engine::{claude::ClaudeState, SIGNED_OUT}, settings::Plan};
    let f = fixture(|_| Ok("unused".into()));
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Plan { plan: Plan::Claude, model: None };
        settings.format_enabled = false;
        settings.live_summary_seconds = 0;
    }
    let id = meeting(&f, &transcript());
    f.vault.edit_meta(&id, |meta| meta.final_pending = true).unwrap();
    let refused = |events: &[Event]| events.iter().filter(|e| matches!(e, Event::State { pass: "final", state: "failed", code: Some(SIGNED_OUT), .. })).count();
    f.summaries.resume();
    wait_for(&f, |events| refused(events) == 1);
    assert!(wait_until_removed(&f, &id));
    let waits = || f.vault.unfinished().unwrap().iter().any(|(meeting, _)| *meeting == id);
    assert!(waits(), "it keeps its flag");
    // While it is known to be signed out, nothing is tried.
    f.summaries.resume();
    assert!(f.summaries.tracks.lock().unwrap().is_empty());
    // The person signed in: the next look tries again.
    f.rig.engines.claude().pretend(ClaudeState { known: true, installed: true, signed_in: true, ..Default::default() });
    f.summaries.resume();
    wait_for(&f, |events| refused(events) == 2);
    assert!(wait_until_removed(&f, &id) && waits());
    assert!(f.warnings.lock().unwrap().is_empty(), "the banner is for the meeting that just ended");
}

/// Claude Code of the test as who writes the summaries, and `count` meetings that wait for theirs.
fn waiting_for_claude(test: &str, count: usize, program: claude::tests::Program) -> (Fixture, Arc<claude::tests::Program>, Vec<String>) {
    let (claude, program) = claude::tests::claude(test, true, program);
    let f = fixture_with(rig_with(Default::default(), claude, |_| Err("unused")));
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Plan { plan: crate::meetings::settings::Plan::Claude, model: None };
        settings.format_enabled = false;
        settings.live_summary_seconds = 0;
    }
    let meetings = (0..count)
        .map(|_| {
            let id = meeting(&f, &transcript());
            f.vault.edit_meta(&id, |meta| meta.final_pending = true).unwrap();
            id
        })
        .collect();
    (f, program, meetings)
}

fn claude_writes(answer: &str) -> String {
    serde_json::json!({"result": answer, "stop_reason": "end_turn"}).to_string()
}

#[test]
fn the_summaries_in_line_for_claude_code_let_the_vault_lock_between_two() {
    use crate::meetings::settings::Relock;
    let turns = claude::tests::Turns::default();
    let (f, program, meetings) = waiting_for_claude("in-line", 3, claude::tests::Program { answer: Mutex::new(claude_writes(ANSWER)), turns: Some(turns.clone()), ..Default::default() });
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let bound = std::time::Instant::now() + crate::test_support::WAIT_BOUND;
        while !done() {
            assert!(std::time::Instant::now() < bound, "{what}");
            thread::sleep(Duration::from_millis(5));
        }
    };
    let left = || f.vault.unfinished().unwrap().len();
    let at_work = || f.summaries.tracks.lock().unwrap().len();
    f.summaries.resume();
    f.summaries.resume();
    until("the first one starts", &|| program.calls() == 1);
    assert_eq!(at_work(), 1, "the others hold nothing");
    // The screen locks while the first one is written: the vault waits for that one alone.
    f.activity.locked.store(true, std::sync::atomic::Ordering::SeqCst);
    f.vault.tick(true, Relock::ScreenLock);
    assert!(!f.vault.is_locked() && f.vault.lock_waits());
    claude::tests::allow(&turns, 100);
    until("the first one ends", &|| at_work() == 0 && !f.vault.busy());
    assert_eq!(left(), 2);
    f.vault.tick(true, Relock::ScreenLock);
    assert!(f.vault.is_locked() && !f.vault.lock_waits());
    f.summaries.resume();
    assert_eq!(at_work(), 0, "nothing starts in a locked vault");
    // Once it opens, one look writes all the others, one after another.
    f.activity.locked.store(false, std::sync::atomic::Ordering::SeqCst);
    f.vault.unlock(false).unwrap();
    f.summaries.resume();
    until("the others follow", &|| left() == 0 && at_work() == 0);
    assert!(meetings.iter().all(|id| f.vault.read(id).unwrap().summary.is_some()));
}

#[test]
fn a_final_summary_waits_for_the_plan_of_claude_code_to_have_room_again() {
    let spent = r#"{"is_error":true,"api_error_status":429,"terminal_reason":"api_error","result":"You've hit your limit · resets 2:42am"}"#;
    let (f, program, _) = waiting_for_claude("no-room", 2, claude::tests::Program { answer: Mutex::new(spent.into()), ..Default::default() });
    f.summaries.resume();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "failed", code: Some(LIMIT), .. })));
    let idle = || f.summaries.tracks.lock().unwrap().is_empty();
    let bound = std::time::Instant::now() + crate::test_support::WAIT_BOUND;
    while !idle() && std::time::Instant::now() < bound {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!((f.vault.unfinished().unwrap().len(), program.calls()), (2, 1), "both keep their flag, and the second is not tried");
    f.summaries.resume();
    assert!(idle());
    // Another model may have room of its own.
    *program.answer.lock().unwrap() = claude_writes(ANSWER);
    f.rig.settings.lock().unwrap().summary.engine = Choice::Plan { plan: crate::meetings::settings::Plan::Claude, model: Some("haiku".into()) };
    f.summaries.resume();
    let bound = std::time::Instant::now() + crate::test_support::WAIT_BOUND;
    while !f.vault.unfinished().unwrap().is_empty() && std::time::Instant::now() < bound {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(f.vault.unfinished().unwrap().is_empty());
}

#[test]
fn turning_off_format_and_summaries_skips_automatic_calls_while_keeping_engines() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let f = fixture(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok("unused".into())
    });
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Test;
        settings.format.engine = Choice::Test;
        settings.format_enabled = false;
        settings.summaries_enabled = false;
        settings.live_format = true;
        settings.live_summary_seconds = 30;
    }
    let id = meeting(&f, &transcript());
    f.vault.edit_meta(&id, |meta| {
        meta.final_pending = true;
        meta.format_pending = true;
    }).unwrap();
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "loading" });
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "done" });
    assert!(wait_until_removed(&f, &id));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "neither formatting nor summary calls run while both toggles are off");
    assert!(f.vault.unfinished().unwrap().is_empty());
}

#[test]
fn a_waiting_meeting_on_a_hub_output_holds_while_offline_and_resumes_when_the_hub_recovers() {
    use crate::meetings::settings::Output;
    use std::sync::atomic::{AtomicBool, Ordering};

    let hub_up = Arc::new(AtomicBool::new(false));
    let up_flag = hub_up.clone();
    let f = fixture(|_| Ok(r#"{"overview":"Resumen listo.","topics":[],"tasks":[]}"#.into()));
    let providers = crate::providers::Providers::new(
        Box::new(crate::providers::MemoryKeys::default()),
        crate::providers::launches::Store::memory(),
        crate::platform::fake::system().processes,
    );
    let observed = Arc::new(Mutex::new(Vec::<Output>::new()));
    let seen = observed.clone();
    let p = providers.clone();
    f.rig.engines.set_route(Arc::new(move |output| {
        seen.lock().unwrap().push(output.clone());
        if !up_flag.load(Ordering::SeqCst) {
            return Err("hubChannelUnavailable");
        }
        let channels = Arc::new(crate::remote::hub_channels::HubChannels::with(None, Duration::from_secs(1)));
        p.open_route("hub-1", Arc::new(crate::remote::hub_channels::HubStreams(channels)))
    }));

    let hub_out = Output::Hub { hub: "hub-1".into(), via: Some("office-1".into()) };
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Test;
        settings.format.engine = Choice::Unset;
        settings.output = hub_out.clone();
    }
    let id = meeting(&f, &transcript());
    f.vault.edit_meta(&id, |meta| meta.final_pending = true).unwrap();

    // Hub unavailable: resume checks the Hub exit, never falls back to direct, and keeps `final_pending`.
    f.summaries.resume();
    assert_eq!(observed.lock().unwrap().as_slice(), std::slice::from_ref(&hub_out));
    assert!(f.summaries.tracks.lock().unwrap().is_empty());
    assert!(f.vault.unfinished().unwrap().iter().any(|(m, _)| *m == id));

    // Hub recovers: resume runs and completes the waiting summary.
    hub_up.store(true, Ordering::SeqCst);
    f.summaries.resume();
    wait_for(&f, |events| events.iter().any(|e| matches!(e, Event::State { pass: "final", state: "done", .. })));
    assert!(wait_until_removed(&f, &id));
    assert!(f.vault.read(&id).unwrap().summary.is_some());
    assert!(f.vault.unfinished().unwrap().is_empty());
}

/// A meeting that ended with only its formatting left, whose engine answers with what `failure` holds until it is empty.
/// `route_fails` says that the way out itself refuses meanwhile, as the one of a Hub does.
fn formatting_left(output: crate::meetings::settings::Output, summaries_enabled: bool, route_fails: bool, failure: &Arc<Mutex<Option<Code>>>) -> (Fixture, String, Arc<std::sync::atomic::AtomicUsize>) {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let calls = Arc::new(AtomicUsize::new(0));
    let engine = holding_engine(Arc::new(AtomicBool::new(false)), Arc::default(), "never");
    let (fails, count) = (failure.clone(), calls.clone());
    let f = fixture(move |parts| {
        if parts.iter().any(|part| part.text.contains("NEW LINES")) {
            count.fetch_add(1, Ordering::SeqCst);
        }
        fails.lock().unwrap().map_or_else(|| engine(parts), Err)
    });
    let providers = crate::providers::Providers::new(
        Box::new(crate::providers::MemoryKeys::default()),
        crate::providers::launches::Store::memory(),
        crate::platform::fake::system().processes,
    );
    let refuses = failure.clone();
    f.rig.engines.set_route(Arc::new(move |_| {
        if route_fails && refuses.lock().unwrap().is_some() {
            return Err("hubChannelUnavailable");
        }
        let channels = Arc::new(crate::remote::hub_channels::HubChannels::with(None, Duration::from_secs(1)));
        providers.open_route("place", Arc::new(crate::remote::hub_channels::HubStreams(channels)))
    }));
    {
        let mut settings = f.rig.settings.lock().unwrap();
        settings.summary.engine = Choice::Test;
        settings.format.engine = Choice::Test;
        settings.summaries_enabled = summaries_enabled;
        settings.live_summary_seconds = 0;
        settings.live_format = false;
        settings.output = output;
    }
    let id = meeting(&f, &transcript());
    f.vault.edit_meta(&id, |meta| meta.format_pending = true).unwrap();
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "loading" });
    f.summaries.observe(&transcribe::Event::Segments { meeting: id.clone(), segments: transcript() });
    f.summaries.observe(&transcribe::Event::State { meeting: id.clone(), state: "done" });
    assert!(wait_until_removed(&f, &id));
    (f, id, calls)
}

#[test]
fn a_formatting_that_could_not_leave_through_its_exit_waits_and_is_done_when_the_exit_answers_again() {
    use crate::meetings::settings::Output;
    let device = || Output::Device { device: "studio".into() };
    let hub = || Output::Hub { hub: "hub-1".into(), via: None };
    for (output, summaries_enabled, route_fails) in [(device(), true, false), (device(), false, false), (hub(), true, true), (hub(), false, true)] {
        let failure = Arc::new(Mutex::new(Some(crate::meetings::engine::EXIT_OFFLINE)));
        let (f, id, _) = formatting_left(output.clone(), summaries_enabled, route_fails, &failure);
        let waits = || f.vault.unfinished().unwrap().iter().any(|(meeting, _)| *meeting == id);
        assert!(waits(), "{output:?} {summaries_enabled}: the formatting keeps its flag");
        f.warnings.lock().unwrap().clear();
        // It is still away at the next minutes: the flag stays, and no banner repeats.
        for _ in 0..2 {
            f.summaries.resume();
            assert!(wait_until_removed(&f, &id));
            assert!(waits(), "{output:?} {summaries_enabled}");
        }
        assert!(f.warnings.lock().unwrap().is_empty());
        *failure.lock().unwrap() = None;
        f.summaries.resume();
        assert!(wait_until_removed(&f, &id));
        assert_eq!(f.vault.read(&id).unwrap().formatted.len(), 3, "{output:?} {summaries_enabled}");
        assert!(!waits(), "{output:?} {summaries_enabled}");
    }
}

#[test]
fn a_formatting_that_fails_for_another_reason_is_not_tried_again() {
    let failure = Arc::new(Mutex::new(Some("engineRefused")));
    let (f, id, calls) = formatting_left(crate::meetings::settings::Output::Device { device: "studio".into() }, false, false, &failure);
    let tried = calls.load(std::sync::atomic::Ordering::SeqCst);
    assert!(tried > 0);
    assert!(f.vault.unfinished().unwrap().is_empty());
    for _ in 0..2 {
        f.summaries.resume();
        assert!(wait_until_removed(&f, &id));
    }
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), tried);
}
