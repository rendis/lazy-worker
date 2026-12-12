//! The checks of `poc/meetings/p3-vault` (backend B), as `cargo test` runs them, and the checks of the lock around it.
//! They use only fake platform adapters (no Keychain, no Touch ID prompt) and real files in a folder of their own.

use super::*;
use crate::meetings::settings::Retention;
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
    Segment { id, start_ms, end_ms: start_ms + 900, speaker: None, text: text.into() }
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
            f.vault.put_summary(&id, &json!({"text": "kept"})).unwrap();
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
    assert!(f.vault.name_from_window(&id, "Weekly sync").unwrap());
    assert!(!f.vault.name_from_window(&id, "Weekly sync").unwrap(), "the same name changes nothing");
    assert!(!f.vault.suggest_title(&id, "Lanzamiento de enero").unwrap(), "the meeting's own name stays the proposal");
    let item = f.vault.read(&id).unwrap().item;
    assert_eq!((item.title.as_str(), item.suggested_title.as_deref()), ("teams 2026-12-07 10:00", Some("Weekly sync")));
    // The person's own title is never offered a replacement.
    let own = f.open().0.create_meeting(Meta { title: "Mine".into(), ..Meta::default() }).unwrap();
    f.vault.name_from_window(&own, "Weekly sync").unwrap();
    assert_eq!(f.vault.read(&own).unwrap().item.suggested_title, None);
}

#[test]
fn a_meeting_round_trips_through_a_restart() {
    let mut f = Fixture::new("roundtrip");
    let id = f.open().meeting("Weekly");
    f.vault.append_segment(&id, &segment(2, 2000, "second")).unwrap();
    f.vault.append_segment(&id, &segment(1, 1000, "first")).unwrap();
    f.vault.append_segment(&id, &Segment { speaker: Some("v1".into()), ..segment(2, 2000, "second, fixed") }).unwrap();
    f.vault.put_summary(&id, &json!({"items": [{"text": "decided", "sources": [1]}]})).unwrap();
    f.vault.put_notes(&id, "old notes").unwrap();
    f.vault.put_notes(&id, "new notes").unwrap();
    let picture = PictureInfo { id: 7, at_ms: 1500, mime: "image/png".into(), width: 0, height: 0 };
    f.vault.put_picture(&id, &picture, &vec![9u8; 6000]).unwrap();
    f.vault.put_voiceprint(Some(&id), &Voiceprint { id: "v1".into(), name: None, embedding: vec![0.5; 4] }).unwrap();
    f.vault.put_voiceprint(None, &Voiceprint { id: "v1".into(), name: Some("Laura".into()), embedding: vec![0.25; 4] }).unwrap();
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

fn folder_of(id: &str, name: &str) -> crate::meetings::model::Folder {
    crate::meetings::model::Folder { id: id.into(), name: name.into(), parent: None }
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
        inner.as_mut().unwrap().container.rewrite(Rewrite { key: next.copy(), recovery: None, rekey: None, supersede: &[] }).unwrap();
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
    f.vault.put_summary(&target, &json!({"text": "the summary"})).unwrap();
    f.vault.put_notes(&target, "my notes").unwrap();
    f.vault.put_picture(&target, &PictureInfo { id: 1, at_ms: 0, mime: "image/png".into(), width: 0, height: 0 }, &[3u8; 5000]).unwrap();
    f.vault.put_voiceprint(Some(&target), &Voiceprint { id: "v".into(), name: None, embedding: vec![1.0; 8] }).unwrap();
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
    assert_eq!(container.rewrite(Rewrite { key: SecretKey::random(), recovery: None, rekey: None, supersede: &[] }), Err(container::READ_ONLY));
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
    container.rewrite(Rewrite { key: SecretKey::random(), recovery: None, rekey: None, supersede: records::REPLACED }).unwrap();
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
    f.vault.put_summary(&id, &json!({"text": text})).unwrap();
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
    assert_eq!(platform::core_dump_limit(), (0, 0));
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
    f.vault.put_summary(&id, &summary("Review prices")).unwrap();
    // Until the person edits the items, they are the model's, and they follow its next summary.
    assert_eq!(f.vault.read(&id).unwrap().item.tasks.iter().map(|task| task.text.as_str()).collect::<Vec<_>>(), ["Review prices"]);
    f.vault.put_summary(&id, &summary("Review the new prices")).unwrap();
    assert_eq!(f.vault.read(&id).unwrap().item.tasks[0].text, "Review the new prices");

    // The person edits the text, a task, the people and the notes: all of it round-trips, also over a restart.
    let doc = json!({"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "my words"}]}]}).to_string();
    let mut task = f.vault.read(&id).unwrap().item.tasks[0].clone();
    task.done = true;
    let change = Change { summary_doc: Some(doc.clone()), tasks: Some(vec![task]), people: Some(vec!["Laura".into()]), notes: Some("notes".into()), ..Change::default() };
    f.vault.update(&id, &change).unwrap();
    f.vault.put_summary(&id, &summary("A third summary")).unwrap();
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
    let folder = |id: &str, parent: Option<&str>| Folder { id: id.into(), name: id.into(), parent: parent.map(str::to_string) };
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
fn a_folder_tree_from_the_webview_is_checked() {
    let folder = |id: &str, parent: Option<&str>| Folder { id: id.into(), name: "name".into(), parent: parent.map(str::to_string) };
    assert!(Folder::validate_tree(&[folder("a", None), folder("b", Some("a"))]).is_ok());
    assert!(Folder::validate_tree(&[folder("a", Some("b")), folder("b", Some("a"))]).is_err(), "a cycle");
    assert!(Folder::validate_tree(&[folder("a", Some("a"))]).is_err(), "its own parent");
    assert!(Folder::validate_tree(&[folder("a", Some("missing"))]).is_err());
    assert!(Folder::validate_tree(&[folder("a", None), folder("a", None)]).is_err(), "two with one id");
    assert!(Folder::validate_tree(&[Folder { id: "a".into(), name: "  ".into(), parent: None }]).is_err());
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
    vault.put_summary(&id, &json!({"text": "kept"})).unwrap();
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
    assert_eq!((f.vault.own_title(&id), f.vault.suggested_title(&id)), (Some("Launch plan".to_string()), None));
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
