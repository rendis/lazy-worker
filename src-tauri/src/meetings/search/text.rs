//! The words of search: how a text is folded and cut into tokens, which words are ignored, how a meeting is cut into
//! passages, and how a hit shows its snippet. Everything here is a pure function of text. The text came from a meeting,
//! so it never reaches a log or an error.

use crate::meetings::{export::Language, summary::Roster};
use serde::Serialize;
use serde_json::Value;

/// What a passage is made from. The webview shows it as the place of a hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Title,
    Properties,
    Summary,
    Notes,
    Transcript,
}

/// A piece of a meeting that search finds as a whole: a title, the tags and people, a stretch of the summary or the
/// notes, or about 100 to 150 words of the transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    pub kind: Kind,
    pub text: String,
    /// The first segment of a passage of the transcript, so a hit can jump to it.
    pub segment: Option<u64>,
}

/// The words of a passage of the transcript, from where it stops growing to where it must stop.
const PASSAGE_WORDS: usize = 100;
const PASSAGE_MAX_WORDS: usize = 150;
/// The longest snippet of a hit, in characters.
pub const SNIPPET_CHARS: usize = 240;
/// A token this long or longer also matches as the beginning of a longer word, which stands in for a stem.
pub const PREFIX_MIN: usize = 4;
const TOKEN_MAX: usize = 40;

/// The lowercase letter without its accent. It is one character for one, so a position in the folded text is a position
/// in the text.
pub fn fold(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
        'è' | 'é' | 'ê' | 'ë' | 'ē' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        other => other,
    }
}

const STOP_WORDS: &[&str] = &[
    // Spanish
    "a", "al", "algo", "ante", "aqui", "asi", "aun", "bien", "cada", "como", "con", "cual", "cuando", "de", "del", "desde", "donde", "dos", "el", "ella",
    "ellos", "en", "entre", "era", "es", "esa", "ese", "eso", "esta", "estaba", "estan", "estas", "este", "esto", "estos", "fue", "ha", "han", "hay", "hasta",
    "la", "las", "le", "les", "lo", "los", "mas", "me", "mi", "mis", "muy", "ni", "no", "nos", "nosotros", "o", "otra", "otro", "para", "pero", "por", "porque",
    "que", "quien", "se", "ser", "si", "sin", "sobre", "son", "su", "sus", "tambien", "te", "tiene", "todo", "tu", "un", "una", "uno", "unos", "unas", "y", "ya",
    "yo", "vamos", "hacer", "puede", "pues", "ahi", "ahora",
    // English
    "about", "after", "all", "also", "am", "an", "and", "any", "are", "as", "at", "be", "because", "been", "but", "by", "can", "could", "did", "do", "does",
    "for", "from", "had", "has", "have", "he", "her", "his", "how", "if", "in", "into", "is", "it", "its", "just", "me", "my", "of", "on", "or", "our", "she",
    "so", "than", "that", "the", "their", "them", "then", "there", "these", "they", "this", "to", "too", "up", "us", "was", "we", "were", "what", "when", "where",
    "which", "who", "will", "with", "would", "you", "your",
];

fn stop_word(token: &str) -> bool {
    static SET: std::sync::OnceLock<std::collections::HashSet<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| STOP_WORDS.iter().copied().collect()).contains(token)
}

/// The tokens of a text with where each starts and ends (in characters): runs of letters and digits, folded. Words that
/// say nothing, and one letter that is not a digit, are left out.
pub fn tokens_at(text: &str) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut start = 0;
    let mut at = 0;
    let mut end = |current: &mut String, start: usize, at: usize| {
        let token = std::mem::take(current);
        let long_enough = token.chars().count() > 1 || token.chars().all(|c| c.is_ascii_digit());
        if long_enough && !stop_word(&token) {
            out.push((token, start, at));
        }
    };
    for (index, c) in text.chars().enumerate() {
        at = index;
        if c.is_alphanumeric() {
            if current.is_empty() {
                start = index;
            }
            if current.chars().count() < TOKEN_MAX {
                current.push(fold(c));
            }
        } else if !current.is_empty() {
            end(&mut current, start, at);
        }
    }
    if !current.is_empty() {
        end(&mut current, start, at + 1);
    }
    out
}

pub fn tokens(text: &str) -> Vec<String> {
    tokens_at(text).into_iter().map(|(token, _, _)| token).collect()
}

