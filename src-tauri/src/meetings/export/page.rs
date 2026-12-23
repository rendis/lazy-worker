//! The summary as the document shows it (`src/meetings/summary-page.ts`), in Markdown: what matters most, what is on the
//! person at the device, what is on everyone else, what was decided and what is left, and the detail by topic. The parts come
//! from the summary that the model wrote or from the text that the person edited; the tasks go in the part of their owner.

use super::{blocks, inline, listed, one_line, People, Words};
use crate::meetings::{
    model::Task,
    summary::{decided::decided, prompt::{Contributes, Contribution, Kind, Report, Settled}, Summary},
};
use serde_json::Value;

/// What the summary says of a person, as Markdown lines.
struct Person {
    name: String,
    lines: Vec<String>,
}

/// The parts of a summary, each one already Markdown.
#[derive(Default)]
pub(super) struct Page {
    lead: String,
    people: Vec<Person>,
    decided: String,
    topics: String,
    /// A summary of before, with its sections in one text: the tasks go before it.
    sections: bool,
}

/// The part that carries a meeting, by its type (`centerOf` in `src/meetings/summary-blocks.ts`).
#[derive(PartialEq)]
enum Center {
    People,
    Decided,
    Topics,
}

fn center(kind: Option<&str>) -> Center {
    match kind {
        Some("planning" | "refinement") => Center::Decided,
        Some("interview") => Center::Topics,
        _ => Center::People,
    }
}

/// With a client, what they ask for shows even when a task answers it.
fn shows_asks(kind: Option<&str>) -> bool {
    kind == Some("client")
}

/// The replies to a point and what came of it: a nested list under the point ("Esteban recomienda: …"), then "→ Quedó: …"
/// with who sees to it, or "→ Por definir: …".
fn replies(contributions: &[Contribution], outcome: Option<&crate::meetings::summary::prompt::Outcome>, question: bool, w: &Words, people: &People, out: &mut String) {
    for reply in contributions.iter().filter(|reply| !reply.text.trim().is_empty()) {
        let how = w.replies[Contributes::ALL.iter().position(|kind| *kind == reply.kind).unwrap_or(4)];
        out.push_str(&format!("  - {} {how}: {}\n", people.person(&reply.speaker), people.short(&reply.text)));
    }
    if let Some(outcome) = outcome {
        // A question that stayed open says so once, on its point.
        let mark = if question && outcome.kind == Settled::Open { String::new() } else { format!("**{}:** ", if outcome.kind == Settled::Agreed { w.agreed } else { w.question }) };
        out.push_str(&format!("  - → {mark}{}{}\n", people.short(&outcome.text), seen_by(outcome.owner.as_deref(), w, people)));
    }
}

/// " (lo ve Esteban)", " (lo ves tú)", or nothing when nobody sees to it yet.
pub(super) fn seen_by(owner: Option<&str>, w: &Words, people: &People) -> String {
    match owner {
        Some("@{you}") if people.roster.me().is_none() => format!(" ({})", w.seen_by_you),
        Some(owner) => format!(" ({} {})", w.seen_by, people.person(owner)),
        None => String::new(),
    }
}

