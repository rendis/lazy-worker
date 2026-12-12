//! A meeting as Markdown text, for the pasteboard ("Copiar resumen") and for a file ("Exportar"). Both leave the vault,
//! so the webview asks for them by id and the app builds the text itself: the content never travels through a request.
//!
//! The summary is the one the person sees: their edited text when they edited it (Tiptap JSON, read here as a tree of
//! blocks), the model's summary otherwise. The pending items are the structured ones, as a task list.

use crate::meetings::vault::Meeting;
use chrono::{Local, TimeZone};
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
    tasks: &'static str,
    questions: &'static str,
    key_points: &'static str,
    notes: &'static str,
    transcript: &'static str,
    you: &'static str,
    person: &'static str,
    minutes: &'static str,
}

const EN: Words = Words { date: "Date", people: "People", folder: "Folder", tags: "Tags", decisions: "Decisions", tasks: "Tasks", questions: "Open questions", key_points: "Key points", notes: "Notes", transcript: "Transcript", you: "You", person: "Person", minutes: "min" };
const ES: Words = Words { date: "Fecha", people: "Personas", folder: "Carpeta", tags: "Etiquetas", decisions: "Decisiones", tasks: "Pendientes", questions: "Preguntas abiertas", key_points: "Puntos clave", notes: "Notas", transcript: "Transcripción", you: "Tú", person: "Persona", minutes: "min" };

fn words(language: Language) -> &'static Words {
    match language {
        Language::En => &EN,
        Language::Es => &ES,
    }
}

/// The whole meeting: properties, summary, tasks, notes and, when it still has one, the transcript.
pub fn markdown(meeting: &Meeting, folder: Option<&str>, language: Language, transcript: bool) -> String {
    let w = words(language);
    let mut out = format!("# {}\n\n", one_line(&meeting.item.title));
    out.push_str(&properties(meeting, folder, w));
    out.push_str(&summary(meeting, language));
    if !meeting.notes.trim().is_empty() {
        out.push_str(&format!("## {}\n\n{}\n\n", w.notes, meeting.notes.trim()));
    }
    if transcript && !meeting.segments.is_empty() {
        out.push_str(&format!("## {}\n\n", w.transcript));
        for (voice, start_ms, text) in paragraphs(&meeting.segments) {
            let seconds = start_ms / 1000;
            out.push_str(&format!("**{}** ({:02}:{:02}): {}\n\n", speaker(voice.as_deref(), w, &meeting.voices.names), seconds / 60, seconds % 60, text));
        }
    }
    out
}

