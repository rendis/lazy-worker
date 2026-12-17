//! The vault side of the organization (`meetings::organize`): the registry of types and tags, the series, and what a
//! classification or a reorganization changes. Every method decides and writes under one lock, from the state that the vault
//! has at that moment, so a person's edit that came while a model worked is never overwritten.

use super::{id_of, meeting_of, random_id, records, Meta, Unlocked, Vault};
use crate::{
    meetings::{
        export::Language,
        model::Folder,
        organize::{
            self, kinds,
            place::{self, Context, Placement, Verdict},
            reorganize::Proposal,
            tags::Origin,
            Before, FolderPick, Learned, Op, Organization, Organized, Part, Series, Suggested, TagView, Undo, View,
        },
    },
    platform::Code,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The proposal was made over folders that the person has changed since: it must be asked for again.
pub const ORGANIZATION_CHANGED: Code = "meetingsOrganizationChanged";

/// A newer release wrote the registry: this version cannot change it (`View::read_only`).
pub const ORGANIZATION_READ_ONLY: Code = "meetingsOrganizationReadOnly";

/// Refuses a change that the person asked for while the registry is from a newer release: it could not be kept.
fn writable(unlocked: &Unlocked) -> Result<(), Code> {
    if unlocked.organization_unreadable {
        Err(ORGANIZATION_READ_ONLY)
    } else {
        Ok(())
    }
}

/// What the classifier created that the registry did not have: new tags, and a proposed type in both languages.
pub struct Created {
    pub tags: Vec<String>,
    pub kind: Option<(String, String)>,
}

/// A meeting with the registry, the folders and the other meetings around it.
pub type State = (Meta, Organization, Vec<Folder>, Vec<(String, Meta)>);

/// What a classification did to a meeting, for the views.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// The app applied it by itself (Undo can take it back); otherwise it is waiting as suggestions.
    pub auto: bool,
    pub organized: Option<Organized>,
    pub suggested: Option<Suggested>,
}

/// What an `Op` answers: a key that it made, and a name that waits for its other language.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    pub key: Option<String>,
    /// A type that the person added with a name that has a translation: (key, name, language of the name).
    #[serde(skip)]
    pub translate: Option<(String, String, Language)>,
}

/// Writes the registry. A record that this version could not read (a newer release wrote it) is never replaced by what this
/// version made of it: its sealed bytes stay, and the changes live only until the vault locks.
pub(super) fn save_organization(unlocked: &mut Unlocked) -> Result<(), Code> {
    if unlocked.organization_unreadable {
        eprintln!("Meetings: the organization record is from a newer version; it is kept and not written");
        return Ok(());
    }
    unlocked.container.append(super::LIBRARY, records::ORGANIZATION, &records::encode(&unlocked.organization))
}

fn save_meta(unlocked: &mut Unlocked, meeting: u64, meta: Meta) -> Result<(), Code> {
    unlocked.container.append(meeting, records::META, &records::encode(&meta))?;
    unlocked.index.insert(meeting, meta);
    Ok(())
}

fn save_folders(unlocked: &mut Unlocked) -> Result<(), Code> {
    unlocked.container.append(super::LIBRARY, records::FOLDERS, &records::encode(&unlocked.folders))
}

/// Finds or makes the folders of a path, from the top. The last one made takes `kind` as its rule. Answers the last folder
/// and the folders that were made.
fn make_path(folders: &mut Vec<Folder>, path: &[String], kind: Option<&str>) -> (Option<String>, Vec<String>) {
    let (mut parent, mut created): (Option<String>, Vec<String>) = (None, Vec::new());
    for (index, name) in path.iter().enumerate().take(2) {
        let key = organize::normalize(name);
        let found = folders.iter().find(|folder| folder.parent == parent && organize::normalize(&folder.name) == key).map(|folder| folder.id.clone());
        let id = match found {
            Some(id) => id,
            None => {
                let id = random_id();
                let last = index + 1 == path.len().min(2);
                folders.push(Folder { id: id.clone(), name: name.clone(), parent: parent.clone(), types: kind.filter(|_| last).map(|kind| vec![kind.to_owned()]).unwrap_or_default(), auto: true });
                created.push(id.clone());
                id
            }
        };
        parent = Some(id);
    }
    (parent, created)
}

