//! The checks of `poc/meetings/p3-vault` (backend B), as `cargo test` runs them, and the checks of the lock around it.
//! They use only fake platform adapters (no Keychain, no Touch ID prompt) and real files in a folder of their own.

use super::*;
use crate::meetings::{export::Language, settings::Retention};
use crate::platform::{fake, VERIFY_DENIED};
use serde_json::json;
use std::{fs, path::Path, sync::atomic::Ordering, sync::Mutex, time::Duration};

/// A folder for one test, removed when the test ends.
struct TempFolder(PathBuf);

impl TempFolder {
    fn new(name: &str) -> Self {
        let path = crate::test_support::fresh_path(&format!("lw-vault-{name}"));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    folder: TempFolder,
    secrets: Arc<fake::Secrets>,
    verification: Arc<fake::Verification>,
    activity: Arc<fake::SessionActivity>,
    vault: Vault,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let folder = TempFolder::new(name);
        let secrets = Arc::new(fake::Secrets::default());
        let verification = Arc::new(fake::Verification::default());
        let activity = Arc::new(fake::SessionActivity::default());
        let vault = Self::vault_in(&folder, &secrets, &verification, &activity);
        Self { folder, secrets, verification, activity, vault }
    }

    fn vault_in(folder: &TempFolder, secrets: &Arc<fake::Secrets>, verification: &Arc<fake::Verification>, activity: &Arc<fake::SessionActivity>) -> Vault {
        Vault::new(folder.path().join("meetings"), secrets.clone(), verification.clone(), activity.clone()).quick()
    }

    /// The same device after a restart: a new vault over the same folder and the same Keychain.
    fn restart(&mut self) {
        self.vault.lock();
        self.vault = Self::vault_in(&self.folder, &self.secrets, &self.verification, &self.activity);
    }

    fn file(&self) -> PathBuf {
        self.folder.path().join("meetings").join(container::FILE_NAME)
    }

    fn key(&self) -> Vec<u8> {
        self.secrets.get(KEY_NAME).unwrap().unwrap().to_vec()
    }

    fn open(&self) -> Id<'_> {
        self.vault.unlock(false).unwrap();
        Id(&self.vault)
    }
}

/// A short way to make meetings in a test.
struct Id<'a>(&'a Vault);

impl Id<'_> {
    fn meeting(&self, title: &str) -> String {
        self.0.create_meeting(Meta { title: title.into(), started_at: 100, ..Meta::default() }).unwrap()
    }
}

fn segment(id: u64, start_ms: u64, text: &str) -> Segment {
    Segment { id, start_ms, end_ms: start_ms + 900, speaker: None, text: text.into(), tentative: false, model: None }
}

/// The unique marker of a test: a string that no code writes anywhere but into a meeting.
fn marker(label: &str) -> String {
    let mut bytes = [0u8; 12];
    crypto::random(&mut bytes);
    format!("{label}-{}", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>())
}

/// Every file under `dir` that holds `needle` as plain bytes.
fn find_in_files(dir: &Path, needle: &[u8]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(find_in_files(&path, needle));
        } else if fs::read(&path).map(|bytes| bytes.windows(needle.len()).any(|window| window == needle)).unwrap_or(false) {
            found.push(path);
        }
    }
    found
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

// ---- the lock ----

#[test]
fn a_recording_opens_a_locked_vault_with_no_prompt_and_it_stays_locked_for_the_person() {
    let f = Fixture::new("shut");
    f.vault.unlock(true).unwrap();
    f.vault.lock();
    let asked = || f.verification.asked.load(Ordering::SeqCst);

    // The recording writes at once. Nothing asked, and every view still hears that the vault is locked.
    let recording = f.vault.recording();
    f.vault.unlock_to_record(true).unwrap();
    assert_eq!(asked(), 0);
    let id = f.vault.create_meeting(Meta::default()).unwrap();
    assert!(f.vault.shut() && f.vault.state().locked && !f.vault.is_locked());
    f.vault.tick(true, Relock::Idle10);
    assert!(f.vault.read(&id).is_ok(), "the app keeps writing while it records");

    // A refused prompt changes nothing; a proof opens it for the person, and a later recording does not close it to them.
    *f.verification.answer.lock().unwrap() = Err(VERIFY_DENIED);
    assert_eq!(f.vault.unlock(true), Err(VERIFY_DENIED));
    assert!(f.vault.shut());
    *f.verification.answer.lock().unwrap() = Ok(());
    f.vault.unlock(true).unwrap();
    assert_eq!(asked(), 2);
    assert!(!f.vault.shut() && !f.vault.state().locked);
    f.vault.unlock_to_record(true).unwrap();
    assert!(!f.vault.shut());
    drop(recording);

    // With nobody there, the vault closes as soon as the work of the recording ends.
    f.vault.lock();
    let recording = f.vault.recording();
    f.vault.unlock_to_record(true).unwrap();
    drop(recording);
    f.vault.tick(true, Relock::ScreenLock);
    assert!(f.vault.is_locked() && !f.vault.shut());
    // With Touch ID off there is nothing to prove.
    f.vault.unlock_to_record(false).unwrap();
    assert!(!f.vault.shut() && !f.vault.state().locked);
}

#[test]
fn a_locked_vault_answers_locked_and_opens_only_after_the_person_proves_themselves() {
    let f = Fixture::new("lock");
    assert_eq!(f.vault.state(), VaultState { exists: false, locked: true, recovery: false, damaged: false, biometrics: false });
    assert_eq!(f.vault.list(&Filter::default()).unwrap_err(), LOCKED);

    // The first unlock makes an empty vault, which holds nothing to protect: it asks nothing.
    *f.verification.answer.lock().unwrap() = Err(VERIFY_DENIED);
    f.vault.unlock(true).unwrap();
    assert_eq!(f.verification.asked.load(Ordering::SeqCst), 0);
    assert_eq!(f.vault.state(), VaultState { exists: true, locked: false, recovery: false, damaged: false, biometrics: false });

    // A vault that exists opens only after the person proves themselves.
    f.vault.lock();
    assert_eq!(f.vault.unlock(true), Err(VERIFY_DENIED));
    assert!(f.vault.state().locked, "a refused prompt opens nothing");
    *f.verification.answer.lock().unwrap() = Ok(());
    f.vault.unlock(true).unwrap();
    assert_eq!(f.verification.asked.load(Ordering::SeqCst), 2);
    // An open vault does not ask again.
    f.vault.unlock(true).unwrap();
    assert_eq!(f.verification.asked.load(Ordering::SeqCst), 2);

    f.vault.lock();
    assert!(f.vault.state().locked);
    assert_eq!(f.vault.read("0123456789abcdef").unwrap_err(), LOCKED);
    // With Touch ID off the vault opens without a prompt.
    f.vault.unlock(false).unwrap();
    assert_eq!(f.verification.asked.load(Ordering::SeqCst), 2);
}

#[test]
fn the_vault_locks_when_the_screen_locks_or_after_the_idle_time_but_not_during_a_recording() {
    let f = Fixture::new("tick");
    f.vault.unlock(false).unwrap();

    f.activity.idle.store(599, Ordering::SeqCst);
    f.vault.tick(true, Relock::Idle10);
    assert!(!f.vault.state().locked, "10 minutes have not passed");
    f.activity.idle.store(600, Ordering::SeqCst);
    f.vault.tick(true, Relock::ScreenLock);
    assert!(!f.vault.state().locked, "the choice 'when the screen locks' ignores idle time");
    f.vault.tick(false, Relock::Idle10);
    assert!(!f.vault.state().locked, "with Touch ID off there is nothing to ask again");

    let recording = f.vault.recording();
    f.vault.tick(true, Relock::Idle10);
    assert!(!f.vault.state().locked, "a recording keeps the vault open");
    drop(recording);
    f.vault.tick(true, Relock::Idle10);
    assert!(f.vault.state().locked);

    f.activity.idle.store(0, Ordering::SeqCst);
    f.vault.unlock(false).unwrap();
    f.activity.locked.store(true, Ordering::SeqCst);
    f.vault.tick(true, Relock::ScreenLock);
    assert!(f.vault.state().locked, "the screen lock locks the vault with either choice");
}

#[test]
fn a_vault_with_no_lock_opens_by_itself_after_a_launch() {
    let mut f = Fixture::new("by-itself");
    f.vault.open_by_itself();
    assert!(!f.vault.state().exists, "it never makes a vault");
    f.vault.unlock(false).unwrap();
    f.restart();
    assert!(f.vault.state().locked);
    f.vault.open_by_itself();
    assert!(!f.vault.state().locked);

    // Open for a recording only, and then the lock is turned off.
    f.vault.lock();
    let recording = f.vault.recording();
    f.vault.unlock_to_record(true).unwrap();
    assert!(f.vault.state().locked);
    f.vault.open_by_itself();
    assert!(!f.vault.state().locked);
    drop(recording);
}

#[test]
fn a_vault_that_cannot_open_by_itself_waits_for_the_person() {
    let mut f = Fixture::new("by-itself-fails");
    f.vault.unlock(false).unwrap();
    f.restart();
    let key = f.secrets.get(KEY_NAME).unwrap().unwrap();
    f.secrets.delete(KEY_NAME).unwrap();
    f.vault.open_by_itself();
    assert!(f.vault.state().locked);
    f.secrets.set(KEY_NAME, &key).unwrap();
    f.vault.open_by_itself();
    assert!(f.vault.state().locked, "it is not tried again at every read");
    f.vault.unlock(false).unwrap();
    f.vault.lock();
    f.vault.open_by_itself();
    assert!(!f.vault.state().locked, "once the person opened it, it opens by itself again");
}

#[test]
fn old_transcripts_go_after_the_time_the_person_chose_and_the_summary_stays() {
    let f = Fixture::new("retention");
    assert!(!f.vault.expire(Retention::Days7, 1_000_000_000), "a locked vault is never opened by it");
    let open = f.open();
    let spoken = marker("spoken");
    let day = 86_400;
    let make = |title: &str, started_at: u64, summary: bool| {
        let id = open.0.create_meeting(Meta { title: title.into(), started_at, seconds: 600, ..Meta::default() }).unwrap();
        f.vault.append_segment(&id, &segment(1, 0, &spoken)).unwrap();
        if summary {
            f.vault.put_summary(&id, f.vault.stand(&id), &json!({"text": "kept"})).unwrap();
        }
        id
    };
    let now = 100 * day;
    let old = make("old", now - 40 * day, true);
    let recent = make("recent", now - 10 * day, true);
    let unsummarized = make("unsummarized", now - 50 * day, false);

    assert!(!f.vault.expire(Retention::Always, now), "the default keeps everything");
    assert!(f.vault.expire(Retention::Days30, now));
    assert!(!f.vault.expire(Retention::Days30, now), "the others are not due");
    assert!(f.vault.read(&old).unwrap().segments.is_empty() && f.vault.read(&old).unwrap().summary.is_some());
    assert_eq!(f.vault.read(&recent).unwrap().segments.len(), 1, "ten days is inside 30");
    assert_eq!(f.vault.read(&unsummarized).unwrap().segments.len(), 1, "a meeting with no summary keeps its transcript");

    assert!(f.vault.expire(Retention::Days7, now));
    assert!(f.vault.read(&recent).unwrap().segments.is_empty());
    assert!(!f.vault.expire(Retention::Days7, now));
    let _recording = f.vault.recording();
    assert!(!f.vault.expire(Retention::Days7, now + 100 * day), "a recording runs");
}

#[test]
fn the_vault_key_is_random_and_lives_only_in_the_keychain() {
    let f = Fixture::new("keychain");
    f.open().meeting("a");
    let key = f.key();
    assert_eq!(key.len(), 32);
    let file = fs::read(f.file()).unwrap();
    assert!(!contains(&file, &key), "the key is not in the file");
}

// ---- records ----

#[test]
fn the_name_of_the_call_window_is_proposed_and_a_summary_does_not_replace_it() {
    let f = Fixture::new("window-title");
    let id = f.open().0.create_meeting(Meta { title: "teams 2026-12-07 10:00".into(), title_auto: true, ..Meta::default() }).unwrap();
    assert!(f.vault.name_from_window(&id, "Weekly sync", Language::Es).unwrap());
    assert!(!f.vault.name_from_window(&id, "Weekly sync", Language::Es).unwrap(), "the same name changes nothing");
    let item = f.vault.read(&id).unwrap().item;
    assert_eq!((item.title.as_str(), item.suggested_title.as_deref()), ("teams 2026-12-07 10:00", Some("Weekly sync")), "with no AI it waits for a yes");
    // The first summary names the meeting: with its own name, not with one of the content.
    assert!(f.vault.suggest_title(&id, "Lanzamiento de enero").unwrap());
    let item = f.vault.read(&id).unwrap().item;
    assert_eq!((item.title.as_str(), item.title_suggested, item.title_auto, item.suggested_title), ("Weekly sync", true, false, None));
    assert!(!f.vault.suggest_title(&id, "Lanzamiento de enero").unwrap(), "the meeting's own name stays");
    // The person's own title is never offered a replacement.
    let own = f.open().0.create_meeting(Meta { title: "Mine".into(), ..Meta::default() }).unwrap();
    f.vault.name_from_window(&own, "Weekly sync", Language::Es).unwrap();
    assert_eq!(f.vault.read(&own).unwrap().item.suggested_title, None);
}

#[test]
fn a_title_of_the_ai_stands_once_the_person_closes_the_meeting_or_says_yes() {
    let f = Fixture::new("title-suggested");
    let open = f.open();
    let id = open.0.create_meeting(Meta { title: "zoom 10:00".into(), title_auto: true, final_pending: true, ..Meta::default() }).unwrap();
    let seen = |title: &str| f.vault.update(&id, &Change { seen_title: Some(title.into()), ..Change::default() }).unwrap();
    let now = || { let item = f.vault.read(&id).unwrap().item; (item.title, item.title_suggested) };
    assert!(f.vault.suggest_title(&id, "Obra norte").unwrap());
    seen("Obra norte");
    assert_eq!(now(), ("Obra norte".into(), true), "its summary is still to come: a better title may follow");
    f.vault.edit_meta(&id, |meta| meta.final_pending = false).unwrap();
    assert!(f.vault.suggest_title(&id, "Entrega de la obra norte").unwrap());
    seen("Obra norte");
    assert_eq!(now(), ("Entrega de la obra norte".into(), true), "the person did not see this one");
    seen("Entrega de la obra norte");
    assert_eq!(now(), ("Entrega de la obra norte".into(), false));
    assert!(!f.vault.suggest_title(&id, "Otro").unwrap());
}

#[test]
fn a_name_that_every_call_has_never_takes_the_place_of_the_title_of_the_ai() {
    let mut f = Fixture::new("title-generic");
    let open = f.open();
    let make = |waiting: Option<&str>| open.0.create_meeting(Meta { title: "teams".into(), title_auto: true, suggested_title: waiting.map(str::to_owned), ..Meta::default() }).unwrap();
    let title = |id: &str| { let item = f.vault.read(id).unwrap().item; (item.title, item.title_suggested) };
    // The window first, and then the summary; and the other way round.
    let (first, second, older) = (make(None), make(None), make(Some("Meeting")));
    f.vault.name_from_window(&first, "Reunión", Language::Es).unwrap();
    assert!(f.vault.suggest_title(&first, "Presupuesto").unwrap());
    f.vault.suggest_title(&second, "Presupuesto").unwrap();
    f.vault.name_from_window(&second, "Reunión", Language::Es).unwrap();
    assert_eq!([title(&first), title(&second)], [("Presupuesto".to_owned(), true), ("Presupuesto".to_owned(), true)]);
    f.vault.put_summary(&older, f.vault.stand(&older), &json!({ "overview": "La obra avanza." })).unwrap();
    f.restart();
    f.vault.unlock(false).unwrap();
    assert_eq!(f.vault.read(&older).unwrap().item.title, "teams");
}

#[test]
fn a_title_that_waited_since_an_older_release_is_the_title_when_the_ai_read_the_meeting() {
    let mut f = Fixture::new("title-waited");
    let waiting = |title: &str| Meta { title: "teams".into(), title_auto: true, suggested_title: Some(title.into()), ..Meta::default() };
    let (read, unread) = { let open = f.open(); (open.0.create_meeting(waiting("Obra norte")).unwrap(), open.0.create_meeting(waiting("Obra sur")).unwrap()) };
    let stand = f.vault.stand(&read);
    f.vault.put_summary(&read, stand, &json!({ "overview": "La obra avanza." })).unwrap();
    f.restart();
    f.vault.unlock(false).unwrap();
    let item = |id: &str| f.vault.read(id).unwrap().item;
    assert_eq!((item(&read).title.as_str(), item(&read).title_suggested, item(&read).suggested_title), ("Obra norte", true, None));
    assert_eq!((item(&unread).title.as_str(), item(&unread).suggested_title.as_deref()), ("teams", Some("Obra sur")), "with no AI it still waits for a yes");
}

#[test]
fn a_call_name_that_comes_back_is_proposed_with_its_date() {
    let f = Fixture::new("window-title-date");
    let open = f.open();
    let named = |at: u64, name: &str| {
        let id = open.0.create_meeting(Meta { title: "teams".into(), title_auto: true, started_at: at, ..Meta::default() }).unwrap();
        f.vault.name_from_window(&id, name, Language::Es).unwrap();
        f.vault.read(&id).unwrap().item.suggested_title.unwrap()
    };
    let at = 1_765_000_000;
    let moment = crate::meetings::organize::short_moment(at, Language::Es);
    assert_eq!(named(at, "Planning Norte"), format!("Planning Norte · {moment}"), "a ritual, the first time it is recorded");
    assert_eq!(named(at, "Presupuesto Norte"), "Presupuesto Norte", "a name of its own has no date");
}

