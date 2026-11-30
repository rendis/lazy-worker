//! Which name does a voice have: the votes of the meeting window (proof of concept p8).
//!
//! While people talk, the window is read now and then (`screens::reading`), and each reading that shows a name is a
//! sighting at a moment of the meeting clock. The transcript says which voice talked at that moment. A sighting is a
//! vote for the voice that talked, and a voice gets a proposal when one name has at least `NEED` votes and at least
//! `SHARE` of all its votes. p8 tried 50, 60 and 70 percent with 3 votes, and 60 and 80 with 5: none proposed a wrong
//! name on Zoom and Meet, so the setting that names more people is the one used. The proposal is only a question for the
//! person: nothing is named without a yes.

use crate::meetings::vault::Proposal;
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// The least votes for a name.
pub const NEED: u32 = 3;
/// The least share of the votes of a voice that one name must have.
pub const SHARE: f32 = 0.6;
/// A sighting counts for a voice that spoke up to this long before or after it.
pub const SLACK_MS: u64 = 600;
/// How many sightings of one meeting are kept. A meeting of hours reads every few seconds.
pub const MAX_SIGHTINGS: usize = 20_000;

/// A name that the window showed at a moment of the meeting clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sighting {
    pub at_ms: u64,
    pub name: String,
}

/// A phrase of one voice. Only the voices of the meeting count, never the person at this device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub start_ms: u64,
    pub end_ms: u64,
    pub voice: String,
}

/// Lowercase letters of the whole label, without accents or marks (any script: a name is decomposed, its combining marks
/// go, and the letters stay), and without what a tile adds after the name (a role, a parenthesis, a cut).
pub fn norm(label: &str) -> String {
    // Lowercase first: a capital such as "İ" only decomposes into marks after it was lowered.
    let folded: String = label.to_lowercase().nfkd().filter(|c| !is_combining_mark(*c)).collect();
    // Cut at a role, a parenthesis, or the cut itself.
    let end = [" - ", " | ", "(", "[", "...", "…"].iter().filter_map(|mark| folded.find(mark)).min().unwrap_or(folded.len());
    folded[..end].chars().map(|c| if c.is_alphabetic() { c } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether the tile cut the label ("Laura Mén...").
fn is_cut(label: &str) -> bool {
    let label = label.trim();
    label.ends_with("...") || label.ends_with('…')
}

/// The key of a label: its whole normalized name, so two people with a first name and a similar surname never share a
/// tally. A label that the tile cut keeps only what it shows; `tally` joins it to the whole name it is the start of.
pub fn key(label: &str) -> String {
    norm(label)
}

/// Whether two labels name the same person: one starts with the other, or most of their words are shared.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (norm(a), norm(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if (b.starts_with(&a) && a.len() >= 4) || a.starts_with(&b) {
        return true;
    }
    let (left, right): (BTreeSet<&str>, BTreeSet<&str>) = (a.split(' ').collect(), b.split(' ').collect());
    left.intersection(&right).count() as f32 / left.union(&right).count() as f32 >= 0.5
}

/// What one voice was called: votes by key, the longest form read for each key, and the total.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub total: u32,
    pub names: BTreeMap<String, (u32, String)>,
}

/// The voice that talked at `at_ms`: the one whose phrase holds the moment, else the one whose phrase is within the
/// slack. A moment between two voices belongs to neither.
fn voice_at<'a>(turns: &'a [Turn], at_ms: u64) -> Option<&'a str> {
    let first = turns.partition_point(|turn| turn.start_ms + 60_000 < at_ms);
    let near: Vec<&Turn> = turns[first..].iter().take_while(|turn| turn.start_ms <= at_ms + SLACK_MS).filter(|turn| turn.end_ms + SLACK_MS >= at_ms).collect();
    let inside: BTreeSet<&str> = near.iter().filter(|turn| turn.start_ms <= at_ms && at_ms <= turn.end_ms).map(|turn| turn.voice.as_str()).collect();
    let pick = |set: BTreeSet<&'a str>| (set.len() == 1).then(|| set.into_iter().next().unwrap());
    match inside.len() {
        0 => pick(near.iter().map(|turn| turn.voice.as_str()).collect()),
        _ => pick(inside),
    }
}

