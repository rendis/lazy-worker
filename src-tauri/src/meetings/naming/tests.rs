//! Naming voices against a real vault in a folder of its own and the fake platform.

use super::*;
use crate::{meetings::vault::Meta, platform::fake};
use std::{path::PathBuf, sync::Mutex};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    _folder: Folder,
    vault: Arc<Vault>,
    naming: Arc<Naming>,
    events: Arc<Mutex<Vec<Event>>>,
}

fn fixture() -> Fixture {
    let folder = Folder(crate::test_support::fresh_path("lw-naming"));
    let system = fake::system();
    let vault = Arc::new(Vault::new(folder.0.join("meetings"), system.secrets, system.verification, system.session_activity));
    vault.unlock(false).unwrap();
    let naming = Naming::new(vault.clone());
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    naming.set_events(Arc::new(move |event| sink.lock().unwrap().push(event)));
    Fixture { _folder: folder, vault, naming, events }
}

fn segment(id: u64, start_ms: u64, voice: &str) -> Segment {
    Segment { id, start_ms, end_ms: start_ms + 3_000, speaker: Some(voice.into()), text: format!("phrase {id}"), tentative: false, model: None }
}

/// A meeting where `v1` and `v2` talk in turns, three phrases each.
fn meeting(f: &Fixture) -> String {
    let id = f.vault.create_meeting(Meta { title: "Plan".into(), ..Meta::default() }).unwrap();
    let segments: Vec<Segment> = (1..=6).map(|n| segment(n, (n - 1) * 5_000, if n % 2 == 1 { "v1" } else { "v2" })).collect();
    for segment in &segments {
        f.vault.append_segment(&id, segment).unwrap();
    }
    f.naming.heard(&transcribe::Event::Segments { meeting: id.clone(), segments });
    id
}

fn direction(which: usize, wobble: f32) -> Vec<f32> {
    let mut v = vec![0.0; 8];
    v[which] = 1.0;
    v[(which + 4) % 8] = wobble;
    v
}

#[test]
fn the_names_that_the_window_showed_become_a_proposal_for_the_voice_that_talked_then() {
    let f = fixture();
    let id = meeting(&f);
    // v1 talks at 0-3 s, 10-13 s, 20-23 s. The window showed Laura each time.
    for at in [1_000, 11_000, 21_000] {
        f.naming.sighted(&id, at, "Laura Méndez - Product", "zoom");
    }
    // v2 talks in between and the window showed another name twice only.
    f.naming.sighted(&id, 6_000, "Carlos Vega", "zoom");
    f.naming.sighted(&id, 16_000, "Carlos Vega", "zoom");
    let voices = f.vault.voices(&id).unwrap();
    assert_eq!(voices.proposals.get("v1"), Some(&Proposal { name: "Laura Méndez - Product".into(), votes: 3, of: 3, program: "zoom".into() }));
    assert!(!voices.proposals.contains_key("v2"), "two votes are not enough");
    assert!(voices.names.is_empty(), "nothing is named without a yes");
    // The live views heard the proposal, once.
    let proposals: Vec<Event> = f.events.lock().unwrap().clone();
    assert_eq!(proposals.len(), 1);
    let Event::Voices { voices, .. } = &proposals[0];
    assert_eq!(voices.proposals["v1"].name, "Laura Méndez - Product");
    // The meeting reads them too.
    assert_eq!(f.vault.read(&id).unwrap().voices.proposals["v1"].votes, 3);
}

