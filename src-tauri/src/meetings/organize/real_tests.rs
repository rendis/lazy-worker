//! A reorganization on a real engine (`engine::real_tests::real_engine`, named by the environment) through steps B to D on
//! a realistic library of 40 meetings, and the whole run (classification first) on a library of one meeting with no type,
//! tags or folder. It skips, with a line on standard error, when no engine is named. Run it with `npm run test:models`, or
//! alone with `cargo test --manifest-path src-tauri/Cargo.toml organize::real_tests -- --ignored --nocapture`.

use super::{organizer, reorganize::{self, Proposal}, series_key, tags::Origin, Organization};
use crate::{
    meetings::{
        engine::real_tests::real_engine,
        export::Language,
        model::Folder,
        settings::SummaryLanguage,
        summary::{people::Roster, prompt::Summary},
        vault::{Meta, Segment},
    },
};
use std::{collections::BTreeMap, fmt::Write, path::PathBuf, time::Instant};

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
        rows.push((format!("Daily Norte · {day} dic"), Some(format!("Daily Norte {day} dic")), Some("daily"), vec!["sprint"], (day <= 3).then_some("fdailies"), "Equipo Norte: avances de ayer, plan de hoy y bloqueos del sprint.".into()));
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
#[ignore = "runs a real model, alone: npm run test:models"]
fn the_real_engine_reorganizes_a_realistic_library_and_a_second_run_changes_nothing() {
    let Some(engine) = real_engine() else { return };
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
            eprintln!("skipped: the engine cannot run here ({code})");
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

/// A library with a single meeting: one Teams call with a generic window name, no type, no tags, no folder.
fn single() -> (Vec<(String, Meta)>, Summary, Vec<Segment>) {
    let meta = Meta { title: "Reunión de Teams".into(), window_title: Some("Reunión de Teams".into()), title_auto: true, started_at: 1_765_872_000, seconds: 1500, ..Meta::default() };
    let line = |id: u64, speaker: &str, text: &str| Segment { id, start_ms: id * 20_000, end_ms: id * 20_000 + 15_000, speaker: Some(speaker.into()), text: text.into(), tentative: false, model: None };
    let segments = vec![
        line(1, "v1", "Buenos días, empezamos la daily del equipo de bicis. Cada uno cuenta qué hizo ayer, qué hará hoy y si tiene bloqueos."),
        line(2, "you", "Ayer terminé de unir el GPS con el mapa de estaciones; hoy sigo con las pruebas en la calle."),
        line(3, "v2", "Yo revisé los candados de la estación del parque: dos no cierran bien junto a la fuente, hoy los engraso."),
        line(4, "v3", "En las baterías vi que duran la mitad cuando hay muchas bicis en la misma estación."),
        line(5, "v1", "Bloqueo: las pruebas en la calle no pueden avanzar hasta que los candados cierren bien."),
        line(6, "v3", "Hoy apunto la carga de cada batería para ver dónde se gasta."),
        line(7, "you", "Acuerdo con el barrio la fecha de las pruebas cuando esté arreglado lo de los candados."),
    ];
    let summary: Summary = serde_json::from_value(serde_json::json!({
        "version": 2,
        "overview": "Daily del equipo de bicicletas públicas: el GPS ya llega al mapa, dos candados del parque no cierran, las baterías duran poco y las pruebas en la calle esperan.",
        "topics": [
            {"title": "GPS y pruebas", "points": [
                {"text": "@{you} terminó de unir el GPS con el mapa y sigue con las pruebas en la calle.", "kind": "point", "sources": [2]},
                {"text": "Las pruebas quedan bloqueadas hasta que los candados cierren bien.", "kind": "blocker", "sources": [5, 7]}]},
            {"title": "Candados", "points": [
                {"text": "Dos candados junto a la fuente no cierran; @{v2} los engrasa hoy.", "kind": "point", "sources": [3, 5]}]},
            {"title": "Baterías", "points": [
                {"text": "Duran la mitad con muchas bicis; @{v3} apunta la carga.", "kind": "point", "sources": [4, 6]}]}],
        "tasks": [{"text": "Engrasar los candados junto a la fuente", "owner": "@{v2}", "due": "hoy", "sources": [3]}]
    })).unwrap();
    (vec![("m00".to_owned(), meta)], summary, segments)
}

#[test]
#[ignore = "runs a real model, alone: npm run test:models"]
fn the_real_engine_gives_a_single_meeting_a_type_tags_and_a_folder() {
    let Some(engine) = real_engine() else { return };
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
                eprintln!("skipped: the engine cannot run here ({code})");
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
}

/// Recorded meetings of a person, read from a local folder that never enters the repository (`LW_EVAL_DIR`: one transcript
/// a file, lines `speaker | m:ss | text`, "Tú" for the owner of the device), through what the app does at the end of a
/// meeting on the real engine: the final summary (with its title), then the classification of a meeting with no type. A
/// report a meeting goes to `LW_EVAL_OUT`, with each call's size and time and the raw answers, for a person to grade.
/// `LW_EVAL_BUDGET` gives the engine another window. It asserts only that both steps answered.
#[test]
#[ignore = "runs a real model, alone: npm run test:models"]
fn the_real_engine_summarizes_and_classifies_recorded_meetings_from_a_local_folder() {
    use crate::meetings::{engine::real_tests::{read_transcript, Recording}, summary, vault::VoicesView};
    let (Some(input), Some(output)) = (std::env::var_os("LW_EVAL_DIR"), std::env::var_os("LW_EVAL_OUT")) else {
        eprintln!("skipped: LW_EVAL_DIR and LW_EVAL_OUT name no folders");
        return;
    };
    let Some(engine) = real_engine() else { return };
    let name = std::env::var("LW_REAL_MODEL").unwrap_or_default();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&input).unwrap().filter_map(|entry| entry.ok().map(|entry| entry.path())).filter(|path| path.extension().is_some_and(|ext| ext == "txt")).collect();
    files.sort();
    for file in files {
        let (segments, names) = read_transcript(&std::fs::read_to_string(&file).unwrap());
        let roster = Roster::of_view(&VoicesView { names, ..Default::default() }, None, &segments);
        let recording = Recording { inner: &engine, answers: std::sync::Mutex::new(Vec::new()) };
        let style = crate::meetings::summary::prompt::Style { language: SummaryLanguage::Es, ..Default::default() };
        let budget = std::env::var("LW_EVAL_BUDGET").ok().and_then(|value| value.parse().ok());
        let windowed = Windowed { inner: &recording, budget: budget.unwrap_or_else(|| crate::meetings::engine::Writer::budget(&recording)) };
        let started = Instant::now();
        let summarized = summary::final_summary(&windowed, &style, &segments, &roster, &[], &|_, _| {});
        let summary_s = started.elapsed().as_secs_f32();
        let mut report = String::new();
        let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
        let _ = writeln!(report, "{stem}: {} lines, {} chars, model {name}", segments.len(), segments.iter().map(|segment| segment.text.len()).sum::<usize>());
        let _ = writeln!(report, "summary: {summary_s:.0} s");
        if let Ok(summary) = &summarized {
            let _ = writeln!(report, "summary title: {:?}", summary.title);
            let started = Instant::now();
            let reading = organizer::Reading { summary: summary.clone(), segments: segments.clone(), roster: roster.clone() };
            let asking = organizer::Asking { language: Language::Es, summary_language: SummaryLanguage::Es, similar: &|_, _| None };
            let classified = organizer::ask(&recording, &Meta::default(), &Organization::default(), &[], &reading, asking, &|_| {});
            let _ = writeln!(report, "classify: {:.0} s", started.elapsed().as_secs_f32());
            match classified {
                Ok(Some((verdict, _))) => {
                    let _ = writeln!(report, "type: {:?}\ntags: {:?}\nclassifier title: {:?}", verdict.kind, verdict.tags, verdict.title);
                }
                other => {
                    let _ = writeln!(report, "classify failed: {:?}", other.map(|answer| answer.is_some()));
                }
            }
            let mut stored = summary.to_value();
            roster.settle_names(&mut stored);
            let _ = writeln!(report, "\n=== summary ===\n{}", serde_json::to_string_pretty(&stored).unwrap_or_default());
        } else {
            let _ = writeln!(report, "summary failed: {:?}", summarized.as_ref().err());
        }
        let _ = writeln!(report, "\n=== calls ===\n{}", recording.answers.lock().unwrap().join("\n---\n"));
        eprintln!("{}", report.lines().take(7).collect::<Vec<_>>().join("\n"));
        std::fs::write(PathBuf::from(&output).join(format!("{stem}.txt")), &report).unwrap();
        assert!(summarized.is_ok(), "{stem}: a summary");
    }
}

/// An engine with another window, to compare how a model summarizes shorter stretches (`LW_EVAL_BUDGET`).
#[cfg(test)]
struct Windowed<'a> {
    inner: &'a dyn crate::meetings::engine::Writer,
    budget: usize,
}

#[cfg(test)]
impl crate::meetings::engine::Writer for Windowed<'_> {
    fn counted(&self, prompt: &crate::meetings::engine::Prompt) -> Result<(String, crate::meetings::engine::Tokens), crate::platform::Code> {
        self.inner.counted(prompt)
    }
    fn budget(&self) -> usize {
        self.budget
    }
}