/// Every tag of every meeting follows the registry: an alias becomes its tag, and a tag appears once.
fn follow_registry(unlocked: &mut Unlocked) -> Result<(), Code> {
    let changes: Vec<(u64, Meta)> = unlocked
        .index
        .iter()
        .filter_map(|(meeting, meta)| {
            let mut tags: Vec<String> = Vec::new();
            for tag in &meta.tags {
                let canonical = unlocked.organization.canonical(tag);
                if !tags.iter().any(|known| organize::normalize(known) == organize::normalize(&canonical)) {
                    tags.push(canonical);
                }
            }
            (tags != meta.tags).then(|| (*meeting, Meta { tags, ..meta.clone() }))
        })
        .collect();
    for (meeting, meta) in changes {
        save_meta(unlocked, meeting, meta)?;
    }
    Ok(())
}

impl Unlocked {
    /// The tags that meetings carry and the registry does not know yet (from the last stable release, or typed by the person) join it.
    pub(super) fn backfill_tags(&mut self) {
        let names: Vec<String> = self.index.values().flat_map(|meta| meta.tags.iter().cloned()).collect();
        for name in names {
            self.organization.ensure_tag(&name, Origin::User);
        }
    }
}

impl Vault {
    /// The organization of the library as the webview reads it.
    pub fn organization_view(&self) -> Result<View, Code> {
        self.with(|unlocked| {
            let org = &unlocked.organization;
            let tags = org
                .tags
                .iter()
                .map(|tag| {
                    let key = organize::normalize(&tag.name);
                    let count = unlocked.index.values().filter(|meta| meta.tags.iter().any(|name| organize::normalize(name) == key)).count();
                    TagView { name: tag.name.clone(), origin: tag.origin, aliases: tag.aliases.clone(), count: u32::try_from(count).unwrap_or(u32::MAX) }
                })
                .collect();
            Ok(View { kinds: org.kinds(), suggested_kinds: org.suggested_kinds.clone(), tags, can_undo: org.undo.is_some(), read_only: unlocked.organization_unreadable })
        })
    }

    /// Refuses with `ORGANIZATION_READ_ONLY` while a newer release's registry is open: a proposal could never be applied.
    pub fn organization_writable(&self) -> Result<(), Code> {
        self.with(|unlocked| writable(unlocked))
    }

    pub fn organization(&self) -> Result<Organization, Code> {
        self.with(|unlocked| Ok(unlocked.organization.clone()))
    }

