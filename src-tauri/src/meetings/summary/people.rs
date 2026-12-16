//! How the people of a meeting are called: the labels the engine reads, the tokens the summary stores, and the names that
//! the exports and the search read.
//!
//! ```text
//! transcript lines   "[7] Laura: ..."      label  = confirmed name, else proposed name, else "Person n" ("You" for the owner)
//! model answer       "Laura decided ..."   --tokenize-->  "@{v3} decided ..."   (stored in the summary)
//! views              "@{v3}"               a chip with the live name of v3 (never resolved here)
//! export / search    "@{v3}"               --resolve-->  "Laura"   (confirmed, else proposed, else "Persona 3" / "Person 3")
//! earlier summary    "@{v3}"               --labelize--> "Laura"   (back to the engine, as data)
//! ```
//!
//! A token is `@{v<n>}` for a voice of the meeting and `@{you}` for the person who owns the device. The name of a voice
//! can change at any time, so the summary never stores one: this module is the only place that turns labels into tokens
//! and tokens into text.

use crate::meetings::{export::Language, vault::{Proposal, Segment, Voices, VoicesView}};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The generic ways a model may call an unnamed voice, besides the label it was given.
const GENERIC: &[&str] = &["person", "persona", "speaker", "hablante", "voz", "voice", "participant", "participante"];
/// Names that are also common words, which a sentence may start with ("Mark the API as deprecated", "Will it ship?"). At the
/// start of a sentence such a name stays text: a capital there says nothing.
const WORD_NAMES: &[&str] = &[
    "will", "mark", "may", "grace", "hope", "faith", "joy", "rose", "june", "april", "august", "bill", "pat", "sue", "rob", "jack",
    "frank", "miles", "dawn", "summer", "ray", "drew", "chase", "art", "sky", "ivy", "iris", "holly", "max", "luz", "paz", "rosa",
    "pilar", "cruz", "dolores", "amparo", "soledad", "consuelo", "rocío", "mercedes", "socorro", "victoria", "sol", "flor",
];
/// The shortest name that a misheard spelling is matched to (`Roster::misheard_at`): a shorter one is too close to common words.
const MISHEARD_MIN: usize = 4;
/// Consonants that speech recognition swaps for each other in a name (Spanish b/v sound alike).
const CONFUSED: &[(char, char)] = &[('b', 'p'), ('b', 'v'), ('d', 't'), ('g', 'k'), ('c', 'k'), ('v', 'f'), ('s', 'z')];
/// What a model may write for the owner of the device.
const YOU: &[&str] = &["You", "Tú"];
/// The owner of a task as a whole word: these mean the owner of the device.
const YOU_OWNER: &[&str] = &["you", "tú", "yo"];
/// A token is short: `@{v` and digits, or `@{you}`. Anything longer is plain text.
const TOKEN_MAX: usize = 16;
/// The longest label a name makes, and the shortest that is safe to find inside a text.
const LABEL_MAX: usize = 60;
const LABEL_MIN: usize = 2;

