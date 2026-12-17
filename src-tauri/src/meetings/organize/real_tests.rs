//! A reorganization on the real local engine: Gemma 4 E4B (compact, Q4_0) through steps B to D on a realistic library of 40
//! meetings, and the whole run (classification first) on a library of one meeting with no type, tags or folder. It skips, with a line on standard error, when the file is not in `~/.cache/lazy-worker-poc/models` or when this
//! system has no adapter. Run it with `npm run test:models`, or alone with
//! `cargo test --manifest-path src-tauri/Cargo.toml organize::real_tests -- --ignored --nocapture`.

use super::{organizer, reorganize::{self, Proposal}, series_key, tags::Origin, Organization};
use crate::{
    meetings::{
        engine::local::Local,
        export::Language,
        model::Folder,
        models::ModelStore,
        settings::SummaryLanguage,
        summary::{people::Roster, prompt::Summary},
        vault::{Meta, Segment},
    },
    platform,
};
use std::{collections::BTreeMap, fmt::Write, path::PathBuf, time::Instant};

const MODEL: &str = "gemma-4-E4B-it-Q4_0.gguf";

fn cached_model() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("HOME")?).join(".cache/lazy-worker-poc/models/gemma-4-e4b").join(MODEL);
    path.exists().then_some(path)
}

fn folder(id: &str, name: &str) -> Folder {
    Folder { id: id.into(), name: name.into(), parent: None, types: Vec::new(), auto: false }
}

/// Two teams' dailies, retros, refinements, plannings, reviews, calls with three clients, 1:1s, and a few meetings with no
/// type. "Dailies" holds part of one daily series and "Clientes" two Acme calls; a 1:1 sits in "Clientes" because the
/// person put it there.
/// The folders, the meetings, the registry, and an overview for each meeting.
type Sample = (Vec<Folder>, Vec<(String, Meta)>, Organization, BTreeMap<String, String>);
/// (title, call window, type, tags, folder, overview)
type Row<'a> = (String, Option<String>, Option<&'a str>, Vec<&'a str>, Option<&'a str>, String);

