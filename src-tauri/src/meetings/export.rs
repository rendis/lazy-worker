//! A meeting as Markdown text, for the pasteboard ("Copiar resumen") and for a file ("Exportar"). Both leave the vault,
//! so the webview asks for them by id and the app builds the text itself: the content never travels through a request.
//!
//! The summary is the one the person sees: their edited text when they edited it (Tiptap JSON, read here as a tree of
//! blocks), the model's summary otherwise. The pending items are the structured ones, as a task list.

use crate::meetings::{
    summary::{prompt::{Contributes, Contribution, Kind, Outcome, Report, Settled}, Roster, Summary},
    vault::Meeting,
};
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
    overview: &'static str,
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
    by_person: &'static str,
    blockers: &'static str,
    and: &'static str,
    /// done, next, blocker, waiting, asks (`Report::ALL`).
    reports: [&'static str; 5],
    /// One and many of: agreements, blockers, open questions, tasks.
    counts: [(&'static str, &'static str); 4],
    /// The points of a daily that nobody raised as their own, what came of a point when agreed, and how a person replied
    /// (recommends, helps, proposes, objects, informs: `Contributes::ALL`).
    team: &'static str,
    agreed: &'static str,
    replies: [&'static str; 5],
}

// The words of the document (`src/i18n/messages.ts`: docAgreements, kindDecision, docAbsent, docByPerson, report…, count…,
// docRowTeam, docOutcomeAgreed, docContrib…).
const EN: Words = Words {
    date: "Date", people: "People", folder: "Folder", tags: "Tags", decisions: "Agreements", tasks: "Tasks", overview: "Overview", decision: "Agreement", question: "Open question",
    blocker: "Blocker", questions: "Open questions", key_points: "Key points", notes: "Notes", transcript: "Transcript", you: "You", minutes: "min", absent: "Absent",
    by_person: "By person", blockers: "Blockers", and: "and", reports: ["Did", "Next", "Blocker", "Waiting on", "Asks"],
    counts: [("agreement", "agreements"), ("blocker", "blockers"), ("open question", "open questions"), ("task", "tasks")],
    team: "Shared", agreed: "Agreed", replies: ["recommends", "helps", "proposes", "objects", "informs"],
};
const ES: Words = Words {
    date: "Fecha", people: "Personas", folder: "Carpeta", tags: "Etiquetas", decisions: "Acuerdos", tasks: "Tareas", overview: "Lo importante", decision: "Acuerdo", question: "Por definir",
    blocker: "Bloqueo", questions: "Por definir", key_points: "Puntos clave", notes: "Notas", transcript: "Transcripción", you: "Tú", minutes: "min", absent: "Ausente",
    by_person: "Por persona", blockers: "Bloqueos", and: "y", reports: ["Hizo", "Sigue", "Bloqueo", "Espera", "Pide"],
    counts: [("acuerdo", "acuerdos"), ("bloqueo", "bloqueos"), ("por definir", "por definir"), ("tarea", "tareas")],
    team: "De todos", agreed: "Quedó", replies: ["recomienda", "ayuda", "propone", "objeta", "informa"],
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

    /// "Gonzalo and You", "Ana, Luis and You".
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
        for (voice, start_ms, text) in paragraphs(&meeting.segments) {
            let seconds = start_ms / 1000;
            out.push_str(&format!("**{}** ({:02}:{:02}): {}\n\n", speaker(voice.as_deref(), w, &people), seconds / 60, seconds % 60, text));
        }
    }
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
    if let Some(doc) = &meeting.summary_doc {
        // The person's own text. A broken document falls back to nothing here, never to a loss: it stays in the vault.
        if let Ok(doc) = serde_json::from_str::<Value>(doc) {
            blocks(&doc, 0, &mut out, people);
        }
    } else if let Some(summary) = meeting.summary.as_ref().and_then(|summary| serde_json::from_value::<Summary>(summary.clone()).ok()) {
        let daily = meeting.item.kind.as_deref() == Some(crate::meetings::organize::kinds::DAILY) && !summary.by_person.is_empty();
        model_summary(&summary, daily, meeting.item.tasks.len(), w, people, &mut out);
    }
    if !meeting.item.tasks.is_empty() {
        out.push_str(&format!("## {}\n\n", w.tasks));
        for task in &meeting.item.tasks {
            let mut line = format!("- [{}] {}", if task.done { "x" } else { " " }, one_line(&people.resolve(&task.text)));
            let by: Vec<String> = task.owner.iter().map(|owner| one_line(&people.resolve(owner))).chain(task.due.iter().cloned()).collect();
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

/// The replies to a point and what came of it, as the document shows them: a nested list under the point ("Gonzalo
/// recomienda: …"), then "→ Quedó: …" with who does it, or "→ Por definir: …".
fn replies(contributions: &[Contribution], outcome: Option<&Outcome>, w: &Words, people: &People, out: &mut String) {
    for reply in contributions.iter().filter(|reply| !reply.text.trim().is_empty()) {
        let how = w.replies[Contributes::ALL.iter().position(|kind| *kind == reply.kind).unwrap_or(4)];
        out.push_str(&format!("  - {} {how}: {}\n", people.person(&reply.speaker), people.short(&reply.text)));
    }
    if let Some(outcome) = outcome.filter(|outcome| !outcome.text.trim().is_empty()) {
        let (word, owner) = match outcome.kind {
            Settled::Agreed => (w.agreed, outcome.owner.as_deref().map(|owner| format!(" ({})", people.person(owner))).unwrap_or_default()),
            Settled::Open => (w.question, String::new()),
        };
        out.push_str(&format!("  - → **{word}:** {}{owner}\n", people.short(&outcome.text)));
    }
}

/// The agreements that came of the points of a daily, listed once in Acuerdos with everyone who brought them there.
fn agreements(summary: &Summary) -> Vec<(&Outcome, Vec<String>)> {
    fn with<'a>(author: Option<&String>, contributions: &[Contribution], outcome: &'a Option<Outcome>) -> Option<(&'a Outcome, Vec<String>)> {
        let outcome = outcome.as_ref().filter(|outcome| outcome.kind == Settled::Agreed && !outcome.text.trim().is_empty())?;
        let mut who: Vec<String> = Vec::new();
        for person in author.into_iter().chain(contributions.iter().map(|reply| &reply.speaker)).chain(outcome.owner.as_ref()) {
            if person.starts_with("@{") && !who.contains(person) {
                who.push(person.clone());
            }
        }
        Some((outcome, who))
    }
    let persons = summary.by_person.iter().flat_map(|person| person.items.iter().filter_map(move |item| with(Some(&person.person), &item.contributions, &item.outcome)));
    let team = summary.team.iter().filter_map(|point| with(point.author.as_ref(), &point.contributions, &point.outcome));
    let topics = summary.topics.iter().flat_map(|topic| &topic.points).filter_map(|point| with(point.author.as_ref(), &point.contributions, &point.outcome));
    persons.chain(team).chain(topics).collect()
}

/// The summary that the model wrote, as the document shows it. Version 2 is the overview, then the topics with the people
/// who spoke in each and their points (agreements, open questions and blockers named in words), or, for a daily with updates
/// by person, the agreements, blockers and open questions together and then each person's updates. Version 1 is its
/// sections. The tasks come apart, from the structured ones (`tasks` counts them for the line of counts).
fn model_summary(summary: &Summary, daily: bool, tasks: usize, w: &Words, people: &People, out: &mut String) {
    let time = |ms: u64| format!("{:02}:{:02}", ms / 60_000, ms / 1000 % 60);
    let shared = |list: &[String]| if list.len() > 1 { format!(" ({})", people.joined(list, w)) } else { String::new() };
    if summary.is_v2() {
        if let Some(overview) = &summary.overview {
            out.push_str(&format!("## {}\n\n{}\n\n", w.overview, people.short(overview)));
        }
        let points: Vec<&crate::meetings::summary::prompt::Point> = summary.topics.iter().flat_map(|topic| &topic.points).collect();
        let count = |kind: Kind| points.iter().filter(|point| point.kind == kind).count();
        let absent = |out: &mut String| {
            for absent in &summary.absent {
                let reason = absent.reason.as_deref().map(|reason| format!(", {}", one_line(reason))).unwrap_or_default();
                out.push_str(&format!("*{}: {}{reason}*\n\n", w.absent, one_line(&absent.name)));
            }
        };
        if daily {
            if !summary.team.is_empty() {
                out.push_str(&format!("### {}\n\n", w.team));
                for point in &summary.team {
                    out.push_str(&format!("- {}\n", people.short(&point.text)));
                    replies(&point.contributions, point.outcome.as_ref(), w, people, out);
                }
                out.push('\n');
            }
            let agreed = agreements(summary);
            for (kind, title) in [(Kind::Decision, w.decisions), (Kind::Blocker, w.blockers), (Kind::Question, w.questions)] {
                let outcomes: &[(&Outcome, Vec<String>)] = if kind == Kind::Decision { &agreed } else { &[] };
                // An agreement that also came as a point of its own is listed once, as what came of its point.
                let same = |a: &str, b: &str| a.trim().trim_end_matches(['.', ';', ':']).eq_ignore_ascii_case(b.trim().trim_end_matches(['.', ';', ':']));
                let of_kind: Vec<_> = points.iter().filter(|point| point.kind == kind && !outcomes.iter().any(|(outcome, _)| same(&outcome.text, &point.text))).collect();
                if of_kind.is_empty() && outcomes.is_empty() {
                    continue;
                }
                out.push_str(&format!("### {title}\n\n"));
                for point in of_kind {
                    out.push_str(&format!("- {}{}\n", people.short(&point.text), shared(&point.people)));
                }
                for (outcome, who) in outcomes {
                    let owner = outcome.owner.as_deref().map(|owner| format!(" → {}", people.person(owner))).unwrap_or_default();
                    out.push_str(&format!("- {}{owner}{}\n", people.short(&outcome.text), shared(who)));
                }
                out.push('\n');
            }
            out.push_str(&format!("## {}\n\n", w.by_person));
            for person in &summary.by_person {
                out.push_str(&format!("### {}\n\n", people.person(&person.person)));
                for kind in Report::ALL {
                    let label = w.reports[Report::ALL.iter().position(|known| *known == kind).unwrap_or(0)];
                    for item in person.items.iter().filter(|item| item.kind == kind) {
                        out.push_str(&format!("- **{label}:** {}{}\n", people.short(&item.text), shared(&item.people)));
                        replies(&item.contributions, item.outcome.as_ref(), w, people, out);
                    }
                }
                out.push('\n');
            }
            absent(out);
            return;
        }
        let counted: Vec<String> = [count(Kind::Decision), count(Kind::Blocker), count(Kind::Question), tasks]
            .into_iter()
            .zip(w.counts)
            .filter(|(count, _)| *count > 0)
            .map(|(count, (one, many))| format!("{count} {}", if count == 1 { one } else { many }))
            .collect();
        if !counted.is_empty() {
            out.push_str(&format!("{}\n\n", counted.join(" · ")));
        }
        absent(out);
        for topic in &summary.topics {
            let title = one_line(&people.resolve(&topic.title));
            let range = topic.start_ms.zip(topic.end_ms).map(|(start, end)| format!(" ({}–{})", time(start), time(end))).unwrap_or_default();
            let who = if topic.people.is_empty() { String::new() } else { format!(" · {}", topic.people.iter().map(|person| people.person(person)).collect::<Vec<_>>().join(", ")) };
            out.push_str(&format!("## {}{range}{who}\n\n", if title.is_empty() { "…" } else { &title }));
            for point in &topic.points {
                let kind = match point.kind {
                    Kind::Point => None,
                    Kind::Decision => Some(w.decision),
                    Kind::Question => Some(w.question),
                    Kind::Blocker => Some(w.blocker),
                };
                let text = people.short(&point.text);
                out.push_str(&match kind {
                    Some(kind) => format!("- **{kind}:** {text}\n"),
                    None => format!("- {text}\n"),
                });
                replies(&point.contributions, point.outcome.as_ref(), w, people, out);
            }
            out.push('\n');
        }
        return;
    }
    for (items, title) in [(&summary.decisions, w.decisions), (&summary.questions, w.questions), (&summary.key_points, w.key_points)] {
        if !items.is_empty() {
            out.push_str(&format!("## {title}\n\n"));
            for item in items {
                out.push_str(&format!("- {}\n", one_line(&people.resolve(&item.text))));
            }
            out.push('\n');
        }
    }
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
                let parts = item.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                // A point that several people share names them after its text, as the document does.
                let sharing = listed(item, "/attrs/people");
                let shared = if sharing.len() > 1 { format!(" ({})", people.joined(&sharing, words(people.language))) } else { String::new() };
                let mut first = true;
                for part in parts {
                    if matches!(part.get("type").and_then(Value::as_str), Some("bulletList" | "orderedList")) {
                        blocks(part, depth + 1, out, people);
                    } else {
                        let text = inline(part.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(), people);
                        let lead = if first { format!("{}{marker} ", "  ".repeat(depth)) } else { "  ".repeat(depth + 1) };
                        let after = if first { shared.as_str() } else { "" };
                        out.push_str(&format!("{lead}{text}{after}\n"));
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
            loss_note: false,
            formatted: Vec::new(),
            segments: vec![Segment { id: 1, start_ms: 65_000, end_ms: 70_000, speaker: Some("v2".into()), text: "Yes,\nthe 15th".into(), tentative: false, model: None }],
            summary: Some(json!({"decisions": [{"text": "Launch on the 15th", "sources": [1]}], "tasks": [], "questions": [], "keyPoints": []})),
            summary_doc: doc.map(|doc| doc.to_string()),
            edited: false,
            notes: "Check margins".into(),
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
        assert!(text.contains("## Tasks\n\n- [x] Review prices (Pedro)\n"));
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
    fn a_daily_exports_by_person_and_any_other_meeting_by_topic_with_its_people() {
        let mut m = meeting(None);
        m.voices.names.insert("v2".into(), "Gonzalo Pérez".into());
        m.voices.names.insert("v3".into(), "Ricardo".into());
        m.summary = Some(json!({"version": 2, "overview": "@{v2} avanzó.",
            "topics": [{"title": "Salida", "startMs": 40_000, "endMs": 370_000, "people": ["@{v2}", "@{you}"], "points": [
                {"text": "El POS no llega a la API.", "kind": "blocker", "sources": [1], "people": ["@{v2}", "@{you}"]},
                {"text": "Instrumentar los servicios.", "kind": "decision", "sources": [1]}]}],
            "absent": [{"name": "David", "reason": "en una entrevista", "sources": [1]}],
            "byPerson": [{"person": "@{v2}", "items": [{"kind": "done", "text": "Habilitó la salida.", "sources": [1]}, {"kind": "blocker", "text": "El POS.", "sources": [1]}]},
                         {"person": "Ricardo", "items": [{"kind": "waiting", "text": "El correo de @{v2}.", "sources": [1]}]}],
            "tasks": []}));
        let topics = summary_markdown(&m, Language::Es, None);
        assert!(topics.contains("## Lo importante\n\nGonzalo avanzó.\n\n1 acuerdo · 1 bloqueo · 1 tarea\n\n*Ausente: David, en una entrevista*\n\n## Salida (00:40–06:10) · Gonzalo, Tú\n\n- **Bloqueo:** El POS"), "{topics}");
        assert!(!topics.contains("Por persona"), "{topics}");
        m.item.kind = Some("daily".into());
        let daily = summary_markdown(&m, Language::Es, None);
        assert!(daily.contains("### Acuerdos\n\n- Instrumentar los servicios.\n\n### Bloqueos\n\n- El POS no llega a la API. (Gonzalo y Tú)\n\n## Por persona\n\n### Gonzalo\n\n- **Hizo:** Habilitó la salida.\n- **Bloqueo:** El POS.\n\n### Ricardo\n\n- **Espera:** El correo de Gonzalo.\n\n*Ausente: David, en una entrevista*\n"), "{daily}");
        assert!(!daily.contains("## Salida"), "{daily}");
        // A daily with no updates by person reads by topic.
        m.summary.as_mut().unwrap()["byPerson"] = json!([]);
        assert!(summary_markdown(&m, Language::En, None).contains("## Salida (00:40–06:10) · Gonzalo, You"));
    }

    #[test]
    fn replies_and_outcomes_export_as_a_nested_list_and_agreements_are_listed_once_with_who_brought_them() {
        let mut m = meeting(None);
        m.item.kind = Some("daily".into());
        m.voices.names.insert("v2".into(), "Gonzalo".into());
        m.voices.names.insert("v3".into(), "Jorge".into());
        m.summary = Some(json!({"version": 2, "overview": "Daily.",
            "topics": [{"title": "Salida", "points": [{"text": "El POS no llega a la API.", "kind": "blocker", "sources": [1]},
                {"text": "Instrumentar los servicios", "kind": "decision", "sources": [1]}]}],
            "byPerson": [{"person": "@{v2}", "items": [{"kind": "blocker", "text": "El POS.", "sources": [1],
                "contributions": [{"speaker": "@{you}", "kind": "informs", "text": "No llega nada.", "sources": [1]},
                                  {"speaker": "@{v3}", "kind": "recommends", "text": "Probar desde la tienda.", "sources": [1]}],
                "outcome": {"kind": "agreed", "text": "Instrumentar los servicios.", "owner": "@{you}", "sources": [1]}}]}],
            "team": [{"text": "No hay DHCP.", "kind": "blocker", "sources": [1],
                "contributions": [{"speaker": "@{v3}", "kind": "objects", "text": "No alcanza el tiempo.", "sources": [1]}],
                "outcome": {"kind": "open", "text": "Se decide mañana.", "sources": [1]}}],
            "tasks": []}));
        let daily = summary_markdown(&m, Language::Es, None);
        assert!(daily.contains("### De todos\n\n- No hay DHCP.\n  - Jorge objeta: No alcanza el tiempo.\n  - → **Por definir:** Se decide mañana.\n\n### Acuerdos\n\n- Instrumentar los servicios. → Tú (Gonzalo, Tú y Jorge)\n"), "{daily}");
        assert_eq!(daily.matches("Instrumentar los servicios").count(), 2, "{daily}");
        assert!(daily.contains("- **Bloqueo:** El POS.\n  - Tú informa: No llega nada.\n  - Jorge recomienda: Probar desde la tienda.\n  - → **Quedó:** Instrumentar los servicios. (Tú)\n"), "{daily}");
        // By topic the same replies nest under their point.
        m.item.kind = None;
        m.summary.as_mut().unwrap()["topics"][0]["points"][0]["contributions"] = json!([{"speaker": "@{v3}", "kind": "helps", "text": "Lo mira hoy.", "sources": [1]}]);
        let topics = summary_markdown(&m, Language::En, None);
        assert!(topics.contains("- **Blocker:** El POS no llega a la API.\n  - Jorge helps: Lo mira hoy.\n"), "{topics}");
    }

    #[test]
    fn a_summary_of_version_two_exports_its_overview_topics_and_tasks_with_the_names_of_its_people() {
        let mut m = meeting(None);
        m.voices.names.insert("v2".into(), "Tommy".into());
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
        assert!(es.contains("## Lo importante\n\nTommy y Laura cierran el plan con Persona 7.\n\n1 acuerdo · 1 bloqueo · 1 por definir · 1 tarea\n\n## Precios (01:05–02:05)\n\n"), "{es}");
        assert!(es.contains("- Los precios suben.\n- **Acuerdo:** Tommy aprueba la subida.\n- **Por definir:** ¿Quién avisa a clientes?\n- **Bloqueo:** Falta el contrato.\n"), "{es}");
        assert!(es.contains("## Tareas\n\n- [ ] Tú envía el plan a Laura (Tú, viernes)\n"), "{es}");
        assert!(!es.contains("legacy only") && !es.contains("@{"), "version 2 does not print the sections that fill version 1");
        let en = summary_markdown(&m, Language::En, Some("Reynaldo"));
        assert!(en.contains("- **Agreement:** Tommy aprueba"), "{en}");
        assert!(en.contains("- [ ] Reynaldo envía el plan a Laura (Reynaldo, viernes)"), "{en}");
        assert!(en.contains("## Overview"), "{en}");
        // A person named in the text of the edited summary, by token or by mention node, also reads as a name.
        let doc = json!({"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Habló @{v2} con "}, {"type": "mention", "attrs": {"voice": "v3"}}]}]});
        m.summary_doc = Some(doc.to_string());
        assert!(summary_markdown(&m, Language::Es, None).contains("Habló Tommy con Laura"));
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
}