#[test]
fn a_meeting_round_trips_through_a_restart() {
    let mut f = Fixture::new("roundtrip");
    let id = f.open().meeting("Weekly");
    f.vault.append_segment(&id, &segment(2, 2000, "second")).unwrap();
    f.vault.append_segment(&id, &segment(1, 1000, "first")).unwrap();
    f.vault.append_segment(&id, &Segment { speaker: Some("v1".into()), ..segment(2, 2000, "second, fixed") }).unwrap();
    f.vault.put_summary(&id, f.vault.stand(&id), &json!({"items": [{"text": "decided", "sources": [1]}]})).unwrap();
    f.vault.put_notes(&id, "old notes").unwrap();
    f.vault.put_notes(&id, "new notes").unwrap();
    let picture = PictureInfo { id: 7, at_ms: 1500, mime: "image/png".into(), width: 0, height: 0 };
    f.vault.put_picture(&id, &picture, &vec![9u8; 6000]).unwrap();
    f.vault.put_voiceprint(Some(&id), &Voiceprint { id: "v1".into(), name: None, embedding: vec![0.5; 4], ..Voiceprint::default() }).unwrap();
    f.vault.put_voiceprint(None, &Voiceprint { id: "v1".into(), name: Some("Laura".into()), embedding: vec![0.25; 4], ..Voiceprint::default() }).unwrap();
    f.vault.put_folders(vec![folder_of("f1", "Clients")]).unwrap();

    f.restart();
    f.vault.unlock(false).unwrap();
    let meeting = f.vault.read(&id).unwrap();
    assert_eq!(meeting.item.title, "Weekly");
    assert_eq!(meeting.segments.iter().map(|s| (s.id, s.text.as_str())).collect::<Vec<_>>(), [(1, "first"), (2, "second, fixed")], "a later record with the same id replaces it");
    assert_eq!(meeting.segments[1].speaker.as_deref(), Some("v1"));
    assert_eq!(meeting.summary.unwrap()["items"][0]["sources"], json!([1]));
    assert_eq!(meeting.notes, "new notes");
    assert_eq!(meeting.pictures, std::slice::from_ref(&picture));
    let (info, bytes) = f.vault.picture(&id, 7).unwrap();
    assert_eq!((info, bytes.len()), (picture, 6000));
    assert_eq!(f.vault.voiceprints(Some(&id)).unwrap().len(), 1);
    assert_eq!(f.vault.voiceprints(None).unwrap()[0].name.as_deref(), Some("Laura"));
    assert_eq!(f.vault.list(&Filter::default()).unwrap().folders[0].name, "Clients");
    // The wire shape of a meeting holds no voiceprint.
    assert!(serde_json::to_string(&f.vault.read(&id).unwrap()).unwrap().find("embedding").is_none());
}

#[test]
fn voices_of_another_model_are_deleted_once_and_the_rest_of_the_library_stays() {
    let mut f = Fixture::new("old-voices");
    let id = f.open().meeting("Weekly");
    f.vault.put_glossary(&["Laura".to_owned()]).unwrap();
    f.vault.put_folders(vec![folder_of("f1", "Clients")]).unwrap();
    f.vault.put_voices(&id, &Voices { names: BTreeMap::from([("v1".to_owned(), "Laura".to_owned())]), ..Voices::default() }).unwrap();
    // As the release before wrote them: no model.
    let old = |voice: &str, name: Option<&str>| records::encode(&json!({"id": voice, "name": name, "embedding": [0.6, 0.8]}));
    f.vault.with(|unlocked| {
        unlocked.container.append(LIBRARY, records::VOICEPRINT, &old("k1", Some("Laura")))?;
        unlocked.container.append(LIBRARY, records::OWNER_VOICE, &old("you", None))?;
        unlocked.container.append(u64::from_str_radix(&id, 16).unwrap(), records::VOICEPRINT, &old("v1", None))
    }).unwrap();
    f.vault.put_voiceprint(None, &Voiceprint { id: "k2".into(), name: Some("Pedro".into()), embedding: vec![1.0, 0.0], ..Voiceprint::default() }).unwrap();
    let known = |f: &Fixture| f.vault.voiceprints(None).unwrap().into_iter().filter_map(|print| print.name).collect::<Vec<_>>();
    assert_eq!(known(&f), ["Pedro"], "an old print is never read");

    let key = f.key();
    f.restart();
    f.vault.unlock(false).unwrap();
    let rewritten = f.key();
    assert_ne!(rewritten, key, "the old numbers went with their key");
    f.vault.with(|unlocked| {
        assert_eq!(unlocked.container.read(LIBRARY, &[records::VOICEPRINT, records::OWNER_VOICE])?.len(), 1);
        Ok(())
    }).unwrap();
    assert_eq!(known(&f), ["Pedro"]);
    assert_eq!(f.vault.owner_voice().unwrap(), None);
    assert!(f.vault.voiceprints(Some(&id)).unwrap().is_empty());
    assert_eq!(f.vault.glossary().unwrap(), ["Laura"]);
    assert_eq!(f.vault.list(&Filter::default()).unwrap().folders[0].name, "Clients");
    assert_eq!(f.vault.voices(&id).unwrap().names["v1"], "Laura", "the meeting keeps its names");

    f.vault.put_owner_voice(&[0.0, 1.0]).unwrap();
    f.restart();
    f.vault.unlock(false).unwrap();
    assert_eq!(f.key(), rewritten, "only once");
    assert_eq!(f.vault.owner_voice().unwrap(), Some(vec![0.0, 1.0]));
}

/// The library as a release that mixed voices left it: without the mark that its voices are gone.
fn before_the_clearing(vault: &Vault) {
    vault.with(|unlocked| unlocked.container.rewrite_in_place(records::REPLACED, container::Replace { meeting: LIBRARY, drop: vec![records::VOICES_CLEARED], add: Vec::new() })).unwrap();
}

/// A meeting of four voices: one with a name, one joined to it, one with no name, and the person at this device.
fn mixed_meeting(vault: &Vault) -> String {
    let id = Id(vault).meeting("Garden");
    let line = |line: u64, voice: &str| Segment { speaker: Some(voice.into()), tentative: line == 3, ..segment(line, line * 1000, &format!("line {line}")) };
    for (at, voice) in [(1, "v1"), (2, "v4"), (3, "v7"), (4, "you")] {
        vault.append_segment(&id, &line(at, voice)).unwrap();
    }
    let voices = Voices { names: BTreeMap::from([("v1".to_owned(), "Olga".to_owned())]), merged: BTreeMap::from([("v4".to_owned(), "v1".to_owned())]), ..Voices::default() };
    vault.put_voices(&id, &voices).unwrap();
    vault.put_voiceprint(Some(&id), &Voiceprint { id: "v1".into(), embedding: vec![1.0, 0.0], ..Voiceprint::default() }).unwrap();
    vault.put_summary(&id, vault.stand(&id), &json!({"topics": [{"title": "Soil", "points": [{"text": "@{v4} buys it, @{v7} and @{you} help", "sources": [2]}]}]})).unwrap();
    vault.update(&id, &Change { notes: Some("my notes".into()), ..Change::default() }).unwrap();
    vault.edit_meta(&id, |meta| {
        meta.people = vec!["Olga".into(), "Bruno".into()];
        meta.unnamed = 1;
        meta.waiting = true;
    }).unwrap();
    id
}

#[test]
fn the_mixed_voices_of_the_releases_before_go_once_and_the_text_stays() {
    let mut f = Fixture::new("mixed-voices");
    f.vault.unlock(false).unwrap();
    let id = mixed_meeting(&f.vault);
    let quiet = f.vault.create_meeting(Meta { title: "No voices".into(), ..Meta::default() }).unwrap();
    f.vault.put_voiceprint(None, &Voiceprint { id: "k1".into(), name: Some("Olga".into()), embedding: vec![1.0, 0.0], ..Voiceprint::default() }).unwrap();
    f.vault.put_owner_voice(&[0.0, 1.0]).unwrap();
    f.vault.put_glossary(&["compost".to_owned()]).unwrap();
    before_the_clearing(&f.vault);
    let key = f.key();

    f.restart();
    f.vault.unlock(false).unwrap();
    assert_ne!(f.key(), key, "a copy of the old file does not open");
    let meeting = f.vault.read(&id).unwrap();
    assert_eq!(meeting.segments.iter().map(|line| (line.id, line.speaker.as_deref(), line.text.as_str(), line.tentative)).collect::<Vec<_>>(),
        [(1, None, "line 1", false), (2, None, "line 2", false), (3, None, "line 3", false), (4, Some("you"), "line 4", false)]);
    assert_eq!(meeting.summary.unwrap()["topics"][0]["points"][0]["text"], "Olga buys it, @{v7} and @{you} help");
    assert_eq!(meeting.voices.numbers, BTreeMap::from([("v7".to_owned(), 2)]), "the summary still says Person 2");
    assert!(meeting.voices.names.is_empty() && meeting.voices.merged.is_empty());
    assert_eq!((meeting.notes.as_str(), meeting.item.people, meeting.item.unnamed, meeting.item.waiting), ("my notes", vec!["Bruno".to_owned()], 0, false));
    assert!(f.vault.voiceprints(Some(&id)).unwrap().is_empty() && f.vault.voiceprints(None).unwrap().is_empty());
    assert_eq!(f.vault.owner_voice().unwrap(), Some(vec![0.0, 1.0]), "the person's own voice stays");
    assert_eq!(f.vault.glossary().unwrap(), ["compost"]);
    assert_eq!(f.vault.read(&quiet).unwrap().item.title, "No voices");

    // What is named from now on stays, also after a rewrite of the library.
    let named = mixed_meeting(&f.vault);
    for voice in ["k2", "k3"] {
        f.vault.put_voiceprint(None, &Voiceprint { id: voice.into(), name: Some(voice.into()), embedding: vec![1.0, 0.0], ..Voiceprint::default() }).unwrap();
    }
    f.vault.delete_known_voice("k2").unwrap();
    f.vault.delete_owner_voice().unwrap();
    let key = f.key();
    f.restart();
    f.vault.unlock(false).unwrap();
    assert_eq!(f.key(), key, "only once");
    assert_eq!(f.vault.voices(&named).unwrap().names["v1"], "Olga");
    assert_eq!(f.vault.read(&named).unwrap().segments[0].speaker.as_deref(), Some("v1"));
    assert_eq!(f.vault.voiceprints(None).unwrap().len(), 1);
}

#[test]
fn a_clearing_of_voices_that_fails_changes_nothing_and_is_tried_again() {
    let (_folder, secrets, vault) = flaky_vault("mixed-voices-fail");
    vault.unlock(false).unwrap();
    let id = mixed_meeting(&vault);
    before_the_clearing(&vault);
    vault.lock();
    *secrets.fail_set.lock().unwrap() = Some("vault-key-next");
    vault.unlock(false).unwrap();
    assert_eq!(vault.voices(&id).unwrap().names["v1"], "Olga");
    assert_eq!(vault.read(&id).unwrap().segments[0].speaker.as_deref(), Some("v1"));
    vault.lock();
    // The new file is in its place and the Keychain write after it fails: the next unlock opens it, whole.
    *secrets.fail_set.lock().unwrap() = Some("vault-key");
    assert!(vault.unlock(false).is_err());
    *secrets.fail_set.lock().unwrap() = None;
    vault.unlock(false).unwrap();
    let meeting = vault.read(&id).unwrap();
    assert!(meeting.voices.names.is_empty() && meeting.segments.len() == 4 && meeting.segments[0].speaker.is_none());
}

#[test]
fn the_old_versions_of_a_known_voice_do_not_pile_up() {
    let f = Fixture::new("voice-versions");
    f.open();
    let voice = |n| Voiceprint { id: "k1".into(), name: Some(format!("Laura {n}")), embedding: vec![1.0, 0.0], ..Voiceprint::default() };
    // Seed the encrypted history once. Going through put_voiceprint for setup rereads every earlier version on each write.
    f.vault.with(|unlocked| {
        for n in 0..OLD_VOICES {
            unlocked.container.append(LIBRARY, records::VOICEPRINT, &encode_voice(&voice(n)))?;
        }
        Ok(())
    }).unwrap();
    let kept = || f.vault.with(|unlocked| Ok(unlocked.container.read(LIBRARY, &[records::VOICEPRINT])?.len())).unwrap();
    f.vault.put_voiceprint(None, &voice(OLD_VOICES)).unwrap();
    assert_eq!(kept(), OLD_VOICES + 1);
    f.vault.put_voiceprint(None, &voice(OLD_VOICES + 1)).unwrap();
    assert_eq!(kept(), 1);
    assert_eq!(f.vault.voiceprints(None).unwrap()[0].name.as_deref(), Some(format!("Laura {}", OLD_VOICES + 1).as_str()));
}

fn folder_of(id: &str, name: &str) -> crate::meetings::model::Folder {
    crate::meetings::model::Folder { id: id.into(), name: name.into(), parent: None, ..Default::default() }
}

#[test]
fn the_library_lists_newest_first_and_the_filter_narrows_it() {
    let f = Fixture::new("library");
    let open = f.open();
    let (a, b, c) = (open.meeting("a"), open.meeting("b"), open.meeting("c"));
    let meta = |title: &str, started_at: u64, tags: &[&str], people: &[&str], folder: Option<&str>| Meta {
        title: title.into(),
        started_at,
        tags: tags.iter().map(|tag| tag.to_string()).collect(),
        people: people.iter().map(|person| person.to_string()).collect(),
        folder: folder.map(str::to_string),
        ..Meta::default()
    };
    f.vault.put_meta(&a, meta("a", 100, &["x"], &["Laura"], Some("f1"))).unwrap();
    f.vault.put_meta(&b, meta("b", 300, &["y", "x"], &[], None)).unwrap();
    f.vault.put_meta(&c, meta("c", 200, &[], &["Laura"], Some("f1"))).unwrap();
    let titles = |filter: Filter| f.vault.list(&filter).unwrap().meetings.into_iter().map(|item| item.title).collect::<Vec<_>>();
    assert_eq!(titles(Filter::default()), ["b", "c", "a"]);
    assert_eq!(titles(Filter { tag: Some("x".into()), ..Filter::default() }), ["b", "a"]);
    assert_eq!(titles(Filter { person: Some("Laura".into()), ..Filter::default() }), ["c", "a"]);
    assert_eq!(titles(Filter { folder: Some("f1".into()), from: Some(150), ..Filter::default() }), ["c"]);
    assert_eq!(titles(Filter { to: Some(150), ..Filter::default() }), ["a"]);
    assert_eq!(titles(Filter { folder: Some(String::new()), ..Filter::default() }), ["b"], "the inbox holds what is in no folder");
    assert_eq!(f.vault.list(&Filter::default()).unwrap().tags, ["x", "y"]);

    f.vault.update(&a, &Change { title: Some("renamed".into()), folder: Some(String::new()), tags: Some(vec!["z".into()]), notes: Some("n".into()), ..Change::default() }).unwrap();
    let meeting = f.vault.read(&a).unwrap();
    assert_eq!((meeting.item.title.as_str(), meeting.item.folder.clone(), meeting.item.tags.clone(), meeting.notes.as_str()), ("renamed", None, vec!["z".to_string()], "n"));
}

#[test]
fn retries_preserve_another_edit_to_the_same_meeting() {
    let f = Fixture::new("draft-notes");
    let id = f.open().meeting("First");
    let draft = Change { notes: Some("Draft".into()), expected_notes: Some(String::new()), ..Change::default() };
    f.vault.update(&id, &draft).unwrap();
    f.vault.update(&id, &draft).unwrap();
    f.vault.update(&id, &Change { notes: Some("Correction".into()), ..Change::default() }).unwrap();
    let stale = Change { title: Some("Old".into()), ..draft };
    assert_eq!(f.vault.update(&id, &stale), Err("meetingNotesConflict"));
    let read = f.vault.read(&id).unwrap();
    assert_eq!(read.notes, "Correction");
    assert_eq!(read.item.title, "First");
    let malformed = Change { title: Some("Bad".into()), expected_notes: Some("Any".into()), ..Change::default() };
    assert_eq!(malformed.validate(), Err("badRequest"));
    assert!(!malformed.is_live());
}