/// The votes of every voice. `turns` need not be sorted. A cut label votes with the one whole name that it starts (in the
/// same voice); with none or with several it keeps its own key, and a cut name is never proposed alone.
pub fn tally(sightings: &[Sighting], turns: &[Turn]) -> BTreeMap<String, Tally> {
    let mut ordered = turns.to_vec();
    ordered.sort_by_key(|turn| (turn.start_ms, turn.end_ms));
    let mut heard: BTreeMap<String, Vec<(&str, String)>> = BTreeMap::new();
    for sighting in sightings {
        let Some(voice) = voice_at(&ordered, sighting.at_ms) else { continue };
        let name = sighting.name.trim();
        let key = key(name);
        if !key.is_empty() {
            heard.entry(voice.to_owned()).or_default().push((name, key));
        }
    }
    let mut all: BTreeMap<String, Tally> = BTreeMap::new();
    for (voice, list) in heard {
        let wholes: BTreeSet<&str> = list.iter().filter(|(name, _)| !is_cut(name)).map(|(_, key)| key.as_str()).collect();
        let tally = all.entry(voice).or_default();
        for (name, key) in &list {
            let cut = is_cut(name);
            let mut starts = wholes.iter().filter(|whole| cut && whole.starts_with(key.as_str()));
            let key = match (starts.next(), starts.next()) {
                (Some(whole), None) => (*whole).to_owned(),
                _ => key.clone(),
            };
            tally.total += 1;
            let entry = tally.names.entry(key).or_insert((0, String::new()));
            entry.0 += 1;
            // The longest form that the tile did not cut is the name to show.
            if !cut && name.chars().count() > entry.1.chars().count() {
                entry.1 = (*name).to_owned();
            }
        }
    }
    all
}