#[test]
fn a_yes_names_the_voice_the_meeting_and_the_people_and_a_no_stops_that_name() {
    let f = fixture();
    let id = meeting(&f);
    for at in [1_000, 11_000, 21_000] {
        f.naming.sighted(&id, at, "Laura Méndez", "zoom");
    }
    f.naming.sighted(&id, 6_000, "Pedro Ruiz", "zoom");
    f.naming.sighted(&id, 16_000, "Pedro Ruiz", "zoom");
    f.naming.sighted(&id, 26_000, "Pedro Ruiz", "zoom");
    let view = f.naming.name(&id, "v1", "Laura Méndez").unwrap();
    assert_eq!(view.names["v1"], "Laura Méndez");
    assert!(!view.proposals.contains_key("v1"));
    let meeting = f.vault.read(&id).unwrap();
    assert_eq!(meeting.item.people, vec!["Laura Méndez".to_owned()]);
    assert_eq!(meeting.voices.names["v1"], "Laura Méndez");
    // v2 has three phrases and no name yet: the library says one voice waits.
    assert_eq!((meeting.item.unnamed, meeting.item.waiting), (1, true));
    // "No" to Pedro for v2: no proposal is left for it.
    let view = f.naming.reject(&id, "v2").unwrap();
    assert!(!view.proposals.contains_key("v2"));
    assert_eq!(f.vault.voices(&id).unwrap().rejected["v2"], vec!["pedro ruiz".to_owned()]);
    // A typed name does the rest.
    f.naming.name(&id, "v2", "Pedro Ruiz").unwrap();
    let meeting = f.vault.read(&id).unwrap();
    assert_eq!((meeting.item.unnamed, meeting.item.waiting), (0, false));
    assert_eq!(meeting.item.people.len(), 2);
}

#[test]
fn a_name_that_cannot_be_a_name_or_a_voice_that_does_not_exist_is_refused() {
    let f = fixture();
    let id = meeting(&f);
    assert_eq!(f.naming.name(&id, "v1", "   "), Err(BAD_NAME));
    assert_eq!(f.naming.name(&id, "v1", "Laura\nMéndez"), Err(BAD_NAME));
    assert_eq!(f.naming.name(&id, "v1", &"a".repeat(NAME_MAX + 1)), Err(BAD_NAME));
    assert_eq!(f.naming.name(&id, "v9", "Laura"), Err(crate::meetings::NOT_FOUND));
    assert_eq!(f.naming.name(&id, YOU, "Laura"), Err(crate::meetings::NOT_FOUND));
}

#[test]
fn two_voices_given_the_same_name_become_one_voice() {
    let f = fixture();
    let id = meeting(&f);
    f.naming.name(&id, "v1", "Laura Méndez").unwrap();
    let view = f.naming.name(&id, "v2", "laura mendez").unwrap();
    assert_eq!(view.names.len(), 1, "one person");
    assert_eq!(view.merged["v2"], "v1");
    let Event::Voices { voices, .. } = f.events.lock().unwrap().last().unwrap().clone();
    assert_eq!(voices.merged, view.merged);
    let meeting = f.vault.read(&id).unwrap();
    // Every phrase is the first voice's now, in the vault, which is what search, the summary and the export read.
    assert!(meeting.segments.iter().all(|segment| segment.speaker.as_deref() == Some("v1")), "{:?}", meeting.segments);
    assert_eq!(meeting.segments.len(), 6);
    // The voice that is still being heard speaks as the first, from then on.
    assert_eq!(f.naming.alias(&id, "v2"), "v1");
    assert_eq!(f.naming.alias(&id, "v1"), "v1");
    assert_eq!(f.naming.alias(&id, "v3"), "v3");
    assert_eq!((meeting.item.unnamed, meeting.item.people.len()), (0, 1));
}

#[test]
fn a_merge_after_the_end_pass_moves_only_the_speaker_of_the_lines_that_stand() {
    let f = fixture();
    let id = meeting(&f);
    f.naming.name(&id, "v1", "Laura Méndez").unwrap();
    // v2 had a name of its own (a confirmed voice) when the person says it is Laura too.
    f.naming.name(&id, "v2", "Pedro").unwrap();
    // The end pass rewrote line 2 and dropped line 6 (into line 5).
    let since = f.vault.transcript_epoch(&id);
    f.vault
        .replace_transcript(&id, since, |current, _| {
            let mut lines: Vec<Segment> = current.iter().filter(|line| line.id != 6).cloned().collect();
            lines[1].text = "phrase 2 heard again".into();
            Some(crate::meetings::vault::Transcript { segments: lines, moved: std::collections::BTreeMap::from([(6, 5)]) })
        })
        .unwrap();
    f.naming.name(&id, "v2", "laura mendez").unwrap();
    let meeting = f.vault.read(&id).unwrap();
    assert_eq!(meeting.segments.iter().map(|line| line.id).collect::<Vec<_>>(), vec![1, 2, 3, 4, 5], "a dropped line never comes back");
    assert!(meeting.segments.iter().all(|line| line.speaker.as_deref() == Some("v1")), "{:?}", meeting.segments);
    assert_eq!(meeting.segments[1].text, "phrase 2 heard again", "only the speaker changed");
}

