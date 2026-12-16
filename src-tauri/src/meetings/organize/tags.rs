//! The registry of tags and what is made of the tags that a classifier proposes: reuse first, a new tag only when nothing
//! similar exists and the subject has weight.

use super::{normalize, Organization};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Who made a tag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    #[default]
    User,
    System,
}

/// A tag: its name as the meetings carry it, who made it, and the other names that mean it (a name it had before a rename,
/// or the name of a tag that was merged into it), so the classifier never makes the old name again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TagDef {
    pub name: String,
    pub origin: Origin,
    pub aliases: Vec<String>,
}

/// From this many tags on, the classifier gets only the most similar ones.
pub const ALL_BELOW: usize = 150;
/// How many tags it gets then.
pub const TOP: usize = 25;
/// An embedding similarity from this value on says two tags are the same subject.
pub const SIMILAR: f32 = 0.80;
/// The most tags that one classification adds, and the most new ones.
pub const MOST: usize = 10;
pub const MOST_NEW: usize = 3;

/// A tag as the meetings carry it: one word of letters, digits and hyphens, no `#`, at most 40 characters.
pub fn clean(raw: &str) -> Option<String> {
    let word: String = raw.trim().trim_start_matches('#').split_whitespace().collect::<Vec<_>>().join("-").chars().filter(|c| !c.is_control()).take(40).collect();
    let word = word.trim_matches('-').to_owned();
    (!word.is_empty()).then_some(word)
}

impl TagDef {
    fn is(&self, key: &str) -> bool {
        normalize(&self.name) == key || self.aliases.iter().any(|alias| normalize(alias) == key)
    }
}

impl Organization {
    /// The tag that a name means, by its name or an alias, ignoring case, accents and plurals.
    pub fn tag(&self, name: &str) -> Option<&TagDef> {
        let key = normalize(name);
        (!key.is_empty()).then(|| self.tags.iter().find(|tag| tag.is(&key))).flatten()
    }

    /// The tag in the registry for `name`, making it when it is new. Answers the name that the meetings carry.
    pub fn ensure_tag(&mut self, name: &str, origin: Origin) -> Option<String> {
        let name = clean(name)?;
        if let Some(found) = self.tag(&name) {
            return Some(found.name.clone());
        }
        self.tags.push(TagDef { name: name.clone(), origin, aliases: Vec::new() });
        Some(name)
    }

    /// Renames a tag. The old name stays as an alias. Answers the new name, or none when the tag does not exist. A new name
    /// that another tag has makes a merge: answers that tag's name.
    pub fn rename_tag(&mut self, from: &str, to: &str) -> Option<String> {
        let to = clean(to)?;
        let at = self.tags.iter().position(|tag| tag.is(&normalize(from)))?;
        if let Some(other) = self.tags.iter().position(|tag| tag.is(&normalize(&to))).filter(|other| *other != at) {
            let into = self.tags[other].name.clone();
            self.merge_tags(from, &into);
            return Some(into);
        }
        let tag = &mut self.tags[at];
        let old = std::mem::replace(&mut tag.name, to.clone());
        if normalize(&old) != normalize(&to) && !tag.aliases.iter().any(|alias| normalize(alias) == normalize(&old)) {
            tag.aliases.push(old);
        }
        tag.aliases.retain(|alias| normalize(alias) != normalize(&to));
        Some(to)
    }

    /// Joins `from` into `into`: the name and the aliases of `from` become aliases of `into`.
    pub fn merge_tags(&mut self, from: &str, into: &str) -> bool {
        let (Some(a), Some(b)) = (self.tags.iter().position(|tag| tag.is(&normalize(from))), self.tags.iter().position(|tag| tag.is(&normalize(into)))) else { return false };
        if a == b {
            return false;
        }
        let gone = self.tags.remove(a);
        let at = if a < b { b - 1 } else { b };
        let target = &mut self.tags[at];
        for alias in std::iter::once(gone.name).chain(gone.aliases) {
            if normalize(&alias) != normalize(&target.name) && !target.aliases.iter().any(|known| normalize(known) == normalize(&alias)) {
                target.aliases.push(alias);
            }
        }
        if gone.origin == Origin::User {
            target.origin = Origin::User;
        }
        true
    }