#[test]
fn favorites_stay_in_the_vault_and_survive_unrelated_changes() {
    let mut f = Fixture::new("favorites");
    let id = f.open().meeting("Private");
    let old: Meta = serde_json::from_str(r#"{"title":"Old"}"#).unwrap();
    assert!(!old.favorite);
    f.vault.update(&id, &Change { favorite: Some(true), cover: Some(false), ..Change::default() }).unwrap();
    f.vault.update(&id, &Change { title: Some("New".into()), ..Change::default() }).unwrap();
    f.restart();
    assert!(f.vault.list(&Filter::default()).is_err());
    f.vault.unlock(false).unwrap();
    let item = &f.vault.list(&Filter::default()).unwrap().meetings[0];
    assert!(item.favorite);
    assert_eq!(item.cover, Some(false));
    assert_eq!(item.title, "New");
    let unpin = Change { favorite: Some(false), title: Some("New".into()), ..Change::default() };
    assert!(!unpin.is_live());
    f.vault.update(&id, &unpin).unwrap();
    assert!(!f.vault.read(&id).unwrap().item.favorite);
}

#[test]
fn an_id_that_names_no_meeting_is_refused_and_the_library_meeting_has_none() {
    let f = Fixture::new("ids");
    f.vault.unlock(false).unwrap();
    for id in ["", "zz", "0000000000000000", "0123456789ABCDEF", "0123456789abcde", "0123456789abcdef0"] {
        assert_eq!(f.vault.read(id).unwrap_err(), crate::meetings::NOT_FOUND, "{id}");
    }
    assert_eq!(f.vault.read("0123456789abcdef").unwrap_err(), crate::meetings::NOT_FOUND);
    assert_eq!(f.vault.append_segment("0123456789abcdef", &segment(1, 0, "x")).unwrap_err(), crate::meetings::NOT_FOUND);
}

// ---- delete, keep only the summary, and the vault key ----

#[test]
fn a_deleted_meeting_cannot_be_read_and_the_vault_key_is_new() {
    let mut f = Fixture::new("delete");
    let open = f.open();
    let (gone, keep) = (open.meeting("gone"), open.meeting("keep"));
    let secret = marker("deleted-text");
    for index in 0..5 {
        f.vault.append_segment(&gone, &segment(index, index * 1000, &secret)).unwrap();
        f.vault.append_segment(&keep, &segment(index, index * 1000, "kept text")).unwrap();
    }
    let old_key = f.key();
    let old_file = fs::read(f.file()).unwrap();
    let old_bodies: Vec<Vec<u8>> = {
        let inner = f.vault.guard().unwrap();
        inner.as_ref().unwrap().container.sealed_bodies(u64::from_str_radix(&gone, 16).unwrap()).unwrap()
    };
    assert_eq!(old_bodies.len(), 6);

    f.vault.delete(&gone).unwrap();
    assert_eq!(f.vault.read(&gone).unwrap_err(), crate::meetings::NOT_FOUND);
    assert_eq!(f.vault.delete(&gone).unwrap_err(), crate::meetings::NOT_FOUND);
    assert_ne!(f.key(), old_key, "deleting a meeting gives the vault a new key");
    assert!(f.secrets.get(NEXT_NAME).unwrap().is_none(), "the next key is promoted and gone");
    let file = fs::read(f.file()).unwrap();
    assert!(file.len() < old_file.len(), "the file is compacted");
    for body in &old_bodies {
        assert!(!contains(&file, &body[..64]), "no ciphertext of the deleted meeting stays");
    }
    // The old vault key opens nothing of the new file.
    assert_eq!(Container::open(&f.folder.path().join("meetings"), SecretKey::from_slice(&old_key).unwrap(), false).err(), Some(container::WRONG_KEY));

    f.restart();
    f.vault.unlock(false).unwrap();
    assert_eq!(f.vault.read(&gone).unwrap_err(), crate::meetings::NOT_FOUND);
    assert_eq!(f.vault.read(&keep).unwrap().segments.len(), 5);
    f.vault.append_segment(&keep, &segment(9, 9000, "after")).unwrap();
    assert_eq!(f.vault.read(&keep).unwrap().segments.len(), 6);
}

#[test]
fn a_crash_between_the_destroyed_key_and_the_rewrite_is_finished_at_the_next_unlock() {
    let mut f = Fixture::new("half-delete");
    let open = f.open();
    let (gone, keep) = (open.meeting("gone"), open.meeting("keep"));
    f.vault.append_segment(&gone, &segment(1, 0, "x")).unwrap();
    {
        let mut inner = f.vault.guard().unwrap();
        inner.as_mut().unwrap().container.destroy_meeting(u64::from_str_radix(&gone, 16).unwrap()).unwrap();
    }
    f.restart();
    f.vault.unlock(false).unwrap();
    assert_eq!(f.vault.read(&gone).unwrap_err(), crate::meetings::NOT_FOUND);
    assert_eq!(f.vault.list(&Filter::default()).unwrap().meetings.len(), 1);
    assert!(!f.vault.guard().unwrap().as_ref().unwrap().container.has_garbage());
    assert_eq!(f.vault.read(&keep).unwrap().item.title, "keep");
}

#[test]
fn a_crash_after_the_rename_and_before_the_keychain_write_loses_nothing() {
    let mut f = Fixture::new("half-rotate");
    let id = f.open().meeting("kept");
    f.vault.append_segment(&id, &segment(1, 0, "x")).unwrap();
    let next = SecretKey::random();
    f.secrets.set(NEXT_NAME, next.bytes()).unwrap();
    {
        let mut inner = f.vault.guard().unwrap();
        inner.as_mut().unwrap().container.rewrite(Rewrite { key: next.copy(), recovery: None, rekey: None, supersede: &[], replace: Vec::new() }).unwrap();
    }
    assert_ne!(f.key(), next.bytes().to_vec(), "the Keychain item of the vault key is still the old one");
    f.restart();
    f.vault.unlock(false).unwrap();
    assert_eq!(f.key(), next.bytes().to_vec(), "unlock finishes the step");
    assert!(f.secrets.get(NEXT_NAME).unwrap().is_none());
    assert_eq!(f.vault.read(&id).unwrap().segments.len(), 1);
}

#[test]
fn a_rewrite_that_failed_before_the_rename_leaves_the_vault_as_it_was() {
    let mut f = Fixture::new("stale-next");
    let id = f.open().meeting("kept");
    f.secrets.set(NEXT_NAME, SecretKey::random().bytes()).unwrap();
    f.restart();
    f.vault.unlock(false).unwrap();
    assert!(f.secrets.get(NEXT_NAME).unwrap().is_none(), "a key that nothing uses is dropped");
    assert_eq!(f.vault.read(&id).unwrap().item.title, "kept");
}

#[test]
fn keeping_only_the_summary_destroys_the_transcript_the_pictures_and_the_voiceprints() {
    let mut f = Fixture::new("summary-only");
    let open = f.open();
    let (target, other) = (open.meeting("target"), open.meeting("other"));
    let secret = marker("transcript");
    for index in 0..4 {
        f.vault.append_segment(&target, &segment(index, index * 1000, &secret)).unwrap();
        f.vault.append_segment(&other, &segment(index, index * 1000, "other text")).unwrap();
    }
    f.vault.put_summary(&target, f.vault.stand(&target), &json!({"text": "the summary"})).unwrap();
    f.vault.put_notes(&target, "my notes").unwrap();
    f.vault.put_picture(&target, &PictureInfo { id: 1, at_ms: 0, mime: "image/png".into(), width: 0, height: 0 }, &[3u8; 5000]).unwrap();
    f.vault.put_voiceprint(Some(&target), &Voiceprint { id: "v".into(), name: None, embedding: vec![1.0; 8], ..Voiceprint::default() }).unwrap();
    let before: Vec<Vec<u8>> = {
        let inner = f.vault.guard().unwrap();
        inner.as_ref().unwrap().container.sealed_bodies(u64::from_str_radix(&target, 16).unwrap()).unwrap()
    };
    let old_key = f.key();

    f.vault.keep_only_summary(&target).unwrap();
    let meeting = f.vault.read(&target).unwrap();
    assert!(meeting.summary_only && meeting.segments.is_empty() && meeting.pictures.is_empty());
    assert_eq!(meeting.summary.unwrap()["text"], "the summary");
    assert_eq!(meeting.notes, "my notes");
    assert!(f.vault.voiceprints(Some(&target)).unwrap().is_empty());
    // A recording that still names voices brings no print back, nor any other record of the transcript.
    let print = Voiceprint { id: "v".into(), name: None, embedding: vec![1.0; 8], ..Voiceprint::default() };
    assert_eq!(f.vault.put_voiceprint(Some(&target), &print), Err(crate::meetings::NOT_FOUND));
    assert_eq!(f.vault.put_voices(&target, &Voices::default()), Err(crate::meetings::NOT_FOUND));
    assert_eq!(f.vault.put_picture(&target, &PictureInfo { id: 2, at_ms: 0, mime: "image/png".into(), width: 0, height: 0 }, &[3u8; 50]), Err(crate::meetings::NOT_FOUND));
    assert!(f.vault.voiceprints(Some(&target)).unwrap().is_empty());
    f.vault.put_voiceprint(None, &print).unwrap();
    assert_eq!(f.vault.picture(&target, 1).unwrap_err(), crate::meetings::NOT_FOUND);
    assert_eq!(f.vault.read(&other).unwrap().segments.len(), 4);
    assert_ne!(f.key(), old_key);
    let file = fs::read(f.file()).unwrap();
    for body in &before {
        assert!(!contains(&file, &body[..64]), "a record of the old meeting key stays in the file");
    }

    f.restart();
    f.vault.unlock(false).unwrap();
    let again = f.vault.read(&target).unwrap();
    assert!(again.summary_only && again.segments.is_empty());
    assert_eq!(f.vault.list(&Filter::default()).unwrap().meetings.iter().filter(|item| item.title == "target").count(), 1);
}

// ---- the recovery phrase ----

#[test]
fn the_recovery_phrase_opens_the_vault_when_the_keychain_item_is_gone_and_survives_a_new_key() {
    let mut f = Fixture::new("recovery");
    let open = f.open();
    let (id, other) = (open.meeting("kept"), open.meeting("other"));
    f.vault.append_segment(&id, &segment(1, 0, "kept text")).unwrap();
    let phrase = f.vault.create_recovery_phrase().unwrap();
    assert_eq!(phrase.split(' ').count(), 24);
    assert!(f.vault.state().recovery);
    // A delete gives the vault a new key. The phrase must still open the new file.
    f.vault.delete(&other).unwrap();

    f.restart();
    f.secrets.delete(KEY_NAME).unwrap();
    f.secrets.delete(RECOVERY_NAME).unwrap();
    assert_eq!(f.vault.unlock(false), Err(KEY_MISSING));
    assert_eq!(f.vault.recover("not a phrase"), Err(PHRASE_INVALID));
    let stranger = bip39::Mnemonic::from_entropy(&[1u8; 32]).unwrap().to_string();
    assert_eq!(f.vault.recover(&stranger), Err(PHRASE_INVALID), "a valid phrase of another vault opens nothing");
    assert!(f.vault.state().locked);

    f.vault.recover(&phrase).unwrap();
    assert_eq!(f.vault.read(&id).unwrap().segments[0].text, "kept text");
    assert!(f.secrets.has(KEY_NAME).unwrap() && f.secrets.has(RECOVERY_NAME).unwrap(), "the Keychain has the keys again");
    // The phrase keeps working after the next rotation.
    let third = f.vault.create_meeting(Meta::default()).unwrap();
    f.vault.delete(&third).unwrap();
    f.restart();
    f.secrets.delete(KEY_NAME).unwrap();
    f.vault.recover(&phrase).unwrap();
    assert_eq!(f.vault.read(&id).unwrap().item.title, "kept");
}

#[test]
fn a_vault_without_a_phrase_cannot_be_recovered_and_a_missing_key_is_named() {
    let mut f = Fixture::new("no-recovery");
    f.open().meeting("a");
    f.restart();
    f.secrets.delete(KEY_NAME).unwrap();
    assert_eq!(f.vault.unlock(false), Err(KEY_MISSING));
    let phrase = bip39::Mnemonic::from_entropy(&[2u8; 32]).unwrap().to_string();
    assert_eq!(f.vault.recover(&phrase), Err(NO_RECOVERY));
    assert_eq!(f.vault.create_recovery_phrase().unwrap_err(), LOCKED);
}

// ---- the container (p3, backend B) ----

fn container_in(folder: &TempFolder) -> (Container, Vec<u8>) {
    let key = SecretKey::random();
    let bytes = key.bytes().to_vec();
    (Container::create(folder.path(), key, None, false).unwrap(), bytes)
}

fn reopen(folder: &TempFolder, key: &[u8]) -> Result<Container, Code> {
    Container::open(folder.path(), SecretKey::from_slice(key).unwrap(), false)
}

#[test]
fn the_container_recovers_from_a_torn_tail_and_only_from_a_torn_tail() {
    let folder = TempFolder::new("torn");
    let (mut container, key) = container_in(&folder);
    container.create_meeting(1).unwrap();
    for index in 0..3u8 {
        container.append(1, records::SEGMENT, &[index; 20]).unwrap();
    }
    let good_len = fs::metadata(container.path()).unwrap().len();
    container.write_torn_tail(1000).unwrap();
    drop(container);
    let mut container = reopen(&folder, &key).unwrap();
    assert_eq!(container.torn_bytes, 1000);
    assert_eq!(fs::metadata(container.path()).unwrap().len(), good_len);
    assert_eq!(container.read(1, &[records::SEGMENT]).unwrap().len(), 3);
    container.append(1, records::SEGMENT, b"after").unwrap();
    drop(container);
    assert_eq!(reopen(&folder, &key).unwrap().torn_bytes, 0);

}

/// A container with meeting 1 (a key and three segments, four blocks) and meeting 2 (a key and one segment).
fn two_meetings(name: &str) -> (TempFolder, Vec<u8>, PathBuf) {
    let folder = TempFolder::new(name);
    let (mut container, key) = container_in(&folder);
    container.create_meeting(1).unwrap();
    for index in 0..3u8 {
        container.append(1, records::SEGMENT, &[index; 20]).unwrap();
    }
    container.create_meeting(2).unwrap();
    container.append(2, records::SEGMENT, b"two").unwrap();
    let path = container.path().to_path_buf();
    drop(container);
    (folder, key, path)
}

const BLOCK: usize = 4096;

#[test]
fn damage_in_the_middle_opens_what_comes_before_it_read_only_and_deletes_nothing() {
    let (folder, key, path) = two_meetings("damage");
    let mut bytes = fs::read(&path).unwrap();
    // The header of the key record of meeting 2.
    bytes[256 + 4 * BLOCK + 4 + 30] ^= 1;
    fs::write(&path, &bytes).unwrap();
    let mut container = reopen(&folder, &key).unwrap();
    assert!(container.is_damaged());
    assert_eq!(container.read(1, &[records::SEGMENT]).unwrap().len(), 3, "the records before the damage read");
    assert!(!container.has_meeting(2));
    assert_eq!(container.append(1, records::SEGMENT, b"x"), Err(container::READ_ONLY));
    assert_eq!(container.create_meeting(3), Err(container::READ_ONLY));
    assert_eq!(container.rewrite(Rewrite { key: SecretKey::random(), recovery: None, rekey: None, supersede: &[], replace: Vec::new() }), Err(container::READ_ONLY));
    drop(container);
    assert_eq!(fs::read(&path).unwrap(), bytes, "the file keeps every byte");
}

#[test]
fn a_whole_last_record_that_fails_is_damage_and_not_a_torn_write() {
    let (folder, key, path) = two_meetings("whole-last");
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - BLOCK;
    bytes[last + 4 + 30] ^= 1;
    fs::write(&path, &bytes).unwrap();
    let container = reopen(&folder, &key).unwrap();
    assert!(container.is_damaged() && container.torn_bytes == 0);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_length_that_disagrees_with_the_authenticated_header_is_damage() {
    let (folder, key, path) = two_meetings("length");
    let mut bytes = fs::read(&path).unwrap();
    // Shorten the length prefix of the last record by one block: it would have cut the file silently.
    let last = bytes.len() - BLOCK;
    bytes[last..last + 4].copy_from_slice(&((BLOCK * 2 - 4) as u32).to_le_bytes());
    bytes.extend(vec![0u8; BLOCK]);
    fs::write(&path, &bytes).unwrap();
    let container = reopen(&folder, &key).unwrap();
    assert!(container.is_damaged());
    assert_eq!(fs::read(&path).unwrap().len(), bytes.len());
}

#[test]
fn a_length_that_no_writer_makes_is_damage_and_never_cuts_the_rest_of_the_file() {
    let (folder, key, path) = two_meetings("odd-length");
    let mut bytes = fs::read(&path).unwrap();
    // A flipped bit in the length of a middle record: not a multiple of a block.
    bytes[256 + BLOCK..256 + BLOCK + 4].copy_from_slice(&((10 * BLOCK + 3) as u32).to_le_bytes());
    fs::write(&path, &bytes).unwrap();
    let mut container = reopen(&folder, &key).unwrap();
    assert!(container.is_damaged() && container.torn_bytes == 0);
    assert_eq!(container.append(1, records::SEGMENT, b"x"), Err(container::READ_ONLY));
    drop(container);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_rewrite_drops_old_versions_of_replaced_records_and_keeps_the_newest() {
    let folder = TempFolder::new("supersede");
    let (mut container, key) = container_in(&folder);
    container.create_meeting(1).unwrap();
    for version in 0..5u8 {
        container.append(1, records::NOTES, &[version; 30]).unwrap();
        container.append(1, records::SEGMENT, &[version; 30]).unwrap();
    }
    assert_eq!(container.superseded_bytes(records::REPLACED), 4 * BLOCK as u64);
    let newest_before = container.newest(&[records::NOTES, records::SEGMENT]);
    container.rewrite(Rewrite { key: SecretKey::random(), recovery: None, rekey: None, supersede: records::REPLACED, replace: Vec::new() }).unwrap();
    assert_eq!(container.superseded_bytes(records::REPLACED), 0);
    let notes = container.read(1, &[records::NOTES]).unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].2.as_slice(), &[4u8; 30]);
    assert_eq!(container.read(1, &[records::SEGMENT]).unwrap().len(), 5, "segments are not replaced");
    assert_eq!(container.newest(&[records::NOTES, records::SEGMENT]), newest_before, "the search index sees no change");
    let _ = key;
}

#[test]
fn a_tail_of_zeros_after_a_power_loss_is_cut_like_a_torn_tail() {
    let folder = TempFolder::new("zeroed");
    let (mut container, key) = container_in(&folder);
    container.create_meeting(1).unwrap();
    container.append(1, records::SEGMENT, &[7u8; 20]).unwrap();
    let good_len = fs::metadata(container.path()).unwrap().len();
    drop(container);
    let path = folder.path().join(container::FILE_NAME);
    let mut bytes = fs::read(&path).unwrap();
    bytes.extend(vec![0u8; 5000]);
    fs::write(&path, &bytes).unwrap();
    let container = reopen(&folder, &key).unwrap();
    assert_eq!(container.torn_bytes, 5000);
    assert_eq!(fs::metadata(container.path()).unwrap().len(), good_len);
    assert_eq!(container.read(1, &[records::SEGMENT]).unwrap().len(), 1);
}

#[test]
fn every_record_is_a_whole_number_of_blocks_so_kinds_and_sizes_do_not_show() {
    let folder = TempFolder::new("padding");
    let (mut container, key) = container_in(&folder);
    let length = |container: &Container| fs::metadata(container.path()).unwrap().len();
    let start = length(&container);
    container.create_meeting(1).unwrap();
    let after_key = length(&container);
    container.append(1, records::SEGMENT, b"x").unwrap();
    let after_text = length(&container);
    container.append(1, records::SEGMENT, &[1u8; 3000]).unwrap();
    let after_long = length(&container);
    container.append(1, records::PICTURE, &[1u8; 200_000]).unwrap();
    assert_eq!(after_key - start, 4096, "a key record");
    assert_eq!(after_text - after_key, 4096, "a short text");
    assert_eq!(after_long - after_text, 4096, "a text of 3000 bytes");
    assert_eq!((length(&container) - after_long) % 4096, 0);
    assert_eq!(container.append(1, records::PICTURE, &vec![0u8; container::MAX_RECORD + 1]), Err(container::TOO_LARGE));
    assert_eq!(reopen(&folder, &key).unwrap().read(1, &[records::PICTURE]).unwrap()[0].2.len(), 200_000);
}

#[test]
fn a_wrong_key_or_a_file_that_is_not_a_vault_opens_nothing_and_changes_nothing() {
    let folder = TempFolder::new("wrong-key");
    let (mut container, key) = container_in(&folder);
    container.create_meeting(1).unwrap();
    drop(container);
    let before = fs::read(folder.path().join(container::FILE_NAME)).unwrap();
    assert_eq!(Container::open(folder.path(), SecretKey::random(), false).err(), Some(container::WRONG_KEY));
    assert_eq!(fs::read(folder.path().join(container::FILE_NAME)).unwrap(), before, "a wrong key never cuts the file");
    assert!(reopen(&folder, &key).is_ok());
    fs::write(folder.path().join(container::FILE_NAME), vec![7u8; 600]).unwrap();
    assert_eq!(reopen(&folder, &key).err(), Some(container::FAILED));
}

// ---- the hard rules ----

#[test]
fn nothing_of_a_meeting_reaches_the_disk_in_plain() {
    let mut f = Fixture::new("leak");
    let open = f.open();
    let text = marker("spoken");
    let note = marker("noted");
    let picture = marker("shown");
    let id = open.meeting(&marker("title"));
    let _recording = f.vault.recording();
    for index in 0..6 {
        f.vault.append_segment(&id, &segment(index, index * 1000, &text)).unwrap();
    }
    f.vault.put_notes(&id, &note).unwrap();
    f.vault.put_picture(&id, &PictureInfo { id: 1, at_ms: 0, mime: "image/png".into(), width: 0, height: 0 }, picture.as_bytes()).unwrap();
    f.vault.put_summary(&id, f.vault.stand(&id), &json!({"text": text})).unwrap();
    f.vault.delete(&open.meeting("other")).unwrap();
    f.vault.keep_only_summary(&id).unwrap();
    let started = std::time::SystemTime::now() - Duration::from_secs(120);

    // Positive control: the search finds a marker that is written in plain.
    let control = marker("control");
    fs::write(f.folder.path().join("control.txt"), &control).unwrap();
    assert_eq!(find_in_files(f.folder.path(), control.as_bytes()).len(), 1);

    for needle in [&text, &note, &picture] {
        let found: Vec<_> = find_in_files(f.folder.path(), needle.as_bytes()).into_iter().filter(|path| !path.ends_with("control.txt")).collect();
        assert!(found.is_empty(), "plain marker on disk: {found:?}");
    }
    // The vault wrote one file, and its half-made copy is gone.
    let files: Vec<_> = fs::read_dir(f.folder.path().join("meetings")).unwrap().flatten().map(|entry| entry.file_name()).collect();
    assert_eq!(files, [std::ffi::OsString::from(container::FILE_NAME)]);
    // Nothing the vault wrote reached the system's temporary folder either (files of the last two minutes).
    for entry in fs::read_dir(crate::test_support::temp_root()).unwrap().flatten() {
        let recent = entry.metadata().ok().filter(|meta| meta.is_file() && meta.len() < 50_000_000 && meta.modified().is_ok_and(|time| time >= started));
        if let (Some(_), Ok(bytes)) = (recent, fs::read(entry.path())) {
            for needle in [&text, &note, &picture] {
                assert!(!contains(&bytes, needle.as_bytes()), "plain marker in {:?}", entry.path());
            }
        }
    }
    f.restart();
}

#[test]
fn core_dumps_are_off_and_keys_are_locked_in_memory() {
    harden();
    if platform::disable_core_dumps().is_ok() {
        assert_eq!(platform::core_dump_limit(), (0, 0));
    }
    let before = crypto::lock_counts();
    let keys: Vec<_> = (0..64).map(|_| SecretKey::random()).collect();
    let after = crypto::lock_counts();
    assert!(after.0 >= before.0 + 64, "every key is locked");
    assert_eq!(after.1, 0, "the system refused no lock");
    drop(keys);
}

// ---- a kill during a meeting loses seconds only ----

const KILL_TEST: &str = "meetings::vault::tests::kill_child";

/// The child of `a_kill_during_a_meeting_loses_only_the_last_seconds`. It appends a record every 100 ms, prints
/// `ack <n>` after each one is durable, and runs until the parent kills it. Run alone, it does nothing.
#[test]
#[ignore = "started by a_kill_during_a_meeting_loses_only_the_last_seconds"]
fn kill_child() {
    use std::io::{BufRead, Write};
    let Ok(dir) = std::env::var("LW_VAULT_KILL_DIR") else {
        return;
    };
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).unwrap();
    let key: Vec<u8> = (0..32).map(|index| u8::from_str_radix(&line.trim()[index * 2..index * 2 + 2], 16).unwrap()).collect();
    let mut container = Container::create(Path::new(&dir), SecretKey::from_slice(&key).unwrap(), None, false).unwrap();
    container.create_meeting(1).unwrap();
    let mut out = std::io::stdout();
    for count in 0..400u64 {
        container.append(1, records::SEGMENT, &records::encode(&segment(count, count * 100, "kill test"))).unwrap();
        writeln!(out, "ack {count}").unwrap();
        out.flush().unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_kill_during_a_meeting_loses_only_the_last_seconds() {
    use std::io::{BufRead, Write};
    let folder = TempFolder::new("kill");
    let key = SecretKey::random();
    let hex: String = key.bytes().iter().map(|byte| format!("{byte:02x}")).collect();
    let mut child = crate::spawn::command(std::env::current_exe().unwrap())
        .args(["--exact", KILL_TEST, "--ignored", "--nocapture", "--test-threads=1"])
        .env("LW_VAULT_KILL_DIR", folder.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{hex}").unwrap();
    let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let mut acked = 0u64;
    // Wait for 20 acknowledged records (about 2 s of the meeting), then kill the process in the middle of the next.
    while acked < 20 {
        let line = lines.next().expect("the child ended early").unwrap();
        if let Some(count) = line.strip_prefix("ack ") {
            acked = count.parse::<u64>().unwrap() + 1;
        }
    }
    child.kill().unwrap();
    child.wait().unwrap();
    // The acks that were already in the pipe count too.
    for line in lines.map_while(Result::ok) {
        if let Some(count) = line.strip_prefix("ack ") {
            acked = count.parse::<u64>().unwrap() + 1;
        }
    }

    let container = Container::open(folder.path(), SecretKey::from_slice(key.bytes()).unwrap(), false).unwrap();
    let records = container.read(1, &[records::SEGMENT]).unwrap();
    // Every acknowledged record survived. At most one more was in flight.
    assert!(records.len() as u64 >= acked && records.len() as u64 <= acked + 1, "acknowledged {acked}, survived {}", records.len());
    let last = records.last().map(|(_, _, data)| records::decode::<Segment>(data).unwrap().start_ms).unwrap();
    assert!(last >= (acked - 1) * 100, "the last record is at {last} ms");
}

// ---- the library of S6: edits, tasks, folders ----

#[test]
fn the_summary_that_the_person_edits_is_kept_and_the_models_next_summary_leaves_it() {
    let mut f = Fixture::new("edits");
    let id = f.open().meeting("m");
    let summary = |text: &str| json!({"live": false, "decisions": [{"text": "model decision", "sources": [1]}], "tasks": [{"text": text, "owner": "Pedro", "sources": [1], "unsourced": false}]});
    f.vault.put_summary(&id, f.vault.stand(&id), &summary("Review prices")).unwrap();
    // Until the person edits the items, they are the model's, and they follow its next summary.
    assert_eq!(f.vault.read(&id).unwrap().item.tasks.iter().map(|task| task.text.as_str()).collect::<Vec<_>>(), ["Review prices"]);
    f.vault.put_summary(&id, f.vault.stand(&id), &summary("Review the new prices")).unwrap();
    assert_eq!(f.vault.read(&id).unwrap().item.tasks[0].text, "Review the new prices");

    // The person edits the text, a task, the people and the notes: all of it round-trips, also over a restart.
    let doc = json!({"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "my words"}]}]}).to_string();
    let mut task = f.vault.read(&id).unwrap().item.tasks[0].clone();
    task.done = true;
    let change = Change { summary_doc: Some(doc.clone()), tasks: Some(vec![task]), people: Some(vec!["Laura".into()]), notes: Some("notes".into()), ..Change::default() };
    f.vault.update(&id, &change).unwrap();
    f.vault.put_summary(&id, f.vault.stand(&id), &summary("A third summary")).unwrap();
    f.restart();
    f.vault.unlock(false).unwrap();
    let meeting = f.vault.read(&id).unwrap();
    assert_eq!(meeting.summary_doc.as_deref(), Some(doc.as_str()));
    assert_eq!((meeting.item.tasks.len(), meeting.item.tasks[0].text.as_str(), meeting.item.tasks[0].done), (1, "Review the new prices", true), "the model leaves the edited items alone");
    assert_eq!((meeting.item.people.clone(), meeting.notes.as_str()), (vec!["Laura".to_string()], "notes"));
    assert_eq!(meeting.summary.unwrap()["tasks"][0]["text"], "A third summary", "the model's own summary keeps being written");

    // Asking for the summary again drops the edits and takes the items of the model's summary.
    f.vault.update(&id, &Change { reset_summary: true, ..Change::default() }).unwrap();
    let meeting = f.vault.read(&id).unwrap();
    assert_eq!((meeting.summary_doc, meeting.item.tasks[0].text.as_str(), meeting.item.tasks[0].done), (None, "A third summary", false));
}

#[test]
fn a_line_is_marked_and_unmarked_by_its_id_and_the_marks_survive_a_restart() {
    use crate::meetings::model::MarkLine;
    let mut f = Fixture::new("marked");
    let id = f.open().meeting("m");
    let mark = |segment, marked| Change { mark: Some(MarkLine { segment, marked }), ..Change::default() };
    f.vault.update(&id, &mark(7, true)).unwrap();
    f.vault.update(&id, &mark(3, true)).unwrap();
    f.vault.update(&id, &mark(7, true)).unwrap();
    assert_eq!(f.vault.read(&id).unwrap().marked, vec![3, 7], "sorted, and a line counts once");
    f.vault.update(&id, &mark(7, false)).unwrap();
    f.restart();
    f.vault.unlock(false).unwrap();
    assert_eq!(f.vault.read(&id).unwrap().marked, vec![3]);
    assert!(mark(0, true).validate().is_err(), "no line has id 0");
}

#[test]
fn deleting_a_folder_sends_its_meetings_back_to_recientes_and_a_meeting_needs_a_folder_that_exists() {
    let f = Fixture::new("folders");
    let id = f.open().meeting("m");
    let folder = |id: &str, parent: Option<&str>| Folder { id: id.into(), name: id.into(), parent: parent.map(str::to_string), ..Default::default() };
    assert_eq!(f.vault.update(&id, &Change { folder: Some("f1".into()), ..Change::default() }).unwrap_err(), crate::meetings::NOT_FOUND);
    f.vault.put_folders(vec![folder("f1", None), folder("f2", Some("f1"))]).unwrap();
    f.vault.update(&id, &Change { folder: Some("f2".into()), ..Change::default() }).unwrap();
    assert_eq!(f.vault.list(&Filter::default()).unwrap().meetings[0].folder.as_deref(), Some("f2"));
    f.vault.put_folders(vec![folder("f1", None)]).unwrap();
    assert_eq!(f.vault.list(&Filter::default()).unwrap().meetings[0].folder, None);
}

#[test]
fn keeping_only_the_summary_keeps_the_edited_summary_and_the_tasks() {
    let f = Fixture::new("keep-edits");
    let id = f.open().meeting("m");
    f.vault.append_segment(&id, &segment(1, 0, "spoken words")).unwrap();
    let task = Task { text: "do it".into(), ..Task::default() };
    f.vault.update(&id, &Change { summary_doc: Some("{\"type\":\"doc\"}".into()), tasks: Some(vec![task]), notes: Some("n".into()), ..Change::default() }).unwrap();
    f.vault.keep_only_summary(&id).unwrap();
    let meeting = f.vault.read(&id).unwrap();
    assert!(meeting.segments.is_empty() && meeting.summary_only);
    assert_eq!((meeting.summary_doc.as_deref(), meeting.item.tasks.len(), meeting.notes.as_str()), (Some("{\"type\":\"doc\"}"), 1, "n"));
}

#[test]
fn a_person_with_no_name_keeps_their_number_when_the_transcript_goes() {
    use crate::meetings::summary::Roster;
    let mut f = Fixture::new("keep-numbers");
    let id = f.open().meeting("m");
    for (at, voice) in [(1, "v2"), (2, "v31"), (3, "v144")] {
        f.vault.append_segment(&id, &Segment { speaker: Some(voice.into()), ..segment(at, at * 1000, "words") }).unwrap();
    }
    f.vault.put_voices(&id, &Voices { names: [("v2".to_owned(), "Laura".to_owned())].into(), ..Voices::default() }).unwrap();
    f.vault.put_summary(&id, f.vault.stand(&id), &json!({"version": 2, "overview": "@{v144} sends the budget to @{v2}."})).unwrap();
    let says = |vault: &Vault| {
        let meeting = vault.read(&id).unwrap();
        Roster::of_view(&meeting.voices, None, &meeting.segments).resolve(meeting.summary.unwrap()["overview"].as_str().unwrap(), Language::En)
    };
    let before = says(&f.vault);
    assert_eq!(before, "Person 3 sends the budget to Laura.");
    f.vault.keep_only_summary(&id).unwrap();
    assert_eq!(says(&f.vault), before);
    // A second pass has no lines to count from, and a restart reads what the first one left.
    f.vault.keep_only_summary(&id).unwrap();
    f.restart();
    f.vault.unlock(false).unwrap();
    assert_eq!(says(&f.vault), before);
}

#[test]
fn keeping_only_the_summary_writes_the_names_of_its_people_into_it() {
    let f = Fixture::new("keep-names");
    let id = f.open().meeting("m");
    f.vault.append_segment(&id, &Segment { speaker: Some("v3".into()), ..segment(1, 0, "I approve the budget") }).unwrap();
    f.vault.put_voices(&id, &Voices { names: [("v3".to_owned(), "Laura".to_owned())].into(), merged: [("v5".to_owned(), "v1".to_owned())].into(), ..Voices::default() }).unwrap();
    let summary = json!({"version": 2, "overview": "@{v3} approved the budget with @{you} and @{v5}.",
        "topics": [{"title": "Budget", "points": [{"text": "@{v3} approved it", "kind": "decision", "sources": [1]}]}],
        "tasks": [{"text": "Laura sends the plan", "owner": "Laura", "ownerVoice": "v3", "sources": [1]}]});
    f.vault.put_summary(&id, f.vault.stand(&id), &summary).unwrap();
    let doc = json!({"type": "doc", "content": [{"type": "paragraph", "content": [
        {"type": "text", "text": "Lau", "marks": [{"type": "link", "attrs": {"href": "lazy-worker:voice/v3"}}]},
        {"type": "text", "text": " decided"}]}]});
    f.vault.update(&id, &Change { summary_doc: Some(doc.to_string()), ..Change::default() }).unwrap();

    f.vault.keep_only_summary(&id).unwrap();
    let meeting = f.vault.read(&id).unwrap();
    assert!(meeting.summary_only && meeting.voices.names.is_empty(), "the voices go with the transcript");
    let kept = meeting.summary.clone().unwrap();
    assert_eq!(kept["overview"], "Laura approved the budget with @{you} and @{v1}.", "the owner and an unnamed voice read the same without the voices");
    assert_eq!(kept["topics"][0]["points"][0]["text"], "Laura approved it");
    assert!(kept["tasks"][0].get("ownerVoice").is_none() && meeting.item.tasks[0].owner_voice.is_none() && meeting.item.tasks[0].owner.as_deref() == Some("Laura"));
    let edited: Value = serde_json::from_str(meeting.summary_doc.as_deref().unwrap()).unwrap();
    assert_eq!(edited["content"][0]["content"][0], json!({"type": "text", "text": "Laura"}));
    let language = crate::meetings::export::Language::En;
    let exported = crate::meetings::export::summary_markdown(&meeting, language, None);
    assert!(exported.contains("Laura") && !exported.contains("Person 3"), "{exported}");
    let model = Meeting { summary_doc: None, ..meeting };
    let exported = crate::meetings::export::summary_markdown(&model, language, None);
    assert!(exported.contains("Laura approved the budget") && !exported.contains("Person 3"), "{exported}");
    let corpus = f.vault.search_corpus().unwrap();
    let texts: Vec<String> = (0..corpus.passages() as u32).map(|at| { let (docs, place) = corpus.at(at); docs.prompt(place).to_owned() }).collect();
    assert!(texts.iter().any(|text| text.contains("Laura")) && !texts.iter().any(|text| text.contains("Person 3")), "{texts:?}");
}

#[test]
fn a_folder_tree_from_the_webview_is_checked() {
    let folder = |id: &str, parent: Option<&str>| Folder { id: id.into(), name: "name".into(), parent: parent.map(str::to_string), ..Default::default() };
    assert!(Folder::validate_tree(&[folder("a", None), folder("b", Some("a"))]).is_ok());
    assert!(Folder::validate_tree(&[folder("a", Some("b")), folder("b", Some("a"))]).is_err(), "a cycle");
    assert!(Folder::validate_tree(&[folder("a", Some("a"))]).is_err(), "its own parent");
    assert!(Folder::validate_tree(&[folder("a", Some("missing"))]).is_err());
    assert!(Folder::validate_tree(&[folder("a", None), folder("a", None)]).is_err(), "two with one id");
    assert!(Folder::validate_tree(&[Folder { id: "a".into(), name: "  ".into(), parent: None, ..Default::default() }]).is_err());
}

// ---- the review fixes (V1 to V14) ----

/// A Keychain whose writes of one item fail while armed.
#[derive(Default)]
struct Flaky {
    inner: fake::Secrets,
    fail_set: Mutex<Option<&'static str>>,
}

impl crate::platform::SecretStore for Flaky {
    fn get(&self, name: SecretName) -> Result<Option<crate::platform::Secret>, Code> {
        self.inner.get(name)
    }

    fn set(&self, name: SecretName, value: &[u8]) -> Result<(), Code> {
        if *self.fail_set.lock().unwrap() == Some(name.account) {
            return Err("secretStoreFailed");
        }
        self.inner.set(name, value)
    }

    fn has(&self, name: SecretName) -> Result<bool, Code> {
        self.inner.has(name)
    }

    fn delete(&self, name: SecretName) -> Result<(), Code> {
        self.inner.delete(name)
    }
}

fn flaky_vault(name: &str) -> (TempFolder, Arc<Flaky>, Vault) {
    let folder = TempFolder::new(name);
    let secrets = Arc::new(Flaky::default());
    let vault = Vault::new(folder.path().join("meetings"), secrets.clone(), Arc::new(fake::Verification::default()), Arc::new(fake::SessionActivity::default())).quick();
    (folder, secrets, vault)
}

const DAY: u64 = 86_400;

#[test]
fn a_keep_only_summary_that_failed_before_the_rewrite_is_not_marked_and_is_tried_again() {
    let (_folder, secrets, vault) = flaky_vault("v1-before");
    vault.unlock(false).unwrap();
    let id = vault.create_meeting(Meta { started_at: 0, seconds: 60, ..Meta::default() }).unwrap();
    vault.append_segment(&id, &segment(1, 0, "spoken")).unwrap();
    vault.put_summary(&id, vault.stand(&id), &json!({"text": "kept"})).unwrap();
    *secrets.fail_set.lock().unwrap() = Some("vault-key-next");
    assert!(vault.keep_only_summary(&id).is_err());
    let meeting = vault.read(&id).unwrap();
    assert!(!meeting.summary_only && meeting.segments.len() == 1, "nothing changed");
    *secrets.fail_set.lock().unwrap() = None;
    assert!(vault.expire(Retention::Days7, 30 * DAY), "the next pass does it");
    let done = vault.read(&id).unwrap();
    assert!(done.summary_only && done.segments.is_empty());
}

#[test]
fn a_failure_after_the_rename_closes_the_vault_and_the_next_unlock_opens_the_new_file() {
    let (_folder, secrets, vault) = flaky_vault("v3-after");
    vault.unlock(false).unwrap();
    let (gone, kept) = (vault.create_meeting(Meta::default()).unwrap(), vault.create_meeting(Meta { title: "kept".into(), ..Meta::default() }).unwrap());
    vault.append_segment(&kept, &segment(1, 0, "x")).unwrap();
    *secrets.fail_set.lock().unwrap() = Some("vault-key");
    assert!(vault.delete(&gone).is_err());
    assert!(vault.state().locked, "a container that no longer matches its file is closed");
    assert_eq!(vault.read(&kept).err(), Some(LOCKED));
    *secrets.fail_set.lock().unwrap() = None;
    vault.unlock(false).unwrap();
    assert_eq!(vault.read(&kept).unwrap().segments.len(), 1);
    assert_eq!(vault.read(&gone).err(), Some(crate::meetings::NOT_FOUND));
    assert!(secrets.inner.get(NEXT_NAME).unwrap().is_none(), "the step is finished");
}

#[test]
fn a_vault_with_a_damaged_middle_opens_read_only_and_says_so() {
    let mut f = Fixture::new("v4");
    let open = f.open();
    let first = open.meeting("first");
    f.vault.append_segment(&first, &segment(1, 0, "x")).unwrap();
    let second = open.meeting("second");
    f.vault.lock();
    let second_at = Container::open(&f.folder.path().join("meetings"), SecretKey::from_slice(&f.key()).unwrap(), false).unwrap().first_offset_of(u64::from_str_radix(&second, 16).unwrap()).unwrap();
    let mut bytes = fs::read(f.file()).unwrap();
    bytes[second_at as usize + 4 + 30] ^= 1;
    fs::write(f.file(), &bytes).unwrap();
    f.restart();
    f.vault.unlock(false).unwrap();
    assert!(f.vault.state().damaged);
    assert!(!f.vault.takes_writes(), "work that would only fail its write waits");
    assert_eq!(f.vault.read(&first).unwrap().segments.len(), 1);
    assert_eq!(f.vault.append_segment(&first, &segment(2, 0, "y")), Err(container::READ_ONLY));
    assert_eq!(f.vault.create_meeting(Meta::default()).err(), Some(container::READ_ONLY));
    f.vault.lock();
    assert_eq!(fs::read(f.file()).unwrap(), bytes, "nothing was deleted or changed");
}

#[test]
fn old_versions_of_edited_records_are_compacted_once_they_pass_the_threshold() {
    let f = Fixture::new("v7");
    let open = f.open();
    let id = open.meeting("edited");
    f.vault.append_segment(&id, &segment(1, 0, "spoken")).unwrap();
    for version in 0..(COMPACT_AFTER as usize / 4096 + 10) {
        f.vault.put_notes(&id, &format!("notes {version}")).unwrap();
    }
    let big = fs::metadata(f.file()).unwrap().len();
    f.vault.maintain(Retention::Always, 0);
    let small = fs::metadata(f.file()).unwrap().len();
    assert!(small < big / 10, "{small} < {big}");
    let meeting = f.vault.read(&id).unwrap();
    assert!(meeting.notes.starts_with("notes ") && meeting.segments.len() == 1);
    f.vault.maintain(Retention::Always, 0);
    assert_eq!(fs::metadata(f.file()).unwrap().len(), small, "nothing left to compact");
}

#[test]
fn a_panic_inside_the_vault_does_not_keep_it_from_locking_or_unlocking() {
    let f = Fixture::new("v8");
    let id = f.open().meeting("a");
    std::thread::scope(|scope| {
        let handle = scope.spawn(|| f.vault.with(|_| -> Result<(), Code> { panic!("a closure that fails") }));
        assert!(handle.join().is_err());
    });
    f.vault.lock();
    assert!(f.vault.state().locked, "the keys are gone");
    f.vault.unlock(false).unwrap();
    assert_eq!(f.vault.read(&id).unwrap().item.title, "a");
}

#[test]
fn a_recovery_phrase_typed_with_capitals_works() {
    let mut f = Fixture::new("v14-case");
    let id = f.open().meeting("kept");
    let phrase = f.vault.create_recovery_phrase().unwrap();
    f.restart();
    f.secrets.delete(KEY_NAME).unwrap();
    f.vault.recover(&format!("  {}  ", phrase.to_uppercase())).unwrap();
    assert_eq!(f.vault.read(&id).unwrap().item.title, "kept");
}

#[test]
fn a_lost_recovery_item_stops_a_new_file_instead_of_dropping_the_phrase() {
    let f = Fixture::new("v14-lost");
    let open = f.open();
    let (kept, other) = (open.meeting("kept"), open.meeting("other"));
    f.vault.create_recovery_phrase().unwrap();
    f.secrets.delete(RECOVERY_NAME).unwrap();
    assert_eq!(f.vault.delete(&other), Err(RECOVERY_LOST));
    assert_eq!(f.vault.read(&other).unwrap().item.title, "other", "nothing was destroyed");
    assert!(f.vault.state().recovery, "the phrase is still in the file");
    // A new phrase puts the Keychain item back, and the delete goes through.
    f.vault.create_recovery_phrase().unwrap();
    f.vault.delete(&other).unwrap();
    assert!(f.vault.state().recovery);
    assert_eq!(f.vault.read(&kept).unwrap().item.title, "kept");
}

#[test]
fn the_title_a_person_accepts_is_read_back_while_the_recording_runs() {
    let f = Fixture::new("own-title");
    f.vault.unlock(false).unwrap();
    let id = f.vault.create_meeting(Meta { title: "Zoom 10:00".into(), title_auto: true, suggested_title: Some("Launch plan".into()), started_at: 100, ..Meta::default() }).unwrap();
    assert_eq!((f.vault.own_title(&id), f.vault.suggested_title(&id)), (None, Some("Launch plan".to_string())));
    f.vault.update(&id, &Change { title: Some("Launch plan".into()), ..Change::default() }).unwrap();
    assert_eq!((f.vault.own_title(&id), f.vault.suggested_title(&id)), (Some(("Launch plan".to_string(), false)), None));
}

#[test]
fn a_restart_keeps_the_words_and_marks_an_interrupted_writer_without_affecting_notes() {
    use crate::meetings::capture::losses::Reason;
    let mut f = Fixture::new("interrupted");
    let open = f.open();
    let notes = open.meeting("notes");
    let id = f.vault.create_meeting(Meta { transcribing: true, seconds: 44, ..Meta::default() }).unwrap();
    let guard = f.vault.recording();
    assert_eq!(f.vault.lock_if_idle(), Err(crate::meetings::recorder::BUSY));
    f.vault.append_segment(&id, &segment(1, 0, "already sealed")).unwrap();
    drop(guard);
    f.restart();
    f.vault.unlock(false).unwrap();
    assert!(f.vault.read(&notes).unwrap().losses.is_empty());
    let doc = f.vault.read(&id).unwrap();
    assert_eq!(doc.segments[0].text, "already sealed");
    assert_eq!(doc.losses[0].reason, Reason::Interrupted);
    assert_eq!(doc.losses[0].end_ms, 44_000);
    assert!(f.vault.lock_if_idle().is_ok());
}

// ---- the organization ----------------------------------------------------------------------------------------------------

mod organization {
    use super::*;
    use crate::meetings::vault::organize::Created;
    use crate::meetings::{
        export::Language,
        organize::{place::Verdict, reorganize::{Merge, Proposal}, Op, Part, Series},
    };

    fn call(open: &Id, title: &str, window: &str, at: u64) -> String {
        open.0.create_meeting(Meta { title: title.into(), title_auto: true, window_title: Some(window.into()), series: crate::meetings::organize::series_key(window), started_at: at, ..Meta::default() }).unwrap()
    }

    fn verdict(kind: &str, tags: &[&str]) -> Verdict {
        Verdict { kind: Some(kind.into()), tags: tags.iter().map(|tag| tag.to_string()).collect(), title: Some("Avance".into()), ..Verdict::default() }
    }

    fn folder_name(f: &Fixture, id: &Option<String>) -> Option<String> {
        let folders = f.vault.list(&Filter::default()).unwrap().folders;
        let find = |id: &str| folders.iter().find(|folder| folder.id == id).cloned();
        let folder = find(id.as_deref()?)?;
        Some(match folder.parent.as_deref().and_then(find) {
            Some(parent) => format!("{} > {}", parent.name, folder.name),
            None => folder.name,
        })
    }

    #[test]
    fn a_meeting_from_before_this_release_reads_and_the_new_fields_stay_out_of_the_record_until_used() {
        let old = br#"{"title":"Plan","favorite":false,"startedAt":5,"seconds":9,"app":"zoom","folder":"f1","tags":["x"],"people":[],"waiting":false,"transcribing":false,"summaryOnly":false,"titleAuto":true,"suggestedTitle":null,"windowTitle":"Daily Norte","tasks":[],"tasksEdited":false,"unnamed":0,"somethingFromTheFuture":1}"#;
        let meta: Meta = records::decode(old).unwrap();
        assert_eq!((meta.kind.clone(), meta.series.clone(), meta.suggested.clone(), meta.organized.clone(), meta.placed_by_hand), (None, None, None, None, false));
        let written = String::from_utf8(records::encode(&meta)).unwrap();
        for field in ["kind", "kindByHand", "series", "placedByHand", "suggested", "organized"] {
            assert!(!written.contains(&format!("\"{field}\"")), "{field} must not be written while it holds nothing: {written}");
        }
        // The folders that the last stable release wrote read with no rule, and its own reader ignores the rule.
        let folder: Folder = records::decode(br#"{"id":"a","name":"A","parent":null}"#).unwrap();
        assert!(folder.types.is_empty() && !folder.auto);
        assert!(!String::from_utf8(records::encode(&folder)).unwrap().contains("types"));
        // The library of that release has no ORGANIZATION record: the vault starts from the base list.
        let f = Fixture::new("org-old");
        f.open();
        assert_eq!(f.vault.organization_view().unwrap().kinds.len(), crate::meetings::organize::kinds::base().len());
        assert!(records::REPLACED.contains(&records::ORGANIZATION) && records::ORGANIZATION == 17);
    }

    #[test]
    fn the_registry_survives_a_restart_and_a_rotation_of_the_key() {
        let mut f = Fixture::new("org-restart");
        let open = f.open();
        let a = call(&open, "a", "Daily Norte", 1);
        f.vault.organize(&Op::AddKind { name: "Kanban".into(), language: Language::En }).unwrap();
        f.vault.update(&a, &Change { tags: Some(vec!["Presupuesto".into()]), ..Change::default() }).unwrap();
        let doomed = open.meeting("doomed");
        f.vault.delete(&doomed).unwrap();
        f.restart();
        f.open();
        let view = f.vault.organization_view().unwrap();
        assert!(view.kinds.iter().any(|kind| kind.en == "Kanban"));
        assert!(view.tags.iter().any(|tag| tag.name == "Presupuesto" && tag.count == 1 && tag.origin == crate::meetings::organize::Origin::User));
    }

    #[test]
    fn auto_organization_sets_the_type_tags_and_folder_and_undo_takes_them_back_with_the_folders_it_made() {
        let f = Fixture::new("org-auto");
        let open = f.open();
        let first = call(&open, "Retro 1", "Retro Norte", 100);
        let second = call(&open, "Retro 2", "Retro Sur", 200);
        // The first meeting of a type groups nothing: type and tags, no folder.
        let one = f.vault.apply_classification(&first, Language::Es, true, &verdict("retro", &["equipo"]), Created { tags: vec!["equipo".to_string()], kind: Some(("Board".into(), "Junta".into())) }, 1).unwrap();
        assert!(one.auto && one.organized.as_ref().is_some_and(|organized| organized.folder.is_none()));
        let meeting = f.vault.read(&first).unwrap();
        assert_eq!((meeting.item.kind.as_deref(), meeting.item.tags.clone()), (Some("retro"), vec!["equipo".to_string()]));
        // The second one makes the folder, two levels, with the rule of the type.
        let two = f.vault.apply_classification(&second, Language::Es, true, &verdict("retro", &["equipo", "nube"]), Created { tags: ["nube".to_string()].to_vec(), kind: None }, 2).unwrap();
        let organized = two.organized.unwrap();
        assert_eq!(organized.created.len(), 2);
        let library = f.vault.list(&Filter::default()).unwrap();
        let in_folder = library.meetings.iter().find(|item| item.id == second).unwrap().folder.clone();
        assert_eq!(folder_name(&f, &in_folder).as_deref(), Some("Rituales sprint > Retrospectiva"));
        let made = library.folders.iter().find(|folder| Some(&folder.id) == in_folder.as_ref()).unwrap();
        assert_eq!((made.types.clone(), made.auto), (vec!["retro".to_string()], true));
        // The registry has the tag that was created, with the origin of the app; the type that the app proposed waits.
        let view = f.vault.organization_view().unwrap();
        assert!(view.tags.iter().any(|tag| tag.name == "nube" && tag.origin == crate::meetings::organize::Origin::System));
        assert_eq!(view.suggested_kinds.len(), 1);
        // The title is the meeting's at once, marked until the person answers.
        let item = f.vault.read(&second).unwrap().item;
        assert_eq!((item.title == "Retro 2", item.title_suggested, item.suggested_title), (false, true, None));
        // Undo gives the meeting back what it had and removes the folders that nobody else uses.
        f.vault.organize(&Op::Undo { id: second.clone() }).unwrap();
        let after = f.vault.read(&second).unwrap().item;
        assert_eq!((after.folder, after.tags, after.organized), (None, Vec::<String>::new(), None));
        assert!(f.vault.list(&Filter::default()).unwrap().folders.is_empty());
        // The folder that was undone is the person's call from now on.
        assert!(f.vault.organize(&Op::Undo { id: second }).is_err(), "there is nothing left to undo");
    }

    #[test]
    fn what_the_person_placed_by_hand_is_never_moved_and_the_series_follows_where_they_put_it() {
        let f = Fixture::new("org-hand");
        let open = f.open();
        f.vault.put_folders(vec![Folder { id: "mine".into(), name: "Mía".into(), parent: None, ..Default::default() }, Folder { id: "rule".into(), name: "Dailies".into(), parent: None, types: vec!["daily".into()], auto: false }]).unwrap();
        let a = call(&open, "Daily 1", "Daily Norte", 100);
        let b = call(&open, "Daily 2", "Daily Norte 17 dic", 200);
        let c = call(&open, "Daily 3", "Daily Norte 18 dic", 300);
        // The person puts the first one in "mine": the folder is theirs, the series learns it.
        f.vault.update(&a, &Change { folder: Some("mine".into()), ..Change::default() }).unwrap();
        f.vault.apply_classification(&a, Language::Es, true, &verdict("daily", &[]), Created { tags: [].to_vec(), kind: None }, 1).unwrap();
        assert_eq!(f.vault.read(&a).unwrap().item.folder.as_deref(), Some("mine"), "a classification does not move what the person placed");
        // The next meeting of the series goes where the person put the first, over the rule of the type.
        f.vault.apply_classification(&b, Language::Es, true, &verdict("daily", &[]), Created { tags: [].to_vec(), kind: None }, 2).unwrap();
        assert_eq!(f.vault.read(&b).unwrap().item.folder.as_deref(), Some("mine"));
        // A meeting that the person took out of every folder stays out.
        f.vault.update(&c, &Change { folder: Some(String::new()), ..Change::default() }).unwrap();
        f.vault.apply_classification(&c, Language::Es, true, &verdict("daily", &[]), Created { tags: [].to_vec(), kind: None }, 3).unwrap();
        assert_eq!(f.vault.read(&c).unwrap().item.folder, None);
    }

    #[test]
    fn deleting_a_meeting_takes_its_series_and_its_undo_line_out_of_the_registry() {
        let f = Fixture::new("org-delete");
        let open = f.open();
        let a = call(&open, "a", "Acme layoffs sync", 100);
        let b = call(&open, "b", "Daily Norte", 200);
        let c = call(&open, "c", "Daily Norte 2", 300);
        for id in [&a, &b] {
            f.vault.update(id, &Change { kind: Some("daily".into()), ..Change::default() }).unwrap();
        }
        {
            let mut inner = f.vault.guard().unwrap();
            let undo = &mut inner.as_mut().unwrap().organization.undo;
            let line = || [(a.clone(), Default::default()), (c.clone(), Default::default())].into();
            *undo = Some(crate::meetings::organize::Undo { meetings: line(), applied: line(), series: [("acme layoffs sync".to_owned(), Default::default())].into(), ..Default::default() });
        }
        f.vault.delete(&a).unwrap();
        let check = |vault: &Vault| {
            let organization = vault.organization().unwrap();
            assert!(!organization.series.contains_key("acme layoffs sync") && organization.series.contains_key("daily norte"));
            let undo = organization.undo.unwrap();
            assert!(!undo.meetings.contains_key(&a) && !undo.applied.contains_key(&a) && undo.meetings.contains_key(&c) && undo.series.is_empty());
        };
        check(&f.vault);
        let mut f = f;
        f.restart();
        f.vault.unlock(false).unwrap();
        check(&f.vault);
    }

    #[test]
    fn deleting_a_meeting_keeps_a_series_that_another_meeting_reaches_by_its_window_title() {
        let f = Fixture::new("org-delete-window");
        let open = f.open();
        let organized = call(&open, "a", "Daily Norte", 100);
        // An older call of the same series: no `series` of its own, only the window title.
        let older = open.0.create_meeting(Meta { title: "b".into(), window_title: Some("Daily Norte".into()), started_at: 50, ..Meta::default() }).unwrap();
        assert_eq!(f.vault.read(&older).unwrap().item.series, None);
        f.vault.update(&organized, &Change { kind: Some("daily".into()), ..Change::default() }).unwrap();
        assert!(f.vault.organization().unwrap().series.contains_key("daily norte"));
        f.vault.delete(&organized).unwrap();
        assert_eq!(f.vault.organization().unwrap().series.get("daily norte").and_then(|series| series.kind.clone()), Some("daily".into()));
    }

    #[test]
    fn a_registry_or_a_usage_that_this_version_cannot_read_is_never_written_over() {
        let mut f = Fixture::new("org-unreadable");
        let id = f.open().meeting("m");
        let meeting = meeting_of(&id).unwrap();
        let future = br#"{"tags": "a shape of a newer release"}"#;
        {
            let mut inner = f.vault.guard().unwrap();
            let unlocked = inner.as_mut().unwrap();
            unlocked.container.append(LIBRARY, records::ORGANIZATION, future).unwrap();
            unlocked.container.append(meeting, records::USAGE, future).unwrap();
        }
        f.restart();
        f.vault.unlock(false).unwrap();
        f.vault.update(&id, &Change { tags: Some(vec!["new".into()]), ..Change::default() }).unwrap();
        // The person is told the registry is read-only, and an edit is refused instead of vanishing when the vault locks.
        assert!(f.vault.organization_view().unwrap().read_only);
        assert_eq!(f.vault.organize(&Op::AddKind { name: "Sprint".into(), language: Language::En }).err(), Some(crate::meetings::vault::organize::ORGANIZATION_READ_ONLY));
        assert_eq!(f.vault.undo_reorganization().err(), Some(crate::meetings::vault::organize::ORGANIZATION_READ_ONLY));
        let call = crate::meetings::engine::Spent { job: "summary".into(), engine: "e".into(), model: "m".into(), calls: 1, ..Default::default() };
        f.vault.add_usage(&id, vec![call]).unwrap();
        let newest = |meeting: u64, kind: u8| f.vault.guard().unwrap().as_ref().unwrap().container.read(meeting, &[kind]).unwrap().pop().unwrap().2.to_vec();
        assert_eq!((newest(LIBRARY, records::ORGANIZATION), newest(meeting, records::USAGE)), (future.to_vec(), future.to_vec()));
    }

    #[test]
    fn the_type_that_the_person_confirms_is_inherited_by_the_series_and_never_replaced() {
        let f = Fixture::new("org-series-kind");
        let open = f.open();
        let a = call(&open, "a", "Daily Norte", 100);
        let b = call(&open, "b", "Daily Norte 2", 200);
        f.vault.update(&a, &Change { kind: Some("daily".into()), ..Change::default() }).unwrap();
        assert!(f.vault.update(&a, &Change { kind: Some("no-existe".into()), ..Change::default() }).is_err());
        // The model says retro; the series says daily, and the person's own choice for `a` stands too.
        f.vault.apply_classification(&b, Language::Es, true, &verdict("retro", &[]), Created { tags: [].to_vec(), kind: None }, 1).unwrap();
        f.vault.apply_classification(&a, Language::Es, true, &verdict("retro", &[]), Created { tags: [].to_vec(), kind: None }, 1).unwrap();
        assert_eq!((f.vault.read(&a).unwrap().item.kind.as_deref(), f.vault.read(&b).unwrap().item.kind.as_deref()), (Some("daily"), Some("daily")));
        assert_eq!(f.vault.organization().unwrap().series.get("daily norte").and_then(|series: &Series| series.kind.clone()), Some("daily".into()));
    }

    #[test]
    fn with_auto_organization_off_the_result_waits_as_suggestions_that_one_tap_accepts() {
        let f = Fixture::new("org-suggest");
        let open = f.open();
        let a = call(&open, "a", "Cliente Acme", 100);
        let b = call(&open, "b", "Cliente Acme", 200);
        f.vault.apply_classification(&a, Language::Es, false, &verdict("client", &["acme"]), Created { tags: ["acme".to_string()].to_vec(), kind: None }, 1).unwrap();
        let outcome = f.vault.apply_classification(&b, Language::Es, false, &verdict("client", &["acme"]), Created { tags: [].to_vec(), kind: None }, 2).unwrap();
        assert!(!outcome.auto);
        let suggested = outcome.suggested.unwrap();
        assert_eq!((suggested.kind.as_deref(), suggested.tags.clone()), (Some("client"), vec!["acme".to_string()]));
        assert_eq!(suggested.folder.as_ref().map(|pick| pick.path.clone()), Some(vec!["Cliente".to_string()]));
        let before = f.vault.read(&b).unwrap().item;
        assert_eq!((before.kind, before.folder, before.tags), (None, None, Vec::<String>::new()), "nothing changed yet");
        f.vault.organize(&Op::Accept { id: b.clone(), part: Part::Kind }).unwrap();
        assert_eq!(f.vault.read(&b).unwrap().item.suggested.unwrap().kind, None);
        f.vault.organize(&Op::Accept { id: b.clone(), part: Part::All }).unwrap();
        let after = f.vault.read(&b).unwrap().item;
        assert_eq!((after.kind.as_deref(), after.tags.clone(), after.suggested.is_none()), (Some("client"), vec!["acme".to_string()], true));
        assert_eq!(folder_name(&f, &after.folder).as_deref(), Some("Cliente"));
        // Dismissing waits for nothing.
        f.vault.apply_classification(&a, Language::Es, false, &verdict("client", &["otro"]), Created { tags: [].to_vec(), kind: None }, 3).unwrap();
        f.vault.organize(&Op::Dismiss { id: a.clone() }).unwrap();
        assert!(f.vault.read(&a).unwrap().item.suggested.is_none());
    }

    #[test]
    fn renaming_and_merging_tags_rewrite_every_meeting_and_removing_one_takes_it_off_them() {
        let f = Fixture::new("org-tags");
        let open = f.open();
        let a = open.meeting("a");
        let b = open.meeting("b");
        f.vault.update(&a, &Change { tags: Some(vec!["presu".into(), "x".into()]), ..Change::default() }).unwrap();
        f.vault.update(&b, &Change { tags: Some(vec!["budget".into(), "presu".into()]), ..Change::default() }).unwrap();
        f.vault.organize(&Op::RenameTag { from: "presu".into(), to: "presupuesto".into() }).unwrap();
        assert_eq!(f.vault.read(&a).unwrap().item.tags, ["presupuesto", "x"]);
        f.vault.organize(&Op::MergeTags { from: "budget".into(), into: "presupuesto".into() }).unwrap();
        assert_eq!(f.vault.read(&b).unwrap().item.tags, ["presupuesto"], "a meeting that had both has one");
        f.vault.organize(&Op::RemoveTag { name: "x".into() }).unwrap();
        assert_eq!(f.vault.read(&a).unwrap().item.tags, ["presupuesto"]);
        assert!(f.vault.organize(&Op::RenameTag { from: "nada".into(), to: "otra".into() }).is_err());
        assert_eq!(f.vault.list(&Filter::default()).unwrap().tags, ["presupuesto"]);
    }

    #[test]
    fn removing_a_type_clears_it_from_the_meetings_and_the_rules_of_folders() {
        let f = Fixture::new("org-remove-kind");
        let open = f.open();
        let a = open.meeting("a");
        f.vault.put_folders(vec![Folder { id: "r".into(), name: "R".into(), parent: None, types: vec!["client".into(), "daily".into()], auto: false }]).unwrap();
        f.vault.update(&a, &Change { kind: Some("client".into()), ..Change::default() }).unwrap();
        f.vault.organize(&Op::RemoveKind { key: "client".into() }).unwrap();
        assert_eq!(f.vault.read(&a).unwrap().item.kind, None);
        assert_eq!(f.vault.list(&Filter::default()).unwrap().folders[0].types, ["daily"]);
    }

    fn arrangement(f: &Fixture, a: &str, b: &str) -> Proposal {
        let mut proposal = Proposal {
            base: f.vault.folders().unwrap(),
            folders: vec![Folder { id: "new1".into(), name: "Nueva".into(), parent: None, ..Default::default() }],
            merges: vec![Merge { from: "presu".into(), into: "presupuesto".into() }],
            ..Proposal::default()
        };
        proposal.moves.insert(a.into(), Some("new1".into()));
        proposal.moves.insert(b.into(), Some("new1".into()));
        proposal
    }

    #[test]
    fn a_reorganization_writes_nothing_when_any_part_is_wrong_and_one_undo_restores_everything() {
        let f = Fixture::new("org-reorganize");
        let open = f.open();
        let a = open.meeting("a");
        let b = open.meeting("b");
        f.vault.put_folders(vec![Folder { id: "old".into(), name: "Vieja".into(), parent: None, ..Default::default() }]).unwrap();
        f.vault.update(&a, &Change { folder: Some("old".into()), tags: Some(vec!["presu".into()]), ..Change::default() }).unwrap();
        f.vault.update(&b, &Change { tags: Some(vec!["presupuesto".into()]), ..Change::default() }).unwrap();
        let snapshot = |f: &Fixture| {
            let library = f.vault.list(&Filter::default()).unwrap();
            (library.folders.iter().map(|folder| folder.id.clone()).collect::<Vec<_>>(), library.meetings.iter().map(|item| (item.id.clone(), item.folder.clone(), item.kind.clone(), item.tags.clone())).collect::<Vec<_>>())
        };
        let before = snapshot(&f);
        // Each of these has one wrong part, and the right ones with it must not be written.
        let mut wrong = arrangement(&f, &a, &b);
        wrong.moves.insert("ffffffffffffffff".into(), None);
        assert!(f.vault.apply_reorganization(&wrong).is_err());
        let mut wrong = arrangement(&f, &a, &b);
        wrong.merges.push(Merge { from: "no".into(), into: "presupuesto".into() });
        assert!(f.vault.apply_reorganization(&wrong).is_err());
        let mut wrong = arrangement(&f, &a, &b);
        wrong.folders[0].parent = Some("new1".into());
        assert!(f.vault.apply_reorganization(&wrong).is_err());
        let mut wrong = arrangement(&f, &a, &b);
        wrong.moves.remove(&a);
        assert!(f.vault.apply_reorganization(&wrong).is_err(), "the folder that goes still holds a meeting");
        assert_eq!(snapshot(&f), before);
        assert!(!f.vault.organization_view().unwrap().can_undo);
        // The right one applies as one step.
        f.vault.apply_reorganization(&arrangement(&f, &a, &b)).unwrap();
        let (folders, meetings) = snapshot(&f);
        assert_eq!(folders, ["new1"]);
        assert!(meetings.iter().all(|(_, folder, _, tags)| folder.as_deref() == Some("new1") && tags == &["presupuesto".to_string()]));
        assert_eq!(f.vault.read(&b).unwrap().item.kind, None, "a reorganization gives a type only to the meetings it classified");
        assert!(f.vault.read(&a).unwrap().item.title == "a", "a title never changes");
        // What the reorganization placed is not the person's placement, and what the person placed stays theirs.
        let flags = |f: &Fixture| f.vault.metas().unwrap().into_iter().map(|(id, meta)| (id, (meta.placed_by_hand, meta.reorganized))).collect::<std::collections::BTreeMap<_, _>>();
        let applied = flags(&f);
        assert!(applied.values().all(|(_, reorganized)| *reorganized) && applied.values().any(|(by_hand, _)| !by_hand), "{applied:?}");
        assert!(f.vault.organization_view().unwrap().can_undo);
        f.vault.undo_reorganization().unwrap();
        assert_eq!(snapshot(&f), before);
        assert!(flags(&f).values().all(|(_, reorganized)| !reorganized), "undo takes the mark back");
        assert!(f.vault.undo_reorganization().is_err());
        assert!(f.vault.organization().unwrap().tag("presu").is_some(), "the registry is back too");
    }

    #[test]
    fn a_reorganization_gives_the_types_and_tags_it_classified_never_over_the_persons_and_undo_takes_them_back() {
        use crate::meetings::organize::reorganize::Classified;
        let f = Fixture::new("org-classified");
        let open = f.open();
        let a = f.vault.create_meeting(Meta { title: "a".into(), title_auto: true, started_at: 100, ..Meta::default() }).unwrap();
        let b = open.meeting("b");
        f.vault.update(&a, &Change { tags: Some(vec!["presupuesto".into()]), ..Change::default() }).unwrap();
        let mut proposal = Proposal { base: f.vault.folders().unwrap(), folders: vec![Folder { id: "new1".into(), name: "Dailies".into(), parent: None, ..Default::default() }], ..Proposal::default() };
        proposal.moves.insert(a.clone(), Some("new1".into()));
        proposal.classified.insert(a.clone(), Classified { kind: Some("daily".into()), tags: vec!["candados".into(), "presupuesto".into()], title: Some("Daily Candados".into()) });
        proposal.classified.insert(b.clone(), Classified { kind: Some("daily".into()), tags: vec!["gps".into()], title: None });
        // The person gives b a type after the proposal: theirs stands.
        f.vault.update(&b, &Change { kind: Some("client".into()), ..Change::default() }).unwrap();
        let mut wrong = proposal.clone();
        wrong.classified.get_mut(&a).unwrap().kind = Some("no-such-type".into());
        assert!(f.vault.apply_reorganization(&wrong).is_err(), "a type that is not in the list");
        f.vault.apply_reorganization(&proposal).unwrap();
        let read = |id: &str| f.vault.read(id).unwrap().item;
        assert_eq!((read(&a).kind.as_deref(), read(&a).tags, read(&a).folder.as_deref()), (Some("daily"), vec!["presupuesto".to_string(), "candados".into()], Some("new1")));
        assert_eq!((read(&a).title.as_str(), read(&a).title_suggested), ("Daily Candados", true));
        assert_eq!((read(&b).title.as_str(), read(&b).title_suggested), ("b", false));
        assert_eq!((read(&b).kind.as_deref(), read(&b).tags), (Some("client"), vec!["gps".to_string()]), "the person's type stands; tags are only added");
        assert!(f.vault.organization().unwrap().tag("candados").is_some());
        f.vault.undo_reorganization().unwrap();
        assert_eq!((read(&a).kind, read(&a).tags, read(&a).folder), (None, vec!["presupuesto".to_string()], None));
        assert_eq!((read(&a).title.as_str(), read(&a).title_auto, read(&a).title_suggested), ("a", true, false));
        assert_eq!((read(&b).kind.as_deref(), read(&b).tags), (Some("client"), Vec::<String>::new()));
        let org = f.vault.organization().unwrap();
        assert!(org.tag("candados").is_none() && org.tag("gps").is_none(), "the tags it made go with it");
        assert!(org.tag("presupuesto").is_some(), "a tag that was there stays");
    }

    #[test]
    fn an_unchanged_proposal_writes_nothing_and_keeps_the_last_undo() {
        let f = Fixture::new("org-unchanged");
        let open = f.open();
        let (a, b) = (open.meeting("a"), open.meeting("b"));
        f.vault.put_folders(vec![Folder { id: "old".into(), name: "Vieja".into(), parent: None, ..Default::default() }]).unwrap();
        f.vault.update(&a, &Change { folder: Some("old".into()), tags: Some(vec!["presu".into()]), ..Change::default() }).unwrap();
        f.vault.update(&b, &Change { tags: Some(vec!["presupuesto".into()]), ..Change::default() }).unwrap();
        f.vault.apply_reorganization(&arrangement(&f, &a, &b)).unwrap();
        let undo = f.vault.organization().unwrap().undo;
        let folders = f.vault.folders().unwrap();
        let same = Proposal { folders: folders.clone(), base: folders, ..Proposal::default() };
        assert!(same.unchanged());
        f.vault.apply_reorganization(&same).unwrap();
        assert_eq!(f.vault.organization().unwrap().undo, undo, "the undo of the real reorganization stays");
    }

    fn folder_ids(f: &Fixture) -> Vec<String> {
        f.vault.folders().unwrap().into_iter().map(|folder| folder.id).collect()
    }

    #[test]
    fn a_proposal_over_folders_that_changed_since_is_refused_and_folders_made_since_are_kept() {
        let f = Fixture::new("org-stale");
        let open = f.open();
        let (a, b) = (open.meeting("a"), open.meeting("b"));
        f.vault.put_folders(vec![Folder { id: "old".into(), name: "Vieja".into(), parent: None, ..Default::default() }]).unwrap();
        f.vault.update(&a, &Change { folder: Some("old".into()), ..Change::default() }).unwrap();
        f.vault.update(&a, &Change { tags: Some(vec!["presu".into()]), ..Change::default() }).unwrap();
        f.vault.update(&b, &Change { tags: Some(vec!["presupuesto".into()]), ..Change::default() }).unwrap();
        let proposal = arrangement(&f, &a, &b);
        // The person renames the folder that the proposal saw: nothing is overwritten.
        f.vault.put_folders(vec![Folder { id: "old".into(), name: "Renombrada".into(), parent: None, ..Default::default() }]).unwrap();
        assert_eq!(f.vault.apply_reorganization(&proposal), Err(super::super::organize::ORGANIZATION_CHANGED));
        assert_eq!(f.vault.folders().unwrap()[0].name, "Renombrada");
        assert!(!f.vault.organization_view().unwrap().can_undo);
        // A folder made after the proposal (by hand, or by a classification) is not lost.
        f.vault.put_folders(vec![Folder { id: "old".into(), name: "Vieja".into(), parent: None, ..Default::default() }]).unwrap();
        let proposal = arrangement(&f, &a, &b);
        let mut folders = f.vault.folders().unwrap();
        folders.push(Folder { id: "later".into(), name: "Despues".into(), parent: None, ..Default::default() });
        f.vault.put_folders(folders).unwrap();
        f.vault.apply_reorganization(&proposal).unwrap();
        let mut ids = folder_ids(&f);
        ids.sort();
        assert_eq!(ids, ["later", "new1"]);
    }

    /// A meeting that is not in the file: writing it fails after the folders and the other meetings were written.
    fn ghost(f: &Fixture) -> String {
        let id = u64::MAX - 1;
        f.vault.with(|unlocked| {
            unlocked.index.insert(id, Meta { title: "ghost".into(), ..Meta::default() });
            Ok(())
        }).unwrap();
        id_of(id)
    }

    #[test]
    fn a_write_that_fails_midway_puts_memory_and_file_back_as_they_were() {
        let mut f = Fixture::new("org-rollback");
        let (a, b) = (f.open().meeting("a"), f.open().meeting("b"));
        f.vault.put_folders(vec![Folder { id: "old".into(), name: "Vieja".into(), parent: None, ..Default::default() }]).unwrap();
        f.vault.update(&a, &Change { folder: Some("old".into()), tags: Some(vec!["presu".into()]), ..Change::default() }).unwrap();
        f.vault.update(&b, &Change { tags: Some(vec!["presupuesto".into()]), ..Change::default() }).unwrap();
        let before = (f.vault.list(&Filter::default()).unwrap().folders, f.vault.metas().unwrap());
        let mut proposal = arrangement(&f, &a, &b);
        let ghost = ghost(&f);
        proposal.moves.insert(ghost, Some("new1".into()));
        let expected = f.vault.metas().unwrap();
        assert!(f.vault.apply_reorganization(&proposal).is_err());
        assert_eq!(f.vault.metas().unwrap(), expected, "memory is as before");
        assert_eq!(f.vault.folders().unwrap(), before.0);
        assert!(!f.vault.organization_view().unwrap().can_undo);
        assert!(f.vault.organization().unwrap().tag("presu").is_some());
        // The file says the same after a restart.
        f.restart();
        let _open = f.open();
        assert_eq!(f.vault.folders().unwrap(), before.0);
        assert_eq!(f.vault.metas().unwrap(), before.1);
        assert!(!f.vault.organization_view().unwrap().can_undo);
    }

    #[test]
    fn undo_reverts_only_what_is_still_as_the_reorganization_left_it() {
        let f = Fixture::new("org-undo-selective");
        let open = f.open();
        let (a, b, c) = (open.meeting("a"), open.meeting("b"), open.meeting("c"));
        f.vault.put_folders(vec![Folder { id: "old".into(), name: "Vieja".into(), parent: None, ..Default::default() }]).unwrap();
        for id in [&a, &b] {
            f.vault.update(id, &Change { folder: Some("old".into()), ..Change::default() }).unwrap();
        }
        f.vault.update(&a, &Change { tags: Some(vec!["presu".into()]), ..Change::default() }).unwrap();
        f.vault.update(&c, &Change { tags: Some(vec!["presupuesto".into()]), ..Change::default() }).unwrap();
        let proposal = arrangement(&f, &a, &b);
        f.vault.apply_reorganization(&proposal).unwrap();
        // Afterwards the person moves b, a folder is made that holds c, and the series of a learns another folder.
        let mut folders = f.vault.folders().unwrap();
        folders.push(Folder { id: "mine".into(), name: "Mia".into(), parent: None, ..Default::default() });
        folders.push(Folder { id: "empty".into(), name: "Vacia".into(), parent: None, ..Default::default() });
        f.vault.put_folders(folders).unwrap();
        f.vault.update(&b, &Change { folder: Some("mine".into()), ..Change::default() }).unwrap();
        f.vault.update(&c, &Change { folder: Some("mine".into()), ..Change::default() }).unwrap();
        f.vault.undo_reorganization().unwrap();
        let folder_of = |id: &str| f.vault.read(id).unwrap().item.folder;
        assert_eq!(folder_of(&a).as_deref(), Some("old"), "a was still as left, so it goes back");
        assert_eq!(folder_of(&b).as_deref(), Some("mine"), "b was moved since: it stays");
        assert_eq!(folder_of(&c).as_deref(), Some("mine"));
        let mut ids = folder_ids(&f);
        ids.sort();
        assert_eq!(ids, ["empty", "mine", "old"], "what was made after stays; the folder of the reorganization is gone only when empty");
        assert!(f.vault.organization().unwrap().tag("presu").is_some());
        assert!(f.vault.read(&a).unwrap().item.tags.contains(&"presu".to_string()));
    }

    #[test]
    fn undo_keeps_a_folder_of_the_reorganization_that_holds_a_meeting_and_a_folder_that_no_longer_exists_clears_the_id() {
        let f = Fixture::new("org-undo-folders");
        let open = f.open();
        let (a, b) = (open.meeting("a"), open.meeting("b"));
        f.vault.put_folders(vec![Folder { id: "old".into(), name: "Vieja".into(), parent: None, ..Default::default() }]).unwrap();
        f.vault.update(&a, &Change { folder: Some("old".into()), ..Change::default() }).unwrap();
        f.vault.update(&a, &Change { tags: Some(vec!["presu".into()]), ..Change::default() }).unwrap();
        f.vault.update(&b, &Change { tags: Some(vec!["presupuesto".into()]), ..Change::default() }).unwrap();
        f.vault.apply_reorganization(&arrangement(&f, &a, &b)).unwrap();
        // A third meeting lands in the new folder after the reorganization.
        let c = f.open().meeting("c");
        f.vault.update(&c, &Change { folder: Some("new1".into()), ..Change::default() }).unwrap();
        // The person deletes the folder the meetings were in before.
        f.vault.put_folders(f.vault.folders().unwrap().into_iter().filter(|folder| folder.id != "old").collect()).unwrap();
        f.vault.undo_reorganization().unwrap();
        let ids = folder_ids(&f);
        assert!(ids.contains(&"new1".to_string()), "the folder that holds c stays");
        assert!(!ids.contains(&"old".to_string()) || f.vault.read(&a).unwrap().item.folder.as_deref() == Some("old"));
        for id in [&a, &b, &c] {
            let folder = f.vault.read(id).unwrap().item.folder;
            assert!(folder.is_none_or(|folder| ids.contains(&folder)), "no meeting points at a folder that is gone");
        }
    }

    #[test]
    fn undo_puts_back_the_folder_that_a_reorganization_taught_a_series() {
        let f = Fixture::new("org-undo-series");
        let open = f.open();
        let a = call(&open, "Standup", "Standup 16 dic", 100);
        let b = open.meeting("b");
        f.vault.put_folders(vec![Folder { id: "old".into(), name: "Vieja".into(), parent: None, ..Default::default() }]).unwrap();
        f.vault.update(&a, &Change { folder: Some("old".into()), ..Change::default() }).unwrap();
        let key = f.vault.read(&a).unwrap().item.series.clone().expect("a series key");
        f.vault.update(&a, &Change { tags: Some(vec!["presu".into()]), ..Change::default() }).unwrap();
        f.vault.update(&b, &Change { tags: Some(vec!["presupuesto".into()]), ..Change::default() }).unwrap();

        let learned_before = f.vault.organization().unwrap().series.get(&key).cloned();
        f.vault.apply_reorganization(&arrangement(&f, &a, &b)).unwrap();
        assert_eq!(f.vault.organization().unwrap().series.get(&key).and_then(|learned| learned.folder.clone()).as_deref(), Some("new1"));
        f.vault.undo_reorganization().unwrap();
        assert_eq!(f.vault.organization().unwrap().series.get(&key).cloned(), learned_before, "the series is as it was before the reorganization");
    }

    #[test]
    fn a_recurring_series_shares_one_folder_named_by_the_series_that_the_first_meeting_joins_too() {
        let f = Fixture::new("org-series-folder");
        let open = f.open();
        let a = call(&open, "Standup 1", "Standup 16 dic", 100);
        let classify = |id: &str, at: u64| f.vault.apply_classification(id, Language::Es, true, &verdict("other", &[]), Created { tags: [].to_vec(), kind: None }, at).unwrap();
        classify(&a, 1);
        assert_eq!(f.vault.read(&a).unwrap().item.folder, None, "one meeting is not a series yet");
        let b = call(&open, "Standup 2", "Standup 17 dic", 200);
        let c = call(&open, "Standup 3", "Standup 18 dic", 300);
        classify(&b, 2);
        let folder = f.vault.read(&b).unwrap().item.folder.clone();
        assert_eq!(folder_name(&f, &folder).as_deref(), Some("Standup"), "named by the series, not by this call");
        assert_eq!(f.vault.read(&a).unwrap().item.folder, folder, "the first meeting joins it");
        let key = f.vault.read(&b).unwrap().item.series.clone().unwrap();
        assert_eq!(f.vault.organization().unwrap().series.get(&key).and_then(|series| series.folder.clone()), folder, "the series learned its folder");
        classify(&c, 3);
        assert_eq!(f.vault.read(&c).unwrap().item.folder, folder);
        assert_eq!(f.vault.folders().unwrap().iter().filter(|folder| folder.name.starts_with("Standup")).count(), 1, "one folder for the whole series");
    }
}

#[test]
fn the_end_pass_replaces_the_transcript_atomically_and_what_cites_a_line_follows_it() {
    let f = Fixture::new("replace-transcript");
    let id = f.open().meeting("pass");
    for (n, text) in [(1, "hola a todos"), (2, "el lanzamiento es el quince"), (3, "de enero sin falta"), (4, "reviso los precios")].into_iter() {
        f.vault.append_segment(&id, &segment(n, n * 1000, text)).unwrap();
    }
    f.vault.append_formatted(&id, f.vault.stand(&id), &[records::Formatted { id: 1, text: "Hola a todos.".into() }, records::Formatted { id: 4, text: "Reviso los precios.".into() }]).unwrap();
    f.vault.put_summary(&id, f.vault.stand(&id), &json!({ "topics": [{ "title": "Plan", "points": [{ "text": "Fecha", "sources": [2, 3] }] }], "tasks": [{ "text": "Precios", "sources": [4, 9] }] })).unwrap();
    f.vault.edit_meta(&id, |meta| meta.tasks = vec![crate::meetings::model::Task { text: "Precios".into(), sources: vec![2, 4, 3], ..Default::default() }]).unwrap();
    // The summary that the person edited cites lines with its markers too.
    let edited = json!({ "type": "doc", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "Fecha" }, { "type": "source", "attrs": { "ids": [3, 2], "unsourced": false } }, { "type": "source", "attrs": { "ids": [9] } }] }] });
    f.vault.update(&id, &Change { summary_doc: Some(edited.to_string()), ..Change::default() }).unwrap();
    let key = f.key();
    let meeting = meeting_of(&id).unwrap();
    f.vault.with(|unlocked| unlocked.container.append(meeting, records::MARKED, &records::encode(&vec![3u64]))).unwrap();
    // The pass hears lines 2 and 3 as one line (id 2), changes the words of line 4, and keeps line 1 as it was.
    let old = marker("old-words");
    f.vault.append_segment(&id, &segment(4, 4000, &old)).unwrap();
    let lines = f
        .vault
        .replace_transcript(&id, f.vault.transcript_epoch(&id), |current, _| {
            assert_eq!(current.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 2, 3, 4], "the plan reads the newest lines");
            Some(Transcript {
                segments: vec![segment(1, 1000, "hola a todos"), segment(2, 2000, "el lanzamiento es el quince de enero sin falta"), segment(4, 4000, "reviso los precios mañana")],
                moved: BTreeMap::from([(3, 2)]),
            })
        })
        .unwrap()
        .unwrap();
    assert_eq!(lines.len(), 3);
    let doc = f.vault.read(&id).unwrap();
    assert_eq!(doc.segments.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 2, 4]);
    assert_eq!(doc.segments[1].text, "el lanzamiento es el quince de enero sin falta");
    // A formatted line stays only where its line kept its text.
    assert_eq!(doc.formatted.iter().map(|line| line.id).collect::<Vec<_>>(), vec![1]);
    // The citations of line 3 now point to line 2; one that named no line goes.
    let summary = doc.summary.unwrap();
    assert_eq!(summary["topics"][0]["points"][0]["sources"], json!([2]));
    assert_eq!(summary["tasks"][0]["sources"], json!([4]));
    // [2, 4, 3] re-points to [2, 4, 2]: each line is cited once.
    assert_eq!(doc.item.tasks[0].sources, vec![2, 4]);
    assert_eq!(doc.marked, vec![2]);
    let markers: Value = serde_json::from_str(doc.summary_doc.as_deref().unwrap()).unwrap();
    assert_eq!(markers["content"][0]["content"][1]["attrs"]["ids"], json!([2]), "the edited summary follows the line");
    assert_eq!(markers["content"][0]["content"][2]["attrs"]["ids"], json!([]), "a marker of a line that never was cites none");
    // The pass changes no key: the Keychain is not written.
    assert_eq!(f.key(), key);
    // The old words are not in the file any more, and the vault reads the same after a restart.
    assert!(find_in_files(f.folder.path(), old.as_bytes()).is_empty());
    let mut f = f;
    f.restart();
    f.vault.unlock(false).unwrap();
    assert_eq!(f.vault.read(&id).unwrap().segments.len(), 3);
    // A plan that keeps the live text changes nothing.
    let since = f.vault.transcript_epoch(&id);
    assert_eq!(f.vault.replace_transcript(&id, since, |_, _| None).unwrap(), None);
    assert_eq!(f.vault.read(&id).unwrap().segments.len(), 3);
}