    /// The folders, the other meetings and the registry, for a call that has to choose what to ask.
    pub fn organization_state(&self, id: &str) -> Result<State, Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
            let others = unlocked.index.iter().filter(|(other, _)| **other != meeting).map(|(other, meta)| (id_of(*other), meta.clone())).collect();
            Ok((meta, unlocked.organization.clone(), unlocked.folders.clone(), others))
        })
    }

    /// Every meeting's properties, by id.
    pub fn metas(&self) -> Result<Vec<(String, Meta)>, Code> {
        self.with(|unlocked| Ok(unlocked.index.iter().map(|(meeting, meta)| (id_of(*meeting), meta.clone())).collect()))
    }

    /// The overview of each meeting's summary (or its first topic), for a call that reads the whole library at a glance. A
    /// meeting with no summary has none.
    pub fn overviews(&self) -> Result<BTreeMap<String, String>, Code> {
        self.with(|unlocked| {
            let meetings: Vec<u64> = unlocked.index.keys().copied().collect();
            let mut found = BTreeMap::new();
            for meeting in meetings {
                let Some(summary) = unlocked.container.read(meeting, &[records::SUMMARY]).ok().and_then(|mut records| records.pop()).and_then(|(_, _, data)| records::decode::<serde_json::Value>(&data)) else { continue };
                let overview = summary.get("overview").and_then(|text| text.as_str()).filter(|text| !text.is_empty()).map(str::to_owned).or_else(|| summary.pointer("/topics/0/title").and_then(|title| title.as_str()).map(str::to_owned));
                if let Some(overview) = overview {
                    found.insert(id_of(meeting), overview);
                }
            }
            Ok(found)
        })
    }

    /// How long the summary of each meeting asked is, in characters, for the quote of a reorganization that classifies them.
    /// A meeting with no summary is left out.
    pub fn summary_sizes(&self, ids: &[String]) -> Result<BTreeMap<String, usize>, Code> {
        self.with(|unlocked| {
            let mut found = BTreeMap::new();
            for id in ids {
                let Ok(meeting) = meeting_of(id) else { continue };
                if !unlocked.index.contains_key(&meeting) {
                    continue;
                }
                if let Some((_, _, data)) = unlocked.container.read(meeting, &[records::SUMMARY]).ok().and_then(|mut records| records.pop()) {
                    found.insert(id.clone(), data.len());
                }
            }
            Ok(found)
        })
    }

    pub fn folders(&self) -> Result<Vec<Folder>, Code> {
        self.with(|unlocked| Ok(unlocked.folders.clone()))
    }

    /// Applies what a classifier answered to a meeting. `auto` writes the type, the tags and the folder at once and keeps what
    /// it changed for Undo; otherwise they wait in the meeting as suggestions. Either way the title is only proposed, the series
    /// is kept, and a type that the app proposes for the list waits for a yes. What the person did by hand stands.
    pub fn apply_classification(&self, id: &str, language: Language, auto: bool, verdict: &Verdict, created: Created, at: u64) -> Result<Outcome, Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
            let others: Vec<(String, Meta)> = unlocked.index.iter().filter(|(other, _)| **other != meeting).map(|(other, meta)| (id_of(*other), meta.clone())).collect();
            let decision = place::decide(&Context { meta: &meta, org: &unlocked.organization, folders: &unlocked.folders, others: &others, language }, verdict);
            for tag in &created.tags {
                unlocked.organization.ensure_tag(tag, Origin::System);
            }
            for tag in &decision.tags {
                unlocked.organization.ensure_tag(tag, Origin::User);
            }
            if let Some((en, es)) = created.kind {
                unlocked.organization.suggest_kind(&en, &es);
            }
            let mut next = Meta { series: decision.series.clone(), ..meta.clone() };
            if let Some(title) = decision.title.filter(|title| *title != meta.title) {
                next.suggested_title = Some(title);
            }
            let outcome = if auto {
                let mut organized = Organized { at, kind_before: meta.kind.clone(), tags_before: meta.tags.clone(), folder_before: meta.folder.clone(), ..Organized::default() };
                if !meta.kind_by_hand {
                    next.kind = decision.kind.clone();
                }
                organized.kind = next.kind.clone();
                organized.tags = decision.tags.iter().filter(|tag| !meta.tags.contains(tag)).cloned().collect();
                next.tags = decision.tags.clone();
                match decision.placement {
                    Placement::Keep => {}
                    Placement::Existing(folder) => next.folder = Some(folder),
                    Placement::Create { path, kind } => {
                        let (last, created) = make_path(&mut unlocked.folders, &path, kind.as_deref());
                        next.folder = last;
                        organized.created = created;
                        save_folders(unlocked)?;
                        // The folder is the series' from now on, and the meetings of the series that came first and have no
                        // place join it (what the person placed stays where they put it).
                        if let (Some(series), Some(folder)) = (decision.series.as_deref(), next.folder.clone()) {
                            let learned = unlocked.organization.series.entry(series.to_owned()).or_default();
                            if learned.folder.is_none() {
                                learned.folder = Some(folder.clone());
                            }
                            let joining: Vec<(u64, Meta)> = unlocked.index.iter()
                                .filter(|(other, earlier)| **other != meeting && earlier.series.as_deref() == Some(series) && earlier.folder.is_none() && !earlier.placed_by_hand && !earlier.reorganized)
                                .map(|(other, earlier)| (*other, Meta { folder: Some(folder.clone()), ..earlier.clone() }))
                                .collect();
                            for (other, earlier) in joining {
                                save_meta(unlocked, other, earlier)?;
                            }
                        }
                    }
                }
                organized.folder = next.folder.clone();
                next.suggested = None;
                next.organized = Some(organized.clone());
                Outcome { auto: true, organized: Some(organized), suggested: None }
            } else {
                let kind = decision.kind.clone().filter(|kind| meta.kind.as_ref() != Some(kind) && !meta.kind_by_hand);
                let tags = decision.tags.iter().filter(|tag| !meta.tags.contains(tag)).cloned().collect();
                let folder = match decision.placement {
                    Placement::Keep => None,
                    Placement::Existing(folder) => Some(FolderPick { id: Some(folder), ..FolderPick::default() }),
                    Placement::Create { path, kind } => Some(match place::find_path(&unlocked.folders, &path) {
                        Some(id) => FolderPick { id: Some(id), ..FolderPick::default() },
                        None => FolderPick { id: None, path, kind },
                    }),
                };
                let suggested = Suggested { kind, tags, folder };
                next.suggested = Some(suggested.clone()).filter(|suggested| !suggested.is_empty());
                Outcome { auto: false, organized: None, suggested: next.suggested.clone() }
            };
            save_meta(unlocked, meeting, next)?;
            save_organization(unlocked)?;
            Ok(outcome)
        })
    }

    /// What the person does to the registries and to the suggestions of a meeting.
    pub fn organize(&self, op: &Op) -> Result<Reply, Code> {
        self.with(|unlocked| {
            writable(unlocked)?;
            let mut reply = Reply::default();
            match op {
                Op::AddKind { name, language } => {
                    let existing = unlocked.organization.kind_named(name).is_some();
                    let key = unlocked.organization.add_kind(name, *language);
                    if !existing && !kinds::is_proper(name) {
                        reply.translate = Some((key.clone(), name.clone(), *language));
                    }
                    reply.key = Some(key);
                }
                Op::RenameKind { key, name, language } => {
                    if !unlocked.organization.rename_kind(key, name, *language) {
                        return Err(crate::meetings::NOT_FOUND);
                    }
                    if !kinds::is_proper(name) && unlocked.organization.kind(key).is_some_and(|kind| !kind.base) {
                        reply.translate = Some((key.clone(), name.clone(), *language));
                    }
                }
                Op::RemoveKind { key } => {
                    if !unlocked.organization.remove_kind(key) {
                        return Err(crate::meetings::NOT_FOUND);
                    }
                    let affected: Vec<(u64, Meta)> = unlocked.index.iter().filter(|(_, meta)| meta.kind.as_deref() == Some(key.as_str()) || meta.suggested.as_ref().is_some_and(|suggested| suggested.kind.as_deref() == Some(key.as_str()))).map(|(meeting, meta)| (*meeting, meta.clone())).collect();
                    for (meeting, mut meta) in affected {
                        if meta.kind.as_deref() == Some(key.as_str()) {
                            meta.kind = None;
                            meta.kind_by_hand = false;
                        }
                        if let Some(suggested) = meta.suggested.as_mut() {
                            if suggested.kind.as_deref() == Some(key.as_str()) {
                                suggested.kind = None;
                            }
                        }
                        meta.suggested = meta.suggested.filter(|suggested| !suggested.is_empty());
                        save_meta(unlocked, meeting, meta)?;
                    }
                    let mut folders = unlocked.folders.clone();
                    let mut changed = false;
                    for folder in &mut folders {
                        let before = folder.types.len();
                        folder.types.retain(|rule| rule != key);
                        changed |= folder.types.len() != before;
                    }
                    if changed {
                        unlocked.folders = folders;
                        save_folders(unlocked)?;
                    }
                }
                Op::AcceptKind { key } => reply.key = Some(unlocked.organization.accept_kind(key).ok_or(crate::meetings::NOT_FOUND)?),
                Op::DismissKind { key } => unlocked.organization.suggested_kinds.retain(|kind| kind.key != *key),
                Op::RenameTag { from, to } => {
                    unlocked.organization.rename_tag(from, to).ok_or(crate::meetings::NOT_FOUND)?;
                    follow_registry(unlocked)?;
                }
                Op::MergeTags { from, into } => {
                    if !unlocked.organization.merge_tags(from, into) {
                        return Err(crate::meetings::NOT_FOUND);
                    }
                    follow_registry(unlocked)?;
                }
                Op::RemoveTag { name } => {
                    let keys: HashSet<String> = unlocked.organization.tag(name).map(|tag| std::iter::once(&tag.name).chain(&tag.aliases).map(|name| organize::normalize(name)).collect()).ok_or(crate::meetings::NOT_FOUND)?;
                    unlocked.organization.remove_tag(name);
                    let changes: Vec<(u64, Meta)> = unlocked
                        .index
                        .iter()
                        .filter(|(_, meta)| meta.tags.iter().any(|tag| keys.contains(&organize::normalize(tag))))
                        .map(|(meeting, meta)| (*meeting, Meta { tags: meta.tags.iter().filter(|tag| !keys.contains(&organize::normalize(tag))).cloned().collect(), ..meta.clone() }))
                        .collect();
                    for (meeting, meta) in changes {
                        save_meta(unlocked, meeting, meta)?;
                    }
                }
                Op::Accept { id, part } => accept(unlocked, meeting_of(id)?, *part)?,
                Op::Dismiss { id } => {
                    let meeting = meeting_of(id)?;
                    let meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
                    save_meta(unlocked, meeting, Meta { suggested: None, ..meta })?;
                }
                Op::Undo { id } => undo(unlocked, meeting_of(id)?)?,
            }
            save_organization(unlocked)?;
            Ok(reply)
        })
    }

    /// Fills the other language of a type that the person added, when it still has the typed name.
    pub fn fill_kind(&self, key: &str, typed: &str, language: Language, other: &str) -> Result<(), Code> {
        self.with(|unlocked| {
            writable(unlocked)?;
            unlocked.organization.fill_other(key, typed, language, other);
            save_organization(unlocked)
        })
    }

    /// Writes a new arrangement of the library as one step, after checking all of it: the folders, the moves, the types and
    /// tags of the meetings it classified (never over a type the person set or one given since; tags are only added), and the
    /// tags that join. Nothing is written when anything is wrong, and when the disk fails midway the library goes back to how it was.
    /// The state before and after is kept for one `undo_reorganization`. A proposal that the person's own folder changes made stale is refused (`ORGANIZATION_CHANGED`).
    pub fn apply_reorganization(&self, proposal: &Proposal) -> Result<(), Code> {
        self.with(|unlocked| {
            writable(unlocked)?;
            // A library that is already organized writes nothing, and keeps the undo of the last real reorganization.
            if proposal.unchanged() {
                return Ok(());
            }
            Folder::validate_tree(&proposal.folders).map_err(|_| "badRequest")?;
            let tree = settle_folders(proposal, &unlocked.folders)?;
            let folder_ids: HashSet<&str> = tree.iter().map(|folder| folder.id.as_str()).collect();
            let known = |id: &str| meeting_of(id).ok().filter(|meeting| unlocked.index.contains_key(meeting));
            let mut moves: Vec<(u64, Option<String>)> = Vec::new();
            for (id, folder) in &proposal.moves {
                let meeting = known(id).ok_or(crate::meetings::NOT_FOUND)?;
                if folder.as_deref().is_some_and(|folder| !folder_ids.contains(folder)) {
                    return Err("badRequest");
                }
                moves.push((meeting, folder.clone()));
            }
            let mut classified: BTreeMap<u64, &organize::reorganize::Classified> = BTreeMap::new();
            for (id, given) in &proposal.classified {
                let meeting = known(id).ok_or(crate::meetings::NOT_FOUND)?;
                if given.kind.as_deref().is_some_and(|kind| unlocked.organization.kind(kind).is_none()) {
                    return Err("badRequest");
                }
                classified.insert(meeting, given);
            }
            let mut registry = unlocked.organization.clone();
            let mut merged_tags = Vec::new();
            for merge in &proposal.merges {
                if let Some(tag) = registry.tag(&merge.from) {
                    merged_tags.push(tag.clone());
                }
                if !registry.merge_tags(&merge.from, &merge.into) {
                    return Err("badRequest");
                }
            }
            // A folder that goes must hold nobody after the moves.
            let moved: BTreeMap<u64, Option<String>> = moves.iter().cloned().collect();
            let after = |meeting: &u64, meta: &Meta| moved.get(meeting).cloned().unwrap_or_else(|| meta.folder.clone());
            for old in unlocked.folders.iter().filter(|old| !folder_ids.contains(old.id.as_str())) {
                if unlocked.index.iter().any(|(meeting, meta)| after(meeting, meta).as_deref() == Some(old.id.as_str())) {
                    return Err("badRequest");
                }
            }
            // Every change, worked out before the first write.
            let mut undo = Undo { folders: unlocked.folders.clone(), applied_folders: tree.clone(), merged_tags, ..Undo::default() };
            let mut next: BTreeMap<u64, Meta> = BTreeMap::new();
            for (meeting, meta) in &unlocked.index {
                let mut changed = meta.clone();
                if let Some(given) = classified.get(meeting) {
                    if meta.kind.is_none() && !meta.kind_by_hand {
                        changed.kind = given.kind.clone();
                    }
                    for tag in &given.tags {
                        let fresh = registry.tag(tag).is_none();
                        let Some(name) = registry.ensure_tag(tag, Origin::System) else { continue };
                        if fresh {
                            undo.created_tags.push(name.clone());
                        }
                        if !changed.tags.iter().any(|known| organize::normalize(known) == organize::normalize(&name)) {
                            changed.tags.push(name);
                        }
                    }
                    if let Some(title) = given.title.clone().filter(|title| meta.title_auto && *title != meta.title) {
                        changed.suggested_title = Some(title);
                    }
                    // What waited as a suggestion and now stands is no longer a suggestion.
                    if let Some(suggested) = changed.suggested.as_mut() {
                        if suggested.kind.is_some() && suggested.kind == changed.kind {
                            suggested.kind = None;
                        }
                        let tags = changed.tags.clone();
                        suggested.tags.retain(|tag| !tags.iter().any(|known| organize::normalize(known) == organize::normalize(tag)));
                    }
                    changed.suggested = changed.suggested.filter(|suggested| !suggested.is_empty());
                }
                if let Some(folder) = moved.get(meeting) {
                    changed.folder = folder.clone();
                    // The person approved it, but did not place it: a later reorganization may still move it, and a
                    // placement by hand that the instructions for this run moved stays the person's.
                    changed.reorganized = true;
                }
                let mut tags: Vec<String> = Vec::new();
                for tag in &changed.tags {
                    let canonical = registry.canonical(tag);
                    if !tags.iter().any(|known| organize::normalize(known) == organize::normalize(&canonical)) {
                        tags.push(canonical);
                    }
                }
                changed.tags = tags;
                if changed != *meta {
                    undo.meetings.insert(id_of(*meeting), Before::of(meta));
                    undo.applied.insert(id_of(*meeting), Before::of(&changed));
                    next.insert(*meeting, changed);
                }
            }
            for (meeting, meta) in &next {
                if let (Some(series), true) = (meta.series.as_deref(), moved.contains_key(meeting)) {
                    let before = registry.series.get(series).cloned();
                    let learned = registry.series.entry(series.to_owned()).or_default();
                    learned.folder = meta.folder.clone();
                    let after = learned.clone();
                    undo.series.entry(series.to_owned()).and_modify(|known| known.after = after.clone()).or_insert(Learned { before, after });
                }
            }
            let snapshot = (unlocked.folders.clone(), unlocked.organization.clone(), next.keys().map(|meeting| (*meeting, unlocked.index[meeting].clone())).collect::<Vec<_>>());
            registry.undo = Some(undo);
            let result = write_reorganization(unlocked, &tree, next, registry);
            if result.is_err() {
                restore(unlocked, snapshot);
            }
            result
        })
    }

    /// Takes back the last reorganization, and only that: a meeting that changed since stays as it is, a folder made since stays,
    /// and the folders and series that the reorganization removed or changed come back.
    pub fn undo_reorganization(&self) -> Result<(), Code> {
        self.with(|unlocked| {
            writable(unlocked)?;
            let undo = unlocked.organization.undo.clone().ok_or(crate::meetings::NOT_FOUND)?;
            let snapshot = (unlocked.folders.clone(), unlocked.organization.clone(), unlocked.index.iter().map(|(meeting, meta)| (*meeting, meta.clone())).collect::<Vec<_>>());
            let result = revert(unlocked, &undo);
            if result.is_err() {
                restore(unlocked, snapshot);
            }
            result
        })
    }
}

