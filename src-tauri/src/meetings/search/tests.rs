//! Search with the fake platform: a fake embedding model that makes a vector from the words of a text, and a vault in a
//! folder of its own (fake Keychain, no prompt). The real model is in `real_tests`.

use super::*;
use crate::{
    meetings::{
        model::Folder,
        vault::{Meta, Segment, LOCKED},
    },
    platform::fake,
};
use serde_json::json;
use std::{fs, path::PathBuf};

pub(super) struct Fixture {
    dir: PathBuf,
    pub vault: Arc<Vault>,
    pub store: Arc<ModelStore>,
    pub model: Arc<fake::LanguageModel>,
    pub search: Arc<Search>,
}

impl Fixture {
    /// A device whose vault is open. `with_model` puts the model of search on it.
    pub fn new(name: &str, with_model: bool) -> Self {
        let dir = crate::test_support::fresh_path(&format!("lw-search-{name}"));
        fs::create_dir_all(&dir).unwrap();
        let system = fake::system();
        let vault = Arc::new(Vault::new(dir.join("meetings"), system.secrets, system.verification, system.session_activity));
        vault.unlock(false).unwrap();
        let store = ModelStore::new(dir.join("models"));
        if with_model {
            store.pretend_embedding();
        }
        let model = Arc::new(fake::LanguageModel::default());
        let search = Search::manual(vault.clone(), model.clone(), store.clone());
        Self { dir, vault, store, model, search }
    }

    /// Makes a meeting with one segment for each line, and returns its id.
    pub fn meeting(&self, title: &str, tags: &[&str], lines: &[&str], summary: Option<&[&str]>) -> String {
        let meta = Meta { title: title.into(), started_at: 1_000, tags: tags.iter().map(|tag| tag.to_string()).collect(), ..Meta::default() };
        let id = self.vault.create_meeting(meta).unwrap();
        for (at, text) in lines.iter().enumerate() {
            let id_of_segment = at as u64 + 1;
            self.vault.append_segment(&id, &Segment { id: id_of_segment, start_ms: id_of_segment * 8000, end_ms: id_of_segment * 8000 + 6000, speaker: None, text: (*text).into(), tentative: false, model: None }).unwrap();
        }
        if let Some(items) = summary {
            self.vault.put_summary(&id, self.vault.stand(&id), &json!({ "decisions": items.iter().map(|text| json!({ "text": text, "sources": [1] })).collect::<Vec<_>>() })).unwrap();
        }
        id
    }

