//! Which frames of a meeting window become pictures: shared content, and nothing else.
//!
//! The rule is a pure function of what the platform saw (`Look`): numbers and words, no pixels. It keeps a frame only
//! when it holds shared content that changed. It drops a frame, and never keeps part of it, when it holds:
//! - a face in the shared area, a gallery or a speaker view of participants (tiles), or a camera tile;
//! - the meeting app itself (a share of the call, or the banner that says the person at this device shares);
//! - nothing that reads as shared content (no text: a black or waiting screen, an avatar, a video of people);
//! - no change since the last picture.
//! A frame in doubt is dropped. A strip of participants around the shared content (faces along one edge) is left
//! out: the picture is cut to the shared area (`Keep`). The program's own controls at the top and the bottom are left
//! out too.

use crate::platform::meeting_screen::{Layout, Look, Rect};

/// How much of the shared area must have changed (the share of a coarse grid of the area that moved), as in the proof
/// of concept p5: a ticking clock stays below it, a new slide is far above it.
pub const MIN_CHANGE: f32 = 0.015;
/// The least part of the window the shared area must cover. A smaller one is a thumbnail or a toolbar.
const MIN_WIDTH: f32 = 0.45;
const MIN_HEIGHT: f32 = 0.35;
/// The widest strip of participants that can be left out. A wider one is a gallery or a speaker view.
const MAX_STRIP: f32 = 0.38;
/// Room kept around the faces of a strip, as a fraction of the window, for the tile that holds each face.
const STRIP_PAD: f32 = 0.03;
/// The text that tells shared content from a screen with nothing on it: this many words, or this share of the area.
const MIN_WORDS: usize = 8;
const MIN_TEXT_AREA: f32 = 0.012;
/// Tiles of about one size, this many, make a gallery.
const GALLERY_TILES: usize = 3;
/// Two tiles are of one size when their areas differ by less than this share.
const TILE_SIZE_SLACK: f32 = 0.30;

/// Why a frame was dropped. The reason is for tests and counters, never shown, and never holds content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    Unchanged,
    Faces,
    Gallery,
    MeetingApp,
    Doubtful,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Decision {
    /// Keep the picture cut to this area of the window.
    Keep(Rect),
    Drop(Dropped),
}

/// Where the program's own controls sit: the fractions of the window at the top and the bottom that are not content.
fn chrome(layout: Layout) -> (f32, f32) {
    match layout {
        Layout::Zoom => (0.06, 0.10),
        // A browser window also has its tab strip and address bar above the page.
        Layout::Meet => (0.12, 0.12),
        // Teams (the app, or a tab): its toolbar is at the top, and in a browser the tab strip is above it. Strict, so a
        // little of the stage is lost rather than any of the controls kept.
        Layout::Teams => (0.18, 0.10),
        Layout::Other => (0.08, 0.10),
    }
}

pub fn decide(look: &Look) -> Decision {
    if look.change < MIN_CHANGE {
        return Decision::Drop(Dropped::Unchanged);
    }
    // The app's banner for the person who shares is a sure sign that this window shows the call, wherever it is.
    if look.texts.iter().any(|line| says_sharing(&line.text)) {
        return Decision::Drop(Dropped::MeetingApp);
    }
    if look.layout == Layout::Teams && teams_side_pane(look) {
        return Decision::Drop(Dropped::MeetingApp);
    }
    let (top, bottom) = chrome(look.layout);
    let Some(area) = shared_area(look, Rect::new(0.0, top, 1.0, 1.0 - top - bottom)) else { return Decision::Drop(Dropped::Faces) };
    if area.w < MIN_WIDTH || area.h < MIN_HEIGHT {
        return Decision::Drop(Dropped::Doubtful);
    }
    let inside = |rect: &Rect| {
        let (x, y) = rect.center();
        area.contains(x, y)
    };
    if look.faces.iter().any(inside) {
        return Decision::Drop(Dropped::Faces);
    }
    if is_gallery(look.tiles.iter().filter(|tile| inside(tile))) {
        return Decision::Drop(Dropped::Gallery);
    }
    let texts: Vec<&str> = look.texts.iter().filter(|line| inside(&line.rect)).map(|line| line.text.as_str()).collect();
    if meeting_controls(&texts) >= 2 {
        return Decision::Drop(Dropped::MeetingApp);
    }
    let words = texts.iter().flat_map(|text| text.split_whitespace()).filter(|word| word.chars().filter(|c| c.is_alphabetic()).count() >= 2).count();
    let text_area: f32 = look.texts.iter().filter(|line| inside(&line.rect)).map(|line| line.rect.area()).sum();
    if words < MIN_WORDS && text_area / area.area() < MIN_TEXT_AREA {
        return Decision::Drop(Dropped::Doubtful);
    }
    Decision::Keep(area)
}