/// The name to propose for a voice, if the votes agree. A name that the person said no to does not count, and a name
/// that no tile showed whole is not proposed (the person types it).
pub fn propose(tally: &Tally, rejected: &BTreeSet<String>) -> Option<Proposal> {
    let counted: Vec<(&String, &(u32, String))> = tally.names.iter().filter(|(key, _)| !rejected.contains(*key)).collect();
    let total: u32 = counted.iter().map(|(_, (votes, _))| votes).sum();
    let (_, (votes, name)) = counted.into_iter().max_by(|a, b| a.1 .0.cmp(&b.1 .0).then_with(|| b.0.cmp(a.0)))?;
    (*votes >= NEED && *votes as f32 / total as f32 >= SHARE && !name.is_empty()).then(|| Proposal { name: name.clone(), votes: *votes, of: total, program: String::new() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn turn(start_ms: u64, end_ms: u64, voice: &str) -> Turn {
        Turn { start_ms, end_ms, voice: voice.into() }
    }

    fn sighting(at_ms: u64, name: &str) -> Sighting {
        Sighting { at_ms, name: name.into() }
    }

    #[test]
    fn a_cut_name_votes_with_the_full_one_and_the_longest_form_is_proposed() {
        assert_eq!(key("Laura Méndez - Product"), "laura mendez");
        assert_eq!(key("Laura Mén..."), "laura men");
        assert_eq!(key("LAURA MENDEZ (Host)"), "laura mendez");
        assert_eq!(key("Pedro"), "pedro");
        let turns = [turn(0, 20_000, "v1")];
        let seen = [sighting(1_000, "Laura Mén..."), sighting(5_000, "Laura Méndez - Product"), sighting(9_000, "Laura Méndez"), sighting(13_000, "Laura Mén...")];
        let tally = &tally(&seen, &turns)["v1"];
        assert_eq!(tally.total, 4);
        let proposal = propose(tally, &BTreeSet::new()).unwrap();
        assert_eq!(proposal, Proposal { name: "Laura Méndez - Product".into(), votes: 4, of: 4, program: String::new() });
    }

    #[test]
    fn names_in_any_script_have_a_key_and_two_people_with_a_similar_name_do_not_share_one() {
        assert_eq!(key("Łukasz Żółć"), "łukasz zołc");
        assert_eq!(key("Øystein Ødegård"), "øystein ødegard");
        assert_eq!(key("İpek Şahin"), "ipek sahin");
        assert_eq!(key("Šimon Čech"), "simon cech");
        assert_eq!(key("Анна Петрова"), "анна петрова");
        assert_eq!(key("Ελένη Παπά"), "ελενη παπα");
        assert_eq!(key("田中 太郎"), "田中 太郎");
        assert_ne!(key("Juan Pérez"), key("Juan Perera"));
        let turns = [turn(0, 20_000, "v1")];
        let seen = [sighting(1_000, "Анна Петрова"), sighting(2_000, "Анна Петр..."), sighting(3_000, "Анна Петрова"), sighting(4_000, "Juan Pérez"), sighting(5_000, "Juan Perera")];
        let tally = &tally(&seen, &turns)["v1"];
        assert_eq!(tally.names["анна петрова"].0, 3, "the cut label joins the one whole name it starts");
        assert_eq!(tally.names["juan perez"].0 + tally.names["juan perera"].0, 2);
        // Two whole names start with the cut one: it joins neither.
        let seen = [sighting(1_000, "Juan Pérez"), sighting(2_000, "Juan Perera"), sighting(3_000, "Juan Per...")];
        let tally = &super::tally(&seen, &turns)["v1"];
        assert_eq!(tally.names["juan per"].0, 1);
    }

    #[test]
    fn a_name_needs_three_votes_and_sixty_percent() {
        let turns = [turn(0, 100_000, "v1")];
        let two = tally(&[sighting(1_000, "Laura Méndez"), sighting(2_000, "Laura Méndez")], &turns);
        assert_eq!(propose(&two["v1"], &BTreeSet::new()), None, "two votes are not enough");
        // Three of five is 60 percent: enough. Three of six is not.
        let mut seen = vec![sighting(1_000, "Laura Méndez"), sighting(2_000, "Laura Méndez"), sighting(3_000, "Laura Méndez"), sighting(4_000, "Carlos Vega"), sighting(5_000, "Carlos Vega")];
        assert!(propose(&tally(&seen, &turns)["v1"], &BTreeSet::new()).is_some());
        seen.push(sighting(6_000, "Pedro Ruiz"));
        assert_eq!(propose(&tally(&seen, &turns)["v1"], &BTreeSet::new()), None);
    }

    #[test]
    fn a_name_that_was_said_no_to_does_not_count_and_the_next_one_may_win() {
        let turns = [turn(0, 100_000, "v1")];
        let seen = [
            sighting(1_000, "Carlos Vega"), sighting(2_000, "Carlos Vega"), sighting(3_000, "Carlos Vega"), sighting(4_000, "Carlos Vega"), sighting(4_500, "Carlos Vega"),
            sighting(5_000, "Laura Méndez"), sighting(6_000, "Laura Méndez"), sighting(7_000, "Laura Méndez"),
        ];
        let tally = &tally(&seen, &turns)["v1"];
        assert_eq!(propose(tally, &BTreeSet::new()).unwrap().name, "Carlos Vega");
        let no = BTreeSet::from([key("Carlos Vega")]);
        assert_eq!(propose(tally, &no), Some(Proposal { name: "Laura Méndez".into(), votes: 3, of: 3, program: String::new() }));
    }

    #[test]
    fn a_sighting_belongs_to_the_voice_that_talked_then_and_to_none_between_two() {
        let turns = [turn(0, 4_000, "v1"), turn(4_200, 9_000, "v2")];
        let seen = [sighting(2_000, "Laura"), sighting(4_100, "Carlos"), sighting(7_000, "Pedro"), sighting(9_400, "Pedro"), sighting(30_000, "Nadie")];
        let tallies = tally(&seen, &turns);
        assert_eq!(tallies["v1"].total, 1, "the moment between the two phrases is in doubt");
        assert_eq!(tallies["v2"].total, 2, "the slack after the last phrase still counts");
        assert_eq!(tallies.len(), 2, "a sighting when nobody talked is no vote");
    }

    #[test]
    fn two_labels_name_the_same_person_when_one_starts_with_the_other() {
        assert!(same("Laura Méndez", "laura mendez - Product"));
        assert!(same("Laura Mén...", "Laura Méndez"));
        assert!(same("Laura", "Laura Méndez"));
        assert!(!same("Laura Méndez", "Carlos Vega"));
        assert!(!same("", "Laura"));
    }

    /// p8 measured the reading on Zoom: of 30 sampled turns the frame was right 24 times, wrong once, and showed no name
    /// 5 times. The turns and who spoke them are the truth file of the proof of concept (names stay out of git, so the
    /// names here are made up); the diarization split the 6 people into 14 voices. Every error here is the kind p8 saw.
    #[test]
    fn the_votes_on_the_truth_of_p8_name_the_right_people_and_never_a_wrong_one() {
        let truth: Value = serde_json::from_str(include_str!("../../../../poc/meetings/p8-speaker-names/truth/zoom.json")).unwrap();
        let mut sampled: Vec<(u64, String)> = truth["turns"].as_object().unwrap().iter().map(|(turn, who)| (turn.parse().unwrap(), who.as_str().unwrap().to_owned())).collect();
        sampled.sort();
        assert_eq!(sampled.len(), 30);
        let name_of = |speaker: &str| match speaker {
            "S1" => "Ana Sandoval - Moderator", "S2" => "Bruno Castillo", "S3" => "Carla Ibarra (Host)", "S4" => "Diego Lorenzo", "S5" => "Elena Fuentes - Eng", _ => "Fabio Montes",
        };
        // One turn of 8 s each, 10 s apart. A voice per true speaker, and a second voice for every other turn of S1 and S3.
        let mut turns = Vec::new();
        let mut seen = Vec::new();
        let mut spoken: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (position, (_, who)) in sampled.iter().enumerate() {
            let count = spoken.entry(who.clone()).or_default().len();
            spoken.get_mut(who).unwrap().push(position);
            let voice = if matches!(who.as_str(), "S1" | "S3") && count % 2 == 1 { format!("{who}-b") } else { who.clone() };
            let start = position as u64 * 10_000;
            turns.push(turn(start, start + 8_000, &voice));
            // The reading at the middle of the turn and one more 3 s later (the turns are long): two votes each.
            for (extra, at) in [(0u64, start + 4_000), (1, start + 7_000)] {
                // Measured: 1 wrong in 30 turns, and 5 with no name. The wrong one is a neighbour's tile.
                let none = position % 6 == 5 && extra == 0;
                let wrong = position == 7 && extra == 0;
                if none {
                    continue;
                }
                let shown = if wrong { name_of("S6") } else { name_of(who) };
                // The label is cut often on Zoom.
                let shown = if (position + extra as usize) % 4 == 3 { format!("{}...", &shown[..shown.len().min(9)]) } else { shown.to_owned() };
                seen.push(sighting(at, &shown));
            }
        }
        let tallies = tally(&seen, &turns);
        let mut named = BTreeSet::new();
        for (voice, tally) in &tallies {
            let speaker = voice.trim_end_matches("-b");
            if let Some(proposal) = propose(tally, &BTreeSet::new()) {
                assert!(same(&proposal.name, name_of(speaker)), "{voice} was proposed as {} but is {speaker}", proposal.name);
                named.insert(speaker.to_owned());
            }
        }
        assert!(named.len() >= 4, "most speakers are named: {named:?}");
    }
}
