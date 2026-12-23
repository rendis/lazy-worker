//! Which call a window shows, from the words of its top: the desktop gives a program the picture of a window and not its
//! title, so the address and the tabs of a browser are read. What is not clearly a call is none.

use crate::platform::meeting_screen::Layout;

/// The first word of the title of Teams (`Chat | Ana | Microsoft Teams`) when it shows its chats, teams or calendar. A
/// call has the name of the meeting there.
const TEAMS_SECTIONS: &[&str] = &[
    "chat", "activity", "actividad", "calendar", "calendario", "teams", "equipos", "calls", "llamadas", "files", "archivos", "apps", "aplicaciones", "onedrive", "viva engage",
    "viva insights", "communities", "comunidades", "notifications", "notificaciones", "settings", "configuracion", "ajustes", "search", "buscar", "welcome", "bienvenido", "bienvenida",
    "sign in", "iniciar sesion", "assignments", "tareas", "approvals", "aprobaciones", "workflows", "loading", "cargando",
];
const TEAMS_ADDRESSES: &[&str] = &["teams.microsoft.com", "teams.live.com", "teams.cloud.microsoft"];

/// What a window has to show for its pictures to count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expected {
    /// The page of a call in a browser.
    Page,
    /// Teams outside a browser: its one window also has its chats.
    Teams,
    /// A program whose window says nothing to read. The person chose it.
    Any(Layout),
}

fn plain(text: &str) -> String {
    let same = |c: char| match c {
        'á' => 'a',
        'é' => 'e',
        'í' => 'i',
        'ó' => 'o',
        'ú' => 'u',
        '–' | '—' => '-',
        other => other,
    };
    text.to_lowercase().chars().map(same).collect()
}

/// A call that a window shows, and the room in the address of its page, as the reader gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub layout: Layout,
    pub room: Option<String>,
}

pub fn call(expected: Expected, lines: &[String]) -> Option<Shown> {
    let lines: Vec<String> = lines.iter().map(|line| plain(line)).collect();
    // The reader may put a space into an address.
    let packed: String = lines.concat().chars().filter(|c| !c.is_whitespace()).collect();
    let teams = || {
        let named = lines.iter().any(|line| line.find("microsoft teams").is_some_and(|at| line[..at].chars().filter(|c| c.is_alphanumeric()).count() > 1));
        (!lines.iter().any(|line| teams_section(line))).then_some(named)
    };
    let room = if expected == Expected::Page { meet_room(&packed) } else { None };
    let layout = match expected {
        Expected::Any(layout) => Some(layout),
        Expected::Teams => (teams() == Some(true)).then_some(Layout::Teams),
        Expected::Page if room.is_some() => Some(Layout::Meet),
        Expected::Page if packed.contains("zoom.us/wc/") => Some(Layout::Zoom),
        Expected::Page => (teams().is_some() && TEAMS_ADDRESSES.iter().any(|address| packed.contains(address))).then_some(Layout::Teams),
    };
    layout.map(|layout| Shown { layout, room })
}

/// Whether two readings are of one room. The reader misses a letter or two, and two rooms share almost none.
pub fn same_room(one: &str, other: &str) -> bool {
    changes(&one.chars().collect::<Vec<_>>(), other) <= 3
}

/// `meet.google.com/abc-defg-hij`, and not the pages around a call. The reader takes a small letter or a point for
/// another one now and then (`meet.googlercom/abc-defig-hij`), so nearly the same is enough.
fn meet_room(address: &str) -> Option<String> {
    const HOST: &str = "meet.google.com/";
    let address: Vec<char> = address.chars().collect();
    let letters = |chars: &[char]| chars.iter().take_while(|c| c.is_alphanumeric()).count();
    (0..address.len()).find_map(|at| {
        (HOST.len() - 1..=HOST.len() + 1).find_map(|long| {
            let (Some(host), Some(rest)) = (address.get(at..at + long), address.get(at + long..)) else { return None };
            let first = letters(rest);
            let second = rest.get(first + 1..).map_or(0, letters);
            let third = rest.get(first + second + 2..).map_or(0, letters);
            let dashes = [first, first + second + 1].iter().all(|at| rest.get(*at) == Some(&'-'));
            let room = dashes && (3..=4).contains(&first) && (3..=5).contains(&second) && third >= 3 && changes(host, HOST) <= 2;
            // What follows the address may stick to it.
            room.then(|| rest[..first + second + 5].iter().collect())
        })
    })
}