fn library() -> Sample {
    let folders = vec![folder("fdailies", "Dailies"), folder("fclientes", "Clientes")];
    let mut rows: Vec<Row> = Vec::new();
    for day in 1..=6 {
        rows.push((format!("Daily SOS · {day} dic"), Some(format!("Daily SOS {day} dic")), Some("daily"), vec!["sprint"], (day <= 3).then_some("fdailies"), "Equipo SOS: avances de ayer, plan de hoy y bloqueos del sprint.".into()));
    }
    for day in 1..=5 {
        rows.push((format!("Standup Pagos · {day} dic"), Some(format!("Standup Pagos {day} dic")), Some("daily"), vec!["pagos"], None, "Equipo de pagos: estado de la pasarela, incidencias y bloqueos.".into()));
    }
    for sprint in 11..=13 {
        rows.push((format!("Retro sprint {sprint}"), Some(format!("Retro sprint {sprint}")), Some("retro"), vec!["sprint"], None, "Qué salió bien, qué mejorar y acciones para el próximo sprint.".into()));
    }
    for week in 1..=3 {
        rows.push((format!("Refinamiento backlog {week}"), Some(format!("Refinamiento backlog {week}")), Some("refinement"), vec!["backlog"], None, "Estimación de historias y criterios de aceptación del backlog.".into()));
    }
    for sprint in 12..=13 {
        rows.push((format!("Planning sprint {sprint}"), Some(format!("Planning sprint {sprint}")), Some("planning"), vec!["sprint"], None, "Objetivo del sprint y compromiso de historias del equipo.".into()));
    }
    for sprint in 12..=13 {
        rows.push((format!("Sprint review {sprint}"), Some(format!("Sprint review {sprint}")), Some("review"), vec!["sprint"], None, "Demo de lo terminado en el sprint a los interesados.".into()));
    }
    let clients: [(&str, &str, [&str; 4]); 3] = [
        ("Acme", "acme", ["Acme: propuesta comercial", "Acme: revisión del contrato", "Acme: kickoff del proyecto", "Acme: seguimiento de la integración"]),
        ("Globex", "globex", ["Globex: descubrimiento", "Globex: demo del producto", "Globex: precios y licencias", ""]),
        ("Initech", "initech", ["Initech: reunión inicial", "Initech: requisitos de reportes", "Initech: migración de datos", ""]),
    ];
    for (name, tag, titles) in clients {
        for (at, title) in titles.iter().filter(|title| !title.is_empty()).enumerate() {
            let place = (name == "Acme" && at < 2).then_some("fclientes");
            // One call of each client has no type yet: only its tag and its overview say whose it is.
            let kind = if at == 1 { None } else { Some("client") };
            rows.push((title.to_string(), None, kind, vec![tag], place, format!("Llamada con el cliente {name}: {}.", title.split(": ").nth(1).unwrap_or(title))));
        }
    }
    for (person, count) in [("Laura", 3), ("Pedro", 2)] {
        for at in 1..=count {
            rows.push((format!("1:1 {person} · semana {at}"), Some(format!("1:1 {person}")), Some("one-to-one"), vec![], None, format!("Conversación uno a uno con {person}: carga de trabajo, objetivos y feedback.")));
        }
    }
    rows.push(("Revisión de presupuesto Q1".into(), None, None, vec!["finanzas"], None, "Revisión del presupuesto del trimestre con finanzas.".into()));
    rows.push(("Entrevista candidato backend".into(), None, Some("interview"), vec![], None, "Entrevista técnica a un candidato para el equipo de backend.".into()));
    rows.push(("Charla de seguridad".into(), None, None, vec![], None, "Charla interna sobre buenas prácticas de seguridad.".into()));
    rows.push(("Demo interna del producto".into(), None, None, vec![], None, "Demo interna de las novedades del producto para toda la empresa.".into()));
    let mut org = Organization::default();
    let mut metas = Vec::new();
    let mut overviews = BTreeMap::new();
    for (at, (title, window, kind, tags, place, overview)) in rows.into_iter().enumerate() {
        for tag in &tags {
            org.ensure_tag(tag, Origin::User);
        }
        let id = format!("m{at:02}");
        let meta = Meta {
            title,
            series: window.as_deref().and_then(series_key),
            window_title: window,
            kind: kind.map(str::to_owned),
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            folder: place.map(str::to_owned),
            started_at: 1_764_547_200 + at as u64 * 86_400,
            ..Meta::default()
        };
        overviews.insert(id.clone(), overview);
        metas.push((id, meta));
    }
    // The person put the first 1:1 with Laura in "Clientes".
    let laura = metas.iter_mut().find(|(_, meta)| meta.title.starts_with("1:1 Laura · semana 1")).unwrap();
    laura.1.folder = Some("fclientes".into());
    laura.1.placed_by_hand = true;
    (folders, metas, org, overviews)
}

/// The tree and where each meeting would be, to read.
fn tree(proposal: &Proposal, metas: &[(String, Meta)]) -> String {
    let mut out = String::new();
    let after = |id: &str, meta: &Meta| proposal.moves.get(id).cloned().unwrap_or_else(|| meta.folder.clone());
    let titles = |folder: Option<&str>| metas.iter().filter(|(id, meta)| after(id, meta).as_deref() == folder).map(|(id, meta)| format!("{}{}", meta.title, if proposal.moves.contains_key(id) { " *" } else { "" })).collect::<Vec<_>>();
    for top in proposal.folders.iter().filter(|folder| folder.parent.is_none()) {
        let _ = writeln!(out, "{} [{}]: {}", top.name, top.id, titles(Some(&top.id)).join(" | "));
        for child in proposal.folders.iter().filter(|folder| folder.parent.as_deref() == Some(top.id.as_str())) {
            let _ = writeln!(out, "  {} [{}]: {}", child.name, child.id, titles(Some(&child.id)).join(" | "));
        }
    }
    let _ = writeln!(out, "(no folder): {}", titles(None).join(" | "));
    let _ = writeln!(out, "moves {} · merges {:?} · left out {} · unchanged {}", proposal.moves.len(), proposal.merges, proposal.left_out, proposal.unchanged());
    out
}