/// The folders that an approved proposal leaves: its own, plus the ones made since it was proposed. It is stale when the person
/// renamed, moved or deleted one that it saw.
fn settle_folders(proposal: &Proposal, current: &[Folder]) -> Result<Vec<Folder>, Code> {
    if proposal.base.iter().any(|seen| !current.contains(seen)) {
        return Err(ORGANIZATION_CHANGED);
    }
    let mut tree = proposal.folders.clone();
    for folder in current {
        if !proposal.base.iter().any(|seen| seen.id == folder.id) && !tree.iter().any(|other| other.id == folder.id) {
            tree.push(folder.clone());
        }
    }
    let ids: HashSet<String> = tree.iter().map(|folder| folder.id.clone()).collect();
    for folder in &mut tree {
        if folder.parent.as_ref().is_some_and(|parent| !ids.contains(parent)) {
            folder.parent = None;
        }
    }
    Folder::validate_tree(&tree).map_err(|_| "badRequest")?;
    Ok(tree)
}

/// What a failed write puts back, in memory and, as far as the disk lets it, in the file.
type Snapshot = (Vec<Folder>, Organization, Vec<(u64, Meta)>);

fn restore(unlocked: &mut Unlocked, (folders, organization, metas): Snapshot) {
    unlocked.folders = folders;
    unlocked.organization = organization;
    // Best effort: a disk that failed may fail again, and then the vault closes (`Vault::with`) and reads the file as it is.
    let _ = save_folders(unlocked);
    for (meeting, meta) in metas {
        if unlocked.index.get(&meeting) != Some(&meta) {
            let _ = save_meta(unlocked, meeting, meta.clone());
            unlocked.index.insert(meeting, meta);
        }
    }
    let _ = save_organization(unlocked);
}