/// The shared area: `window` (the window without the program's controls) minus a strip of participants along one edge.
/// `None` when the faces do not form a strip.
fn shared_area(look: &Look, window: Rect) -> Option<Rect> {
    let faces: Vec<&Rect> = look.faces.iter().filter(|face| {
        let (x, y) = face.center();
        window.contains(x, y) || y < window.y
    }).collect();
    if faces.is_empty() {
        return Some(window);
    }
    let (left, top) = faces.iter().fold((1.0f32, 1.0f32), |(l, t), face| (l.min(face.x), t.min(face.y)));
    let (right, bottom) = faces.iter().fold((0.0f32, 0.0f32), |(r, b), face| (r.max(face.right()), b.max(face.bottom())));
    // Each candidate is the shared area when the faces are a strip on that edge, with the room of their tiles.
    let candidates = [
        // The strip is on the right, the left, the top, or the bottom.
        (left >= 0.5, Rect::new(window.x, window.y, (left - STRIP_PAD).max(0.0) - window.x, window.h)),
        (right <= 0.5, Rect::new((right + STRIP_PAD).min(1.0), window.y, window.right() - (right + STRIP_PAD).min(1.0), window.h)),
        (bottom <= window.y + 0.35, Rect::new(window.x, (bottom + STRIP_PAD).min(1.0), window.w, window.bottom() - (bottom + STRIP_PAD).min(1.0))),
        (top >= window.bottom() - 0.35, Rect::new(window.x, window.y, window.w, (top - STRIP_PAD).max(0.0) - window.y)),
    ];
    candidates
        .into_iter()
        .filter(|(edge, area)| *edge && area.w > 0.0 && area.h > 0.0 && area.area() >= window.area() * (1.0 - MAX_STRIP))
        .map(|(_, area)| area)
        .max_by(|a, b| a.area().total_cmp(&b.area()))
}

/// Tiles of about one size, enough of them to be a grid of participants.
fn is_gallery<'a>(tiles: impl Iterator<Item = &'a Rect>) -> bool {
    let areas: Vec<f32> = tiles.map(Rect::area).collect();
    areas.iter().any(|&one| areas.iter().filter(|&&other| (other - one).abs() <= one * TILE_SIZE_SLACK).count() >= GALLERY_TILES)
}

fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            other => other.to_ascii_lowercase(),
        })
        .map(|c| if c == '’' { '\'' } else { c })
        .collect()
}

/// The words that the program prints when the person at this device is the one who shares, in English and Spanish.
const SHARING: &[&str] = &[
    "you are screen sharing", "you are sharing", "you're sharing", "you are presenting", "you're presenting", "stop sharing", "stop share", "stop presenting",
    "estas compartiendo", "estas presentando", "dejar de compartir", "dejar de presentar", "detener uso compartido", "detener presentacion",
];

/// The words of a meeting program's own controls. Slides can use one of them. Two together are the program.
const CONTROLS: &[&str] = &[
    "mute", "unmute", "start video", "stop video", "participants", "reactions", "raise hand", "leave", "end meeting", "share screen", "breakout rooms", "chat",
    "silenciar", "activar sonido", "iniciar video", "detener video", "participantes", "reacciones", "levantar la mano", "salir", "finalizar", "compartir pantalla", "salas", "chat",
];

/// What the chat and the roster of Teams print. The window of Teams holds them beside the stage, so a frame with
/// their words on the right is not the stage: it is dropped whole. The first four are the chat alone.
const TEAMS_PANE: &[&str] = &[
    "type a message", "escribe un mensaje", "meeting chat", "chat de la reunion", "in this meeting", "en esta reunion", "invited", "invitados", "waiting in lobby", "en la sala de espera",
    "organizer", "organizador", "attendee", "asistente", "presenter", "presentador", "search people", "buscar personas", "people", "personas", "send a message", "enviar un mensaje",
];

/// Whether the right of the window looks like the chat or the roster of Teams. Drop when in doubt.
fn teams_side_pane(look: &Look) -> bool {
    let right: Vec<String> = look.texts.iter().filter(|line| line.rect.center().0 >= 0.66).map(|line| fold(&line.text)).collect();
    let named = TEAMS_PANE.iter().filter(|phrase| right.iter().any(|line| line.contains(*phrase))).count();
    named >= 2 || right.iter().any(|line| TEAMS_PANE[..4].iter().any(|phrase| line.contains(phrase)))
}

fn says_sharing(text: &str) -> bool {
    let text = fold(text);
    SHARING.iter().any(|phrase| text.contains(phrase))
}