#[test]
fn a_named_voice_is_known_in_later_meetings_and_only_a_voice_that_sounds_like_it_takes_the_name() {
    let f = fixture();
    let first = meeting(&f);
    f.vault.put_voiceprint(Some(&first), &Voiceprint { id: "v1".into(), name: None, embedding: direction(0, 0.1), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
    f.vault.put_voiceprint(Some(&first), &Voiceprint { id: "v2".into(), name: None, embedding: direction(1, 0.1), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
    f.naming.name(&first, "v1", "Laura Méndez").unwrap();
    f.naming.name(&first, "v2", "Carlos Vega").unwrap();
    assert_eq!(f.naming.known().unwrap().iter().map(|voice| voice.name.as_str()).collect::<Vec<_>>(), vec!["Carlos Vega", "Laura Méndez"]);

    // The next meeting hears a voice like Laura's and one like nobody's.
    let second = meeting(&f);
    f.naming.voices_heard(&second, &[("v1".into(), direction(0, 0.3), 9_000), ("v2".into(), direction(3, 0.0), 9_000)]);
    let voices = f.vault.voices(&second).unwrap();
    assert_eq!(voices.names.get("v1").map(String::as_str), Some("Laura Méndez"));
    assert!(voices.known.contains_key("v1"), "the view says the name came from a known voice");
    assert!(!voices.names.contains_key("v2"));
    // Too little speech does not name a voice, and a name the person gave is never replaced.
    let third = meeting(&f);
    f.naming.voices_heard(&third, &[("v1".into(), direction(0, 0.0), 2_000)]);
    assert!(f.vault.voices(&third).unwrap().names.is_empty());
    f.naming.name(&third, "v1", "Otra Persona").unwrap();
    f.naming.voices_heard(&third, &[("v1".into(), direction(0, 0.0), 9_000)]);
    assert_eq!(f.vault.voices(&third).unwrap().names["v1"], "Otra Persona");
}

/// Two people known from an earlier meeting: Laura (axis 0) and Carlos (axis 1).
fn two_known(f: &Fixture) -> String {
    let id = meeting(f);
    for (voice, axis, name) in [("v1", 0, "Laura Méndez"), ("v2", 1, "Carlos Vega")] {
        f.vault.put_voiceprint(Some(&id), &Voiceprint { id: voice.into(), embedding: direction(axis, 0.0), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
        f.naming.name(&id, voice, name).unwrap();
    }
    id
}

fn sound(voice: &str, embedding: Vec<f32>) -> (String, Vec<f32>, u64) {
    (voice.into(), embedding, 9_000)
}

#[test]
fn a_person_names_one_voice_and_an_early_guess_does_not_stay() {
    let f = fixture();
    two_known(&f);
    let id = meeting(&f);
    let names = || f.vault.voices(&id).unwrap().names;
    f.naming.voices_heard(&id, &[sound("v1", direction(0, 0.6))]);
    assert_eq!(names()["v1"], "Laura Méndez");
    // A voice that is clearly nearer to Laura takes the name, and the first loses it.
    f.naming.voices_heard(&id, &[sound("v1", direction(0, 0.6)), sound("v2", direction(0, 0.0))]);
    assert_eq!(names(), BTreeMap::from([("v2".to_owned(), "Laura Méndez".to_owned())]));
    // Two voices as near as each other: in doubt nobody takes it.
    f.naming.voices_heard(&id, &[sound("v1", direction(0, 0.1)), sound("v2", direction(0, 0.0))]);
    assert!(names().is_empty());
    assert!(f.vault.voices(&id).unwrap().known.is_empty());
    // Once the person said who Laura is, no other voice is called Laura.
    f.naming.name(&id, "v1", "Laura Méndez").unwrap();
    f.naming.voices_heard(&id, &[sound("v1", direction(0, 0.6)), sound("v2", direction(0, 0.0))]);
    assert_eq!(names(), BTreeMap::from([("v1".to_owned(), "Laura Méndez".to_owned())]));
}

#[test]
fn a_no_to_the_name_of_a_known_voice_holds_for_the_rest_of_the_meeting() {
    let f = fixture();
    two_known(&f);
    let id = meeting(&f);
    f.naming.voices_heard(&id, &[sound("v1", direction(0, 0.0))]);
    f.vault.edit_meta(&id, |meta| meta.people = vec!["Laura Méndez".into(), "Soporte".into()]).unwrap();
    let view = f.naming.reject(&id, "v1").unwrap();
    assert!(view.names.is_empty() && view.known.is_empty());
    assert_eq!(f.vault.read(&id).unwrap().item.people, ["Soporte"], "the name leaves the people of the meeting too");
    f.naming.voices_heard(&id, &[sound("v1", direction(0, 0.0))]);
    assert!(f.vault.voices(&id).unwrap().names.is_empty());
}

#[test]
fn a_name_on_the_window_that_disagrees_with_the_sound_is_offered_and_one_that_agrees_is_not() {
    let f = fixture();
    two_known(&f);
    let id = meeting(&f);
    f.naming.voices_heard(&id, &[sound("v1", direction(0, 0.0)), sound("v2", direction(1, 0.0))]);
    for at in [1_000, 11_000, 21_000] {
        f.naming.sighted(&id, at, "Olga Prado", "teams");
        f.naming.sighted(&id, at + 5_000, "Carlos Vega", "teams");
    }
    let voices = f.vault.voices(&id).unwrap();
    assert_eq!((voices.names["v1"].as_str(), voices.names["v2"].as_str()), ("Laura Méndez", "Carlos Vega"));
    assert_eq!(voices.proposals.keys().collect::<Vec<_>>(), ["v1"]);
    assert_eq!(voices.view().proposals["v1"].name, "Olga Prado");
    assert!(f.naming.wants_names(&id), "a guess still needs the window");
}

#[test]
fn a_corrected_name_takes_back_what_was_learned() {
    let f = fixture();
    let first = two_known(&f);
    // A second meeting: the person says that Carlos's voice is Laura, and then corrects it.
    let id = meeting(&f);
    f.vault.put_voiceprint(Some(&id), &Voiceprint { id: "v1".into(), embedding: direction(1, 0.2), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
    let samples = |name: &str| f.vault.voiceprints(None).unwrap().into_iter().find(|print| print.name.as_deref() == Some(name)).map(|print| print.samples.into_iter().map(|sample| sample.meeting).collect::<Vec<_>>());
    f.naming.name(&id, "v1", "Laura Méndez").unwrap();
    assert_eq!(samples("Laura Méndez").unwrap(), [first.clone(), id.clone()]);
    f.naming.name(&id, "v1", "Carlos Vega").unwrap();
    assert_eq!(samples("Laura Méndez").unwrap(), std::slice::from_ref(&first));
    assert_eq!(samples("Carlos Vega").unwrap(), [first.clone(), id.clone()]);
    // A known voice that was only ever this mistake goes, and naming again does not add a second sample.
    f.naming.name(&id, "v1", "Lara").unwrap();
    assert_eq!(samples("Lara").unwrap(), std::slice::from_ref(&id));
    f.naming.assign(&id, "v1", Target::Owner {}).unwrap();
    assert_eq!(samples("Lara"), None);
    assert_eq!(samples("Carlos Vega").unwrap(), [first]);
}

#[test]
fn a_short_voice_teaches_nothing_and_a_known_voice_keeps_its_newest_meetings() {
    let f = fixture();
    for n in 0..MAX_SAMPLES + 2 {
        let id = meeting(&f);
        let speech_ms = if n == 0 { KNOWN_AFTER_MS - 1 } else { KNOWN_AFTER_MS };
        f.vault.put_voiceprint(Some(&id), &Voiceprint { id: "v1".into(), embedding: direction(0, n as f32 / 10.0), speech_ms, ..Voiceprint::default() }).unwrap();
        f.naming.name(&id, "v1", "Laura").unwrap();
        let known = f.vault.voiceprints(None).unwrap();
        assert_eq!(known.iter().map(|print| print.samples.len()).collect::<Vec<_>>(), if n == 0 { vec![] } else { vec![n.min(MAX_SAMPLES)] });
    }
}

#[test]
fn known_voices_are_listed_by_name_renamed_and_deleted_and_nothing_of_how_they_sound_is_listed() {
    let f = fixture();
    let id = meeting(&f);
    f.vault.put_voiceprint(Some(&id), &Voiceprint { id: "v1".into(), name: None, embedding: direction(0, 0.0), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
    f.vault.put_voiceprint(Some(&id), &Voiceprint { id: "v2".into(), name: None, embedding: direction(1, 0.0), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
    f.naming.name(&id, "v1", "Laura Méndez").unwrap();
    f.naming.name(&id, "v2", "Carlos Vega").unwrap();
    let known = f.naming.known().unwrap();
    assert_eq!(known.len(), 2);
    let json = serde_json::to_string(&known).unwrap();
    assert!(!json.contains("embedding"), "{json}");
    let laura = known.iter().find(|voice| voice.name == "Laura Méndez").unwrap().id.clone();
    f.naming.rename_known(&laura, "Laura M.").unwrap();
    assert!(f.naming.known().unwrap().iter().any(|voice| voice.name == "Laura M."));
    assert_eq!(f.naming.rename_known(&laura, "  "), Err(BAD_NAME));
    f.naming.delete_known(&laura).unwrap();
    let left = f.naming.known().unwrap();
    assert_eq!(left.iter().map(|voice| voice.name.as_str()).collect::<Vec<_>>(), vec!["Carlos Vega"]);
    assert_eq!(f.naming.delete_known(&laura), Err(crate::meetings::NOT_FOUND));
    // The meeting keeps the name that the person gave it: a known voice is only for later meetings.
    assert_eq!(f.vault.voices(&id).unwrap().names["v1"], "Laura Méndez");
}

#[test]
fn the_end_of_the_meeting_keeps_the_proposals_and_counts_the_voices_that_wait() {
    let f = fixture();
    let id = meeting(&f);
    for at in [1_000, 11_000, 21_000] {
        f.naming.sighted(&id, at, "Laura Méndez", "zoom");
    }
    f.naming.heard(&transcribe::Event::State { meeting: id.clone(), state: "done" });
    let meeting = f.vault.read(&id).unwrap();
    assert_eq!(meeting.item.unnamed, 2, "both voices have three phrases and no name");
    assert!(meeting.item.waiting);
    assert_eq!(meeting.voices.proposals["v1"].name, "Laura Méndez");
    // The person confirms it later, with no live state left: the proposal does not vanish while another voice is named.
    f.naming.name(&id, "v2", "Pedro Ruiz").unwrap();
    assert_eq!(f.vault.read(&id).unwrap().voices.proposals["v1"].name, "Laura Méndez");
}

#[test]
fn only_a_voice_with_something_to_say_and_no_name_keeps_the_window_being_read() {
    let f = fixture();
    let id = meeting(&f);
    assert!(f.naming.wants_names(&id));
    f.naming.name(&id, "v1", "Laura Méndez").unwrap();
    assert!(f.naming.wants_names(&id), "v2 still has no name");
    f.naming.name(&id, "v2", "Pedro Ruiz").unwrap();
    assert!(!f.naming.wants_names(&id), "everyone who talked is named");
}

#[test]
fn similar_confirmed_names_stay_distinct_until_a_deliberate_full_name_correction() {
    let f = fixture();
    let id = meeting(&f);
    for (speaker, axis, name) in [("v1", 0, "Laura Méndez"), ("v2", 1, "Laura")] {
        f.vault.put_voiceprint(Some(&id), &Voiceprint { id: speaker.into(), name: None, embedding: direction(axis, 0.1), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
        f.naming.name(&id, speaker, name).unwrap();
    }
    let distinct = f.vault.read(&id).unwrap();
    assert_eq!(distinct.voices.names.len(), 2);
    assert_eq!(distinct.item.people.len(), 2);
    assert_eq!(f.naming.known().unwrap().len(), 2);
    assert_eq!(f.naming.alias(&id, "v2"), "v2");
    f.vault.edit_meta(&id, |meta| meta.people.push("Soporte".into())).unwrap();
    f.naming.name(&id, "v2", "Laura Pérez").unwrap();
    assert_eq!(f.vault.voices(&id).unwrap().names["v2"], "Laura Pérez");
    f.naming.name(&id, "v2", "laura mendez").unwrap();
    let merged = f.vault.read(&id).unwrap();
    assert_eq!(merged.voices.names.len(), 1);
    assert_eq!(merged.voices.names["v1"], "Laura Méndez");
    assert_eq!(merged.item.people, ["Laura Méndez", "Soporte"]);
    assert!(merged.segments.iter().all(|line| line.speaker.as_deref() == Some("v1")));
}

#[test]
fn merging_two_variants_survives_reopening_and_recognizes_either_in_a_new_meeting() {
    for during_recording in [true, false] {
        let f = fixture();
        let id = meeting(&f);
        for (voice, axis) in [("v1", 0), ("v2", 1)] {
            f.vault.put_voiceprint(Some(&id), &Voiceprint { id: voice.into(), name: None, embedding: direction(axis, 0.0), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
        }
        if !during_recording {
            f.naming.finish(&id);
        }
        f.naming.name(&id, "v1", "Laura Méndez").unwrap();
        f.naming.name(&id, "v2", "laura mendez").unwrap();
        if during_recording {
            f.naming.finish(&id);
        }
        f.vault.lock();
        f.vault.unlock(false).unwrap();
        let reopened = Naming::new(f.vault.clone());
        assert_eq!(reopened.alias(&id, "v2"), "v1");
        assert_eq!(reopened.known().unwrap().len(), 1);
        let saved = f.vault.read(&id).unwrap();
        assert!(saved.segments.iter().all(|line| line.speaker.as_deref() == Some("v1")));
        for axis in [0, 1] {
            let next = meeting(&f);
            reopened.voices_heard(&next, &[("v1".into(), direction(axis, 0.0), KNOWN_AFTER_MS)]);
            let voices = f.vault.voices(&next).unwrap();
            assert_eq!(voices.names.get("v1").map(String::as_str), Some("Laura Méndez"),
                "variant {axis}, during recording: {during_recording}");
            assert!(!voices.confirmed("v1"), "a match still needs confirmation before a merge");
        }
    }
}

#[test]
fn assigning_myself_is_local_to_the_meeting_and_does_not_enroll_a_voice() {
    let f = fixture();
    let id = meeting(&f);
    let owner = direction(3, 0.2);
    f.vault.put_owner_voice(&owner).unwrap();
    f.vault.put_voiceprint(Some(&id), &Voiceprint { id: "v1".into(), name: None, embedding: direction(1, 0.0), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
    let view = f.naming.assign(&id, "v1", Target::Owner {}).unwrap();
    assert_eq!(view.merged["v1"], YOU);
    assert!(view.names.is_empty());
    assert_eq!(f.naming.alias(&id, "v1"), YOU);
    assert!(f.naming.confirmed(&id).contains("v1"));
    assert!(f.vault.relabel_speakers(&id, |_| Some("v2".into())).unwrap().is_empty());
    f.naming.finish(&id);
    f.vault.lock();
    f.vault.unlock(false).unwrap();
    let saved = f.vault.read(&id).unwrap();
    assert_eq!(saved.item.unnamed, 1);
    assert_eq!(saved.segments.iter().filter(|line| line.speaker.as_deref() == Some(YOU)).count(), 3);
    assert_eq!(f.vault.owner_voice().unwrap(), Some(owner));
    assert!(f.naming.known().unwrap().is_empty());
    let next = meeting(&f);
    assert_eq!(f.naming.alias(&next, "v1"), "v1");
    for voice in [YOU, "v1"] {
        assert_eq!(f.naming.name(&id, voice, "Pedro"), Err(crate::meetings::NOT_FOUND));
        assert_eq!(f.naming.assign(&id, voice, Target::Owner {}), Err(crate::meetings::NOT_FOUND));
    }
    f.naming.name(&id, "v2", "Tú").unwrap();
    assert_eq!(f.naming.alias(&id, "v2"), "v2");
}

#[test]
fn a_known_identity_is_selected_by_id_and_learned_separately_from_namesakes() {
    let f = fixture();
    let id = meeting(&f);
    let first = "aaaaaaaaaaaaaaaa";
    let second = "bbbbbbbbbbbbbbbb";
    for (voice, axis) in [(first, 0), (second, 1)] {
        f.vault.put_voiceprint(None, &Voiceprint { id: voice.into(), name: Some("Laura".into()), embedding: direction(axis, 0.0), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
    }
    let choose = |voice: &str, known: &str| f.naming.assign(&id, voice, Target::Known { id: known.into() });
    assert_eq!(choose("v1", "bad id"), Err(BAD_NAME));
    assert_eq!(choose("v1", "cccccccccccccccc"), Err(crate::meetings::NOT_FOUND));
    assert!(f.vault.voices(&id).unwrap().names.is_empty());
    f.vault.put_voiceprint(Some(&id), &Voiceprint { id: "v1".into(), name: None, embedding: direction(1, 0.3), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
    let view = choose("v1", second).unwrap();
    assert_eq!(view.names["v1"], "Laura");
    assert!(view.known.is_empty());
    assert!(!serde_json::to_string(&view).unwrap().contains(second));
    let view = choose("v2", first).unwrap();
    assert!(view.merged.is_empty());
    assert_eq!(view.names.len(), 2);
    f.naming.finish(&id);
    f.vault.lock();
    f.vault.unlock(false).unwrap();
    let voices = f.vault.voices(&id).unwrap();
    assert_eq!(voices.assigned["v1"], second);
    assert_eq!(voices.assigned["v2"], first);
    assert!(voices.confirmed("v1"));
    let prints = f.vault.voiceprints(None).unwrap();
    assert_eq!(prints.len(), 2);
    assert_eq!(prints[0].embedding, direction(0, 0.0));
    assert_ne!(prints[1].embedding, direction(1, 0.0));
    choose("v2", second).unwrap();
    assert_eq!(f.naming.alias(&id, "v2"), "v1");
    assert_eq!(f.naming.known().unwrap().len(), 2);
    f.vault.lock();
    assert_eq!(choose("v1", first), Err(crate::meetings::vault::LOCKED));
}

#[test]
fn a_known_voice_deleted_before_the_end_is_not_recreated_at_finish() {
    let f = fixture();
    let meeting = meeting(&f);
    let id = random_id();
    f.vault.put_voiceprint(None, &Voiceprint { id: id.clone(), name: Some("Pedro".into()), embedding: direction(0, 0.0), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
    f.naming.assign(&meeting, "v1", Target::Known { id: id.clone() }).unwrap();
    f.vault.put_voiceprint(Some(&meeting), &Voiceprint { id: "v1".into(), name: None, embedding: direction(0, 0.1), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
    f.naming.delete_known(&id).unwrap();
    f.naming.finish(&meeting);
    assert!(f.naming.known().unwrap().is_empty());
    assert_eq!(f.vault.read(&meeting).unwrap().voices.names["v1"], "Pedro");
}

#[test]
fn a_renamed_known_voice_does_not_merge_into_a_different_visible_name() {
    let f = fixture();
    let meeting = meeting(&f);
    let id = random_id();
    f.vault.put_voiceprint(None, &Voiceprint { id: id.clone(), name: Some("Laura".into()), embedding: direction(0, 0.0), speech_ms: 9_000, ..Voiceprint::default() }).unwrap();
    let choose = |voice| f.naming.assign(&meeting, voice, Target::Known { id: id.clone() }).unwrap();
    choose("v1");
    f.naming.rename_known(&id, "Laura López").unwrap();
    let view = choose("v2");
    assert!(view.merged.is_empty());
    assert_eq!(view.names["v1"], "Laura");
    assert_eq!(view.names["v2"], "Laura López");
    f.naming.finish(&meeting);
    assert_eq!(f.naming.known().unwrap()[0].name, "Laura López");
}