/// The undo record first, so that a crash after any later step can still be taken back; then the folders, the meetings, and
/// the registry.
fn write_reorganization(unlocked: &mut Unlocked, tree: &[Folder], next: BTreeMap<u64, Meta>, registry: Organization) -> Result<(), Code> {
    let mut first = unlocked.organization.clone();
    first.undo = registry.undo.clone();
    unlocked.organization = first;
    save_organization(unlocked)?;
    unlocked.folders = tree.to_vec();
    save_folders(unlocked)?;
    for (meeting, meta) in next {
        save_meta(unlocked, meeting, meta)?;
    }
    unlocked.organization = registry;
    save_organization(unlocked)
}

fn revert(unlocked: &mut Unlocked, undo: &Undo) -> Result<(), Code> {
    let held: HashSet<&str> = unlocked.folders.iter().map(|folder| folder.id.as_str()).collect();
    let applied: HashMap<&str, &Folder> = undo.applied_folders.iter().map(|folder| (folder.id.as_str(), folder)).collect();
    // The folders that the reorganization removed come back; those it changed come back unless the person changed them since.
    let mut tree: Vec<Folder> = Vec::new();
    for folder in &undo.folders {
        match unlocked.folders.iter().find(|now| now.id == folder.id) {
            Some(now) if applied.get(folder.id.as_str()).is_some_and(|left| *left == now) => tree.push(folder.clone()),
            Some(now) => tree.push(now.clone()),
            None if !applied.contains_key(folder.id.as_str()) => tree.push(folder.clone()),
            None => {}
        }
    }
    let mut meetings: Vec<(u64, Meta)> = Vec::new();
    let exists = |id: &str| held.contains(id) || tree.iter().any(|folder| folder.id == id);
    for (id, was) in &undo.meetings {
        let Ok(meeting) = meeting_of(id) else { continue };
        let Some(meta) = unlocked.index.get(&meeting) else { continue };
        // Only a meeting that is still as the reorganization left it goes back.
        if undo.applied.get(id) != Some(&Before::of(meta)) {
            continue;
        }
        let folder = was.folder.clone().filter(|folder| exists(folder));
        meetings.push((meeting, Meta { folder, kind: was.kind.clone(), tags: was.tags.clone(), placed_by_hand: was.placed, reorganized: was.reorganized, ..meta.clone() }));
    }
    // What the reorganization made stays while someone is in it (or in a folder inside it), and what was made after it stays.
    let folder_of = |meeting: &u64, meta: &Meta| meetings.iter().find(|(other, _)| other == meeting).map_or_else(|| meta.folder.clone(), |(_, changed)| changed.folder.clone());
    let mut kept: HashSet<String> = tree.iter().map(|folder| folder.id.clone()).collect();
    let extra: Vec<&Folder> = unlocked.folders.iter().filter(|folder| !kept.contains(&folder.id)).collect();
    loop {
        let more: Vec<&Folder> = extra.iter().copied().filter(|folder| {
            !kept.contains(&folder.id)
                && (!applied.contains_key(folder.id.as_str())
                    || unlocked.index.iter().any(|(meeting, meta)| folder_of(meeting, meta).as_deref() == Some(folder.id.as_str()))
                    || extra.iter().any(|child| kept.contains(&child.id) && child.parent.as_deref() == Some(folder.id.as_str())))
        }).collect();
        if more.is_empty() {
            break;
        }
        for folder in more {
            kept.insert(folder.id.clone());
            tree.push(folder.clone());
        }
    }
    for folder in &mut tree {
        if folder.parent.as_ref().is_some_and(|parent| !kept.contains(parent)) {
            folder.parent = None;
        }
    }
    let alive: HashSet<String> = tree.iter().map(|folder| folder.id.clone()).collect();
    unlocked.folders = tree;
    save_folders(unlocked)?;
    for (meeting, meta) in meetings {
        save_meta(unlocked, meeting, meta)?;
    }
    // The tags that the reorganization made go when no meeting carries them now.
    let unused: Vec<String> = undo
        .created_tags
        .iter()
        .filter(|name| !unlocked.index.values().any(|meta| meta.tags.iter().any(|tag| organize::normalize(tag) == organize::normalize(name))))
        .cloned()
        .collect();
    // The registry: tags that the merges took come back, with the names they left as aliases; a series goes back when nobody
    // changed what the reorganization taught it.
    let organization = &mut unlocked.organization;
    for name in &unused {
        organization.remove_tag(name);
    }
    for gone in &undo.merged_tags {
        if organization.tags.iter().any(|tag| organize::normalize(&tag.name) == organize::normalize(&gone.name)) {
            continue;
        }
        let names: Vec<String> = std::iter::once(gone.name.clone()).chain(gone.aliases.iter().cloned()).map(|name| organize::normalize(&name)).collect();
        for tag in &mut organization.tags {
            tag.aliases.retain(|alias| !names.contains(&organize::normalize(alias)));
        }
        organization.tags.push(gone.clone());
    }
    for (key, learned) in &undo.series {
        if organization.series.get(key) == Some(&learned.after) {
            match &learned.before {
                Some(before) => {
                    let folder = before.folder.clone().filter(|folder| alive.contains(folder));
                    organization.series.insert(key.clone(), Series { folder, ..before.clone() });
                }
                None => {
                    organization.series.remove(key);
                }
            }
        }
    }
    organization.undo = None;
    save_organization(unlocked)
}