    pub fn remove_tag(&mut self, name: &str) -> Option<String> {
        let at = self.tags.iter().position(|tag| tag.is(&normalize(name)))?;
        Some(self.tags.remove(at).name)
    }

    /// The name that the meetings carry for `name`, or `name` itself when the registry does not know it.
    pub fn canonical(&self, name: &str) -> String {
        self.tag(name).map_or_else(|| name.to_owned(), |tag| tag.name.clone())
    }
}

/// Measures how alike a text is to each of some names, by meaning: one number between -1 and 1 for each name, or none when
/// the model of meaning is not on this device.
pub type Similar<'a> = &'a dyn Fn(&str, &[String]) -> Option<Vec<f32>>;

/// The tags that a classifier gets: all of them below `ALL_BELOW`, else the `TOP` that are most like the text (and, with no
/// model of meaning, the ones that most meetings carry).
pub fn candidates(org: &Organization, text: &str, usage: &dyn Fn(&str) -> u32, similar: Similar) -> Vec<String> {
    let names: Vec<String> = org.tags.iter().map(|tag| tag.name.clone()).collect();
    if names.len() < ALL_BELOW {
        return names;
    }
    let mut scored: Vec<(f32, String)> = match similar(text, &names) {
        Some(scores) if scores.len() == names.len() => scores.into_iter().zip(names).collect(),
        _ => names.into_iter().map(|name| (usage(&name) as f32, name)).collect(),
    };
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().take(TOP).map(|(_, name)| name).collect()
}

/// What a classifier answered about tags, before the code settles it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proposed {
    pub tags: Vec<String>,
    /// A new tag and the lines of the transcript that back it.
    pub new_tags: Vec<(String, Vec<u64>)>,
}

/// The tags that stand after the checks. `created` are the ones that are not in the registry yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settled {
    pub tags: Vec<String>,
    pub created: Vec<String>,
}

/// Settles what a classifier proposed:
/// - a name of an existing tag (or an alias, or the same words) is that tag; a name that is not in the registry and was not
///   proposed as new is dropped;
/// - a new tag becomes the existing one when the registry has it by normalized name or alias, or one whose meaning is close
///   (`SIMILAR`);
/// - otherwise it stands only when at least two different lines that it cites are lines of the meeting.
pub fn settle(proposed: &Proposed, org: &Organization, lines: &HashSet<u64>, similar: Similar) -> Settled {
    let mut settled = Settled::default();
    let push = |settled: &mut Settled, name: String| {
        if !settled.tags.iter().any(|known| normalize(known) == normalize(&name)) && settled.tags.len() < MOST {
            settled.tags.push(name);
        }
    };
    for name in &proposed.tags {
        if let Some(found) = org.tag(name) {
            push(&mut settled, found.name.clone());
        }
    }
    let registry: Vec<String> = org.tags.iter().map(|tag| tag.name.clone()).collect();
    for (name, cited) in proposed.new_tags.iter().take(MOST_NEW * 2) {
        if settled.created.len() >= MOST_NEW {
            break;
        }
        let Some(name) = clean(name).map(|name| name.to_lowercase()) else { continue };
        if let Some(found) = org.tag(&name) {
            push(&mut settled, found.name.clone());
            continue;
        }
        if let Some(created) = settled.created.iter().find(|known| normalize(known) == normalize(&name)).cloned() {
            push(&mut settled, created);
            continue;
        }
        if !registry.is_empty() {
            if let Some(scores) = similar(&name, &registry).filter(|scores| scores.len() == registry.len()) {
                if let Some((best, _)) = scores.iter().enumerate().filter(|(_, score)| **score >= SIMILAR).max_by(|a, b| a.1.total_cmp(b.1)) {
                    push(&mut settled, registry[best].clone());
                    continue;
                }
            }
        }
        let backed: HashSet<&u64> = cited.iter().filter(|id| lines.contains(id)).collect();
        if backed.len() >= 2 {
            settled.created.push(name.clone());
            push(&mut settled, name);
        }
    }
    settled
}