#[test]
fn an_end_pass_that_lands_after_keep_only_summary_or_delete_writes_nothing() {
    let f = Fixture::new("replace-after-keep-only");
    let id = f.open().meeting("pass");
    let said = marker("live-words");
    f.vault.append_segment(&id, &segment(1, 1000, &said)).unwrap();
    f.vault.put_summary(&id, f.vault.stand(&id), &json!({ "topics": [{ "title": "Plan", "points": [{ "text": "Fecha", "sources": [1] }] }] })).unwrap();
    f.vault.edit_meta(&id, |meta| meta.improving = true).unwrap();
    // The pass starts, and the person keeps only the summary while it reads.
    let since = f.vault.transcript_epoch(&id);
    f.vault.keep_only_summary(&id).unwrap();
    let heard = marker("heard-again");
    let wrote = f.vault.replace_transcript(&id, since, |_, _| Some(Transcript { segments: vec![segment(1, 1000, &heard)], moved: BTreeMap::new() })).unwrap();
    assert_eq!(wrote, None);
    let doc = f.vault.read(&id).unwrap();
    assert!(doc.summary_only && doc.segments.is_empty() && !doc.improving && !doc.improve_failed);
    assert!(find_in_files(f.folder.path(), heard.as_bytes()).is_empty() && find_in_files(f.folder.path(), said.as_bytes()).is_empty());
    // A summary-only meeting never takes a transcript, even from a pass that began after the keep.
    let after = f.vault.transcript_epoch(&id);
    assert_eq!(f.vault.replace_transcript(&id, after, |_, _| Some(Transcript { segments: vec![segment(1, 1000, &heard)], moved: BTreeMap::new() })).unwrap(), None);
    assert!(f.vault.read(&id).unwrap().segments.is_empty());
    // A deleted meeting: nothing to write, and no error.
    let other = Id(&f.vault).meeting("gone");
    f.vault.append_segment(&other, &segment(1, 0, "texto")).unwrap();
    let since = f.vault.transcript_epoch(&other);
    f.vault.delete(&other).unwrap();
    assert_eq!(f.vault.replace_transcript(&other, since, |_, _| Some(Transcript { segments: vec![segment(1, 0, "otro")], moved: BTreeMap::new() })).unwrap(), None);
}