impl Page {
    /// The parts of the summary that the model wrote.
    pub(super) fn of_model(summary: &Summary, kind: Option<&str>, w: &Words, people: &People) -> Self {
        let mut page = Self::default();
        if !summary.is_v2() {
            page.sections = true;
            for (items, title) in [(&summary.decisions, w.decisions), (&summary.questions, w.questions), (&summary.key_points, w.key_points)] {
                if !items.is_empty() {
                    page.lead.push_str(&format!("## {title}\n\n"));
                    items.iter().for_each(|item| page.lead.push_str(&format!("- {}\n", one_line(&people.resolve(&item.text)))));
                    page.lead.push('\n');
                }
            }
            return page;
        }
        if let Some(overview) = &summary.overview {
            page.lead.push_str(&format!("{}\n\n", people.short(overview)));
        }
        for absent in &summary.absent {
            let reason = absent.reason.as_deref().map(|reason| format!(", {}", one_line(reason))).unwrap_or_default();
            page.lead.push_str(&format!("*{}: {}{reason}*\n\n", w.absent, one_line(&absent.name)));
        }
        for person in &summary.by_person {
            let mut lines = Vec::new();
            for report in [Report::Done, Report::Next, Report::Waiting, Report::Asks] {
                let hidden = |boxed: bool| boxed && !(report == Report::Asks && shows_asks(kind));
                lines.extend(person.items.iter().filter(|item| item.kind == report && !hidden(item.boxed)).map(|item| format!("- **{}:** {}\n", w.report(report), people.short(&item.text))));
            }
            if !lines.is_empty() {
                page.people.push(Person { name: people.whole(&person.person), lines });
            }
        }
        for item in decided(summary) {
            let who = if item.people.is_empty() { String::new() } else { format!(" ({})", people.joined(&item.people.iter().map(|person| (*person).to_owned()).collect::<Vec<_>>(), w)) };
            page.decided.push_str(&format!("- **{}:** {}{who}{}\n", w.kind(item.kind), people.short(item.text), seen_by(item.owner, w, people)));
            replies(item.contributions, item.outcome, item.kind == Kind::Question, w, people, &mut page.decided);
        }
        let time = |ms: u64| format!("{:02}:{:02}", ms / 60_000, ms / 1000 % 60);
        for topic in &summary.topics {
            let points: Vec<_> = topic.points.iter().filter(|point| point.kind == Kind::Point).collect();
            if points.is_empty() {
                continue;
            }
            let title = one_line(&people.resolve(&topic.title));
            let range = topic.start_ms.zip(topic.end_ms).map(|(start, end)| format!(" ({}–{})", time(start), time(end))).unwrap_or_default();
            let who = if topic.people.is_empty() { String::new() } else { format!(" · {}", topic.people.iter().map(|person| people.person(person)).collect::<Vec<_>>().join(", ")) };
            page.topics.push_str(&format!("### {}{range}{who}\n\n", if title.is_empty() { "…" } else { &title }));
            for point in points {
                page.topics.push_str(&format!("- {}\n", people.short(&point.text)));
                // What came of a plain point is in the box.
                replies(&point.contributions, None, false, w, people, &mut page.topics);
            }
            page.topics.push('\n');
        }
        page
    }

    /// The parts of the text that the person edited, as the vault keeps it (`src/meetings/summary-doc.ts`, `flat`): a row of
    /// the box or of a person is a paragraph that says which one, followed by its list.
    pub(super) fn of_doc(doc: &Value, w: &Words, people: &People) -> Self {
        let mut page = Self::default();
        if doc.get("version").and_then(Value::as_u64) != Some(2) {
            page.sections = true;
            blocks(doc, 0, &mut page.lead, people);
            return page;
        }
        let content = doc.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let text = |node: &Value, name: &str| node.pointer(&format!("/attrs/{name}")).and_then(Value::as_str).map(str::to_owned);
        let level = |node: &Value| node.pointer("/attrs/heading").and_then(Value::as_u64);
        let mut started = false;
        let mut at = 0;
        while at < content.len() {
            let node = &content[at];
            let next = content.get(at + 1);
            at += 1;
            if node.pointer("/attrs/compat").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            if let Some(person) = text(node, "person") {
                page.people.push(Person { name: people.whole(&person), lines: Vec::new() });
                started = true;
            } else if let (Some(row), Some(list)) = (text(node, "row"), next.filter(|next| next.get("type").and_then(Value::as_str) == Some("bulletList"))) {
                at += 1;
                started = true;
                let mark = format!("**{}:** ", w.row(&row));
                let items = list.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                let lines = items.iter().map(|one| {
                    let mut line = String::new();
                    list_item(one, "-", 0, &mark, &mut line, people);
                    line
                });
                match page.people.last_mut().filter(|_| node.pointer("/attrs/box").and_then(Value::as_bool) != Some(true)) {
                    Some(person) => person.lines.extend(lines),
                    None => page.decided.extend(lines),
                }
            } else if level(node) == Some(2) && next.is_some_and(|next| text(next, "person").is_some() || text(next, "note").as_deref() == Some("overview")) {
                // The heading that the file keeps for a release of before.
            } else if matches!(text(node, "note").as_deref(), Some("overview" | "absent")) || (!started && level(node).is_none()) {
                blocks(node, 0, &mut page.lead, people);
            } else {
                started = true;
                blocks(node, 0, &mut page.topics, people);
            }
        }
        page.people.retain(|person| !person.lines.is_empty());
        page
    }

