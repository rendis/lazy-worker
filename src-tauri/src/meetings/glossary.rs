//! "Palabras de tus reuniones": the words the person adds (names, products, terms) that a meeting says and a model
//! hears wrong. One list, kept encrypted in the vault (`Vault::put_glossary`), used in two places only:
//! - Whisper's initial prompt (`prompt`): the words help the model spell what it hears (whisper.cpp, `initial_prompt`,
//!   which keeps at most half of the text context, 224 tokens, so the prompt is short).
//! - The live formatting (`format_words`): the engine gets them as context and may fix a misheard term only when the
//!   context makes it clear, and never invents one.
//!
//! No base list, no list for a field of work, no suggestion from a meeting and no text of a shared screen.

/// The most words the list holds, and the longest word. A word is a short text: a name, a product, a term of two or three words.
pub const MAX_WORDS: usize = 60;
pub const MAX_WORD_CHARS: usize = 40;
/// The longest prompt for Whisper, in bytes. Under `meetings_wire::MAX_PROMPT`, and about 100 tokens of the 224 that the
/// model keeps.
pub const MAX_PROMPT_BYTES: usize = 300;

/// A word as it is kept: one line of text with the spaces of its ends and middle tidied. Empty when it has no text.
fn tidy(word: &str) -> String {
    word.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The list as it is kept: tidy words, none twice (by letter case), at most `MAX_WORDS`. A word that is too long or holds
/// a control character is a bad request, not something to cut.
pub fn clean(words: &[String]) -> Result<Vec<String>, &'static str> {
    let mut kept: Vec<String> = Vec::new();
    for word in words {
        if word.chars().any(char::is_control) {
            return Err("badRequest");
        }
        let word = tidy(word);
        if word.is_empty() {
            continue;
        }
        if word.chars().count() > MAX_WORD_CHARS {
            return Err("badRequest");
        }
        if !kept.iter().any(|known| known.to_lowercase() == word.to_lowercase()) {
            kept.push(word);
        }
    }
    if kept.len() > MAX_WORDS {
        return Err("badRequest");
    }
    Ok(kept)
}

/// The initial prompt of Whisper: the words, joined as a list, as many as fit in `MAX_PROMPT_BYTES`. Empty when the list is
/// empty, and then the model is given no prompt at all.
pub fn prompt(words: &[String]) -> String {
    let mut out = String::new();
    for word in words {
        let next = if out.is_empty() { word.clone() } else { format!("{out}, {word}") };
        if next.len() > MAX_PROMPT_BYTES {
            break;
        }
        out = next;
    }
    out
}

/// The words for the formatting prompt, one text for the engine (untrusted data, between the delimiters). None when the
/// list is empty.
pub fn format_words(words: &[String]) -> Option<String> {
    (!words.is_empty()).then(|| words.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn the_list_is_tidy_without_repeats_and_bounded() {
        assert_eq!(clean(&list(&["  Laura  ", "laura", "Kubernetes", "", "  ", "Plan   de   lanzamiento"])).unwrap(), list(&["Laura", "Kubernetes", "Plan de lanzamiento"]));
        assert_eq!(clean(&list(&["una\npalabra"])), Err("badRequest"), "a word is one line");
        assert_eq!(clean(&list(&[&"a".repeat(MAX_WORD_CHARS + 1)])), Err("badRequest"));
        assert!(clean(&vec!["a".repeat(MAX_WORD_CHARS); 1]).is_ok());
        let many: Vec<String> = (0..=MAX_WORDS).map(|n| format!("palabra{n}")).collect();
        assert_eq!(clean(&many), Err("badRequest"));
    }

    #[test]
    fn the_prompt_holds_the_words_that_fit_and_an_empty_list_gives_none() {
        assert_eq!(prompt(&[]), "");
        assert_eq!(prompt(&list(&["Laura", "Kubernetes"])), "Laura, Kubernetes");
        let many: Vec<String> = (0..MAX_WORDS).map(|n| format!("palabra-larga-{n}")).collect();
        let text = prompt(&many);
        assert!(text.len() <= MAX_PROMPT_BYTES && text.starts_with("palabra-larga-0, palabra-larga-1"), "{text}");
        assert!(!text.ends_with(", "), "a word is never cut");
        const _: () = assert!(MAX_PROMPT_BYTES <= meetings_wire::MAX_PROMPT);
        assert_eq!(format_words(&[]), None);
        assert_eq!(format_words(&list(&["Laura", "Zoom"])).as_deref(), Some("Laura\nZoom"));
    }
}