#[test]
fn the_marks_of_the_end_pass_are_absent_when_false_so_the_last_stable_release_reads_them() {
    // What this build writes: the new fields only when they say something.
    let plain = serde_json::to_value(Meta { title: "t".into(), ..Meta::default() }).unwrap();
    assert!(plain.get("improving").is_none() && plain.get("improveFailed").is_none() && plain.get("improve_failed").is_none(), "{plain}");
    let failed = serde_json::to_value(Meta { improve_failed: true, ..Meta::default() }).unwrap();
    // A record of 1.0.0-beta.43 (no such fields) reads with both false, and a newer one reads back.
    let old: Meta = serde_json::from_value(plain).unwrap();
    assert!(!old.improving && !old.improve_failed);
    let back: Meta = serde_json::from_value(failed).unwrap();
    assert!(back.improve_failed);
}

#[test]
fn a_crash_during_the_end_pass_leaves_the_live_text_and_says_it_was_not_improved() {
    let mut f = Fixture::new("crash-improving");
    let id = f.open().meeting("pass");
    f.vault.append_segment(&id, &segment(1, 0, "texto en vivo")).unwrap();
    f.vault.edit_meta(&id, |meta| {
        meta.transcribing = true;
        meta.improving = true;
    })
    .unwrap();
    f.restart();
    f.vault.unlock(false).unwrap();
    let doc = f.vault.read(&id).unwrap();
    assert!(!doc.improving && doc.improve_failed && !doc.transcribing);
    assert!(doc.losses.is_empty(), "every live line was sealed before the pass began");
    assert_eq!(doc.segments.len(), 1);
}