/// The person says yes to what a classification proposed. A yes is the person's own choice: it stands against later
/// classifications, and the series learns from it.
fn accept(unlocked: &mut Unlocked, meeting: u64, part: Part) -> Result<(), Code> {
    let meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
    let mut suggested = meta.suggested.clone().ok_or(crate::meetings::NOT_FOUND)?;
    let mut next = meta.clone();
    let all = part == Part::All;
    if all || part == Part::Kind {
        if let Some(kind) = suggested.kind.take().filter(|kind| unlocked.organization.kind(kind).is_some()) {
            next.kind = Some(kind.clone());
            next.kind_by_hand = true;
            if let Some(series) = &next.series {
                unlocked.organization.series.entry(series.clone()).or_default().kind = Some(kind);
            }
        }
    }
    if all || part == Part::Tags {
        for tag in std::mem::take(&mut suggested.tags) {
            let name = unlocked.organization.ensure_tag(&tag, Origin::System).unwrap_or(tag);
            if !next.tags.iter().any(|known| organize::normalize(known) == organize::normalize(&name)) {
                next.tags.push(name);
            }
        }
    }
    if all || part == Part::Folder {
        if let Some(pick) = suggested.folder.take() {
            let target = match pick.id.filter(|id| unlocked.folders.iter().any(|folder| folder.id == *id)) {
                Some(id) => Some(id),
                None if !pick.path.is_empty() => {
                    let (last, _) = make_path(&mut unlocked.folders, &pick.path, pick.kind.as_deref());
                    save_folders(unlocked)?;
                    last
                }
                None => None,
            };
            if let Some(folder) = target {
                next.folder = Some(folder.clone());
                next.placed_by_hand = true;
                if let Some(series) = &next.series {
                    unlocked.organization.series.entry(series.clone()).or_default().folder = Some(folder);
                }
            }
        }
    }
    next.suggested = Some(suggested).filter(|suggested| !suggested.is_empty());
    save_meta(unlocked, meeting, next)
}