/// Whether a token of a text answers a word of the query: the same word, or the query word is the beginning of it.
pub fn matches(query: &str, token: &str) -> bool {
    token == query || (query.chars().count() >= PREFIX_MIN && token.starts_with(query))
}

fn words(text: &str) -> usize {
    text.split_whitespace().count()
}

/// Cuts text made of lines into pieces of about `PASSAGE_WORDS` words that end at a line. A line over the limit is cut
/// at a word.
fn chunk(lines: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut count = 0;
    for line in lines {
        let line = line.trim().to_owned();
        let size = words(&line);
        if line.is_empty() {
            continue;
        }
        if size > PASSAGE_MAX_WORDS {
            if count > 0 {
                out.push(std::mem::take(&mut current));
                count = 0;
            }
            let all: Vec<&str> = line.split_whitespace().collect();
            out.extend(all.chunks(PASSAGE_WORDS).map(|piece| piece.join(" ")));
            continue;
        }
        if count > 0 && count + size > PASSAGE_MAX_WORDS {
            out.push(std::mem::take(&mut current));
            count = 0;
        }
        if !current.is_empty() {
            current.push('\n');
        }
        current.push_str(&line);
        count += size;
        if count >= PASSAGE_WORDS {
            out.push(std::mem::take(&mut current));
            count = 0;
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// The strings of a JSON value that are text: the `text` of an item or a point of the summary, the title of a topic, and the
/// text nodes of the rich text of the person's own summary. A person that a rich text names with a node is its name.
fn texts_of(value: &Value, out: &mut Vec<String>, top: bool, roster: &Roster) {
    match value {
        Value::Object(map) => {
            // The three headings of the document that the last published release reads say nothing of the meeting.
            if map.get("type").and_then(Value::as_str) == Some("heading") && value.pointer("/attrs/compat").and_then(Value::as_bool) == Some(true) {
                return;
            }
            if let Some(name) = roster.mention(value, Language::En) {
                out.push(name);
                return;
            }
            if let Some(Value::String(text)) = map.get("text") {
                out.push(text.clone());
            }
            for (key, inner) in map {
                match (key.as_str(), inner) {
                    // The title and the overview of the summary itself come first (`summary_text`); a topic has its own title.
                    ("title", Value::String(title)) if !top => out.push(title.clone()),
                    ("text" | "sources" | "type" | "attrs", _) => {}
                    _ => texts_of(inner, out, false, roster),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| texts_of(item, out, false, roster)),
        _ => {}
    }
}

/// The text of a summary record: the model's `{ title, overview, topics: [{ title, points: [{ text }] }], tasks }` (or the
/// four sections of the first version), or the rich text document. A Tiptap document may arrive as a JSON string that holds the
/// JSON. The people of the text, tokens like `@{v3}`, are their names (`roster`), so a search for a name finds what was said
/// of that person.
pub fn summary_text(bytes: &[u8], roster: &Roster) -> String {
    let Ok(mut value) = serde_json::from_slice::<Value>(bytes) else { return String::new() };
    if let Value::String(inner) = &value {
        match serde_json::from_str::<Value>(inner) {
            Ok(parsed) => value = parsed,
            Err(_) => return roster.resolve(inner, Language::En),
        }
    }
    let mut out = Vec::new();
    if let Some(Value::String(title)) = value.get("title") {
        out.push(title.clone());
    }
    if let Some(Value::String(overview)) = value.get("overview") {
        out.push(overview.clone());
    }
    // A summary of the second version also holds its text in the four sections that the last stable release reads.
    if value.get("topics").is_some() || value.get("overview").is_some() {
        if let Value::Object(map) = &mut value {
            for key in ["decisions", "questions", "keyPoints"] {
                map.remove(key);
            }
        }
    }
    texts_of(&value, &mut out, true, roster);
    out.retain(|text| !text.trim().is_empty());
    roster.resolve(&out.join("\n"), Language::En)
}

/// What a meeting is made of, as the vault reads it.
pub struct Parts<'a> {
    pub title: &'a str,
    pub tags: &'a [String],
    pub people: &'a [String],
    pub summary: &'a str,
    pub notes: &'a str,
    /// The segments in time order: id and text.
    pub segments: &'a [(u64, String)],
}

/// The passages of a meeting, in a fixed order, so a stored vector belongs to its passage by place.
pub fn passages(parts: &Parts) -> Vec<Passage> {
    let mut out = Vec::new();
    let mut push = |kind, text: String, segment| {
        if !text.trim().is_empty() {
            out.push(Passage { kind, text, segment });
        }
    };
    push(Kind::Title, parts.title.trim().to_owned(), None);
    let mut properties = Vec::new();
    if !parts.tags.is_empty() {
        properties.push(parts.tags.join(", "));
    }
    if !parts.people.is_empty() {
        properties.push(parts.people.join(", "));
    }
    push(Kind::Properties, properties.join("\n"), None);
    for text in chunk(parts.summary.lines().map(str::to_owned)) {
        push(Kind::Summary, text, None);
    }
    for text in chunk(parts.notes.lines().map(str::to_owned)) {
        push(Kind::Notes, text, None);
    }
    let (mut current, mut count, mut first) = (String::new(), 0, None);
    for (id, text) in parts.segments {
        let size = words(text);
        if count > 0 && count + size > PASSAGE_MAX_WORDS {
            push(Kind::Transcript, std::mem::take(&mut current), first.take());
            count = 0;
        }
        if count == 0 {
            first = Some(*id);
        } else {
            current.push(' ');
        }
        current.push_str(text.trim());
        count += size;
        if count >= PASSAGE_WORDS {
            push(Kind::Transcript, std::mem::take(&mut current), first.take());
            count = 0;
        }
    }
    if count > 0 {
        push(Kind::Transcript, current, first);
    }
    out
}

/// About `SNIPPET_CHARS` characters of `text` around the first word that answers the query, on one line. With no
/// such word it is the beginning.
pub fn snippet(text: &str, query: &[String]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let found = tokens_at(text).into_iter().find(|(token, _, _)| query.iter().any(|word| matches(word, token))).map(|(_, start, _)| start);
    let one_line = |from: usize, to: usize| chars[from..to].iter().map(|c| if c.is_whitespace() { ' ' } else { *c }).collect::<String>();
    let mut from = found.map_or(0, |at| at.saturating_sub(SNIPPET_CHARS / 3));
    // Start at a word, unless it is the very beginning.
    while from > 0 && from < chars.len() && !chars[from - 1].is_whitespace() {
        from += 1;
    }
    let mut to = (from + SNIPPET_CHARS).min(chars.len());
    while to < chars.len() && to > from && !chars[to].is_whitespace() {
        to -= 1;
    }
    if to == from {
        to = (from + SNIPPET_CHARS).min(chars.len());
    }
    let body = one_line(from, to);
    let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}{}{}", if from > 0 { "…" } else { "" }, body, if to < chars.len() { "…" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_folded_cut_into_words_and_stripped_of_empty_ones() {
        assert_eq!(tokens("¿Cuándo lanzamos la reunión de Año Nuevo? Q4, 15 de enero"), ["lanzamos", "reunion", "ano", "nuevo", "q4", "15", "enero"]);
        assert_eq!(tokens("The launch is on the 15th of January, and we are ready"), ["launch", "15th", "january", "ready"]);
        assert!(tokens("a e o 7").contains(&"7".to_owned()) && tokens("a e o 7").len() == 1);
        assert_eq!(tokens(&"x".repeat(100))[0].len(), TOKEN_MAX);
    }

    #[test]
    fn the_stop_words_are_folded_so_that_they_match_folded_tokens() {
        for word in STOP_WORDS {
            assert!(stop_word(word), "{word}");
            assert_eq!(&word.chars().map(fold).collect::<String>(), word, "the list is folded");
        }
    }

    #[test]
    fn a_query_word_matches_the_beginning_of_a_longer_word_only_from_four_characters() {
        assert!(matches("lanzamiento", "lanzamiento"));
        assert!(matches("lanz", "lanzamiento"));
        assert!(!matches("lan", "lanzamiento"), "three characters match whole words only");
        assert!(!matches("lanzamiento", "lanz"));
    }

    fn segments(count: u64, words_each: usize) -> Vec<(u64, String)> {
        (1..=count).map(|id| (id, vec![format!("palabra{id}"); words_each].join(" "))).collect()
    }

    #[test]
    fn the_transcript_is_cut_into_passages_of_one_hundred_to_one_hundred_fifty_words_that_name_their_first_segment() {
        let segments = segments(30, 20);
        let found = passages(&Parts { title: "Plan", tags: &[], people: &[], summary: "", notes: "", segments: &segments });
        let transcript: Vec<&Passage> = found.iter().filter(|passage| passage.kind == Kind::Transcript).collect();
        assert_eq!(transcript.len(), 6, "30 segments of 20 words, 5 each");
        assert!(transcript.iter().all(|passage| (100..=PASSAGE_MAX_WORDS).contains(&words(&passage.text))));
        assert_eq!(transcript.iter().map(|passage| passage.segment).collect::<Vec<_>>(), [Some(1), Some(6), Some(11), Some(16), Some(21), Some(26)]);
        assert_eq!(found[0], Passage { kind: Kind::Title, text: "Plan".into(), segment: None });
    }

    #[test]
    fn a_meeting_makes_a_passage_for_each_part_and_none_for_an_empty_one() {
        let tags = vec!["precios".to_owned(), "q4".to_owned()];
        let people = vec!["Ana".to_owned()];
        let found = passages(&Parts { title: " ", tags: &tags, people: &people, summary: "uno\ndos", notes: "una nota", segments: &[] });
        assert_eq!(found.iter().map(|passage| passage.kind).collect::<Vec<_>>(), [Kind::Properties, Kind::Summary, Kind::Notes]);
        assert_eq!(found[0].text, "precios, q4\nAna");
        assert_eq!(found[1].text, "uno\ndos");
        // A line over the limit is cut at a word.
        let long = vec!["x"; 320].join(" ");
        assert_eq!(chunk([long]).len(), 4);
    }

    #[test]
    fn the_text_of_a_summary_is_the_text_of_its_items_or_of_the_rich_text_nodes() {
        let model = serde_json::json!({ "title": "Lanzamiento", "decisions": [{ "text": "Sale el 15", "sources": [1, 2] }], "tasks": [{ "text": "Enviar plan", "owner": "Ana" }] });
        let nobody = Roster::default();
        assert_eq!(summary_text(&serde_json::to_vec(&model).unwrap(), &nobody), "Lanzamiento\nSale el 15\nEnviar plan");
        let doc = serde_json::json!({ "type": "doc", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "Hola" }, { "type": "text", "text": "mundo", "marks": [{ "type": "bold" }] }] }] });
        assert_eq!(summary_text(&serde_json::to_vec(&doc).unwrap(), &nobody), "Hola\nmundo");
        // The same document as a JSON string that holds JSON.
        assert_eq!(summary_text(&serde_json::to_vec(&doc.to_string()).unwrap(), &nobody), "Hola\nmundo");
        assert_eq!(summary_text(b"not json", &nobody), "");
    }

    #[test]
    fn the_text_of_a_summary_of_version_two_names_its_people_once() {
        use std::collections::BTreeMap;
        let roster = Roster::new(BTreeMap::from([("v3".to_owned(), "Tommy".to_owned())]), BTreeMap::from([("v2".to_owned(), "Laura".to_owned())]));
        let model = serde_json::json!({
            "version": 2, "title": "Precios", "overview": "@{v3} fija la subida.",
            "topics": [{"title": "Contrato", "startMs": 1, "points": [{"text": "@{v2} revisa el contrato con @{v1}.", "kind": "decision", "sources": [4]}]}],
            "tasks": [{"text": "Enviar el plan", "owner": "@{v3}", "sources": [4]}],
            "decisions": [{"text": "copia para la versión anterior"}], "keyPoints": [{"text": "otra copia"}]});
        assert_eq!(summary_text(&serde_json::to_vec(&model).unwrap(), &roster), "Precios\nTommy fija la subida.\nEnviar el plan\nLaura revisa el contrato con Person 1.\nContrato");
        let doc = serde_json::json!({ "type": "doc", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "Habló con" }, { "type": "mention", "attrs": { "voice": "v3" } }] }] });
        assert_eq!(summary_text(&serde_json::to_vec(&doc).unwrap(), &roster), "Habló con\nTommy");
    }

    #[test]
    fn a_snippet_is_one_line_around_the_first_match_and_never_longer_than_the_limit() {
        let text = format!("{} el lanzamiento queda para enero {}", "relleno ".repeat(60), "mas relleno ".repeat(60));
        let shown = snippet(&text, &["lanz".to_owned()]);
        assert!(shown.contains("lanzamiento") && shown.starts_with('…') && shown.ends_with('…'));
        assert!(shown.chars().count() <= SNIPPET_CHARS + 2);
        assert!(!shown.contains('\n'));
        assert_eq!(snippet("corto\ncon salto", &["nada".to_owned()]), "corto con salto");
        assert!(snippet(&"palabra ".repeat(100), &[]).starts_with("palabra") && snippet(&"palabra ".repeat(100), &[]).ends_with('…'));
    }
}