#[test]
fn a_meeting_that_let_its_transcript_go_takes_no_line_formatted_line_voice_or_summary_made_before() {
    let f = Fixture::new("let-go-writes");
    let open = f.open();
    let id = open.meeting("Contrato");
    f.vault.append_segment(&id, &segment(1, 0, "la clausula es secreta")).unwrap();
    f.vault.put_summary(&id, f.vault.stand(&id), &json!({"overview": "resumen"})).unwrap();
    // A worker read the lines here.
    let (_, before) = f.vault.read_standing(&id).unwrap();
    f.vault.keep_only_summary(&id).unwrap();
    let formatted = [records::Formatted { id: 1, text: "La cláusula es secreta.".into() }];
    assert!(f.vault.append_formatted(&id, before, &formatted).is_err());
    assert!(f.vault.put_summary(&id, before, &json!({"overview": "@{v1} otra"})).is_err(), "a summary in flight does not land over the settled one");
    // Nor does anything made after it: a meeting that keeps only its summary takes no line, mask or voice again.
    let now = f.vault.stand(&id);
    assert_ne!(now, before);
    assert!(f.vault.append_formatted(&id, now, &formatted).is_err());
    assert!(f.vault.put_summary(&id, now, &json!({"overview": "otra"})).is_err());
    assert!(f.vault.append_segment(&id, &segment(2, 1000, "vuelve")).is_err());
    assert!(f.vault.put_voices(&id, &Voices::default()).is_err());
    // What it keeps can still change: the notes are the person's.
    f.vault.put_notes(&id, "notas").unwrap();
    let read = f.vault.read(&id).unwrap();
    assert!(read.segments.is_empty() && read.formatted.is_empty());
    assert_eq!(read.summary.unwrap()["overview"], json!("resumen"));
    // A deleted meeting takes nothing either.
    let gone = open.meeting("Otra");
    let (_, read_before) = f.vault.read_standing(&gone).unwrap();
    f.vault.delete(&gone).unwrap();
    assert!(f.vault.put_summary(&gone, read_before, &json!({})).is_err());
    assert!(f.vault.append_formatted(&gone, read_before, &formatted).is_err());
}