/// What applying does to the library, in memory: the tree, the moves (marked as the reorganization's), and the merges.
fn apply(proposal: &Proposal, metas: &mut [(String, Meta)], org: &mut Organization) -> Vec<Folder> {
    for (id, meta) in metas.iter_mut() {
        if let Some(folder) = proposal.moves.get(id) {
            meta.folder = folder.clone();
            meta.reorganized = true;
        }
        for merge in &proposal.merges {
            for tag in &mut meta.tags {
                if *tag == merge.from {
                    *tag = merge.into.clone();
                }
            }
        }
    }
    for merge in &proposal.merges {
        org.merge_tags(&merge.from, &merge.into);
    }
    proposal.folders.clone()
}

/// The checks every proposal passes: valid, every meeting in one folder of the tree (or none), two levels, and the meeting
/// that the person placed where they put it.
fn sound(proposal: &Proposal, metas: &[(String, Meta)]) {
    assert!(proposal.validate().is_ok());
    assert!(Folder::validate_tree(&proposal.folders).is_ok(), "a valid tree");
    let ids: Vec<&str> = proposal.folders.iter().map(|folder| folder.id.as_str()).collect();
    assert!(proposal.folders.iter().all(|folder| folder.parent.as_deref().is_none_or(|parent| proposal.folders.iter().any(|top| top.id == parent && top.parent.is_none()))), "two levels");
    for (id, meta) in metas {
        let after = proposal.moves.get(id).cloned().unwrap_or_else(|| meta.folder.clone());
        assert!(after.as_deref().is_none_or(|folder| ids.contains(&folder)), "{} is in a folder of the tree", meta.title);
        if meta.placed_by_hand {
            assert!(!proposal.moves.contains_key(id), "what the person placed stays: {}", meta.title);
        }
    }
    assert!(proposal.moves.keys().all(|id| metas.iter().any(|(known, _)| known == id)), "only meetings of the library move");
}

