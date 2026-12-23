//! What was decided and what is left: every agreement, blocker and open question of a summary, each one once, whatever the
//! number of places the model wrote it in (a topic, the updates of a person, or what came of another point). The same rules
//! as `boxOf` in `src/meetings/summary-blocks.ts`, which the document uses; this one serves the copies and the exports.

use super::prompt::{Contribution, Kind, Outcome, Point, Report, Settled, Summary};
use crate::meetings::search::text::fold;
use std::collections::HashSet;

/// How much of the shorter sentence the other one repeats, for two that cite a same line, to be the same thing in other words.
const SAME_SHARE: f64 = 0.6;

#[derive(Clone, Debug)]
pub struct Decided<'a> {
    /// `Kind::Point` is a point of the team that is none of the three.
    pub kind: Kind,
    pub text: &'a str,
    sources: &'a [u64],
    /// Who sees to it, as a token or a name.
    pub owner: Option<&'a str>,
    /// Who a blocker stops, as tokens.
    pub people: Vec<&'a str>,
    pub contributions: &'a [Contribution],
    pub outcome: Option<&'a Outcome>,
}

fn same_text(a: &str, b: &str) -> bool {
    let plain = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(['.', ';', ':']).to_lowercase();
    plain(a) == plain(b)
}

/// How the common words of both languages start (`stems`): they say nothing about what a sentence is about.
const COMMON: [&str; 26] = ["about", "como", "cuand", "desde", "entre", "esta", "estan", "este", "esto", "from", "hasta", "have", "para", "pero", "porqu", "sobre", "that", "their", "there", "they", "this", "tiene", "until", "when", "will", "with"];

/// The words of substance of a sentence (long ones, and initials like "GPS"), by how they start: "servicio" and "servicios"
/// are one.
fn stems(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 4 || (word.chars().count() >= 2 && word.chars().all(|c| c.is_uppercase() || c.is_numeric())))
        .map(|word| word.chars().flat_map(char::to_lowercase).map(fold).take(5).collect::<String>())
        .filter(|stem| !COMMON.contains(&stem.as_str()))
        .collect()
}

/// Whether two sentences say the same: the same words, or a line in common and most of the words of the shorter one.
pub fn says_the_same(a: (&str, &[u64]), b: (&str, &[u64])) -> bool {
    if same_text(a.0, b.0) {
        return true;
    }
    if !a.1.iter().any(|id| b.1.contains(id)) {
        return false;
    }
    let (one, other) = (stems(a.0), stems(b.0));
    let short = one.len().min(other.len());
    short >= 2 && one.intersection(&other).count() as f64 / short as f64 >= SAME_SHARE
}

fn told(outcome: &Option<Outcome>) -> Option<&Outcome> {
    outcome.as_ref().filter(|outcome| !outcome.text.trim().is_empty())
}

impl<'a> Decided<'a> {
    fn of(point: &'a Point) -> Self {
        Self { kind: point.kind, text: &point.text, sources: &point.sources, owner: None, people: Vec::new(), contributions: &point.contributions, outcome: told(&point.outcome) }
    }

    fn says(&self, text: &str, sources: &[u64]) -> bool {
        says_the_same((self.text, self.sources), (text, sources))
    }
}

/// Adds an item, or gives what it brings to the one that already says it. `listed` is an item that the app found in the box
/// (`boxed`): by the same line, in any words.
fn put<'a>(items: &mut Vec<Decided<'a>>, next: Decided<'a>, listed: bool) {
    let same = |item: &Decided| item.kind == next.kind && item.says(next.text, next.sources);
    let line = |item: &Decided| listed && item.kind == next.kind && item.sources.iter().any(|id| next.sources.contains(id));
    let Some(at) = items.iter().position(same).or_else(|| items.iter().position(line)) else {
        items.push(next);
        return;
    };
    let known = &mut items[at];
    known.owner = known.owner.or(next.owner);
    for person in next.people {
        if !known.people.contains(&person) {
            known.people.push(person);
        }
    }
    if known.contributions.is_empty() {
        known.contributions = next.contributions;
    }
    known.outcome = known.outcome.or(next.outcome);
}