#[test]
fn formatted_lines_of_words_that_the_end_pass_replaced_are_not_written() {
    let f = Fixture::new("stale-format");
    let open = f.open();
    let id = open.meeting("Paso");
    f.vault.append_segment(&id, &segment(1, 0, "hola a todos")).unwrap();
    let before = f.vault.stand(&id);
    f.vault
        .replace_transcript(&id, f.vault.transcript_epoch(&id), |current, _| Some(Transcript { segments: vec![Segment { text: "hola a todas".into(), ..current[0].clone() }], moved: BTreeMap::new() }))
        .unwrap();
    assert!(f.vault.append_formatted(&id, before, &[records::Formatted { id: 1, text: "Hola a todos.".into() }]).is_err());
    f.vault.append_formatted(&id, f.vault.stand(&id), &[records::Formatted { id: 1, text: "Hola a todas.".into() }]).unwrap();
    assert_eq!(f.vault.read(&id).unwrap().formatted.len(), 1);
}

// ---- one document into two, two into one ----

/// A line of a voice, a second long.
fn line(id: u64, start_ms: u64, speaker: &str, text: &str) -> Segment {
    Segment { speaker: Some(speaker.into()), end_ms: start_ms + 1000, ..segment(id, start_ms, text) }
}

fn texts(vault: &Vault, id: &str) -> Vec<(u64, String)> {
    vault.read(id).unwrap().segments.into_iter().map(|line| (line.start_ms, line.text)).collect()
}

