//! A meeting as Markdown text, for the pasteboard ("Copiar resumen") and for a file ("Exportar"). Both leave the vault,
//! so the webview asks for them by id and the app builds the text itself: the content never travels through a request.
//!
//! The summary is the one the person sees: their edited text when they edited it (Tiptap JSON, read here as a tree of
//! blocks), the model's summary otherwise, in the parts of the document (`page`). The pending items are the structured
//! ones, as task lists, each under who does it.

mod page;

use crate::meetings::{
    summary::{prompt::{Contributes, Kind, Report}, Roster, Summary},
    vault::Meeting,
};
use chrono::{Local, TimeZone};
use page::{list_item, Page};
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    En,
    Es,
}

struct Words {
    date: &'static str,
    people: &'static str,
    folder: &'static str,
    tags: &'static str,
    decisions: &'static str,
    decision: &'static str,
    question: &'static str,
    blocker: &'static str,
    questions: &'static str,
    key_points: &'static str,
    notes: &'static str,
    transcript: &'static str,
    you: &'static str,
    minutes: &'static str,
    absent: &'static str,
    and: &'static str,
    /// done, next, blocker, waiting, asks (`Report::ALL`).
    reports: [&'static str; 5],
    /// The points that nobody raised as their own, what came of a point when agreed, and how a person replied (recommends,
    /// helps, proposes, objects, informs: `Contributes::ALL`).
    team: &'static str,
    agreed: &'static str,
    replies: [&'static str; 5],
    /// The parts of the summary, and the names that some have by the type of the meeting (`export/page.rs`).
    for_you: &'static str,
    others: &'static str,
    other_one: &'static str,
    others_client: &'static str,
    nobody: &'static str,
    decided: &'static str,
    decided_planning: &'static str,
    by_topic: &'static str,
    answers: &'static str,
    seen_by: &'static str,
    seen_by_you: &'static str,
}

impl Words {
    fn report(&self, kind: Report) -> &'static str {
        self.reports[Report::ALL.iter().position(|known| *known == kind).unwrap_or(0)]
    }

    fn kind(&self, kind: Kind) -> &'static str {
        match kind {
            Kind::Decision => self.decision,
            Kind::Blocker => self.blocker,
            Kind::Question => self.question,
            Kind::Point => self.team,
        }
    }

    /// The word of a row as the document stores it (`RowKind` in `src/meetings/summary-doc.ts`).
    fn row(&self, row: &str) -> &'static str {
        match row {
            "decisions" => self.decision,
            "blockers" => self.blocker,
            "questions" => self.question,
            "team" => self.team,
            _ => serde_json::from_value(Value::from(row)).map_or(self.team, |kind| self.report(kind)),
        }
    }

    fn reply(&self, how: &str) -> Option<&'static str> {
        let how: Contributes = serde_json::from_value(Value::from(how)).ok()?;
        Contributes::ALL.iter().position(|kind| *kind == how).map(|at| self.replies[at])
    }
}

// The words of the document (`src/i18n/messages.ts`: docAgreements, kindDecision, docAbsent, report…, docRowTeam,
// docOutcomeAgreed, docContrib…, docForYou, docOthers…, docDecided…).
const EN: Words = Words {
    date: "Date", people: "People", folder: "Folder", tags: "Tags", decisions: "Agreements", decision: "Agreement", question: "Open question",
    blocker: "Blocker", questions: "Open questions", key_points: "Key points", notes: "Notes", transcript: "Transcript", you: "You", minutes: "min", absent: "Absent",
    and: "and", reports: ["Did", "Next", "Blocker", "Waiting on", "Asks"],
    team: "Shared", agreed: "Agreed", replies: ["recommends", "helps", "proposes", "objects", "informs"],
    for_you: "For you", others: "Everyone else", other_one: "The other person", others_client: "Promised and asked for", nobody: "No owner",
    decided: "Decided and still open", decided_planning: "Decisions, scope and estimates", by_topic: "Detail by topic", answers: "Answers and impressions", seen_by: "with", seen_by_you: "with you",
};
const ES: Words = Words {
    date: "Fecha", people: "Personas", folder: "Carpeta", tags: "Etiquetas", decisions: "Acuerdos", decision: "Acuerdo", question: "Por definir",
    blocker: "Bloqueo", questions: "Por definir", key_points: "Puntos clave", notes: "Notas", transcript: "Transcripción", you: "Tú", minutes: "min", absent: "Ausente",
    and: "y", reports: ["Hizo", "Sigue", "Bloqueo", "Espera", "Pide"],
    team: "De todos", agreed: "Quedó", replies: ["recomienda", "ayuda", "propone", "objeta", "informa"],
    for_you: "Para ti", others: "Los demás", other_one: "La otra persona", others_client: "Lo prometido y lo pedido", nobody: "Sin responsable",
    decided: "Qué se decidió y qué falta", decided_planning: "Decisiones, alcance y estimaciones", by_topic: "Detalle por tema", answers: "Respuestas e impresiones", seen_by: "lo ve", seen_by_you: "lo ves tú",
};

