//! The name that a meeting window shows on the tile of the person who speaks (proof of concept p8).
//!
//! Zoom marks the tile of the speaker with a thin green border, Meet with a blue one and a sound wave, and Teams
//! with an indigo ring. The platform finds that border (`Look::highlight`) and reads the text of the window. The name
//! is the label that sits on that tile. A window with no
//! mark, a mark with no label, or a label that does not look like a name gives nothing: no name is better than a
//! wrong one. The text only ever becomes a proposal that the person confirms.

use crate::platform::meeting_screen::{Layout, Look, Rect};

/// The longest name kept. Longer text is a sentence, not a name.
const MAX_NAME_CHARS: usize = 60;
const MAX_NAME_WORDS: usize = 6;
/// A label sits in the lower part of its tile.
const LABEL_FROM: f32 = 0.55;

/// Words that name the person at this device, or a part of the program, and never a person to propose.
const NOT_NAMES: &[&str] = &[
    "you", "tu", "tú", "yo", "me", "mute", "muted", "unmute", "silenciado", "host", "anfitrion", "anfitrión", "co-host", "participants", "participantes", "chat", "recording",
    "grabando", "pinned", "fijado", "presenting", "presentando", "more", "mas", "más",
];

/// Takes a label as the program prints it down to the name: the part before a role (`Laura Méndez - Product`), the
/// parenthesis of the host or of the person at this device, and the marks of the program.
pub fn clean_name(label: &str) -> Option<String> {
    let mut name = label.trim().to_owned();
    for separator in [" - ", " – ", " | ", " · ", " • "] {
        if let Some((before, _)) = name.split_once(separator) {
            name = before.to_owned();
        }
    }
    // A label with a parenthesis names the person in front of it: "(Host)", "(me)", "(Tú)".
    let (before, rest) = match name.split_once('(') {
        Some((before, rest)) => (before.trim().to_owned(), Some(rest.to_lowercase())),
        None => (name.clone(), None),
    };
    if rest.is_some_and(|rest| ["you)", "me)", "tú)", "tu)", "yo)"].iter().any(|own| rest.contains(own))) {
        return None;
    }
    let name: String = before.chars().filter(|c| !c.is_control()).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = name.split_whitespace().count();
    let letters = name.chars().filter(|c| c.is_alphabetic()).count();
    let lower = name.to_lowercase();
    let only_marks = name.chars().all(|c| !c.is_alphabetic());
    (!only_marks && letters >= 2 && words <= MAX_NAME_WORDS && name.chars().count() <= MAX_NAME_CHARS && !NOT_NAMES.contains(&lower.as_str()) && !name.chars().any(|c| c.is_ascii_digit() && words > 2))
        .then_some(name)
}

/// The name of the person whom the window marks as the one who speaks, if it shows one.
pub fn highlighted_name(look: &Look) -> Option<String> {
    if !matches!(look.layout, Layout::Zoom | Layout::Meet | Layout::Teams) {
        return None;
    }
    let tile = look.highlight?;
    // A mark that covers most of the window is not a tile: the program is in a layout with no tiles.
    if tile.area() > 0.6 {
        return None;
    }
    let lower = Rect::new(tile.x, tile.y + tile.h * LABEL_FROM, tile.w, tile.h * (1.0 - LABEL_FROM) + 0.01);
    let mut found: Vec<(f32, f32, String)> = look
        .texts
        .iter()
        .filter(|line| {
            let (x, y) = line.rect.center();
            lower.contains(x, y) && tile.contains(x, y.min(tile.bottom()))
        })
        .filter_map(|line| clean_name_keeping_cut(&line.text).map(|name| (line.rect.y, line.rect.x, name)))
        .collect();
    // The label nearest to the bottom, then the one at the left: a tile has its name at the bottom left.
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.total_cmp(&b.1)));
    found.into_iter().next().map(|(_, _, name)| name)
}

/// A name that the tile cut ("Laura Mén...") stays as it was read: the vote groups it with the full name later.
fn clean_name_keeping_cut(label: &str) -> Option<String> {
    let name = clean_name(label.trim_end_matches(['.', '…']))?;
    Some(if label.trim_end().ends_with("...") || label.trim_end().ends_with('…') { format!("{name}...") } else { name })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::meeting_screen::Text;

    fn text(words: &str, x: f32, y: f32) -> Text {
        Text { text: words.to_owned(), rect: Rect::new(x, y, 0.1, 0.03) }
    }

    fn zoom(highlight: Option<Rect>, texts: Vec<Text>) -> Look {
        Look { frame: 0, layout: Layout::Zoom, width: 1280, height: 720, change: 1.0, faces: Vec::new(), tiles: Vec::new(), texts, highlight }
    }

    #[test]
    fn the_label_on_the_marked_tile_is_the_name() {
        let tile = Rect::new(0.34, 0.05, 0.32, 0.30);
        let look = zoom(Some(tile), vec![text("Carlos Vega", 0.05, 0.30), text("Laura Méndez - Product", 0.36, 0.31), text("Pedro Ruiz", 0.70, 0.31)]);
        assert_eq!(highlighted_name(&look).as_deref(), Some("Laura Méndez"));
    }

    #[test]
    fn a_label_that_the_tile_cut_stays_cut_and_text_above_the_label_is_not_the_name() {
        let tile = Rect::new(0.34, 0.05, 0.32, 0.30);
        let look = zoom(Some(tile), vec![text("Laura Mén...", 0.36, 0.31), text("Quarterly planning", 0.40, 0.10)]);
        assert_eq!(highlighted_name(&look).as_deref(), Some("Laura Mén..."));
    }

    #[test]
    fn nothing_is_proposed_without_a_mark_a_label_or_a_supported_program() {
        let tile = Rect::new(0.34, 0.05, 0.32, 0.30);
        assert_eq!(highlighted_name(&zoom(None, vec![text("Laura Méndez", 0.36, 0.31)])), None);
        assert_eq!(highlighted_name(&zoom(Some(tile), vec![text("Pedro Ruiz", 0.70, 0.31)])), None, "the label is on another tile");
        assert_eq!(highlighted_name(&zoom(Some(Rect::new(0.0, 0.0, 1.0, 1.0)), vec![text("Laura Méndez", 0.36, 0.31)])), None, "no tile");
        let mut other = zoom(Some(tile), vec![text("Laura Méndez", 0.36, 0.31)]);
        other.layout = Layout::Other;
        assert_eq!(highlighted_name(&other), None);
    }

    #[test]
    fn teams_names_the_label_on_the_ringed_tile() {
        let tile = Rect::new(0.34, 0.05, 0.32, 0.30);
        let mut look = zoom(Some(tile), vec![text("Carlos Vega", 0.05, 0.30), text("Laura Méndez (Guest)", 0.36, 0.31)]);
        look.layout = Layout::Teams;
        assert_eq!(highlighted_name(&look).as_deref(), Some("Laura Méndez"));
    }

    #[test]
    fn the_person_at_this_device_and_the_programs_words_are_not_names() {
        for label in ["Laura Méndez (me)", "Carlos (Tú)", "You", "Muted", "Host", "12:45", "…", "Participants"] {
            assert_eq!(clean_name(label), None, "{label}");
        }
        assert_eq!(clean_name("Laura Méndez (Host)").as_deref(), Some("Laura Méndez"));
        assert_eq!(clean_name("  Pedro   Ruiz | Soporte ").as_deref(), Some("Pedro Ruiz"));
        assert_eq!(clean_name(&"a ".repeat(40)), None, "a sentence is not a name");
    }
}