/// How many letters change, come or go between two texts.
fn changes(one: &[char], other: &str) -> usize {
    let other: Vec<char> = other.chars().collect();
    let mut row: Vec<usize> = (0..=other.len()).collect();
    for (i, a) in one.iter().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, b) in other.iter().enumerate() {
            let least = (corner + usize::from(a != b)).min(row[j + 1] + 1).min(row[j] + 1);
            corner = std::mem::replace(&mut row[j + 1], least);
        }
    }
    row[other.len()]
}

/// A tab of Teams that shows one of its sections. The reader may take the bar for another letter, and a tab is cut.
fn teams_section(line: &str) -> bool {
    TEAMS_SECTIONS.iter().any(|section| {
        line.match_indices(section).any(|(at, _)| {
            let before = line[..at].chars().next_back();
            let mut after = line[at + section.len()..].trim_start().chars();
            before.is_none_or(|c| !c.is_alphanumeric()) && after.next().is_some_and(|c| "|!/1il".contains(c)) && after.next().is_none_or(char::is_whitespace)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(lines: &[&str]) -> Option<Layout> {
        shown(lines).map(|shown| shown.layout)
    }

    fn shown(lines: &[&str]) -> Option<Shown> {
        call(Expected::Page, &lines.iter().map(|line| (*line).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn the_room_of_a_call_survives_a_letter_that_was_misread_and_tells_it_from_another() {
        let room = |address: &str| shown(&[address]).and_then(|shown| shown.room);
        let first = room("meet.google.com/abc-defg-hij?authuser=0").unwrap();
        assert_eq!(first, "abc-defg-hij");
        let again = room("» € Y meet.googlercom/abc-defig-hijzsound Y oven").unwrap();
        assert_eq!(again, "abc-defig-hij", "as the reader gave it");
        assert!(same_room(&first, &again));
        assert!(!same_room(&first, &room("meet.google.com/xkw-tpuz-nrb").unwrap()));
        assert_eq!(shown(&["Weekly sync | Microsoft Teams", "teams.microsoft.com/v2/"]).unwrap().room, None);
    }

    #[test]
    fn the_address_of_a_call_says_which_one_it_is() {
        assert_eq!(page(&["Meet – abc-defg-hij  x", "< > C  meet.google.com/abc-defg-hij"]), Some(Layout::Meet));
        assert_eq!(page(&["meet. google.com/abc-defg-hij?authuser=0"]), Some(Layout::Meet));
        assert_eq!(page(&["» € Y meet.googlercom/abc-defig-hijzsound Y oven"]), Some(Layout::Meet), "as the reader gave it");
        assert_eq!(page(&["meet:google:com/abc-defg-hij?sound"]), Some(Layout::Meet));
        assert_eq!(page(&["Weekly sync | Microsoft Teams", "teams.microsoft.com/v2/"]), Some(Layout::Teams));
        assert_eq!(page(&["app.zoom.us/wc/123456789/start"]), Some(Layout::Zoom));
    }

    #[test]
    fn a_page_that_is_no_call_is_none() {
        assert_eq!(page(&["Inbox - Mail", "mail.google.com/mail/u/0"]), None);
        assert_eq!(page(&["meet.google.com/landing"]), None);
        assert_eq!(page(&["Meet - abc-defg-hij", "docs.google.com/document"]), None, "the tab of a call behind another page");
        assert_eq!(page(&["mail.google.com/abc-defg-hij"]), None);
        assert_eq!(page(&["Chat | Ana | Microsoft Teams", "teams.microsoft.com/v2/"]), None);
        assert_eq!(page(&["x Calendario | Microsoft Teams", "teams.microsoft.com/v2/"]), None);
        assert_eq!(page(&["Chat l Ana l Microsoft Teams", "teams.live.com/v2/"]), None, "a bar that was read as a letter");
        assert_eq!(page(&["zoom.us/pricing"]), None);
        assert_eq!(page(&[]), None, "nothing to read is no call");
    }

    #[test]
    fn teams_as_a_program_shows_its_title_and_zoom_needs_none() {
        let teams = |title: &str| call(Expected::Teams, &[title.to_owned()]).map(|shown| shown.layout);
        assert_eq!(teams("Weekly sync | Microsoft Teams"), Some(Layout::Teams));
        assert_eq!(teams("Chat | Ana | Microsoft Teams"), None);
        assert_eq!(teams("Microsoft Teams"), None, "it loads");
        assert_eq!(teams("Something else"), None);
        assert_eq!(call(Expected::Any(Layout::Zoom), &[]), Some(Shown { layout: Layout::Zoom, room: None }));
    }
}
