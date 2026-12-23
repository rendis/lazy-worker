//! The types of a meeting: a base list with stable keys and names in both languages, which the person extends, renames and
//! trims. The first edit copies the list into the organization record; before it the list is the base.

use super::Organization;
use crate::meetings::export::Language;
use serde::{Deserialize, Serialize};

/// A type: the key never changes, the names are what each language shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct KindDef {
    pub key: String,
    pub en: String,
    pub es: String,
    /// The group whose folder holds the folders of the types of that group (`GROUPS`), such as the sprint rituals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Part of the base list.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub base: bool,
}

impl KindDef {
    pub fn name(&self, language: Language) -> &str {
        match language {
            Language::En => &self.en,
            Language::Es => &self.es,
        }
    }
}

/// The group of the meetings that come back every sprint.
pub const RITUALS: &str = "rituals";

/// The groups that hold the folders of related types: key, English name, Spanish name.
pub const GROUPS: &[(&str, &str, &str)] = &[(RITUALS, "Sprint rituals", "Rituales sprint")];

/// The key of the daily: its summary is shown by person (`summary::prompt::Summary::by_person`).
pub const DAILY: &str = "daily";

/// The key of the type that fits nothing else.
pub const OTHER: &str = "other";

fn base_kind(key: &str, en: &str, es: &str, group: Option<&str>) -> KindDef {
    KindDef { key: key.into(), en: en.into(), es: es.into(), group: group.map(str::to_owned), base: true }
}

/// The base list, in the order the views show it.
pub fn base() -> Vec<KindDef> {
    vec![
        base_kind(DAILY, "Daily", "Daily", Some(RITUALS)),
        base_kind("retro", "Retrospective", "Retrospectiva", Some(RITUALS)),
        base_kind("refinement", "Refinement", "Refinamiento", Some(RITUALS)),
        base_kind("planning", "Planning", "Planificación", Some(RITUALS)),
        base_kind("review", "Review / demo", "Review / demo", Some(RITUALS)),
        base_kind("one-to-one", "1:1", "1:1", None),
        base_kind("client", "Client", "Cliente", None),
        base_kind("interview", "Interview", "Entrevista", None),
        base_kind(OTHER, "Other", "Otro", None),
    ]
}

/// The name of a group in a language.
pub fn group_name(group: &str, language: Language) -> Option<&'static str> {
    GROUPS.iter().find(|(key, ..)| *key == group).map(|(_, en, es)| if language == Language::Es { *es } else { *en })
}

/// An acronym, a number or a mixed-case word keeps its spelling in the other language; so does a name with a digit.
pub fn is_proper(name: &str) -> bool {
    let rest = name.chars().skip(1);
    name.chars().any(|c| c.is_ascii_digit()) || rest.clone().any(char::is_uppercase) || name.split_whitespace().count() > 1 && name.split_whitespace().skip(1).any(|word| word.chars().next().is_some_and(char::is_uppercase))
}

fn slug(name: &str) -> String {
    let flat: String = super::normalize(name).replace(' ', "-");
    flat.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(30).collect::<String>().trim_matches('-').to_owned()
}

impl Organization {
    /// The types now: the person's list, or the base.
    pub fn kinds(&self) -> Vec<KindDef> {
        self.kinds.clone().unwrap_or_else(base)
    }

    fn kinds_mut(&mut self) -> &mut Vec<KindDef> {
        self.kinds.get_or_insert_with(base)
    }

    pub fn kind(&self, key: &str) -> Option<KindDef> {
        match &self.kinds {
            Some(list) => list.iter().find(|kind| kind.key == key).cloned(),
            None => base().into_iter().find(|kind| kind.key == key),
        }
    }

    /// A type with this name (in either language) is in the list.
    pub fn kind_named(&self, name: &str) -> Option<KindDef> {
        let wanted = super::normalize(name);
        self.kinds().into_iter().find(|kind| super::normalize(&kind.en) == wanted || super::normalize(&kind.es) == wanted)
    }

    /// Adds a type and answers its key. The name is in `language`; the other language gets the same text until
    /// `fill_other` replaces it. A name that is already in the list answers that type.
    pub fn add_kind(&mut self, name: &str, language: Language) -> String {
        if let Some(found) = self.kind_named(name) {
            return found.key;
        }
        let base = slug(name);
        let base = if base.is_empty() { "type".to_owned() } else { base };
        let mut key = format!("x-{base}");
        let mut number = 2;
        while self.kind(&key).is_some() {
            key = format!("x-{base}-{number}");
            number += 1;
        }
        let _ = language;
        self.kinds_mut().push(KindDef { key: key.clone(), en: name.to_owned(), es: name.to_owned(), group: None, base: false });
        key
    }

    /// Writes the name of a type in a language.
    pub fn rename_kind(&mut self, key: &str, name: &str, language: Language) -> bool {
        let Some(kind) = self.kinds_mut().iter_mut().find(|kind| kind.key == key) else { return false };
        match language {
            Language::En => kind.en = name.to_owned(),
            Language::Es => kind.es = name.to_owned(),
        }
        true
    }

    /// Sets the name of the other language of a type that the person added, when it still equals the typed one.
    pub fn fill_other(&mut self, key: &str, typed: &str, language: Language, other: &str) {
        if let Some(kind) = self.kinds_mut().iter_mut().find(|kind| kind.key == key) {
            let target = if language == Language::Es { &mut kind.en } else { &mut kind.es };
            if target == typed {
                *target = other.to_owned();
            }
        }
    }

    pub fn remove_kind(&mut self, key: &str) -> bool {
        let before = self.kinds().len();
        self.kinds_mut().retain(|kind| kind.key != key);
        self.series.values_mut().filter(|series| series.kind.as_deref() == Some(key)).for_each(|series| series.kind = None);
        self.kinds().len() != before
    }

    /// Keeps a type that the app proposed, unless the list has it already or it waits already. Answers whether it is new.
    pub fn suggest_kind(&mut self, en: &str, es: &str) -> bool {
        let (Some(en), Some(es)) = (super::one_line(en, 40), super::one_line(es, 40)) else { return false };
        if self.kind_named(&en).is_some() || self.kind_named(&es).is_some() || self.suggested_kinds.iter().any(|kind| super::normalize(&kind.en) == super::normalize(&en)) {
            return false;
        }
        if self.suggested_kinds.len() >= 5 {
            self.suggested_kinds.remove(0);
        }
        let base = slug(&en);
        let key = format!("x-{}", if base.is_empty() { "type" } else { &base });
        self.suggested_kinds.push(KindDef { key, en, es, group: None, base: false });
        true
    }

    /// The person accepts a proposed type: it joins the list under a free key.
    pub fn accept_kind(&mut self, key: &str) -> Option<String> {
        let at = self.suggested_kinds.iter().position(|kind| kind.key == key)?;
        let proposal = self.suggested_kinds.remove(at);
        let mut key = proposal.key.clone();
        let mut number = 2;
        while self.kind(&key).is_some() {
            key = format!("{}-{number}", proposal.key);
            number += 1;
        }
        self.kinds_mut().push(KindDef { key: key.clone(), ..proposal });
        Some(key)
    }
}