/// The items of the box, in the order it shows them: agreements, blockers, open questions, then what is of everyone.
pub fn decided(summary: &Summary) -> Vec<Decided<'_>> {
    let mut items: Vec<Decided> = Vec::new();
    let points = || summary.topics.iter().flat_map(|topic| &topic.points);
    let reports = || summary.by_person.iter().flat_map(|person| person.items.iter().map(move |item| (person.person.as_str(), item)));
    points().filter(|point| point.kind != Kind::Point).chain(&summary.team).for_each(|point| put(&mut items, Decided::of(point), false));
    for (person, item) in reports().filter(|(_, item)| item.kind == Report::Blocker) {
        put(&mut items, Decided { kind: Kind::Blocker, text: &item.text, sources: &item.sources, owner: None, people: vec![person], contributions: &item.contributions, outcome: told(&item.outcome) }, item.boxed);
    }
    // What came of an item: who does an agreement goes beside it, and words that the box already says are not said again.
    for at in 0..items.len() {
        let Some(outcome) = items[at].outcome else { continue };
        let settled = (outcome.kind == Settled::Agreed).then(|| items.iter().enumerate().position(|(other, item)| other != at && item.kind == Kind::Decision && item.says(&outcome.text, &outcome.sources))).flatten();
        let own = matches!(items[at].kind, Kind::Decision | Kind::Question) && items[at].says(&outcome.text, &outcome.sources);
        if let Some(to) = settled.or(own.then_some(at)) {
            items[to].owner = items[to].owner.or(outcome.owner.as_deref());
            items[at].outcome = None;
        }
    }
    // What came of a plain point, or of something a person did, is an agreement or an open question of the meeting.
    let plain = points().filter(|point| point.kind == Kind::Point).filter_map(|point| told(&point.outcome));
    let done = reports().filter(|(_, item)| item.kind != Report::Blocker).filter_map(|(_, item)| told(&item.outcome));
    for outcome in plain.chain(done) {
        // It may already read under a blocker.
        if items.iter().filter_map(|item| item.outcome).any(|known| says_the_same((&known.text, &known.sources), (&outcome.text, &outcome.sources))) {
            continue;
        }
        let kind = if outcome.kind == Settled::Agreed { Kind::Decision } else { Kind::Question };
        put(&mut items, Decided { kind, text: &outcome.text, sources: &outcome.sources, owner: outcome.owner.as_deref(), people: Vec::new(), contributions: &[], outcome: None }, false);
    }
    let order = |kind: Kind| [Kind::Decision, Kind::Blocker, Kind::Question, Kind::Point].iter().position(|known| *known == kind);
    items.sort_by_key(|item| order(item.kind));
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// The document reads the same file (`src/meetings/summary-blocks.test.ts`), so a copy says what the page shows.
    #[test]
    fn every_agreement_blocker_and_open_question_is_listed_once_as_the_document_lists_it() {
        let fixture: Value = serde_json::from_str(include_str!("../../../../src/meetings/summary-decided.fixture.json")).unwrap();
        let summary: Summary = serde_json::from_value(fixture["summary"].clone()).unwrap();
        let listed: Vec<Value> = decided(&summary).iter().map(|item| json!({"kind": item.kind, "text": item.text, "owner": item.owner, "people": item.people})).collect();
        assert_eq!(Value::from(listed), fixture["box"]);
    }

    #[test]
    fn two_sentences_are_one_when_they_share_a_line_and_most_words() {
        assert!(says_the_same(("Close the plan.", &[1]), ("close  the plan", &[9])));
        assert!(says_the_same(("El GPS no alcanza el mapa.", &[2]), ("El GPS no alcanza el mapa, aunque las bicis responden.", &[2, 3])));
        // Two ways to tell one blocker, as a model wrote them: the common words do not count.
        assert!(says_the_same(("Los talleres están bloqueados por la nevada para repartir las 30 bicicletas.", &[4]), ("El reparto en el centro está bloqueado por la nevada hasta que pare.", &[4])));
        assert!(!says_the_same(("El GPS no alcanza el mapa.", &[2]), ("El GPS no alcanza el mapa de rutas.", &[7])));
        assert!(!says_the_same(("Suben los precios.", &[2]), ("Falta el contrato.", &[2])));
    }
}