    pub fn embedded(&self) -> usize {
        self.model.embedded.lock().unwrap().len()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn find(search: &Search, query: &str) -> Answer {
    search.search(query, &Filter::default()).unwrap()
}

#[test]
fn words_find_a_meeting_and_tell_where_in_it_without_the_model() {
    let f = Fixture::new("words", false);
    let launch = f.meeting("Lanzamiento", &["producto"], &["buenos días a todos", "el lanzamiento queda para el quince de enero", "Laura envía el plan de pruebas"], Some(&["Se lanza el quince de enero"]));
    f.meeting("Equipo de soporte", &[], &["contratamos a una persona nueva"], None);
    let answer = find(&f.search, "quince enero");
    assert!(!answer.meaning, "words only: the model is not on this device");
    assert_eq!(answer.hits.len(), 1);
    let hit = &answer.hits[0];
    assert_eq!(hit.item.id, launch);
    assert!(!hit.meaning && hit.snippet.contains("enero") && !hit.snippet.contains('\n'));
    assert!(matches!(hit.kind, Kind::Summary | Kind::Transcript | Kind::Title));
    // A transcript hit names the first segment of its passage.
    let hit = &find(&f.search, "plan pruebas").hits[0];
    assert_eq!((hit.kind, hit.segment), (Kind::Transcript, Some(1)));
    // The title and the properties are found as well, with accents and case folded.
    assert_eq!(find(&f.search, "LANZAMIENTO").hits[0].kind, Kind::Title);
    assert_eq!(find(&f.search, "producto").hits[0].kind, Kind::Properties);
    assert!(find(&f.search, "xyzzy").hits.is_empty());
}

#[test]
fn an_empty_query_finds_nothing_and_the_answer_is_serialized_for_the_webview() {
    let f = Fixture::new("empty", false);
    f.meeting("Algo", &[], &["una frase"], None);
    for query in ["", "   ", "de la"] {
        assert!(find(&f.search, query).hits.is_empty(), "{query:?}");
    }
    let shape = serde_json::to_value(find(&f.search, "frase")).unwrap();
    assert_eq!(shape["meaning"], false);
    assert_eq!(shape["pending"], 1);
    let hit = &shape["hits"][0];
    assert_eq!((hit["kind"].as_str(), hit["segment"].clone(), hit["meaning"].clone()), (Some("transcript"), json!(1), json!(false)));
    assert!(hit["item"]["id"].is_string() && hit["snippet"].is_string());
}

#[test]
fn the_filter_narrows_the_answer_and_a_folder_includes_the_folders_below_it() {
    let f = Fixture::new("filter", false);
    let a = f.meeting("Reunión de ventas", &["ventas"], &["revisamos las ventas"], None);
    let b = f.meeting("Reunión de equipo", &["equipo"], &["revisamos al equipo"], None);
    f.vault.put_folders(vec![Folder { id: "top".into(), name: "Top".into(), parent: None, ..Default::default() }, Folder { id: "sub".into(), name: "Sub".into(), parent: Some("top".into()), ..Default::default() }]).unwrap();
    f.vault.update(&a, &crate::meetings::model::Change { folder: Some("sub".into()), ..Default::default() }).unwrap();
    let ids = |filter: Filter| f.search.search("reunion", &filter).unwrap().hits.into_iter().map(|hit| hit.item.id).collect::<Vec<_>>();
    assert_eq!(ids(Filter::default()).len(), 2);
    assert_eq!(ids(Filter { tag: Some("equipo".into()), ..Default::default() }), std::slice::from_ref(&b));
    assert_eq!(ids(Filter { folder: Some("top".into()), ..Default::default() }), std::slice::from_ref(&a), "a folder includes its sub folders");
    assert_eq!(ids(Filter { folder: Some("sub".into()), ..Default::default() }), [a]);
    assert!(ids(Filter { from: Some(2_000), ..Default::default() }).is_empty());
    assert_eq!(ids(Filter { to: Some(1_000), ..Default::default() }).len(), 2);
}

#[test]
fn the_index_embeds_what_has_no_vector_once_and_a_change_embeds_only_what_changed() {
    let f = Fixture::new("digest", true);
    let id = f.meeting("Precios", &[], &["subimos el plan anual", "el plan mensual queda igual"], Some(&["Sube el plan anual"]));
    assert_eq!(f.search.index_pending(Duration::from_secs(3600)).unwrap(), 0, "a meeting that changed a moment ago waits");
    assert_eq!(f.search.index_pending(Duration::ZERO).unwrap(), 1);
    let first = f.embedded();
    assert_eq!(first, 3, "the title, the summary and one passage of the transcript");
    assert_eq!(f.vault.embeddings(&id).unwrap().len(), 3);
    assert_eq!(f.search.index_pending(Duration::ZERO).unwrap(), 0, "nothing changed, so no vector is made again");
    assert_eq!(f.embedded(), first);
    // The notes are a new passage: only it is embedded.
    f.vault.update(&id, &crate::meetings::model::Change { notes: Some("Pendiente: avisar a los clientes".into()), ..Default::default() }).unwrap();
    assert_eq!(f.search.index_pending(Duration::ZERO).unwrap(), 1);
    assert_eq!(f.embedded(), first + 1);
    assert_eq!(f.vault.embeddings(&id).unwrap().len(), 4);
    // The title is part of what every passage was made from, so a new title makes them all again.
    f.vault.update(&id, &crate::meetings::model::Change { title: Some("Precios nuevos".into()), ..Default::default() }).unwrap();
    assert_eq!(f.search.index_pending(Duration::ZERO).unwrap(), 1);
    assert_eq!(f.embedded(), first + 1 + 4);
    let texts = f.model.embedded.lock().unwrap();
    assert!(texts.iter().all(|text| text.starts_with("title: ")), "documents are made with the prompt of the model: {texts:?}");
}

#[test]
fn the_query_is_embedded_with_the_prompt_of_the_model_and_the_answer_says_that_meaning_was_used() {
    let f = Fixture::new("meaning", true);
    f.meeting("Seguridad", &[], &["la auditoría encontró dos problemas"], None);
    f.meeting("Presupuesto", &[], &["el presupuesto del año se revisa en marzo"], None);
    let before = find(&f.search, "auditoria");
    assert!(!before.meaning, "no vector exists yet: words only");
    assert_eq!(before.pending, 2);
    f.search.index_pending(Duration::ZERO).unwrap();
    let after = find(&f.search, "auditoria");
    assert!(after.meaning && after.pending == 0);
    assert_eq!(after.hits[0].item.title, "Seguridad");
    assert!(f.model.embedded.lock().unwrap().iter().any(|text| text == "task: search result | query: auditoria"));
    // The words-only path of the same query leaves the meaning out.
    assert!(!f.search.query("auditoria", &Filter::default(), false).unwrap().meaning);
}

#[test]
fn keeping_only_the_summary_leaves_no_vector_made_from_the_transcript() {
    let f = Fixture::new("summary-only", true);
    let id = f.meeting("Contrato", &[], &["la clausula de rescision es secreta", "firmamos el viernes"], Some(&["Se firma el viernes"]));
    f.search.index_pending(Duration::ZERO).unwrap();
    assert_eq!(f.vault.embeddings(&id).unwrap().len(), 3);
    assert!(!find(&f.search, "rescision").hits.is_empty());
    let marker = f.embedded();
    f.vault.keep_only_summary(&id).unwrap();
    assert!(f.vault.embeddings(&id).unwrap().is_empty(), "the vectors of the transcript went with it");
    assert!(find(&f.search, "rescision").hits.is_empty(), "the words of the transcript are gone");
    assert_eq!(find(&f.search, "viernes").hits[0].kind, Kind::Summary);
    assert_eq!(f.search.index_pending(Duration::ZERO).unwrap(), 1);
    let new: Vec<String> = f.model.embedded.lock().unwrap()[marker..].to_vec();
    assert_eq!(new.len(), 2, "the title and the summary only: {new:?}");
    assert!(new.iter().all(|text| !text.contains("rescision") && !text.contains("firmamos")));
    assert_eq!(f.vault.embeddings(&id).unwrap().len(), 2);
}

#[test]
fn vectors_read_from_the_lines_before_keeping_only_the_summary_are_refused() {
    let f = Fixture::new("summary-only-late", true);
    let id = f.meeting("Contrato", &[], &["la clausula de rescision es secreta"], Some(&["Se firma el viernes"]));
    // The indexer read the lines and embeds them while the person keeps only the summary.
    let corpus = f.vault.search_corpus().unwrap();
    let doc = corpus.docs.iter().find(|doc| doc.item.id == id).unwrap().clone();
    assert!(doc.passages.iter().any(|passage| passage.text.contains("rescision")));
    f.vault.keep_only_summary(&id).unwrap();
    let late: Vec<Vector> = (0..doc.passages.len()).map(|place| Vector::new(doc.digest(place), &[1.0, 0.0, 0.0])).collect();
    assert_eq!(f.vault.put_embeddings(&id, doc.epoch, &late), Err(crate::meetings::NOT_FOUND));
    assert!(f.vault.embeddings(&id).unwrap().is_empty(), "no vector of a dropped line comes back");
    // The next pass reads the summary that stands and writes its vectors.
    assert_eq!(f.search.index_pending(Duration::ZERO).unwrap(), 1);
    assert_eq!(f.vault.embeddings(&id).unwrap().len(), 2);
}

#[test]
fn locking_the_vault_clears_the_words_and_a_locked_vault_cannot_be_searched() {
    let f = Fixture::new("lock", true);
    f.meeting("Secreto", &[], &["una frase privada"], None);
    assert!(!find(&f.search, "privada").hits.is_empty());
    assert!(!f.vault.search_index_empty());
    f.vault.lock();
    assert!(f.vault.search_index_empty(), "no word of a meeting stays in memory");
    assert_eq!(f.search.search("privada", &Filter::default()).err(), Some(LOCKED));
    assert_eq!(f.search.index_pending(Duration::ZERO), Ok(0), "indexing never opens the vault");
    f.vault.unlock(false).unwrap();
    assert!(!find(&f.search, "privada").hits.is_empty());
}

#[test]
fn nothing_is_embedded_while_a_recording_runs_or_without_the_model() {
    let f = Fixture::new("recording", true);
    f.meeting("En curso", &[], &["se graba ahora"], None);
    let guard = f.vault.recording();
    assert_eq!(f.search.index_pending(Duration::ZERO), Ok(0));
    assert_eq!(f.embedded(), 0);
    drop(guard);
    assert_eq!(f.search.index_pending(Duration::ZERO), Ok(1));
    let without = Fixture::new("no-model", false);
    without.meeting("Sin modelo", &[], &["una frase"], None);
    assert_eq!(without.search.index_pending(Duration::ZERO), Ok(0));
    assert_eq!(without.embedded(), 0);
}

#[test]
fn a_helper_that_fails_makes_the_answer_words_only_and_waits_before_it_tries_again() {
    struct Broken;
    impl LanguageModel for Broken {
        fn open(&self, _: std::fs::File) -> Result<Box<dyn crate::platform::Writing>, Code> {
            Err("no")
        }
        fn open_embedding(&self, _: std::fs::File) -> Result<Box<dyn Embedding>, Code> {
            Err("meetingsModelLoadFailed")
        }
    }
    let f = Fixture::new("broken", true);
    f.meeting("Algo", &[], &["una frase con palabras"], None);
    let search = Search::manual(f.vault.clone(), Arc::new(Broken), f.store.clone());
    assert_eq!(search.index_pending(Duration::ZERO), Err("meetingsModelLoadFailed"));
    assert_eq!(search.index_pending(Duration::ZERO), Err(FAILED), "no new try before the wait is over");
    let answer = search.search("palabras", &Filter::default()).unwrap();
    assert_eq!((answer.hits.len(), answer.meaning), (1, false));
}

#[test]
fn a_long_prompt_is_cut_at_a_character() {
    let long = "é".repeat(MAX_EMBED_TEXT);
    let cut = clip(&long);
    assert!(cut.len() <= MAX_EMBED_TEXT && long.starts_with(&cut));
    assert_eq!(clip("corto"), "corto");
}