#[test]
#[ignore = "runs the real models, alone: npm run test:models"]
fn the_local_model_reorganizes_a_realistic_library_and_a_second_run_changes_nothing() {
    let Some(cached) = cached_model() else {
        eprintln!("skipped: {MODEL} is not in ~/.cache/lazy-worker-poc/models");
        return;
    };
    let dir = crate::test_support::fresh_path("lw-real-reorganize");
    std::fs::create_dir_all(dir.join("engine")).unwrap();
    if std::fs::hard_link(&cached, dir.join("engine").join(MODEL)).is_err() {
        eprintln!("skipped: the cached model cannot be linked into the test folder here");
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let engine = Local::new(platform::system().language_model, ModelStore::new_for(dir.clone(), Some(16 << 30)));
    let (folders, mut metas, mut org, overviews) = library();
    let language = Language::Es;
    let criteria = reorganize::base_criteria(language);
    let mut report = String::new();
    let mut count = 0;
    let mut run = |label: &str, extra: &str, folders: &[Folder], metas: &[(String, Meta)], org: &Organization, report: &mut String| -> Result<Proposal, crate::platform::Code> {
        let lines = |ids: &[String], metas: &[(String, Meta)], org: &Organization| {
            Ok(metas.iter().filter(|(id, _)| ids.contains(id)).map(|(id, meta)| (meta.started_at, id.clone(), reorganize::line(id, meta, folders, org, language, overviews.get(id).map(String::as_str)))).collect())
        };
        // This library has no summaries: its meetings with no type stay so, and steps B to D are what it measures.
        let typing = organizer::Typing { read: &|_| None, summary_language: SummaryLanguage::Es, similar: &|_, _| None };
        let started = Instant::now();
        let mut new_id = || {
            count += 1;
            format!("new{count:02}")
        };
        let proposal = organizer::plan(&engine, criteria, extra, language, organizer::Library { folders, metas, org }, &lines, &typing, &mut new_id)?;
        let text = format!("== {label} ({:.0} s) ==\n{}", started.elapsed().as_secs_f32(), tree(&proposal, metas));
        eprintln!("{text}");
        report.push_str(&text);
        report.push('\n');
        sound(&proposal, metas);
        Ok(proposal)
    };
    let first = match run("first run, no instructions", "", &folders, &metas, &org, &mut report) {
        Ok(proposal) => proposal,
        Err(code) => {
            eprintln!("skipped: the local engine cannot run here ({code})");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
    };
    assert!(!first.unchanged(), "a library with loose meetings gets a proposal");
    let after = apply(&first, &mut metas, &mut org);
    let second = run("second run, no instructions, after applying the first", "", &after, &metas, &org, &mut report).expect("the second run");
    let made = second.folders.iter().filter(|folder| !after.iter().any(|known| known.id == folder.id)).count();
    let clients = run("run with \"una carpeta por cliente\"", "una carpeta por cliente", &after, &metas, &org, &mut report).expect("the run with instructions");
    if let Ok(path) = std::env::var("LW_REORGANIZE_REPORT") {
        let _ = std::fs::write(path, &report);
    }
    let _ = std::fs::remove_dir_all(&dir);
    // A second run on what the first left changes nothing, or almost nothing: no new folder, a few meetings at most.
    assert!(second.unchanged() || (made == 0 && second.moves.len() <= 3), "the second run churns: {} moves, {made} new folders", second.moves.len());
    // The instruction changes only what it covers: a folder that holds no client call keeps its id, name and parent.
    let client_tags = ["acme", "globex", "initech"];
    for before in &after {
        let holds_clients = metas.iter().any(|(_, meta)| meta.folder.as_deref() == Some(before.id.as_str()) && meta.tags.iter().any(|tag| client_tags.contains(&tag.as_str())));
        if holds_clients {
            continue;
        }
        let now = clients.folders.iter().find(|folder| folder.id == before.id).unwrap_or_else(|| panic!("{} stays", before.name));
        assert_eq!((&now.name, &now.parent), (&before.name, &before.parent), "{} stays as it was", before.name);
    }
    // The run's instruction gives each client a folder that holds its calls.
    for (name, tag) in [("acme", "acme"), ("globex", "globex"), ("initech", "initech")] {
        let folder = clients.folders.iter().find(|folder| crate::meetings::organize::normalize(&folder.name).contains(name)).unwrap_or_else(|| panic!("a folder for {name}"));
        let calls: Vec<&(String, Meta)> = metas.iter().filter(|(_, meta)| meta.tags.iter().any(|known| known == tag)).collect();
        let inside = calls.iter().filter(|(id, meta)| clients.moves.get(id).cloned().unwrap_or_else(|| meta.folder.clone()).as_deref() == Some(folder.id.as_str())).count();
        assert!(inside * 2 > calls.len(), "most calls of {name} are in its folder: {inside} of {}", calls.len());
    }
}

/// The library of the owner's first real meeting: one Teams call with a generic window name, no type, no tags, no folder.
fn single() -> (Vec<(String, Meta)>, Summary, Vec<Segment>) {
    let meta = Meta { title: "Reunión de Teams".into(), window_title: Some("Reunión de Teams".into()), title_auto: true, started_at: 1_765_872_000, seconds: 1500, ..Meta::default() };
    let line = |id: u64, speaker: &str, text: &str| Segment { id, start_ms: id * 20_000, end_ms: id * 20_000 + 15_000, speaker: Some(speaker.into()), text: text.into(), tentative: false, model: None };
    let segments = vec![
        line(1, "v1", "Buenos días, empezamos la daily del equipo RFID. Cada uno cuenta qué hizo ayer, qué hará hoy y si tiene bloqueos."),
        line(2, "you", "Ayer terminé la integración del POS con el servicio de inventario RFID; hoy sigo con las pruebas de UAT."),
        line(3, "v2", "Yo revisé las antenas de la tienda piloto: dos lectores pierden etiquetas en la zona de cajas, hoy los recalibro."),
        line(4, "v3", "En los logs de los microservicios vi timeouts del servicio de lecturas RFID cuando hay muchas etiquetas a la vez."),
        line(5, "v1", "Bloqueo: UAT no puede avanzar hasta que el POS reciba bien las lecturas de las antenas."),
        line(6, "v3", "Hoy agrego trazas en los logs de los microservicios para ver dónde se pierden las lecturas RFID."),
        line(7, "you", "Coordino con el cliente la fecha de UAT del POS cuando esté arreglado lo de las antenas."),
    ];
    let summary: Summary = serde_json::from_value(serde_json::json!({
        "version": 2,
        "overview": "Daily standup del equipo de RFID para retail: avances de la integración del POS con el inventario RFID, la calibración de antenas en la tienda piloto, timeouts en los logs de los microservicios y el bloqueo de las pruebas de UAT.",
        "topics": [
            {"title": "Integración POS y UAT", "points": [
                {"text": "@{you} terminó la integración del POS con el inventario RFID y sigue con las pruebas de UAT.", "kind": "point", "sources": [2]},
                {"text": "UAT queda bloqueado hasta que el POS reciba bien las lecturas.", "kind": "blocker", "sources": [5, 7]}]},
            {"title": "Antenas RFID", "points": [
                {"text": "Dos lectores de la zona de cajas pierden etiquetas; @{v2} los recalibra hoy.", "kind": "point", "sources": [3, 5]}]},
            {"title": "Logs de microservicios", "points": [
                {"text": "Timeouts del servicio de lecturas RFID con muchas etiquetas; @{v3} agrega trazas.", "kind": "point", "sources": [4, 6]}]}],
        "tasks": [{"text": "Recalibrar los lectores de la zona de cajas", "owner": "@{v2}", "due": "hoy", "sources": [3]}]
    })).unwrap();
    (vec![("m00".to_owned(), meta)], summary, segments)
}

#[test]
#[ignore = "runs the real models, alone: npm run test:models"]
fn the_local_model_gives_a_single_meeting_a_type_tags_and_a_folder() {
    let Some(cached) = cached_model() else {
        eprintln!("skipped: {MODEL} is not in ~/.cache/lazy-worker-poc/models");
        return;
    };
    let dir = crate::test_support::fresh_path("lw-real-reorganize-single");
    std::fs::create_dir_all(dir.join("engine")).unwrap();
    if std::fs::hard_link(&cached, dir.join("engine").join(MODEL)).is_err() {
        eprintln!("skipped: the cached model cannot be linked into the test folder here");
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let engine = Local::new(platform::system().language_model, ModelStore::new_for(dir.clone(), Some(16 << 30)));
    let (metas, summary, segments) = single();
    let org = Organization::default();
    let mut report = String::new();
    for language in [Language::Es, Language::En] {
        let lines = |ids: &[String], metas: &[(String, Meta)], org: &Organization| {
            Ok(metas.iter().filter(|(id, _)| ids.contains(id)).map(|(id, meta)| (meta.started_at, id.clone(), reorganize::line(id, meta, &[], org, language, summary.overview.as_deref()))).collect())
        };
        let read = |_: &str| Some(organizer::Reading { summary: summary.clone(), segments: segments.clone(), roster: Roster::default() });
        let typing = organizer::Typing { read: &read, summary_language: SummaryLanguage::AsSpoken, similar: &|_, _| None };
        let mut count = 0;
        let mut new_id = || {
            count += 1;
            format!("new{count:02}")
        };
        let started = Instant::now();
        let proposal = match organizer::plan(&engine, reorganize::base_criteria(language), "", language, organizer::Library { folders: &[], metas: &metas, org: &org }, &lines, &typing, &mut new_id) {
            Ok(proposal) => proposal,
            Err(code) => {
                eprintln!("skipped: the local engine cannot run here ({code})");
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
        };
        let given = proposal.classified.get("m00").cloned().unwrap_or_default();
        let text = format!("== one meeting, {language:?} ({:.0} s) ==\nclassified: {:?}\n{}", started.elapsed().as_secs_f32(), given, tree(&proposal, &metas));
        eprintln!("{text}");
        report.push_str(&text);
        report.push('\n');
        sound(&proposal, &metas);
        assert!(!proposal.unchanged(), "a single meeting with nothing gets a proposal");
        assert!(given.kind.is_some(), "the meeting gets a type: {given:?}");
        assert!(!given.tags.is_empty(), "the meeting gets tags: {given:?}");
        let folder = proposal.moves.get("m00").cloned().flatten().unwrap_or_else(|| panic!("the meeting gets a folder\n{text}"));
        assert!(proposal.folders.iter().any(|known| known.id == folder), "its folder is in the tree");
    }
    if let Ok(path) = std::env::var("LW_REORGANIZE_SINGLE_REPORT") {
        let _ = std::fs::write(path, &report);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