fn words(language: Language) -> &'static Words {
    match language {
        Language::En => &EN,
        Language::Es => &ES,
    }
}

/// What turns the tokens of the people in a text into their names: the voices of the meeting, and the person's own name.
struct People {
    roster: Roster,
    language: Language,
}

impl People {
    fn of(meeting: &Meeting, language: Language, me: Option<&str>) -> Self {
        Self { roster: Roster::of_view(&meeting.voices, me, &meeting.segments), language }
    }

    fn resolve(&self, text: &str) -> String {
        self.roster.resolve(text, self.language)
    }

    /// A text of the summary: its people by their short names, as the document shows them inside a sentence.
    fn short(&self, text: &str) -> String {
        one_line(&self.roster.resolve_short(text, self.language))
    }

    /// A person of a list (`@{v3}`, or the name a meeting that kept only its summary holds), by the short name.
    fn person(&self, person: &str) -> String {
        if person.starts_with("@{") { self.short(person) } else { one_line(person) }
    }

    /// A person over their own part, by the whole name.
    fn whole(&self, person: &str) -> String {
        one_line(&self.resolve(person))
    }

    /// "Esteban and You", "Ana, Luis and You".
    fn joined(&self, people: &[String], w: &Words) -> String {
        let names: Vec<String> = people.iter().map(|person| self.person(person)).collect();
        match names.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} {} {last}", rest.join(", "), w.and),
            Some((last, _)) => last.clone(),
            None => String::new(),
        }
    }
}

/// The whole meeting: properties, summary, tasks, notes and, when it still has one, the transcript. `me` is the name that
/// the person gave for their own voice.
pub fn markdown(meeting: &Meeting, folder: Option<&str>, language: Language, transcript: bool, me: Option<&str>) -> String {
    let w = words(language);
    let people = People::of(meeting, language, me);
    let mut out = format!("# {}\n\n", one_line(&meeting.item.title));
    out.push_str(&properties(meeting, folder, w));
    out.push_str(&summary(meeting, language, &people));
    if !meeting.notes.trim().is_empty() {
        out.push_str(&format!("## {}\n\n{}\n\n", w.notes, meeting.notes.trim()));
    }
    if transcript && !meeting.segments.is_empty() {
        out.push_str(&format!("## {}\n\n", w.transcript));
        spoken(meeting, w, &people, &mut out);
    }
    out
}

/// The words of the meeting, one paragraph for each turn: who, when, and what they said.
fn spoken(meeting: &Meeting, w: &Words, people: &People, out: &mut String) {
    for (voice, start_ms, text) in paragraphs(&meeting.segments) {
        let seconds = start_ms / 1000;
        out.push_str(&format!("**{}** ({:02}:{:02}): {}\n\n", speaker(voice.as_deref(), w, people), seconds / 60, seconds % 60, text));
    }
}

/// Which part of a meeting a copy takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    #[default]
    Summary,
    Transcript,
}

/// Only the transcript, for "Copiar transcripción".
pub fn transcript_markdown(meeting: &Meeting, language: Language, me: Option<&str>) -> String {
    let mut out = format!("# {}\n\n", one_line(&meeting.item.title));
    spoken(meeting, words(language), &People::of(meeting, language, me), &mut out);
    out
}

/// Only the summary and the pending items, for "Copiar resumen".
pub fn summary_markdown(meeting: &Meeting, language: Language, me: Option<&str>) -> String {
    format!("# {}\n\n{}", one_line(&meeting.item.title), summary(meeting, language, &People::of(meeting, language, me)))
}

/// A pause longer than this between two lines of one speaker starts a new paragraph. Same rules as `src/meetings/transcript-paragraphs.ts`.
const PAUSE_MS: u64 = 4000;
/// A line of this many words or fewer is a fragment, which joins the open paragraph.
const SHORT_WORDS: usize = 2;

/// The transcript as paragraphs of one speaker: (voice, start in ms, text).
fn paragraphs(segments: &[crate::meetings::vault::Segment]) -> Vec<(Option<String>, u64, String)> {
    let mut ordered: Vec<_> = segments.iter().filter(|segment| !segment.text.trim().is_empty()).collect();
    ordered.sort_by_key(|segment| (segment.start_ms, segment.id));
    let mut out: Vec<(Option<String>, u64, String)> = Vec::new();
    let mut previous_end = 0;
    for segment in ordered {
        let text = one_line(&segment.text);
        let pause = segment.start_ms.saturating_sub(previous_end) > PAUSE_MS;
        match out.last_mut() {
            Some((voice, _, shown)) if *voice == segment.speaker && !(pause && text.split_whitespace().count() > SHORT_WORDS) => {
                let joined = join_text(shown, &text);
                shown.push_str(&joined);
            }
            _ => out.push((segment.speaker.clone(), segment.start_ms, text)),
        }
        previous_end = segment.end_ms;
    }
    out
}

