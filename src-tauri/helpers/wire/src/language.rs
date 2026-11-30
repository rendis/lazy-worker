//! Which language a chunk is written in. A meeting has a set of allowed languages. For each chunk the model's language
//! detection gives one probability per language; the guard takes the best one inside the set, never one outside it, and
//! keeps the language it has until another one wins clearly. Whisper forced into the wrong language translates, and
//! left free it wanders (a phrase in Russian), so the language is always one of the set, chosen here.

/// A language code of Whisper (`es`, `en`), two ASCII letters.
pub type Code = [u8; 2];

/// The best language must hold at least this share of the probability inside the set to count as a clear win.
pub const MARGIN: f32 = 0.8;
/// A chunk at least this long is enough on its own to move the meeting to another language.
pub const LONG_SECONDS: f32 = 12.0;
/// A chunk shorter than this tells too little about its language: once a language is set, it is left alone.
pub const MIN_SECONDS: f32 = 2.0;

pub fn code_str(code: &Code) -> &str {
    std::str::from_utf8(code).unwrap_or("en")
}

/// The language of the meeting so far, and the one that is winning against it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guard {
    current: Option<String>,
    challenger: Option<String>,
}

impl Guard {
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// The language for a chunk of `seconds`, given the probability of each language (`scores`, in any scale).
    /// Languages outside `allowed` are ignored. Without any usable score the language so far, or the first allowed one.
    pub fn choose(&mut self, allowed: &[String], scores: &[(String, f32)], seconds: f32) -> Option<String> {
        if allowed.len() == 1 {
            self.current = Some(allowed[0].clone());
            self.challenger = None;
            return self.current.clone();
        }
        // A language that was set before the set changed no longer holds.
        if self.current.as_ref().is_some_and(|current| !allowed.contains(current)) {
            self.current = None;
            self.challenger = None;
        }
        let inside: Vec<&(String, f32)> = scores.iter().filter(|(code, p)| allowed.contains(code) && p.is_finite() && *p >= 0.0).collect();
        let total: f32 = inside.iter().map(|(_, p)| p).sum();
        let best = inside.iter().max_by(|a, b| a.1.total_cmp(&b.1));
        let Some(best) = best.filter(|_| total > 0.0).map(|(code, p)| (code.clone(), p / total)) else {
            return self.current.clone().or_else(|| allowed.first().cloned());
        };
        let Some(current) = self.current.clone() else {
            // Nothing is set yet: the first chunk with enough audio decides. A shorter one is written in its best
            // guess without setting the meeting's language.
            if seconds >= MIN_SECONDS {
                self.current = Some(best.0.clone());
            }
            return Some(best.0);
        };
        if best.0 == current {
            self.challenger = None;
            return Some(current);
        }
        if seconds < MIN_SECONDS {
            return Some(current);
        }
        if best.1 < MARGIN {
            self.challenger = None;
            return Some(current);
        }
        // Another language wins clearly: on a long chunk at once, otherwise on the second clear chunk in a row.
        if seconds >= LONG_SECONDS || self.challenger.as_deref() == Some(best.0.as_str()) {
            self.current = Some(best.0.clone());
            self.challenger = None;
        } else {
            self.challenger = Some(best.0);
        }
        self.current.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(codes: &[&str]) -> Vec<String> {
        codes.iter().map(|c| c.to_string()).collect()
    }

    fn scores(pairs: &[(&str, f32)]) -> Vec<(String, f32)> {
        pairs.iter().map(|(c, p)| (c.to_string(), *p)).collect()
    }

    #[test]
    fn a_language_outside_the_set_is_never_chosen() {
        let mut guard = Guard::default();
        // Russian is the likeliest of all, but the meeting speaks Spanish or English.
        let chosen = guard.choose(&set(&["es", "en"]), &scores(&[("ru", 0.7), ("es", 0.2), ("en", 0.1)]), 5.0);
        assert_eq!(chosen.as_deref(), Some("es"));
    }

    #[test]
    fn a_single_language_is_forced_whatever_the_model_thinks() {
        let mut guard = Guard::default();
        assert_eq!(guard.choose(&set(&["es"]), &scores(&[("en", 0.99), ("es", 0.01)]), 20.0).as_deref(), Some("es"));
        assert_eq!(guard.choose(&set(&["es"]), &[], 1.0).as_deref(), Some("es"));
    }

    #[test]
    fn the_language_sticks_through_weak_and_short_evidence() {
        let mut guard = Guard::default();
        let both = set(&["es", "en"]);
        assert_eq!(guard.choose(&both, &scores(&[("es", 0.9), ("en", 0.1)]), 6.0).as_deref(), Some("es"));
        // An English question that the model is unsure about, then a short "ok", then a loose English.
        assert_eq!(guard.choose(&both, &scores(&[("es", 0.35), ("en", 0.55)]), 6.0).as_deref(), Some("es"));
        assert_eq!(guard.choose(&both, &scores(&[("es", 0.01), ("en", 0.99)]), 1.0).as_deref(), Some("es"));
        assert_eq!(guard.choose(&both, &scores(&[("es", 0.1), ("en", 0.7)]), 6.0).as_deref(), Some("es"));
        assert_eq!(guard.current(), Some("es"));
    }

    #[test]
    fn two_clear_chunks_in_a_row_or_one_long_chunk_change_the_language() {
        let both = set(&["es", "en"]);
        let english = scores(&[("es", 0.03), ("en", 0.97)]);
        let spanish = scores(&[("es", 0.95), ("en", 0.05)]);
        let mut guard = Guard::default();
        guard.choose(&both, &spanish, 5.0);
        assert_eq!(guard.choose(&both, &english, 5.0).as_deref(), Some("es"), "one clear chunk is not enough");
        assert_eq!(guard.choose(&both, &english, 5.0).as_deref(), Some("en"), "two in a row are");
        // A Spanish chunk between two English ones breaks the run.
        let mut guard = Guard::default();
        guard.choose(&both, &spanish, 5.0);
        guard.choose(&both, &english, 5.0);
        guard.choose(&both, &spanish, 5.0);
        assert_eq!(guard.choose(&both, &english, 5.0).as_deref(), Some("es"));
        // A long chunk decides alone.
        let mut guard = Guard::default();
        guard.choose(&both, &spanish, 5.0);
        assert_eq!(guard.choose(&both, &english, 20.0).as_deref(), Some("en"));
    }

    #[test]
    fn a_user_chosen_pair_works_like_any_set() {
        let pair = set(&["pt", "fr"]);
        let mut guard = Guard::default();
        assert_eq!(guard.choose(&pair, &scores(&[("es", 0.6), ("pt", 0.3), ("fr", 0.1)]), 5.0).as_deref(), Some("pt"));
    }
}
