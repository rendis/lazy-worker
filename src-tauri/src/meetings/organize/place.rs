//! What the app decides for a meeting once a classifier has answered: its series, its type, its tags, the folder it lands in,
//! and the title it proposes. Pure code over the state of the library, so every rule is a test.

use super::{kinds, normalize, one_line, series_key, series_name, short_moment, tags::clean, Organization};
use crate::meetings::{
    export::Language,
    model::Folder,
    vault::Meta,
};

/// What the library looks like to a decision.
pub struct Context<'a> {
    pub meta: &'a Meta,
    pub org: &'a Organization,
    pub folders: &'a [Folder],
    /// Every other meeting of the library, by id.
    pub others: &'a [(String, Meta)],
    pub language: Language,
}

/// What the classifier said, already settled: a type of the list (or none), tags that stand, and a title of the content.
#[derive(Clone, Debug, Default)]
pub struct Verdict {
    pub kind: Option<String>,
    pub tags: Vec<String>,
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    /// The meeting stays where it is.
    Keep,
    Existing(String),
    /// Folders to find or make, from the top, and the type that the last one takes as its rule.
    Create { path: Vec<String>, kind: Option<String> },
}

#[derive(Clone, Debug)]
pub struct Decision {
    pub kind: Option<String>,
    pub series: Option<String>,
    /// The tags of the meeting after it: the person's own, and the ones the classification chose.
    pub tags: Vec<String>,
    pub placement: Placement,
    pub title: Option<String>,
}

/// Whether a meeting of the library is of this series.
fn same_series(meta: &Meta, series: &str) -> bool {
    meta.series.as_deref() == Some(series)
}

/// A folder of the tree by its names from the top, ignoring case and accents.
pub fn find_path(folders: &[Folder], path: &[String]) -> Option<String> {
    let mut parent: Option<&str> = None;
    let mut found = None;
    for name in path {
        let key = normalize(name);
        let folder = folders.iter().find(|folder| folder.parent.as_deref() == parent && normalize(&folder.name) == key)?;
        parent = Some(&folder.id);
        found = Some(folder.id.clone());
    }
    found
}

/// The title that the app proposes while the title is still the recorder's: the call name, refined or dated, or the title of
/// the content when the call name says nothing.
pub fn title(window: Option<&str>, content: Option<&str>, recurring: bool, started_at: u64, language: Language) -> Option<String> {
    let content = content.and_then(|text| one_line(text, 80));
    let window = window.and_then(|text| one_line(text, 80)).filter(|text| !super::is_generic(text));
    let Some(window) = window else { return content };
    if recurring {
        // The date stays whole when the call name is long.
        return Some(format!("{} · {}", one_line(&window, 70)?, short_moment(started_at, language)));
    }
    match content {
        Some(content) if !normalize(&content).contains(&normalize(&window)) => one_line(&format!("{window}: {content}"), 90),
        _ => Some(window),
    }
}

/// The folder for a meeting: what its series learned, a folder whose rule names its type, or a folder that groups something
/// real. Never more than two levels, and never for a meeting that the person placed.
fn place(ctx: &Context, kind: Option<&str>, series: Option<&str>) -> Placement {
    if ctx.meta.placed_by_hand || ctx.meta.reorganized {
        return Placement::Keep;
    }
    let exists = |id: &str| ctx.folders.iter().any(|folder| folder.id == id);
    let current = ctx.meta.folder.as_deref();
    let settle = |id: String| if current == Some(id.as_str()) { Placement::Keep } else { Placement::Existing(id) };
    if let Some(folder) = series.and_then(|key| ctx.org.series.get(key)).and_then(|learned| learned.folder.as_deref()).filter(|id| exists(id)) {
        return settle(folder.to_owned());
    }
    if let Some(kind) = kind {
        if let Some(folder) = ctx.folders.iter().find(|folder| folder.types.iter().any(|rule| rule == kind)) {
            return settle(folder.id.clone());
        }
    }
    let by_kind = kind.filter(|kind| *kind != kinds::OTHER).and_then(|key| ctx.org.kind(key));
    let grouped = by_kind.as_ref().is_some_and(|kind| ctx.others.iter().any(|(_, other)| other.kind.as_deref() == Some(kind.key.as_str())));
    let recurring = series.is_some_and(|key| ctx.others.iter().any(|(_, other)| same_series(other, key)));
    let path: Vec<String> = if let Some(kind) = by_kind.as_ref().filter(|_| grouped || recurring) {
        let mut path = Vec::new();
        if let Some(group) = kind.group.as_deref().and_then(|group| kinds::group_name(group, ctx.language)) {
            path.push(group.to_owned());
        }
        path.push(kind.name(ctx.language).to_owned());
        path
    } else if recurring {
        // The name of the series, not of this call: "Standup 16 dic" and "Standup 17 dic" share the folder "Standup".
        match ctx.meta.window_title.as_deref().and_then(series_name) {
            Some(name) => vec![name],
            None => return Placement::Keep,
        }
    } else {
        return Placement::Keep;
    };
    match find_path(ctx.folders, &path) {
        Some(id) => settle(id),
        None => Placement::Create { path, kind: by_kind.map(|kind| kind.key) },
    }
}

/// Decides for one meeting. `verdict` is what the classifier said; the rest is the state of the library.
pub fn decide(ctx: &Context, verdict: &Verdict) -> Decision {
    let meta = ctx.meta;
    let series = meta.window_title.as_deref().and_then(series_key).or_else(|| meta.series.clone());
    let listed = |key: &str| ctx.org.kind(key).is_some();
    let inherited = series.as_deref().and_then(|key| ctx.org.series.get(key)).and_then(|learned| learned.kind.clone()).filter(|key| listed(key));
    let kind = if meta.kind_by_hand {
        meta.kind.clone()
    } else {
        inherited.or_else(|| verdict.kind.clone().filter(|key| listed(key)))
    };
    let earlier: Vec<&str> = meta.organized.iter().flat_map(|organized| organized.tags.iter().map(String::as_str)).collect();
    let mut tags: Vec<String> = meta.tags.iter().filter(|tag| !earlier.contains(&tag.as_str())).cloned().collect();
    for tag in verdict.tags.iter().filter_map(|tag| clean(tag)) {
        if !tags.iter().any(|known| normalize(known) == normalize(&tag)) {
            tags.push(tag);
        }
    }
    let placement = place(ctx, kind.as_deref(), series.as_deref());
    let recurring = series.as_deref().is_some_and(|key| ctx.others.iter().any(|(_, other)| same_series(other, key)) || ctx.org.series.get(key).is_some_and(|learned| learned.kind.is_some()));
    // A daily or a retrospective comes back even when this is the first one that was recorded.
    let recurring = recurring || kind.as_deref().and_then(|key| ctx.org.kind(key)).is_some_and(|kind| kind.group.as_deref() == Some(kinds::RITUALS));
    let title = meta.title_auto.then(|| title(meta.window_title.as_deref(), verdict.title.as_deref(), recurring, meta.started_at, ctx.language)).flatten();
    Decision { kind, series, tags, placement, title }
}