/// Only the summary and the pending items, for "Copiar resumen".
pub fn summary_markdown(meeting: &Meeting, language: Language) -> String {
    format!("# {}\n\n{}", one_line(&meeting.item.title), summary(meeting, language))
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

fn speaker(voice: Option<&str>, w: &Words, names: &std::collections::BTreeMap<String, String>) -> String {
    if let Some(name) = voice.and_then(|voice| names.get(voice)) {
        return one_line(name);
    }
    match voice {
        Some("you") => w.you.to_owned(),
        Some(voice) => match voice.strip_prefix('v').and_then(|number| number.parse::<u32>().ok()) {
            Some(number) => format!("{} {number}", w.person),
            None => one_line(voice),
        },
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

fn summary(meeting: &Meeting, language: Language) -> String {
    let w = words(language);
    let mut out = String::new();
    if meeting.transcribing || !meeting.losses.is_empty() {
        use crate::meetings::capture::losses::Reason;
        let warning = match language {
            Language::En => "Partial transcript. The summary may omit information.",
            Language::Es => "Transcripción parcial. El resumen puede omitir información.",
        };
        out.push_str(&format!("> **{warning}**\n"));
        for loss in &meeting.losses {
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
    if let Some(doc) = &meeting.summary_doc {
        // The person's own text. A broken document falls back to nothing here, never to a loss: it stays in the vault.
        if let Ok(doc) = serde_json::from_str::<Value>(doc) {
            blocks(&doc, 0, &mut out);
        }
    } else if let Some(summary) = &meeting.summary {
        for (key, title) in [("decisions", w.decisions), ("questions", w.questions), ("keyPoints", w.key_points)] {
            let items: Vec<&str> = summary.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(|item| item.get("text").and_then(Value::as_str)).collect();
            if !items.is_empty() {
                out.push_str(&format!("## {title}\n\n"));
                for item in items {
                    out.push_str(&format!("- {}\n", one_line(item)));
                }
                out.push('\n');
            }
        }
    }
    if !meeting.item.tasks.is_empty() {
        out.push_str(&format!("## {}\n\n", w.tasks));
        for task in &meeting.item.tasks {
            let mut line = format!("- [{}] {}", if task.done { "x" } else { " " }, one_line(&task.text));
            let by: Vec<&str> = task.owner.iter().chain(task.due.iter()).map(String::as_str).collect();
            if !by.is_empty() {
                line.push_str(&format!(" ({})", by.join(", ")));
            }
            out.push_str(&line);
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

/// The blocks of a Tiptap document as Markdown: paragraphs, headings, lists and quotes, with bold, italic, strike,
/// code and links.
fn blocks(node: &Value, depth: usize, out: &mut String) {
    let children = node.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    match node.get("type").and_then(Value::as_str) {
        Some("heading") => {
            let level = node.pointer("/attrs/level").and_then(Value::as_u64).unwrap_or(2).clamp(1, 6) as usize;
            out.push_str(&format!("{} {}\n\n", "#".repeat(level.max(2)), inline(children)));
        }
        Some("paragraph") => {
            let text = inline(children);
            if !text.is_empty() {
                out.push_str(&format!("{text}\n\n"));
            }
        }
        Some(kind @ ("bulletList" | "orderedList")) => {
            for (number, item) in children.iter().enumerate() {
                let marker = if kind == "bulletList" { "-".to_owned() } else { format!("{}.", number + 1) };
                let parts = item.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                let mut first = true;
                for part in parts {
                    if matches!(part.get("type").and_then(Value::as_str), Some("bulletList" | "orderedList")) {
                        blocks(part, depth + 1, out);
                    } else {
                        let text = inline(part.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default());
                        let lead = if first { format!("{}{marker} ", "  ".repeat(depth)) } else { "  ".repeat(depth + 1) };
                        out.push_str(&format!("{lead}{text}\n"));
                        first = false;
                    }
                }
            }
            if depth == 0 {
                out.push('\n');
            }
        }
        Some("blockquote") => {
            let mut inner = String::new();
            children.iter().for_each(|child| blocks(child, depth, &mut inner));
            inner.trim_end().lines().for_each(|line| out.push_str(&format!("> {line}\n")));
            out.push('\n');
        }
        _ => children.iter().for_each(|child| blocks(child, depth, out)),
    }
}

fn inline(nodes: &[Value]) -> String {
    let mut out = String::new();
    for node in nodes {
        match node.get("type").and_then(Value::as_str) {
            Some("text") => {
                let mut text = node.get("text").and_then(Value::as_str).unwrap_or_default().to_owned();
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
            item: Item { id: "1".into(), title: "Plan  Q1".into(), started_at: 0, seconds: 2700, app: None, folder: None, tags: vec!["q1".into()], people: vec!["Laura".into()], favorite: false, cover: None, waiting: false, unnamed: 0, suggested_title: None, title_auto: false, tasks: vec![Task { text: "Review prices".into(), owner: Some("Pedro".into()), done: true, ..Task::default() }] },
            summary_only: false,
            transcribing: false,
            losses: Vec::new(),
            formatted: Vec::new(),
            segments: vec![Segment { id: 1, start_ms: 65_000, end_ms: 70_000, speaker: Some("v2".into()), text: "Yes,\nthe 15th".into() }],
            summary: Some(json!({"decisions": [{"text": "Launch on the 15th", "sources": [1]}], "tasks": [], "questions": [], "keyPoints": []})),
            summary_doc: doc.map(|doc| doc.to_string()),
            edited: false,
            notes: "Check margins".into(),
            pictures: Vec::new(),
            voices: Default::default(),
            marks: Vec::new(),
            marked: Vec::new(),
        }
    }

    #[test]
    fn a_partial_summary_keeps_its_warning_even_without_a_transcript() {
        use crate::meetings::capture::losses::{Loss, Reason};
        let mut doc = meeting(None);
        doc.losses.push(Loss { start_ms: 65_010, end_ms: 66_340, reason: Reason::Queue });
        let en = markdown(&doc, None, Language::En, false);
        let es = summary_markdown(&doc, Language::Es);
        assert!(en.contains("Partial transcript") && en.contains("Processing overloaded"));
        assert!(es.contains("Transcripción parcial") && es.contains("Sobrecarga de procesamiento"));
        assert!(es.contains("01:05.010–01:06.340"));
    }

    #[test]
    fn the_model_summary_exports_with_tasks_notes_and_transcript() {
        let text = markdown(&meeting(None), Some("Launch"), Language::En, true);
        assert!(text.starts_with("# Plan Q1\n\n- Date: "), "{text}");
        assert!(text.contains("- People: Laura\n- Folder: Launch\n- Tags: #q1\n"));
        assert!(text.contains("## Decisions\n\n- Launch on the 15th\n"));
        assert!(text.contains("## Tasks\n\n- [x] Review prices (Pedro)\n"));
        assert!(text.contains("## Notes\n\nCheck margins"));
        assert!(text.contains("**Person 2** (01:05): Yes, the 15th"));
        assert!(!markdown(&meeting(None), None, Language::Es, false).contains("Transcripción"));
    }

    #[test]
    fn the_transcript_exports_as_paragraphs_per_speaker() {
        let line = |id: u64, start_ms: u64, speaker: &str, text: &str| Segment { id, start_ms, end_ms: start_ms + 500, speaker: Some(speaker.into()), text: text.into() };
        let mut m = meeting(None);
        m.segments = vec![
            line(1, 0, "you", "Hola"), line(2, 600, "you", ", todos."), line(3, 1200, "you", "vamos"), line(4, 1800, "you", "a empezar"),
            line(5, 2400, "v1", "Sí."), line(6, 20_000, "v1", "Otra idea que llega mucho después."), line(7, 21_000, "v1", "ok"),
        ];
        let text = markdown(&m, None, Language::En, true);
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
        let text = summary_markdown(&meeting(Some(doc)), Language::Es);
        assert!(text.contains("## Decisiones\n\n- **Lanzamos**\n"), "{text}");
        assert!(!text.contains("Launch on the 15th"));
    }
}