/// Takes back what the classification did to a meeting by itself.
fn undo(unlocked: &mut Unlocked, meeting: u64) -> Result<(), Code> {
    let meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
    let organized = meta.organized.clone().ok_or(crate::meetings::NOT_FOUND)?;
    let mut next = meta.clone();
    next.organized = None;
    next.tags.retain(|tag| !organized.tags.contains(tag));
    if !meta.kind_by_hand {
        next.kind = organized.kind_before.clone();
    }
    if meta.folder == organized.folder && organized.folder != organized.folder_before {
        next.folder = organized.folder_before.clone().filter(|folder| unlocked.folders.iter().any(|known| known.id == *folder));
        next.placed_by_hand = true;
    }
    // A folder that the classification made goes with it, when nobody is in it and nothing is below it.
    let removable: Vec<String> = organized
        .created
        .iter()
        .filter(|id| {
            !unlocked.index.iter().any(|(other, other_meta)| *other != meeting && other_meta.folder.as_deref() == Some(id.as_str()))
                && !unlocked.folders.iter().any(|folder| folder.parent.as_deref() == Some(id.as_str()) && !organized.created.contains(&folder.id))
        })
        .cloned()
        .collect();
    if !removable.is_empty() {
        unlocked.folders.retain(|folder| !removable.contains(&folder.id));
        save_folders(unlocked)?;
    }
    save_meta(unlocked, meeting, next)
}