/// `next` as it shows after `previous`: its join space, and a capital after a sentence end when the model gave a lowercase.
fn join_text(previous: &str, next: &str) -> String {
    let previous = previous.trim_end();
    let mut shown = next.to_owned();
    let ends_sentence = previous.trim_end_matches(['"', '\'', ')', ']', '»', '”', '’']).ends_with(['.', '!', '?', '…']);
    if ends_sentence {
        if let Some((at, letter)) = shown.char_indices().find(|(_, c)| c.is_alphabetic()) {
            if letter.is_lowercase() {
                shown.replace_range(at..at + letter.len_utf8(), &letter.to_uppercase().collect::<String>());
            }
        }
    }
    let closing = shown.starts_with([',', '.', ';', ':', '!', '?', '…', ')', ']', '}', '»', '”', '’', '%']);
    if closing || previous.ends_with(['(', '[', '{', '¿', '¡', '«', '“', '‘']) { shown } else { format!(" {shown}") }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Who speaks a paragraph: the name (confirmed, else proposed), else "Person n"; the owner of the device by the name that
/// the person gave, else "You".
fn speaker(voice: Option<&str>, w: &Words, people: &People) -> String {
    match voice {
        Some("you") => people.roster.me().map_or_else(|| w.you.to_owned(), str::to_owned),
        Some(voice) => one_line(&people.resolve(&format!("@{{{voice}}}"))),
        None => "?".to_owned(),
    }
}

fn properties(meeting: &Meeting, folder: Option<&str>, w: &Words) -> String {
    let item = &meeting.item;
    let mut out = String::new();
    if let chrono::LocalResult::Single(date) = Local.timestamp_opt(item.started_at as i64, 0) {
        out.push_str(&format!("- {}: {}, {} {}\n", w.date, date.format("%Y-%m-%d %H:%M"), item.seconds.div_ceil(60), w.minutes));
    }
    if !item.people.is_empty() {
        out.push_str(&format!("- {}: {}\n", w.people, item.people.join(", ")));
    }
    if let Some(folder) = folder {
        out.push_str(&format!("- {}: {}\n", w.folder, one_line(folder)));
    }
    if !item.tags.is_empty() {
        out.push_str(&format!("- {}: {}\n", w.tags, item.tags.iter().map(|tag| format!("#{tag}")).collect::<Vec<_>>().join(" ")));
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

fn summary(meeting: &Meeting, language: Language, people: &People) -> String {
    let w = words(language);
    let mut out = String::new();
    // The same rule as the note of the document: a real loss only, never a short gap such as the end of a call.
    if meeting.transcribing || crate::meetings::capture::losses::worth_note(&meeting.losses, meeting.item.seconds) {
        use crate::meetings::capture::losses::{gaps, Reason};
        let warning = match language {
            Language::En => "Partial transcript. The summary may omit information.",
            Language::Es => "Transcripción parcial. El resumen puede omitir información.",
        };
        out.push_str(&format!("> **{warning}**\n"));
        for loss in gaps(&meeting.losses) {
            let cause = match (language, loss.reason) {
                (Language::En, Reason::Capture) => "Audio interrupted",
                (Language::Es, Reason::Capture) => "Audio interrumpido",
                (Language::En, Reason::Queue) => "Processing overloaded",
                (Language::Es, Reason::Queue) => "Sobrecarga de procesamiento",
                (Language::En, Reason::Model) => "Transcription failed",
                (Language::Es, Reason::Model) => "Error de transcripción",
                (Language::En, Reason::Interrupted) => "Processing interrupted",
                (Language::Es, Reason::Interrupted) => "Procesamiento interrumpido",
                (Language::En, Reason::Storage) => "Could not save text",
                (Language::Es, Reason::Storage) => "No se pudo guardar el texto",
            };
            let time = |ms| format!("{:02}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000);
            out.push_str(&format!("> - {}–{} · {cause}\n", time(loss.start_ms), time(loss.end_ms)));
        }
        out.push('\n');
    }
    let kind = meeting.item.kind.as_deref();
    let page = if let Some(doc) = &meeting.summary_doc {
        // The person's own text. A broken document falls back to nothing here, never to a loss: it stays in the vault.
        serde_json::from_str::<Value>(doc).map(|doc| Page::of_doc(&doc, w, people)).unwrap_or_default()
    } else {
        meeting.summary.as_ref().and_then(|summary| serde_json::from_value::<Summary>(summary.clone()).ok()).map(|summary| Page::of_model(&summary, kind, w, people)).unwrap_or_default()
    };
    page.write(kind, &meeting.item.tasks, w, people, &mut out);
    out
}

/// The blocks of a Tiptap document as Markdown: paragraphs, headings, lists and quotes, with bold, italic, strike,
/// code and links.
fn blocks(node: &Value, depth: usize, out: &mut String, people: &People) {
    let children = node.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    match node.get("type").and_then(Value::as_str) {
        // The three headings that the last published release reads are not ours to show.
        Some("heading") if node.pointer("/attrs/compat").and_then(Value::as_bool) == Some(true) => {}
        Some("heading") => {
            let level = node.pointer("/attrs/level").and_then(Value::as_u64).unwrap_or(2).clamp(1, 6) as usize;
            out.push_str(&format!("{} {}\n\n", "#".repeat(level.max(2)), inline(children, people)));
        }
        // A heading of layout 2 is kept as a paragraph that says its level.
        Some("paragraph") if node.pointer("/attrs/heading").and_then(Value::as_u64).is_some() => {
            let level = node.pointer("/attrs/heading").and_then(Value::as_u64).unwrap_or(3).clamp(1, 6) as usize;
            // The people who spoke in a topic, as the document shows them beside its title.
            let who = listed(node, "/attrs/people").iter().map(|person| people.person(person)).collect::<Vec<_>>().join(", ");
            let who = if who.is_empty() { who } else { format!(" · {who}") };
            out.push_str(&format!("{} {}{who}\n\n", "#".repeat(level.max(2)), inline(children, people).trim_matches('*')));
        }
        Some("paragraph") => {
            let text = inline(children, people);
            if !text.is_empty() {
                out.push_str(&format!("{text}\n\n"));
            }
        }
        Some(kind @ ("bulletList" | "orderedList")) => {
            for (number, item) in children.iter().enumerate() {
                let marker = if kind == "bulletList" { "-".to_owned() } else { format!("{}.", number + 1) };
                list_item(item, &marker, depth, "", out, people);
            }
            if depth == 0 {
                out.push('\n');
            }
        }
        Some("blockquote") => {
            let mut inner = String::new();
            children.iter().for_each(|child| blocks(child, depth, &mut inner, people));
            inner.trim_end().lines().for_each(|line| out.push_str(&format!("> {line}\n")));
            out.push('\n');
        }
        _ => children.iter().for_each(|child| blocks(child, depth, out, people)),
    }
}

/// The strings of a list attribute of a block (the people of a topic or of a shared point).
fn listed(node: &Value, pointer: &str) -> Vec<String> {
    node.pointer(pointer).and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
}

fn inline(nodes: &[Value], people: &People) -> String {
    let mut out = String::new();
    for node in nodes {
        match node.get("type").and_then(Value::as_str) {
            // A person that the text names: its name, as of now (a mention node, or a name linked to its voice).
            Some("text" | "mention") if people.roster.mention_short(node, people.language).is_some() => {
                out.push_str(&people.roster.mention_short(node, people.language).unwrap_or_default());
            }
            Some("text") => {
                let mut text = people.roster.resolve_short(node.get("text").and_then(Value::as_str).unwrap_or_default(), people.language);
                for mark in node.get("marks").and_then(Value::as_array).into_iter().flatten() {
                    text = match mark.get("type").and_then(Value::as_str) {
                        Some("bold") => format!("**{text}**"),
                        Some("italic") => format!("*{text}*"),
                        Some("strike") => format!("~~{text}~~"),
                        Some("code") => format!("`{text}`"),
                        Some("link") => format!("[{text}]({})", mark.pointer("/attrs/href").and_then(Value::as_str).unwrap_or_default()),
                        _ => text,
                    };
                }
                out.push_str(&text);
            }
            Some("hardBreak") => out.push_str("  \n"),
            // The source markers are for the app: they cite lines of a transcript that the file does not hold.
            _ => {}
        }
    }
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings::{model::{Item, Task}, vault::Segment};
    use serde_json::json;

    fn meeting(doc: Option<Value>) -> Meeting {
        Meeting {
            item: Item { id: "1".into(), title: "Plan  Q1".into(), started_at: 0, seconds: 2700, app: None, folder: None, tags: vec!["q1".into()], people: vec!["Laura".into()], favorite: false, cover: None, waiting: false, unnamed: 0, suggested_title: None, title_auto: false, kind: None, series: None, suggested: None, organized: None, tasks: vec![Task { text: "Review prices".into(), owner: Some("Pedro".into()), done: true, ..Task::default() }] },
            summary_only: false,
            transcribing: false,
            improving: false,
            improve_failed: false,
            losses: Vec::new(),
            losses_seen: false,
            pauses: Vec::new(),
            loss_note: false,
            formatted: Vec::new(),
            segments: vec![Segment { id: 1, start_ms: 65_000, end_ms: 70_000, speaker: Some("v2".into()), text: "Yes,\nthe 15th".into(), tentative: false, model: None }],
            summary: Some(json!({"decisions": [{"text": "Launch on the 15th", "sources": [1]}], "tasks": [], "questions": [], "keyPoints": []})),
            summary_doc: doc.map(|doc| doc.to_string()),
            edited: false,
            notes: "Check margins".into(),
            no_pictures: None,
            pictures: Vec::new(),
            voices: Default::default(),
            marks: Vec::new(),
            marked: Vec::new(),
            usage: Vec::new(),
        }
    }

    #[test]
    fn a_partial_summary_keeps_its_warning_even_without_a_transcript() {
        use crate::meetings::capture::losses::{Loss, Reason};
        let mut doc = meeting(None);
        doc.losses.push(Loss { start_ms: 65_010, end_ms: 106_340, reason: Reason::Queue });
        let en = markdown(&doc, None, Language::En, false, None);
        let es = summary_markdown(&doc, Language::Es, None);
        assert!(en.contains("Partial transcript") && en.contains("Processing overloaded"));
        assert!(es.contains("Transcripción parcial") && es.contains("Sobrecarga de procesamiento"));
        assert!(es.contains("01:05.010–01:46.340"));
    }

    #[test]
    fn a_short_gap_says_nothing_as_in_the_document() {
        use crate::meetings::capture::losses::{Loss, Reason};
        let mut doc = meeting(None);
        // Half a second at the end of a 45 min call.
        doc.losses.push(Loss { start_ms: 2_699_500, end_ms: 2_700_000, reason: Reason::Capture });
        let en = markdown(&doc, None, Language::En, false, None);
        assert!(!en.contains("Partial transcript") && !en.contains("Audio interrupted"), "{en}");
        // A failure whose extent is unknown is told, like in the document.
        doc.losses.push(Loss { start_ms: 10_000, end_ms: 10_000, reason: Reason::Model });
        let en = markdown(&doc, None, Language::En, false, None);
        assert!(en.contains("Partial transcript") && !en.contains("00:10.000–00:10.000"), "{en}");
    }

    #[test]
    fn the_model_summary_exports_with_tasks_notes_and_transcript() {
        let text = markdown(&meeting(None), Some("Launch"), Language::En, true, None);
        assert!(text.starts_with("# Plan Q1\n\n- Date: "), "{text}");
        assert!(text.contains("- People: Laura\n- Folder: Launch\n- Tags: #q1\n"));
        assert!(text.contains("## Agreements\n\n- Launch on the 15th\n"));
        assert!(text.contains("## Everyone else\n\n### Pedro\n\n- [x] Review prices\n"));
        assert!(text.contains("## Notes\n\nCheck margins"));
        assert!(text.contains("**Person 2** (01:05): Yes, the 15th"));
        assert!(!markdown(&meeting(None), None, Language::Es, false, None).contains("Transcripción"));
    }

    #[test]
    fn the_transcript_exports_as_paragraphs_per_speaker() {
        let line = |id: u64, start_ms: u64, speaker: &str, text: &str| Segment { id, start_ms, end_ms: start_ms + 500, speaker: Some(speaker.into()), text: text.into(), tentative: false, model: None };
        let mut m = meeting(None);
        m.segments = vec![
            line(1, 0, "you", "Hola"), line(2, 600, "you", ", todos."), line(3, 1200, "you", "vamos"), line(4, 1800, "you", "a empezar"),
            line(5, 2400, "v1", "Sí."), line(6, 20_000, "v1", "Otra idea que llega mucho después."), line(7, 21_000, "v1", "ok"),
        ];
        let text = markdown(&m, None, Language::En, true, None);
        assert!(text.contains("**You** (00:00): Hola, todos. Vamos a empezar\n\n"), "{text}");
        assert!(text.contains("**Person 1** (00:02): Sí.\n\n"), "{text}");
        assert!(text.contains("**Person 1** (00:20): Otra idea que llega mucho después. Ok\n\n"), "{text}");
    }

    #[test]
    fn the_edited_summary_wins_and_its_markers_stay_out() {
        let doc = json!({"type": "doc", "content": [
            {"type": "heading", "attrs": {"level": 2}, "content": [{"type": "text", "text": "Decisiones"}]},
            {"type": "bulletList", "content": [{"type": "listItem", "content": [{"type": "paragraph", "content": [
                {"type": "text", "text": "Lanzamos", "marks": [{"type": "bold"}]},
                {"type": "source", "attrs": {"ids": [1]}}]}]}]}]});
        let text = summary_markdown(&meeting(Some(doc)), Language::Es, None);
        assert!(text.contains("## Decisiones\n\n- **Lanzamos**\n"), "{text}");
        assert!(!text.contains("Launch on the 15th"));
    }

    #[test]
    fn a_summary_exports_in_the_parts_of_the_document_and_each_task_under_who_does_it() {
        let mut m = meeting(None);
        m.voices.names.insert("v2".into(), "Esteban Pérez".into());
        m.voices.names.insert("v3".into(), "Ramiro".into());
        m.summary = Some(json!({"version": 2, "overview": "@{v2} avanzó.",
            "topics": [{"title": "Estación", "startMs": 40_000, "endMs": 370_000, "people": ["@{v2}", "@{you}"], "points": [
                {"text": "El GPS no llega al mapa.", "kind": "blocker", "sources": [1], "people": ["@{v2}", "@{you}"]},
                {"text": "El suelo está en pendiente.", "kind": "point", "sources": [1]},
                {"text": "Revisar los frenos.", "kind": "decision", "sources": [1]}]}],
            "absent": [{"name": "Bruno", "reason": "en un curso", "sources": [1]}],
            "byPerson": [{"person": "@{v2}", "items": [{"kind": "done", "text": "Abrió la estación.", "sources": [1]}, {"kind": "blocker", "text": "El GPS.", "sources": [1], "boxed": true}]},
                         {"person": "Ramiro", "items": [{"kind": "waiting", "text": "Las llaves de @{v2}.", "sources": [1]}]}],
            "tasks": []}));
        m.item.tasks.push(Task { text: "Llevar las llaves".into(), owner: Some("Esteban Pérez".into()), owner_voice: Some("v2".into()), due: Some("hoy".into()), ..Task::default() });
        m.item.tasks.push(Task { text: "Elegir la ruta".into(), owner: Some("Tú".into()), ..Task::default() });
        m.item.tasks.push(Task { text: "Medir la cuesta".into(), ..Task::default() });
        let text = summary_markdown(&m, Language::Es, None);
        assert_eq!(text, "# Plan Q1\n\nEsteban avanzó.\n\n*Ausente: Bruno, en un curso*\n\n## Para ti\n\n- [ ] Elegir la ruta\n\n## Los demás\n\n\
            ### Esteban Pérez\n\n- **Hizo:** Abrió la estación.\n- [ ] Llevar las llaves (hoy)\n\n### Ramiro\n\n- **Espera:** Las llaves de Esteban.\n\n### Pedro\n\n- [x] Review prices\n\n### Sin responsable\n\n- [ ] Medir la cuesta\n\n\
            ## Qué se decidió y qué falta\n\n- **Acuerdo:** Revisar los frenos.\n- **Bloqueo:** El GPS no llega al mapa. (Esteban)\n\n\
            ## Detalle por tema\n\n### Estación (00:40–06:10) · Esteban, Tú\n\n- El suelo está en pendiente.\n\n");
        // The type of the meeting only moves the parts and names them.
        let order = |kind: &str| {
            let mut m = m.clone();
            m.item.kind = Some(kind.into());
            summary_markdown(&m, Language::En, None).lines().filter_map(|line| line.strip_prefix("## ").map(str::to_owned)).collect::<Vec<_>>()
        };
        assert_eq!(order("daily"), ["For you", "Everyone else", "Decided and still open", "Detail by topic"]);
        assert_eq!(order("client"), ["For you", "Promised and asked for", "Decided and still open", "Detail by topic"]);
        assert_eq!(order("planning"), ["For you", "Decisions, scope and estimates", "Everyone else", "Detail by topic"]);
        assert_eq!(order("interview"), ["For you", "Answers and impressions", "Everyone else", "Decided and still open"]);
    }

    #[test]
    fn replies_and_outcomes_export_as_a_nested_list_and_agreements_are_listed_once_with_who_brought_them() {
        let mut m = meeting(None);
        m.item.kind = Some("daily".into());
        m.voices.names.insert("v2".into(), "Esteban".into());
        m.voices.names.insert("v3".into(), "Hugo".into());
        m.summary = Some(json!({"version": 2, "overview": "Daily.",
            "topics": [{"title": "Estación", "points": [{"text": "El GPS no llega al mapa.", "kind": "blocker", "sources": [1]},
                {"text": "Revisar los frenos", "kind": "decision", "sources": [1]}]}],
            "byPerson": [{"person": "@{v2}", "items": [{"kind": "blocker", "text": "El GPS.", "sources": [1], "boxed": true,
                "contributions": [{"speaker": "@{you}", "kind": "informs", "text": "No llega nada.", "sources": [1]},
                                  {"speaker": "@{v3}", "kind": "recommends", "text": "Probar en el parque.", "sources": [1]}],
                "outcome": {"kind": "agreed", "text": "Revisar los frenos.", "owner": "@{you}", "sources": [1]}}]}],
            "team": [{"text": "No hay corriente.", "kind": "blocker", "sources": [1],
                "contributions": [{"speaker": "@{v3}", "kind": "objects", "text": "No alcanza el tiempo.", "sources": [1]}],
                "outcome": {"kind": "open", "text": "Se decide mañana.", "sources": [1]}}],
            "tasks": []}));
        let text = summary_markdown(&m, Language::Es, None);
        assert!(text.ends_with("## Qué se decidió y qué falta\n\n- **Acuerdo:** Revisar los frenos (lo ves tú)\n- **Bloqueo:** El GPS no llega al mapa. (Esteban)\n  - Tú informa: No llega nada.\n  - Hugo recomienda: Probar en el parque.\n\
            - **Bloqueo:** No hay corriente.\n  - Hugo objeta: No alcanza el tiempo.\n  - → **Por definir:** Se decide mañana.\n\n"), "{text}");
        assert_eq!(text.matches("Revisar los frenos").count(), 1, "{text}");
    }

    #[test]
    fn the_copy_of_the_transcript_has_who_when_and_every_word_and_nothing_of_the_summary() {
        let mut m = meeting(None);
        m.voices.names.insert("v2".into(), "Jimmy".into());
        let line = |id: u64, start_ms: u64, voice: &str, text: &str| crate::meetings::vault::Segment { id, start_ms, end_ms: start_ms + 900, speaker: Some(voice.into()), text: text.into(), tentative: false, model: None };
        m.segments = vec![line(1, 0, "v2", "Buenos días."), line(2, 1000, "v2", "Empezamos."), line(3, 65_000, "you", "Listo.")];
        let title = m.item.title.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(transcript_markdown(&m, Language::Es, None), format!("# {title}\n\n**Jimmy** (00:00): Buenos días. Empezamos.\n\n**Tú** (01:05): Listo.\n\n"));
    }

    #[test]
    fn a_summary_of_version_two_exports_its_overview_topics_and_tasks_with_the_names_of_its_people() {
        let mut m = meeting(None);
        m.voices.names.insert("v2".into(), "Jimmy".into());
        m.voices.proposals.insert("v3".into(), crate::meetings::vault::Proposal { name: "Laura".into(), votes: 3, of: 4, program: "meet".into() });
        m.summary = Some(json!({"version": 2, "overview": "@{v2} y @{v3} cierran el plan con @{v7}.",
            "topics": [{"title": "Precios", "startMs": 65_000, "endMs": 125_000, "points": [
                {"text": "Los precios suben.", "kind": "point", "sources": [1]},
                {"text": "@{v2} aprueba la subida.", "kind": "decision", "sources": [1]},
                {"text": "¿Quién avisa a clientes?", "kind": "question", "sources": []},
                {"text": "Falta el contrato.", "kind": "blocker", "sources": [1]}]}],
            "tasks": [], "decisions": [{"text": "legacy only"}]}));
        m.item.tasks = vec![Task { text: "@{you} envía el plan a @{v3}".into(), owner: Some("@{you}".into()), due: Some("viernes".into()), ..Task::default() }];
        let es = summary_markdown(&m, Language::Es, None);
        assert!(es.contains("\n\nJimmy y Laura cierran el plan con Persona 7.\n\n## Para ti\n\n- [ ] Tú envía el plan a Laura (viernes)\n\n## Qué se decidió y qué falta\n\n"), "{es}");
        assert!(es.contains("- **Acuerdo:** Jimmy aprueba la subida.\n- **Bloqueo:** Falta el contrato.\n- **Por definir:** ¿Quién avisa a clientes?\n\n## Detalle por tema\n\n### Precios (01:05–02:05)\n\n- Los precios suben.\n"), "{es}");
        assert!(!es.contains("legacy only") && !es.contains("@{"), "version 2 does not print the sections that fill version 1");
        // A question that stayed open says so once, whatever the line under it adds.
        let mut open = m.clone();
        open.summary = Some(json!({"version": 2, "topics": [{"title": "Precios", "points": [
            {"text": "Falta fijar la hora.", "kind": "question", "sources": [1], "outcome": {"kind": "open", "text": "Se confirma mañana.", "sources": [1]}},
            {"text": "El plan sigue.", "kind": "point", "sources": [1], "outcome": {"kind": "open", "text": "Falta el sí.", "sources": [1]}}]}]}));
        let text = summary_markdown(&open, Language::Es, None);
        assert!(text.contains("- **Por definir:** Falta fijar la hora.\n  - → Se confirma mañana.\n- **Por definir:** Falta el sí.\n\n") && text.contains("- El plan sigue.\n"), "{text}");
        let en = summary_markdown(&m, Language::En, Some("Reynaldo"));
        assert!(en.contains("- **Agreement:** Jimmy aprueba"), "{en}");
        assert!(en.contains("## For you\n\n- [ ] Reynaldo envía el plan a Laura (viernes)"), "{en}");
        // A person named in the text of the edited summary, by token or by mention node, also reads as a name.
        let doc = json!({"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Habló @{v2} con "}, {"type": "mention", "attrs": {"voice": "v3"}}]}]});
        m.summary_doc = Some(doc.to_string());
        assert!(summary_markdown(&m, Language::Es, None).contains("Habló Jimmy con Laura"));
        // Layout 2 as the vault keeps it: three compat headings, a heading as a bold paragraph, a person as a linked name.
        let link = json!([{"type": "link", "attrs": {"href": "lazy-worker:voice/v3"}}]);
        let doc = json!({"type": "doc", "version": 2, "content": [
            {"type": "heading", "attrs": {"level": 2, "compat": true}, "content": [{"type": "text", "text": "Decisiones"}]},
            {"type": "heading", "attrs": {"level": 2, "compat": true}, "content": [{"type": "text", "text": "Preguntas"}]},
            {"type": "heading", "attrs": {"level": 2, "compat": true}, "content": [{"type": "text", "text": "Lo importante"}]},
            {"type": "paragraph", "attrs": {"heading": 3}, "content": [{"type": "text", "text": "Precios", "marks": [{"type": "bold"}]}]},
            {"type": "paragraph", "content": [{"type": "text", "text": "Antes "}, {"type": "text", "text": "Pedro", "marks": link}]}]});
        m.summary_doc = Some(doc.to_string());
        let kept = summary_markdown(&m, Language::Es, None);
        assert!(kept.contains("### Precios\n\nAntes Laura"), "{kept}");
        assert!(!kept.contains("Decisiones") && !kept.contains("Preguntas"), "{kept}");
    }

    #[test]
    fn the_text_that_the_person_edited_exports_in_the_same_parts() {
        let mut m = meeting(None);
        m.voices.names.insert("v2".into(), "Esteban".into());
        let text = |words: &str| json!({"type": "text", "text": words});
        let item = |content: Value| json!({"type": "listItem", "content": content});
        let list = |items: Value| json!({"type": "bulletList", "content": items});
        let reply = json!({"type": "paragraph", "attrs": {"contrib": "recommends"}, "content": [text("@{v2}"), text(" "), text("Probar en el parque.")]});
        m.summary_doc = Some(json!({"type": "doc", "version": 2, "content": [
            {"type": "heading", "attrs": {"level": 2, "compat": true}, "content": [text("Decisiones")]},
            {"type": "paragraph", "attrs": {"heading": 2}, "content": [text("Lo importante")]},
            {"type": "paragraph", "attrs": {"note": "overview"}, "content": [text("La estación abrió.")]},
            {"type": "paragraph", "attrs": {"heading": 2}, "content": [text("Por persona")]},
            {"type": "paragraph", "attrs": {"heading": 3, "person": "@{v2}"}, "content": [text("Esteban")]},
            {"type": "paragraph", "attrs": {"row": "waiting"}, "content": [text("Espera")]},
            list(json!([item(json!([{"type": "paragraph", "content": [text("La copia de Carlos.")]}]))])),
            {"type": "paragraph", "attrs": {"row": "blockers", "box": true}, "content": [text("Bloqueos")]},
            list(json!([item(json!([{"type": "paragraph", "attrs": {"owner": "@{v2}"}, "content": [text("El GPS no llega.")]}, list(json!([item(json!([reply]))])),
                {"type": "paragraph", "attrs": {"outcome": "agreed"}, "content": [text("Medir la cuesta.")]}]))])),
            {"type": "paragraph", "attrs": {"heading": 3, "people": ["@{v2}"]}, "content": [text("Candados")]},
            list(json!([item(json!([{"type": "paragraph", "content": [text("Van con batería.")]}]))])),
            {"type": "paragraph", "content": [text("Una nota mía.")]}]}).to_string());
        m.item.tasks[0].owner = Some("Esteban".into());
        assert_eq!(summary_markdown(&m, Language::Es, None), "# Plan Q1\n\nLa estación abrió.\n\n## Los demás\n\n### Esteban\n\n- [x] Review prices\n- **Espera:** La copia de Carlos.\n\n\
            ## Qué se decidió y qué falta\n\n- **Bloqueo:** El GPS no llega. (lo ve Esteban)\n  - Esteban recomienda: Probar en el parque.\n  - → **Quedó:** Medir la cuesta.\n\n\
            ## Detalle por tema\n\n### Candados · Esteban\n\n- Van con batería.\n\nUna nota mía.\n\n");
    }
}