    /// The whole summary: the parts in the order of the type of the meeting, each task under who does it.
    pub(super) fn write(mut self, kind: Option<&str>, tasks: &[Task], w: &Words, people: &People, out: &mut String) {
        let me = people.whole("@{you}");
        // Everything of a person, by the name the document shows: what the summary says, and their tasks before it.
        let mut nobody: Vec<String> = Vec::new();
        for (at, task) in tasks.iter().enumerate() {
            let mine = |owner: &str| [me.as_str(), "You", "Tú", "Yo", "Me"].iter().any(|name| name.eq_ignore_ascii_case(owner));
            let owner = match (&task.owner_voice, &task.owner) {
                (Some(voice), _) => Some(people.whole(&format!("@{{{voice}}}"))),
                (None, Some(owner)) => Some(people.whole(owner)).map(|owner| if mine(&owner) { me.clone() } else { owner }),
                (None, None) => None,
            };
            let due = task.due.as_deref().map(|due| format!(" ({})", one_line(due))).unwrap_or_default();
            let line = format!("- [{}] {}{due}\n", if task.done { "x" } else { " " }, one_line(&people.resolve(&task.text)));
            let Some(owner) = owner else {
                nobody.push(line);
                continue;
            };
            let known = self.people.iter().position(|person| person.name.to_lowercase() == owner.to_lowercase()).unwrap_or_else(|| {
                self.people.push(Person { name: owner, lines: Vec::new() });
                self.people.len() - 1
            });
            // In the order they are listed, after what the person did.
            let lines = &mut self.people[known].lines;
            let did = lines.iter().filter(|line| line.starts_with(&format!("- **{}:**", w.report(Report::Done)))).count();
            let before = tasks[..at].iter().filter(|other| (&other.owner_voice, &other.owner) == (&task.owner_voice, &task.owner)).count();
            lines.insert((did + before).min(lines.len()), line);
        }
        let mine = self.people.iter().position(|person| person.name == me).map(|at| self.people.remove(at));
        if !self.sections {
            out.push_str(&self.lead);
        }
        if let Some(mine) = mine {
            out.push_str(&format!("## {}\n\n{}\n", w.for_you, mine.lines.concat()));
        }
        let mut others = String::new();
        for person in &self.people {
            others.push_str(&format!("### {}\n\n{}\n", person.name, person.lines.concat()));
        }
        if !nobody.is_empty() {
            others.push_str(&format!("### {}\n\n{}\n", w.nobody, nobody.concat()));
        }
        let center = if self.sections { Center::People } else { center(kind) };
        let one = self.people.len() == 1 && nobody.is_empty();
        let others = (match kind {
            Some("client") => w.others_client,
            Some("one-to-one") if one => w.other_one,
            _ => w.others,
        }, others);
        let decided = (if center == Center::Decided { w.decided_planning } else { w.decided }, if self.decided.is_empty() { String::new() } else { format!("{}\n", self.decided) });
        let topics = (if center == Center::Topics { w.answers } else { w.by_topic }, self.topics);
        let parts = match center {
            Center::People => [others, decided, topics],
            Center::Decided => [decided, others, topics],
            Center::Topics => [topics, others, decided],
        };
        for (title, text) in parts.into_iter().filter(|(_, text)| !text.is_empty()) {
            out.push_str(&format!("## {title}\n\n{text}"));
        }
        if self.sections {
            out.push_str(&self.lead);
        }
    }
}

/// One item of a list with its replies and what came of it, as the document shows them. `mark` goes before its words.
pub(super) fn list_item(node: &Value, marker: &str, depth: usize, mark: &str, out: &mut String, people: &People) {
    let w = super::words(people.language);
    let parts = node.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let who = listed(node, "/attrs/people");
    // Who a blocker stops, after its text.
    let shared = if who.is_empty() || mark.is_empty() && who.len() < 2 { String::new() } else { format!(" ({})", people.joined(&who, w)) };
    for (at, part) in parts.iter().enumerate() {
        if matches!(part.get("type").and_then(Value::as_str), Some("bulletList" | "orderedList")) {
            blocks(part, depth + 1, out, people);
            continue;
        }
        let content = part.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let attr = |name: &str| part.pointer(&format!("/attrs/{name}")).and_then(Value::as_str);
        let owner = seen_by(attr("owner"), w, people);
        if at == 0 {
            // A reply starts with its person, then how they replied.
            let text = match (attr("contrib").and_then(|how| w.reply(how)), content.split_first()) {
                (Some(how), Some((speaker, said))) => format!("{} {how}: {}", inline(std::slice::from_ref(speaker), people), inline(said, people)),
                _ => inline(content, people),
            };
            out.push_str(&format!("{}{marker} {mark}{text}{shared}{owner}\n", "  ".repeat(depth)));
        } else {
            let text = inline(content, people);
            let lead = "  ".repeat(depth + 1);
            match attr("outcome") {
                Some(outcome) => out.push_str(&format!("{lead}- → **{}:** {text}{owner}\n", if outcome == "open" { w.question } else { w.agreed })),
                None => out.push_str(&format!("{lead}{text}\n")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// A type that the page names must exist: a renamed one would fall back to the people in silence.
    #[test]
    fn the_types_that_change_the_page_exist() {
        let keys: Vec<String> = crate::meetings::organize::kinds::base().into_iter().map(|kind| kind.key).collect();
        for key in ["planning", "refinement", "interview", "client", "one-to-one"] {
            assert!(keys.iter().any(|known| known == key), "{key} in {keys:?}");
        }
    }
}