/// A name as the engine reads it in front of a line: one short line of words, with nothing that the line format uses.
pub fn clean_label(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_control() || matches!(c, '[' | ']' | ':' | '@' | '{' | '}') { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(LABEL_MAX)
        .collect()
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn same(text: &[char], at: usize, pattern: &[char]) -> bool {
    text.len() >= at + pattern.len() && text[at..at + pattern.len()].iter().zip(pattern).all(|(a, b)| lower(*a) == *b)
}

/// A name found in a text: its first letter as the label writes it ("Will" is a person, "will" is a verb), the rest in any case.
fn same_label(text: &[char], at: usize, label: &[char]) -> bool {
    let Some((first, rest)) = label.split_first() else { return false };
    text.len() >= at + label.len() && text[at] == *first && text[at + 1..at + label.len()].iter().zip(rest).all(|(a, b)| lower(*a) == lower(*b))
}

/// Whether a word starts a sentence, a line or a list item, where a capital says nothing: "You" there may be a pronoun.
fn starts_sentence(text: &[char], at: usize) -> bool {
    match text[..at].iter().rev().find(|c| !matches!(c, ' ' | '\t')) {
        None => true,
        Some(c) => matches!(c, '.' | '!' | '?' | ':' | '\n' | '¿' | '¡' | '"' | '“' | '(' | '-' | '•' | '*'),
    }
}

/// Whether a text reads as Spanish: it has Spanish joining words, and more of them than English ones. "You" in it is the
/// label of the owner of the device and never the English pronoun.
pub fn reads_spanish(text: &str) -> bool {
    const ES: &[&str] = &["el", "la", "los", "las", "de", "del", "que", "en", "un", "una", "lo", "se", "por", "para", "con", "al", "y", "su", "cómo", "qué"];
    const EN: &[&str] = &["the", "of", "to", "and", "in", "is", "that", "for", "with", "on", "it", "an", "will", "how", "what"];
    let words: Vec<String> = text.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).collect();
    let count = |list: &[&str]| words.iter().filter(|word| list.contains(&word.as_str())).count();
    count(ES) > count(EN)
}

/// The voices of a meeting and what they are called: the one source of every label and every name of the summary.
#[derive(Clone, Debug, Default)]
pub struct Roster {
    /// Names the person gave, or that a known voice of an earlier meeting gave.
    names: BTreeMap<String, String>,
    /// Names that the meeting window showed for a voice and nobody confirmed.
    proposals: BTreeMap<String, String>,
    merged: BTreeMap<String, String>,
    /// The person's own name, for the exports.
    me: Option<String>,
    /// The voices that speak in the meeting, so "Person 3" is a token only when there is a voice 3.
    present: BTreeSet<String>,
}

impl Roster {
    /// `names` are confirmed names and `proposals` the names that wait for a yes, both by voice.
    pub fn new(names: BTreeMap<String, String>, proposals: BTreeMap<String, String>) -> Self {
        Self { names, proposals, ..Self::default() }
    }

    pub fn of(voices: &Voices, me: Option<&str>, segments: impl IntoIterator<Item = impl std::borrow::Borrow<Segment>>) -> Self {
        Self::from_parts(&voices.names, &voices.proposals, &voices.merged, me, segments)
    }

    /// The same from what a read of the meeting holds (`Meeting::voices`).
    pub fn of_view(voices: &VoicesView, me: Option<&str>, segments: impl IntoIterator<Item = impl std::borrow::Borrow<Segment>>) -> Self {
        Self::from_parts(&voices.names, &voices.proposals, &voices.merged, me, segments)
    }

    fn from_parts(
        names: &BTreeMap<String, String>, proposals: &BTreeMap<String, Proposal>, merged: &BTreeMap<String, String>, me: Option<&str>,
        segments: impl IntoIterator<Item = impl std::borrow::Borrow<Segment>>,
    ) -> Self {
        let mut roster = Self::new(names.clone(), proposals.iter().map(|(voice, proposal)| (voice.clone(), proposal.name.clone())).collect());
        roster.merged = merged.clone();
        roster.me = me.map(clean_label).filter(|name| !name.is_empty());
        for segment in segments {
            if let Some(voice) = segment.borrow().speaker.as_deref() {
                let voice = roster.canon(voice);
                roster.present.insert(voice);
            }
        }
        roster
    }

    #[cfg(test)]
    pub fn with_me(mut self, me: Option<&str>) -> Self {
        self.me = me.map(clean_label).filter(|name| !name.is_empty());
        self
    }

    /// The name that the person gave for their own voice.
    pub fn me(&self) -> Option<&str> {
        self.me.as_deref()
    }

    /// The voice that `voice` speaks as: itself, or the one it was merged into.
    fn canon(&self, voice: &str) -> String {
        let mut at = voice;
        for _ in 0..32 {
            match self.merged.get(at) {
                Some(next) => at = next,
                None => break,
            }
        }
        at.to_owned()
    }

    /// The name of a voice: the confirmed one, else the proposed one.
    fn name(&self, voice: &str) -> Option<String> {
        let voice = self.canon(voice);
        [&self.names, &self.proposals].into_iter().find_map(|names| names.get(&voice).map(|name| clean_label(name)).filter(|name| !name.is_empty()))
    }

    fn number(voice: &str) -> Option<&str> {
        voice.strip_prefix('v').filter(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
    }

    /// The label of a speaker in the transcript the engine reads: a name, else "Person n", and "You" for the owner.
    pub fn label(&self, voice: Option<&str>) -> String {
        let Some(voice) = voice else { return "Speaker".to_owned() };
        if let Some(name) = self.name(voice) {
            return name;
        }
        let voice = self.canon(voice);
        if voice == "you" {
            return "You".to_owned();
        }
        Self::number(&voice).map_or_else(|| "Speaker".to_owned(), |number| format!("Person {number}"))
    }

    /// What the text of a summary says for a token, for the exports and the search.
    fn spoken(&self, voice: &str, language: Language) -> String {
        if voice == "you" {
            return self.me.clone().unwrap_or_else(|| match language { Language::Es => "Tú", Language::En => "You" }.to_owned());
        }
        self.name(voice).unwrap_or_else(|| match Self::number(&self.canon(voice)) {
            Some(number) => format!("{} {number}", match language { Language::Es => "Persona", Language::En => "Person" }),
            None => voice.to_owned(),
        })
    }

    /// The labels that find a voice in a text, longest first: each name, and for the owner of the device nothing else.
    fn named(&self) -> Vec<(Vec<char>, String)> {
        let mut voices: BTreeSet<&String> = self.names.keys().chain(self.proposals.keys()).collect();
        voices.extend(self.present.iter());
        let mut found: Vec<(Vec<char>, String)> = Vec::new();
        for voice in voices {
            let canon = self.canon(voice);
            if let Some(label) = self.name(&canon).filter(|label| label.chars().count() >= LABEL_MIN) {
                let pattern: Vec<char> = label.chars().collect();
                // The first voice with a name owns it: two voices with one name are one person for the reader.
                if !found.iter().any(|(known, _)| known.iter().map(|c| lower(*c)).eq(pattern.iter().map(|c| lower(*c)))) {
                    found.push((pattern, format!("@{{{canon}}}")));
                }
            }
        }
        found.sort_by_key(|(pattern, _)| std::cmp::Reverse(pattern.len()));
        found
    }

    /// Turns the labels of the transcript in a text into tokens: the names (with the first letter of the label, so "will" is
    /// not "Will"), "Person n" and its other spellings when voice n exists, and the capitalized "You" or "Tú" for the owner
    /// of the device in the middle of a sentence. Whole words only, longest first.
    /// Tokens that are already there stay as they are.
    pub fn tokenize(&self, text: &str) -> String {
        let named = self.named();
        let spanish = reads_spanish(text);
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        while at < chars.len() {
            if let Some(end) = token_end(&chars, at) {
                out.extend(&chars[at..end]);
                at = end;
                continue;
            }
            let word_start = at == 0 || !chars[at - 1].is_alphanumeric();
            let found = word_start.then(|| self.match_at(&chars, at, &named, spanish)).flatten();
            match found {
                Some((length, token)) => {
                    out.push_str(&token);
                    at += length;
                }
                None => {
                    out.push(chars[at]);
                    at += 1;
                }
            }
        }
        out
    }

    /// A capitalized word in the middle of a sentence that is a speech-recognition variant of the one-word name of exactly one
    /// person of the meeting: the same letters but one, and that one swaps a consonant for the one it is confused with
    /// ("Betra" for "Petra"). The name must be a person of this meeting, at least four letters and no common word, and the word
    /// no name of the meeting itself; with two candidates it stays text. Nothing else is rewritten.
    fn misheard_at(&self, chars: &[char], at: usize, named: &[(Vec<char>, String)]) -> Option<(usize, String)> {
        let first = chars[at];
        if !first.is_uppercase() {
            return None;
        }
        let length = chars[at..].iter().take_while(|c| c.is_alphabetic()).count();
        let word = &chars[at..at + length];
        if length < MISHEARD_MIN || chars.get(at + length).is_some_and(|c| c.is_alphanumeric()) {
            return None;
        }
        let lowered: Vec<char> = word.iter().map(|c| lower(*c)).collect();
        let names = |pattern: &Vec<char>| pattern.iter().map(|c| lower(*c)).collect::<Vec<char>>();
        if named.iter().any(|(pattern, _)| names(pattern) == lowered) {
            return None;
        }
        let mut found = named.iter().filter(|(pattern, _)| {
            let name = names(pattern);
            let one_word = !pattern.contains(&' ') && name.len() == length && !WORD_NAMES.contains(&name.iter().collect::<String>().as_str());
            one_word && name.iter().zip(&lowered).filter(|(a, b)| a != b).count() == 1 && name.iter().zip(&lowered).all(|(a, b)| a == b || CONFUSED.iter().any(|(x, y)| (a, b) == (x, y) || (a, b) == (y, x)))
        });
        let (_, token) = found.next()?;
        found.next().is_none().then(|| (length, token.clone()))
    }

    /// The longest label that starts at `at`, as its length and its token.
    fn match_at(&self, chars: &[char], at: usize, named: &[(Vec<char>, String)], spanish: bool) -> Option<(usize, String)> {
        let ends_word = |length: usize| chars.get(at + length).is_none_or(|c| !c.is_alphanumeric());
        let mut best: Option<(usize, String)> = None;
        let mut offer = |length: usize, token: String| {
            if best.as_ref().is_none_or(|(known, _)| length > *known) {
                best = Some((length, token));
            }
        };
        let opening = starts_sentence(chars, at);
        for (pattern, token) in named {
            // At the start of a sentence a one-word name that is also a common word stays text: it may be the word.
            let word = !pattern.contains(&' ') && WORD_NAMES.contains(&pattern.iter().map(|c| lower(*c)).collect::<String>().as_str());
            if opening && word {
                continue;
            }
            if same_label(chars, at, pattern) && ends_word(pattern.len()) {
                offer(pattern.len(), token.clone());
            }
        }
        if !opening {
            if let Some((length, token)) = self.misheard_at(chars, at, named) {
                offer(length, token);
            }
        }
        for word in GENERIC {
            let pattern: Vec<char> = word.chars().collect();
            if same(chars, at, &pattern) && chars.get(at + pattern.len()) == Some(&' ') {
                let digits: String = chars[at + pattern.len() + 1..].iter().take_while(|c| c.is_ascii_digit()).collect();
                let length = pattern.len() + 1 + digits.len();
                if !digits.is_empty() && ends_word(length) {
                    let voice = format!("v{digits}");
                    if self.present.contains(&self.canon(&voice)) || self.names.contains_key(&voice) || self.proposals.contains_key(&voice) {
                        offer(length, format!("@{{{}}}", self.canon(&voice)));
                    }
                }
            }
        }
        for word in YOU {
            let pattern: Vec<char> = word.chars().collect();
            // The owner is "You" or "Tú" only in the middle of a sentence: at its start the word may be the pronoun. "You" is no
            // pronoun of a Spanish text, so there it is the owner anywhere.
            let pronoun = starts_sentence(chars, at) && !(spanish && *word == "You");
            if chars.len() >= at + pattern.len() && chars[at..at + pattern.len()] == pattern[..] && ends_word(pattern.len()) && !pronoun {
                offer(pattern.len(), "@{you}".to_owned());
            }
        }
        best
    }

    /// The owner of a task (or the person of an entry), as a token when the whole text is the owner of the device, a label,
    /// or a part of one name that no other person of the meeting shares ("Hugo" for "Hugo Luis Varela").
    pub fn tokenize_owner(&self, owner: &str) -> String {
        if YOU_OWNER.contains(&owner.trim().to_lowercase().as_str()) {
            return "@{you}".to_owned();
        }
        let text = self.tokenize(owner);
        if !self.voices_in(&text).is_empty() {
            return text;
        }
        self.voice_by_part(owner).map_or(text, |voice| format!("@{{{voice}}}"))
    }

    /// The one voice whose name holds every word of `text`: a model often writes a person by the first name, or by the
    /// first name and a surname. Two voices that both match, or none, give nothing.
    fn voice_by_part(&self, text: &str) -> Option<String> {
        let wanted = name_words(text);
        if wanted.is_empty() {
            return None;
        }
        let voices: BTreeSet<String> = self.names.keys().chain(self.proposals.keys()).chain(self.present.iter()).map(|voice| self.canon(voice)).collect();
        let mut found = voices.into_iter().filter(|voice| self.name(voice).is_some_and(|name| {
            let have = name_words(&name);
            wanted.iter().all(|word| have.contains(word))
        }));
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }

    /// Whether `text` names the person of `voice`: by the whole label, or by the short name a sentence uses (`short`: the
    /// first name when no other person shares it). The owner of the device only by the name they gave, never by "you".
    pub fn named_in(&self, voice: &str, text: &str) -> bool {
        let canon = self.canon(voice);
        if canon == "you" {
            return self.me.as_deref().is_some_and(|me| has_phrase(text, me));
        }
        has_phrase(text, &self.label(Some(&canon))) || (self.name(&canon).is_some() && has_phrase(text, &self.short(&canon, Language::En)))
    }

    /// Turns the tokens of a text into the labels that the engine reads (an earlier summary sent back as data).
    pub fn labelize(&self, text: &str) -> String {
        replace_tokens(text, |voice| self.label(Some(voice)))
    }

    /// Turns the tokens of a text into names: confirmed, else proposed, else "Persona n" / "Person n". The owner of the
    /// device is the name that the person gave for it, else "Tú" / "You", as the document shows it.
    pub fn resolve(&self, text: &str, language: Language) -> String {
        replace_tokens(text, |voice| self.spoken(voice, language))
    }

    /// The voices that a text names with a token, in order.
    pub fn voices_in(&self, text: &str) -> Vec<String> {
        let mut found = Vec::new();
        replace_tokens(text, |voice| {
            found.push(self.canon(voice));
            String::new()
        });
        found
    }

    /// Whether `voice` (or the voice it was merged into) speaks a line of the meeting.
    pub fn speaks(&self, voice: &str) -> bool {
        self.present.contains(&self.canon(voice))
    }

    /// The token of a voice as the summary stores it (`@{v3}`), the voice it was merged into for a merged one.
    pub fn token_of(&self, voice: &str) -> String {
        format!("@{{{}}}", self.canon(voice))
    }

    /// How the text of a summary names a person in a sentence: the first word of the name when no other person of the
    /// meeting has a name that starts with it, the whole name otherwise; "Person n" and the owner as `resolve` writes them.
    pub fn short(&self, voice: &str, language: Language) -> String {
        let full = self.spoken(voice, language);
        let canon = self.canon(voice);
        if canon == "you" || self.name(&canon).is_none() {
            return full;
        }
        let first = |name: &str| name.split_whitespace().next().unwrap_or_default().to_lowercase();
        let mine = first(&full);
        let others = self.names.keys().chain(self.proposals.keys()).chain(self.present.iter()).map(|other| self.canon(other)).filter(|other| *other != canon && other != "you");
        let shared = others.filter_map(|other| self.name(&other)).any(|other| first(&other) == mine && other.to_lowercase() != full.to_lowercase());
        if shared { full } else { full.split_whitespace().next().unwrap_or_default().to_owned() }
    }

    /// A text with its tokens as short names (`short`), as the summary shows a person inside a sentence.
    pub fn resolve_short(&self, text: &str, language: Language) -> String {
        replace_tokens(text, |voice| self.short(voice, language))
    }

    /// The same voice, whatever it was merged into.
    pub fn same_voice(&self, a: &str, b: &str) -> bool {
        self.canon(a) == self.canon(b)
    }

    /// A person of the rich text of the person as a name: a mention node (`{"type": "mention", "attrs": {"voice": "v3"}}`), or
    /// the text of a name that a link mark ties to the voice (`lazy-worker:voice/v3`), the form that the vault keeps.
    pub fn mention(&self, node: &Value, language: Language) -> Option<String> {
        Some(self.spoken(mention_voice(node)?, language))
    }

    /// The same by the short name (`short`), as the document shows a person inside a sentence.
    pub fn mention_short(&self, node: &Value, language: Language) -> Option<String> {
        Some(self.short(mention_voice(node)?, language))
    }

    /// A name to write in place of a voice when the voices of the meeting go (`Vault::keep_only_summary`). The owner of the
    /// device and a voice with no name have none: they read the same without the voices of the meeting.
    fn settled(&self, voice: &str) -> Option<String> {
        (self.canon(voice) != "you").then(|| self.name(voice)).flatten()
    }

    /// Writes the names into a stored summary (or tasks) that must read without the voices of the meeting: a token of a voice
    /// with a name becomes the name, a merged voice its own token, and a task owned by a named voice keeps its owner as text,
    /// without the chip.
    pub fn settle_names(&self, value: &mut Value) {
        match value {
            Value::String(text) => {
                *text = replace_tokens(text, |voice| self.settled(voice).unwrap_or_else(|| format!("@{{{}}}", self.canon(voice))));
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.settle_names(item)),
            Value::Object(fields) => {
                if fields.get("ownerVoice").and_then(Value::as_str).is_some_and(|voice| self.settled(voice).is_some()) {
                    fields.remove("ownerVoice");
                }
                fields.values_mut().for_each(|field| self.settle_names(field));
            }
            _ => {}
        }
    }

    /// The same for the rich text that the person edited: a person tied to a voice with a name (a mention node, or a text with a
    /// `lazy-worker:voice/` link) becomes plain text with the name.
    pub fn settle_doc(&self, node: &mut Value) {
        let is_voice = |mark: &Value| mark.pointer("/attrs/href").and_then(Value::as_str).is_some_and(|href| href.starts_with("lazy-worker:voice/"));
        match node.get("type").and_then(Value::as_str) {
            Some("mention") => {
                if let Some(name) = node.pointer("/attrs/voice").and_then(Value::as_str).and_then(|voice| self.settled(voice)) {
                    *node = serde_json::json!({"type": "text", "text": name});
                    return;
                }
            }
            Some("text") => {
                let voice = node.get("marks").and_then(Value::as_array).and_then(|marks| {
                    marks.iter().find_map(|mark| mark.pointer("/attrs/href")?.as_str()?.strip_prefix("lazy-worker:voice/").map(str::to_owned))
                });
                if let (Some(name), Some(fields)) = (voice.and_then(|voice| self.settled(&voice)), node.as_object_mut()) {
                    fields.insert("text".into(), Value::String(name));
                    if let Some(Value::Array(marks)) = fields.get_mut("marks") {
                        marks.retain(|mark| !is_voice(mark));
                        if marks.is_empty() {
                            fields.remove("marks");
                        }
                    }
                }
            }
            _ => {}
        }
        // The people of a topic or a shared point, and the person of an entry of a daily, are tokens in attributes.
        for key in ["people", "person"] {
            if let Some(field) = node.get_mut("attrs").and_then(|attrs| attrs.get_mut(key)) {
                self.settle_names(field);
            }
        }
        if let Some(Value::Array(children)) = node.get_mut("content") {
            children.iter_mut().for_each(|child| self.settle_doc(child));
        }
    }
}

/// The lowercase words of a name or a text, without punctuation.
fn name_words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

/// Whether the words of `phrase` come one after the other in `text`, as whole words.
fn has_phrase(text: &str, phrase: &str) -> bool {
    let (text, phrase) = (name_words(text), name_words(phrase));
    !phrase.is_empty() && text.windows(phrase.len()).any(|part| part == phrase.as_slice())
}

/// The voice of a mention node, or of a name linked to its voice.
fn mention_voice(node: &Value) -> Option<&str> {
    match node.get("type").and_then(Value::as_str) {
        Some("mention") => node.pointer("/attrs/voice").and_then(Value::as_str),
        Some("text") => node.get("marks").and_then(Value::as_array)?.iter().find_map(|mark| mark.pointer("/attrs/href").and_then(Value::as_str)?.strip_prefix("lazy-worker:voice/")),
        _ => None,
    }
}

/// Where a token that starts at `at` ends (after its closing brace), or `None` when `at` does not start one.
fn token_end(chars: &[char], at: usize) -> Option<usize> {
    if chars.get(at) != Some(&'@') || chars.get(at + 1) != Some(&'{') {
        return None;
    }
    let close = chars.iter().skip(at + 2).take(TOKEN_MAX).position(|c| *c == '}')?;
    let id = &chars[at + 2..at + 2 + close];
    (!id.is_empty() && id.iter().all(|c| c.is_ascii_alphanumeric())).then_some(at + 2 + close + 1)
}

fn replace_tokens(text: &str, mut with: impl FnMut(&str) -> String) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        match token_end(&chars, at) {
            Some(end) => {
                let id: String = chars[at + 2..end - 1].iter().collect();
                out.push_str(&with(&id));
                at = end;
            }
            None => {
                out.push(chars[at]);
                at += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roster() -> Roster {
        let names = BTreeMap::from([("v3".to_owned(), "Jimmy".to_owned()), ("v4".to_owned(), "Ana María".to_owned())]);
        let proposals = BTreeMap::from([("v2".to_owned(), "Laura".to_owned())]);
        let mut roster = Roster::new(names, proposals);
        roster.present = ["v1", "v2", "v3", "v4", "you"].into_iter().map(str::to_owned).collect();
        roster
    }

    #[test]
    fn a_voice_is_called_by_its_confirmed_name_then_its_proposed_name_then_its_number() {
        let roster = roster();
        assert_eq!(roster.label(Some("v3")), "Jimmy");
        assert_eq!(roster.label(Some("v2")), "Laura", "a proposal is the name until the person says otherwise");
        assert_eq!(roster.label(Some("v1")), "Person 1");
        assert_eq!(roster.label(Some("you")), "You");
        assert_eq!(roster.label(None), "Speaker");
        assert_eq!(clean_label("Ana [x]: @{v1}"), "Ana x v1");
    }

    #[test]
    fn labels_become_tokens_as_whole_words_longest_first() {
        let roster = roster();
        assert_eq!(roster.tokenize("Jimmy y Ana María aprobaron; Jimmys no."), "@{v3} y @{v4} aprobaron; Jimmys no.");
        assert_eq!(roster.tokenize("Laura revisa. Person 1 y persona 3 y Speaker 4, no Person 9."), "@{v2} revisa. @{v1} y @{v3} y @{v4}, no Person 9.");
        assert_eq!(roster.tokenize("Laura pidió a You que envíe; Jimmy y Tú; tú no; you no."), "@{v2} pidió a @{you} que envíe; @{v3} y @{you}; tú no; you no.");
        assert_eq!(roster.tokenize("Person 1's idea: @{v2} dijo Person 12"), "@{v1}'s idea: @{v2} dijo Person 12", "a token stays; voice 12 does not exist");
        assert_eq!(roster.tokenize("JIMMY and jimmy"), "@{v3} and jimmy", "the first letter is the label's; the rest ignores capitals");
    }

    #[test]
    fn a_merged_voice_speaks_as_the_voice_it_was_merged_into() {
        let mut roster = roster();
        roster.merged.insert("v5".into(), "v3".into());
        assert_eq!(roster.label(Some("v5")), "Jimmy");
        assert_eq!(roster.tokenize("Person 5 llegó"), "@{v3} llegó");
        assert_eq!(roster.resolve("@{v5}", Language::En), "Jimmy");
    }

    #[test]
    fn tokens_resolve_to_names_for_the_exports_and_back_to_labels_for_the_engine() {
        let roster = roster();
        let text = "@{v3} acordó con @{v1}; @{v2} dijo que @{you} envía. @{v9} {x} @{";
        assert_eq!(roster.resolve(text, Language::Es), "Jimmy acordó con Persona 1; Laura dijo que Tú envía. Persona 9 {x} @{");
        assert_eq!(roster.clone().with_me(Some("Reynaldo")).resolve("@{you}", Language::En), "Reynaldo");
        assert_eq!(roster.resolve("@{you} / @{v1}", Language::En), "You / Person 1");
        assert_eq!(roster.labelize("@{v3} y @{you} y @{v1}"), "Jimmy y You y Person 1");
        assert_eq!(roster.voices_in("@{v3} y @{you}"), ["v3", "you"]);
        let node = serde_json::json!({"type": "mention", "attrs": {"voice": "v3"}});
        assert_eq!(roster.mention(&node, Language::En).as_deref(), Some("Jimmy"));
        assert_eq!(roster.mention(&serde_json::json!({"type": "text"}), Language::En), None);
    }

    #[test]
    fn the_owner_of_a_task_is_a_token_when_it_is_the_person_or_a_label() {
        let roster = roster();
        assert_eq!((roster.tokenize_owner("Yo"), roster.tokenize_owner("you"), roster.tokenize_owner("Jimmy"), roster.tokenize_owner("Pedro")), ("@{you}".to_owned(), "@{you}".to_owned(), "@{v3}".to_owned(), "Pedro".to_owned()));
    }

    #[test]
    fn a_part_of_one_name_finds_its_voice_and_a_shared_part_finds_none() {
        let names = BTreeMap::from([("v1".to_owned(), "Hugo Luis Varela".to_owned()), ("v2".to_owned(), "Ramiro José Molina".to_owned()), ("v3".to_owned(), "Ramiro Gómez".to_owned())]);
        let mut roster = Roster::new(names, BTreeMap::new());
        roster.present = ["v1", "v2", "v3", "you"].into_iter().map(str::to_owned).collect();
        assert_eq!(roster.tokenize_owner("Hugo"), "@{v1}");
        assert_eq!(roster.tokenize_owner("Hugo Varela"), "@{v1}");
        assert_eq!(roster.tokenize_owner("Ramiro Molina"), "@{v2}");
        assert_eq!(roster.tokenize_owner("Ramiro"), "Ramiro", "two people are called Ramiro");
        assert_eq!(roster.tokenize_owner("Petra"), "Petra");
        assert!(roster.named_in("v1", "Dale, Hugo, sigue tú") && roster.named_in("v1", "Hugo Luis Varela habla"));
        assert!(!roster.named_in("v2", "Ramiro, ¿me la compartes?"), "the first name of v2 is shared, so it does not name v2");
        assert!(roster.named_in("v2", "Ramiro José Molina, ¿me la compartes?"));
        assert!(!roster.named_in("you", "you do it") && roster.clone().with_me(Some("Reynaldo")).named_in("you", "Reynaldo lo hace"));
    }

    #[test]
    fn a_name_that_is_also_a_word_is_a_token_only_with_the_capital_of_the_label() {
        let names = BTreeMap::from([("v1".to_owned(), "Will".to_owned()), ("v2".to_owned(), "Luz".to_owned()), ("v3".to_owned(), "Paz".to_owned())]);
        let mut roster = Roster::new(names, BTreeMap::new());
        roster.present = ["v1", "v2", "v3"].into_iter().map(str::to_owned).collect();
        assert_eq!(roster.tokenize("The team will ship it. Then Will agreed."), "The team will ship it. Then @{v1} agreed.");
        assert_eq!(roster.tokenize("Dieron luz verde y paz social; Luz y Paz firmaron."), "Dieron luz verde y paz social; @{v2} y @{v3} firmaron.");
    }

    #[test]
    fn a_name_that_is_also_a_word_stays_text_at_the_start_of_a_sentence() {
        let names = BTreeMap::from([("v1".to_owned(), "Will".to_owned()), ("v2".to_owned(), "Mark".to_owned()), ("v3".to_owned(), "Laura".to_owned()), ("v4".to_owned(), "Mark Twain".to_owned())]);
        let mut roster = Roster::new(names, BTreeMap::new());
        roster.present = ["v1", "v2", "v3", "v4"].into_iter().map(str::to_owned).collect();
        assert_eq!(roster.tokenize("Mark the API as deprecated. Will it ship? Ask Mark and Will."), "Mark the API as deprecated. Will it ship? Ask @{v2} and @{v1}.");
        assert_eq!(roster.tokenize("Laura approved. Mark Twain agreed.\n- Will: owner"), "@{v3} approved. @{v4} agreed.\n- Will: owner", "other names and longer labels still match");
    }

    #[test]
    fn you_is_the_owner_in_the_middle_of_a_sentence_and_a_pronoun_at_its_start() {
        let roster = roster();
        assert_eq!(roster.tokenize("You should check this. Then Laura told You to wait.\nYou may go."), "You should check this. Then @{v2} told @{you} to wait.\nYou may go.");
        assert_eq!(roster.tokenize("Tú puedes ir. Laura dijo que Tú envías."), "Tú puedes ir. @{v2} dijo que @{you} envías.");
        assert_eq!(roster.tokenize_owner("You"), "@{you}", "the owner of a task is still the person");
        // In a Spanish text "You" is never the pronoun, so the start of a sentence is the owner too.
        assert_eq!(roster.tokenize("You lo revisa antes de definir el cambio. Luego avisa."), "@{you} lo revisa antes de definir el cambio. Luego avisa.");
        assert_eq!(roster.tokenize("Tú puedes con esto."), "Tú puedes con esto.", "the Spanish pronoun stays a word");
    }
}