/// Two calls in one document: the first until 60 s, the second from 100 s on.
fn two_calls(f: &Fixture) -> String {
    let id = f.vault.create_meeting(Meta { title: "Daily".into(), started_at: 1000, seconds: 120, app: Some("teams".into()), people: vec!["Laura".into(), "Carlos".into()], ..Meta::default() }).unwrap();
    for line in [line(1, 0, "v1", "hola"), line(2, 59_000, "you", "chao"), line(3, 100_000, "v2", "te llamo"), line(4, 110_000, "you", "dime")] {
        f.vault.append_segment(&id, &line).unwrap();
    }
    f.vault.append_formatted(&id, f.vault.stand(&id), &[Formatted { id: 1, text: "Hola.".into() }, Formatted { id: 3, text: "Te llamo.".into() }]).unwrap();
    for (picture, at_ms) in [(1, 5_000), (2, 105_000)] {
        f.vault.put_picture(&id, &PictureInfo { id: picture, at_ms, mime: "image/webp".into(), width: 1, height: 1 }, &[picture as u8; 9]).unwrap();
    }
    let names = [("v1", "Laura"), ("v2", "Carlos")].map(|(voice, name)| (voice.to_owned(), name.to_owned())).into();
    f.vault.put_voices(&id, &Voices { names, ..Voices::default() }).unwrap();
    for voice in ["v1", "v2"] {
        f.vault.put_voiceprint(Some(&id), &Voiceprint { id: voice.into(), embedding: vec![0.5; 4], ..Voiceprint::default() }).unwrap();
    }
    let samples = vec![VoiceSample { meeting: id.clone(), voice: "v2".into(), embedding: vec![0.5; 4] }];
    f.vault.put_voiceprint(None, &Voiceprint { id: "k2".into(), name: Some("Carlos".into()), embedding: vec![0.5; 4], samples, ..Voiceprint::default() }).unwrap();
    f.vault.put_summary(&id, f.vault.stand(&id), &json!({"topics": [{"sources": [1, 3]}], "tasks": [{"text": "Llamar", "sources": [1, 4]}]})).unwrap();
    f.vault.put_notes(&id, "mis notas").unwrap();
    f.vault.update(&id, &Change { mark: Some(crate::meetings::model::MarkLine { segment: 3, marked: true }), ..Change::default() }).unwrap();
    f.vault.edit_meta(&id, |meta| meta.pauses = vec![Pause { start_ms: 60_000, end_ms: 100_000 }]).unwrap();
    id
}

#[test]
fn a_split_puts_each_line_picture_and_voice_in_one_document_with_its_own_clock() {
    let mut f = Fixture::new("split");
    f.open();
    let first = two_calls(&f);
    let second = f.vault.split(&first, 3).unwrap();
    // What is on disk says the same after a restart.
    f.restart();
    f.vault.unlock(false).unwrap();
    assert_eq!(texts(&f.vault, &first), [(0, "hola".into()), (59_000, "chao".into())]);
    assert_eq!(texts(&f.vault, &second), [(0, "te llamo".into()), (10_000, "dime".into())]);
    let (one, two) = (f.vault.read(&first).unwrap(), f.vault.read(&second).unwrap());
    assert_eq!((one.item.started_at, one.item.seconds, two.item.started_at, two.item.seconds), (1000, 60, 1100, 60));
    assert_eq!((one.formatted.len(), two.formatted.len()), (1, 1));
    assert_eq!((one.pictures[0].at_ms, two.pictures[0].at_ms), (5_000, 5_000));
    assert_eq!(f.vault.picture(&second, two.pictures[0].id).unwrap().1.as_slice(), [2; 9]);
    assert_eq!((one.marked.as_slice(), two.marked.as_slice()), ([].as_slice(), [3].as_slice()));
    assert_eq!((one.item.people, two.item.people), (vec!["Laura".to_owned()], vec!["Carlos".to_owned()]));
    assert!(!one.voices.names.contains_key("v2") && !two.voices.names.contains_key("v1"), "no name of someone who was not there");
    assert_eq!((f.vault.voiceprints(Some(&first)).unwrap().len(), f.vault.voiceprints(Some(&second)).unwrap().len()), (1, 1));
    assert!(one.pauses.is_empty() && two.pauses.is_empty(), "the wait between the two calls is in neither");
    assert_eq!(one.notes, "mis notas");
    assert_eq!(one.summary.unwrap()["topics"][0]["sources"], json!([1]), "its sources keep the lines that stay");
    assert_eq!(one.item.tasks[0].sources, [1]);
    assert!(two.summary.is_none() && two.item.title_auto);
    assert!(two.item.title.starts_with("Microsoft Teams "));
    // The saved voice of Carlos was heard in the new document, so a correction there can take it back.
    assert_eq!(f.vault.voiceprints(None).unwrap()[0].samples[0].meeting, second);
}

#[test]
fn a_split_needs_something_on_both_sides_and_a_document_at_rest() {
    let f = Fixture::new("split-refused");
    f.open();
    let id = two_calls(&f);
    assert_eq!(f.vault.split(&id, 1).unwrap_err(), parts::NOTHING_THERE);
    assert_eq!(f.vault.split(&id, 99).unwrap_err(), crate::meetings::NOT_FOUND);
    f.vault.edit_meta(&id, |meta| meta.transcribing = true).unwrap();
    assert_eq!(f.vault.split(&id, 3).unwrap_err(), parts::STILL_WRITING);
    assert_eq!(f.vault.join(&id, &two_calls(&f), None).unwrap_err(), parts::STILL_WRITING);
}

#[test]
fn a_document_that_was_split_joins_again_as_it_was() {
    let mut f = Fixture::new("join-back");
    f.open();
    for from_second in [false, true] {
        let first = two_calls(&f);
        let before = texts(&f.vault, &first);
        let second = f.vault.split(&first, 3).unwrap();
        // Whichever one the person has open keeps its place, and the time decides the order.
        let (kept, other) = if from_second { (&second, &first) } else { (&first, &second) };
        f.vault.join(kept, other, None).unwrap();
        f.restart();
        f.vault.unlock(false).unwrap();
        assert_eq!(texts(&f.vault, kept), before);
        assert_eq!(f.vault.read(other).unwrap_err(), crate::meetings::NOT_FOUND);
        let whole = f.vault.read(kept).unwrap();
        assert_eq!((whole.item.started_at, whole.item.seconds), (1000, 120));
        assert_eq!(whole.pauses, [Pause { start_ms: 60_000, end_ms: 100_000 }]);
        assert_eq!(whole.pictures.iter().map(|picture| picture.at_ms).collect::<std::collections::BTreeSet<_>>(), [5_000, 105_000].into());
        assert_eq!(whole.notes, "mis notas");
        assert_eq!(whole.voices.names.len(), 2);
        let speaker = |text: &str| whole.segments.iter().find(|line| line.text == text).and_then(|line| line.speaker.clone()).unwrap();
        assert_eq!((whole.voices.names[&speaker("hola")].as_str(), whole.voices.names[&speaker("te llamo")].as_str(), speaker("dime").as_str()), ("Laura", "Carlos", "you"));
        assert_eq!(whole.formatted.len(), 2);
        let marked: Vec<&str> = whole.segments.iter().filter(|line| whole.marked.contains(&line.id)).map(|line| line.text.as_str()).collect();
        assert_eq!(marked, ["te llamo"]);
        f.vault.delete(kept).unwrap();
        f.vault.delete_known_voice("k2").unwrap();
    }
}

#[test]
fn a_call_answered_during_a_pause_joins_inside_it_and_the_same_person_is_one_voice() {
    let f = Fixture::new("join-pause");
    f.open();
    let daily = f.vault.create_meeting(Meta { started_at: 1000, seconds: 20, pauses: vec![Pause { start_ms: 10_000, end_ms: 60_000 }], ..Meta::default() }).unwrap();
    let call = f.vault.create_meeting(Meta { started_at: 1020, seconds: 11, ..Meta::default() }).unwrap();
    for (id, line) in [(&daily, line(1, 0, "v1", "empezamos")), (&daily, line(2, 60_000, "v1", "seguimos")), (&call, line(1, 0, "v1", "te llamo")), (&call, line(2, 10_000, "v2", "listo"))] {
        f.vault.append_segment(id, &line).unwrap();
    }
    let named = |voice: &str| Voices { names: [(voice.to_owned(), "Laura".to_owned())].into(), ..Voices::default() };
    f.vault.put_voices(&daily, &named("v1")).unwrap();
    f.vault.put_voices(&call, &named("v2")).unwrap();
    f.vault.join(&daily, &call, Some("resumen de la llamada")).unwrap();
    let whole = f.vault.read(&daily).unwrap();
    let said: Vec<_> = whole.segments.iter().map(|line| (line.start_ms, line.text.as_str(), line.speaker.as_deref().unwrap())).collect();
    assert_eq!(said, [(0, "empezamos", "v1"), (20_000, "te llamo", "v2"), (30_000, "listo", "v1"), (60_000, "seguimos", "v1")]);
    assert_eq!(whole.pauses, [Pause { start_ms: 10_000, end_ms: 20_000 }, Pause { start_ms: 31_000, end_ms: 60_000 }]);
    assert_eq!(whole.item.seconds, 31);
    assert_eq!(whole.notes, "resumen de la llamada", "a summary that nothing writes again is not lost");
}