/// How many different controls of the program the lines name. A control is a whole line or a line made of it (a
/// toolbar button is one or two words), so a sentence that has the word inside does not count.
fn meeting_controls(texts: &[&str]) -> usize {
    let mut found: Vec<&str> = Vec::new();
    for text in texts {
        let text = fold(text);
        let text = text.trim_matches(|c: char| !c.is_alphanumeric());
        if text.split_whitespace().count() > 3 {
            continue;
        }
        if let Some(control) = CONTROLS.iter().find(|control| text == **control || text.starts_with(&format!("{control} ")) || text.ends_with(&format!(" {control}"))) {
            if !found.contains(control) {
                found.push(control);
            }
        }
    }
    found.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::meeting_screen::Text;

    fn text(words: &str, x: f32, y: f32) -> Text {
        Text { text: words.to_owned(), rect: Rect::new(x, y, 0.02 * words.len() as f32 / 4.0, 0.03) }
    }

    /// A slide: a title and a few bullet lines, in the middle of the window.
    fn slide() -> Vec<Text> {
        vec![
            text("Plan del primer trimestre", 0.1, 0.25),
            text("Lanzamiento el 15 de enero", 0.1, 0.35),
            text("Precios y licencias por revisar", 0.1, 0.45),
            text("Equipo de soporte y guion nuevo", 0.1, 0.55),
        ]
    }

    fn look(texts: Vec<Text>) -> Look {
        Look { frame: 1, layout: Layout::Zoom, width: 1280, height: 720, change: 0.5, faces: Vec::new(), tiles: Vec::new(), texts, highlight: None }
    }

    #[test]
    fn a_slide_that_changed_is_kept_cut_to_the_area_without_the_programs_controls() {
        let Decision::Keep(area) = decide(&look(slide())) else { panic!("kept") };
        assert!(area.y >= 0.06 && area.bottom() <= 0.90 + 1e-4, "the controls at the top and the bottom are left out: {area:?}");
        assert!(area.w > 0.99);
    }

    #[test]
    fn a_frame_that_did_not_change_is_dropped() {
        let mut still = look(slide());
        still.change = 0.004;
        assert_eq!(decide(&still), Decision::Drop(Dropped::Unchanged));
        still.change = MIN_CHANGE;
        assert!(matches!(decide(&still), Decision::Keep(_)));
    }

    #[test]
    fn a_face_in_the_shared_area_drops_the_frame() {
        let mut frame = look(slide());
        frame.faces = vec![Rect::new(0.40, 0.30, 0.15, 0.25)];
        assert_eq!(decide(&frame), Decision::Drop(Dropped::Faces));
    }

    #[test]
    fn a_strip_of_participants_on_one_edge_is_left_out_of_the_picture() {
        for (faces, check) in [
            (vec![Rect::new(0.84, 0.15, 0.06, 0.10), Rect::new(0.84, 0.35, 0.06, 0.10), Rect::new(0.84, 0.55, 0.06, 0.10)], "right"),
            (vec![Rect::new(0.05, 0.08, 0.05, 0.08), Rect::new(0.25, 0.08, 0.05, 0.08), Rect::new(0.45, 0.08, 0.05, 0.08)], "top"),
        ] {
            let mut frame = look(slide());
            // The slide's lines sit away from the strip.
            frame.texts = vec![
                text("Plan del primer trimestre", 0.1, 0.40),
                text("Lanzamiento el 15 de enero", 0.1, 0.50),
                text("Precios y licencias por revisar", 0.1, 0.60),
                text("Equipo de soporte y guion nuevo", 0.1, 0.70),
            ];
            frame.faces = faces.clone();
            let Decision::Keep(area) = decide(&frame) else { panic!("kept with a strip on the {check}") };
            for face in &faces {
                assert!(face.intersection(&area).is_none(), "the {check} strip is outside {area:?}");
            }
        }
    }

    #[test]
    fn faces_spread_over_the_window_are_a_gallery_or_a_speaker_view_and_never_kept() {
        let mut frame = look(slide());
        frame.faces = vec![Rect::new(0.1, 0.2, 0.1, 0.15), Rect::new(0.5, 0.2, 0.1, 0.15), Rect::new(0.1, 0.6, 0.1, 0.15), Rect::new(0.5, 0.6, 0.1, 0.15)];
        assert_eq!(decide(&frame), Decision::Drop(Dropped::Faces));
    }

    #[test]
    fn camera_tiles_without_faces_are_a_gallery() {
        // Cameras off: initials and names in tiles of one size.
        let mut frame = look(vec![text("LM", 0.15, 0.3), text("CV", 0.5, 0.3), text("PR", 0.15, 0.65), text("Laura Méndez", 0.1, 0.45)]);
        frame.tiles = vec![Rect::new(0.05, 0.1, 0.4, 0.38), Rect::new(0.5, 0.1, 0.4, 0.38), Rect::new(0.05, 0.52, 0.4, 0.38), Rect::new(0.5, 0.52, 0.4, 0.38)];
        assert_eq!(decide(&frame), Decision::Drop(Dropped::Gallery));
        // The same names with no tile are not content either: too little text.
        frame.tiles.clear();
        assert_eq!(decide(&frame), Decision::Drop(Dropped::Doubtful));
    }

    #[test]
    fn a_share_of_the_meeting_app_itself_is_dropped() {
        // Someone shares a window that shows the call: its own controls are in the shared area.
        let mut frame = look(slide());
        frame.texts.extend([text("Mute", 0.2, 0.5), text("Participants", 0.4, 0.5), text("Chat", 0.5, 0.5)]);
        assert_eq!(decide(&frame), Decision::Drop(Dropped::MeetingApp));
        // The person at this device shares: the program says so, in either language and anywhere in the window.
        for banner in ["You are screen sharing", "Estás compartiendo tu pantalla", "Dejar de compartir"] {
            let mut own = look(slide());
            own.texts.push(text(banner, 0.4, 0.02));
            assert_eq!(decide(&own), Decision::Drop(Dropped::MeetingApp), "{banner}");
        }
    }

    #[test]
    fn a_slide_that_names_one_control_in_a_sentence_is_still_a_slide() {
        let mut frame = look(slide());
        frame.texts.push(text("Chat", 0.5, 0.65));
        frame.texts.push(text("How to leave feedback in the chat", 0.1, 0.75));
        assert!(matches!(decide(&frame), Decision::Keep(_)));
    }

    #[test]
    fn a_frame_with_no_content_or_a_sliver_of_it_is_in_doubt_and_dropped() {
        assert_eq!(decide(&look(Vec::new())), Decision::Drop(Dropped::Doubtful));
        assert_eq!(decide(&look(vec![text("Waiting for the host", 0.4, 0.5)])), Decision::Drop(Dropped::Doubtful));
        // A strip so wide that little is left.
        let mut frame = look(slide());
        frame.faces = vec![Rect::new(0.55, 0.2, 0.08, 0.15), Rect::new(0.75, 0.2, 0.08, 0.15)];
        assert_eq!(decide(&frame), Decision::Drop(Dropped::Faces));
    }

    fn teams(texts: Vec<Text>) -> Look {
        Look { layout: Layout::Teams, ..look(texts) }
    }

    #[test]
    fn a_teams_stage_is_cut_inside_its_toolbar_and_tab_strip() {
        let Decision::Keep(area) = decide(&teams(slide())) else { panic!("kept") };
        assert!(area.y >= 0.18 && area.bottom() <= 0.90 + 1e-4, "{area:?}");
    }

    #[test]
    fn a_teams_frame_with_its_chat_or_roster_is_dropped_whole() {
        let mut chat = teams(slide());
        chat.texts.extend([text("Meeting chat", 0.75, 0.25), text("Type a message", 0.74, 0.85)]);
        assert_eq!(decide(&chat), Decision::Drop(Dropped::MeetingApp));
        let mut roster = teams(slide());
        roster.texts.extend([text("En esta reunión", 0.75, 0.2), text("Laura Méndez Organizador", 0.75, 0.3)]);
        assert_eq!(decide(&roster), Decision::Drop(Dropped::MeetingApp));
        // One roster word on the left is the slide's own text.
        let mut slide_with_word = teams(slide());
        slide_with_word.texts.push(text("People first", 0.1, 0.65));
        assert!(matches!(decide(&slide_with_word), Decision::Keep(_)));
    }

    #[test]
    fn a_teams_frame_with_a_face_or_a_tile_grid_is_dropped() {
        let mut face = teams(slide());
        face.faces = vec![Rect::new(0.40, 0.30, 0.15, 0.25)];
        assert_eq!(decide(&face), Decision::Drop(Dropped::Faces));
        let mut grid = teams(vec![text("LM", 0.15, 0.3), text("CV", 0.5, 0.3), text("PR", 0.15, 0.65), text("Laura Méndez", 0.1, 0.45)]);
        grid.tiles = vec![Rect::new(0.05, 0.2, 0.4, 0.3), Rect::new(0.5, 0.2, 0.4, 0.3), Rect::new(0.05, 0.55, 0.4, 0.3), Rect::new(0.5, 0.55, 0.4, 0.3)];
        assert!(matches!(decide(&grid), Decision::Drop(_)));
    }

    #[test]
    fn a_browser_window_leaves_out_its_tab_strip() {
        let mut frame = look(slide());
        frame.layout = Layout::Meet;
        frame.texts.iter_mut().for_each(|line| line.rect.y += 0.05);
        let Decision::Keep(area) = decide(&frame) else { panic!("kept") };
        assert!(area.y >= 0.12);
    }
}
