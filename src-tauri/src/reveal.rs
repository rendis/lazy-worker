//! Every window starts hidden and shows once its page has painted, so it never shows a page
//! without its styles. The page says so with `WindowReady`. A window that has not said so within
//! `FALLBACK` shows anyway, so it never stays invisible. The panel of a launch that the person did not ask for
//! (`created_closed`) paints and stays closed until somebody opens it. The meeting preview has its own
//! deadline and reports failure to the person instead of showing a blank window.

use std::{collections::HashMap, sync::Mutex, thread, time::Duration};
use tauri::{AppHandle, Manager, WebviewWindow};

/// How long a new window waits for its page before it shows anyway.
const FALLBACK: Duration = Duration::from_secs(3);

/// The windows whose page has not painted yet.
#[derive(Default)]
pub struct Reveal(Mutex<Loading>);

/// Each waiting window by label. A window that closes and opens again gets a new number, so the fallback of the old
/// one cannot show the new one early.
#[derive(Default)]
struct Loading {
    waiting: HashMap<String, Waiting>,
    count: u64,
}

struct Waiting {
    creation: u64,
    /// The window shows once it has painted. False until somebody asks for a window that starts closed.
    shows: bool,
}

impl Loading {
    /// A window was made. It waits for its page. Answers the number of this creation.
    fn created(&mut self, label: &str, shows: bool) -> u64 {
        self.count += 1;
        self.waiting.insert(label.to_owned(), Waiting { creation: self.count, shows });
        self.count
    }

    /// Somebody asks for the window. True when it may show now: its page has painted, or it is not one that waits.
    /// Otherwise it shows when it has.
    fn ask(&mut self, label: &str) -> bool {
        match self.waiting.get_mut(label) {
            Some(waiting) => {
                waiting.shows = true;
                false
            }
            None => true,
        }
    }

    /// The page painted (`None`), or the fallback of one creation ran out. True only the first
    /// time for that creation, which shows the window unless it starts closed.
    fn reveal(&mut self, label: &str, creation: Option<u64>) -> bool {
        match (self.waiting.get(label), creation) {
            (Some(waiting), Some(creation)) if waiting.creation != creation => false,
            (Some(_), _) => self.waiting.remove(label).is_some_and(|waiting| waiting.shows),
            (None, _) => false,
        }
    }
}

/// Records a window that is made hidden, and shows it after `FALLBACK` if its page never says it is ready.
/// Call it before the window is built, so a fast page cannot report before it is recorded.
pub fn created(app: &AppHandle, label: &str) {
    wait(app, label, true);
}

/// The same for a window that stays closed when its page has painted, until somebody asks for it.
pub fn created_closed(app: &AppHandle, label: &str) {
    wait(app, label, false);
}

fn wait(app: &AppHandle, label: &str, shows: bool) {
    let Ok(creation) = app.state::<Reveal>().0.lock().map(|mut loading| loading.created(label, shows)) else {
        return;
    };
    let (app, label) = (app.clone(), label.to_owned());
    thread::spawn(move || {
        thread::sleep(FALLBACK);
        reveal(&app, &label, Some(creation));
    });
}

/// The page of this window painted. The window shows the first time, and not again after that.
pub fn ready(app: &AppHandle, label: &str) {
    if label == crate::meetings::floating::PREVIEW {
        crate::meetings::floating::preview_ready(app);
    } else {
        reveal(app, label, None);
    }
}

fn reveal(app: &AppHandle, label: &str, creation: Option<u64>) {
    let first = app
        .state::<Reveal>()
        .0
        .lock()
        .map_or(true, |mut loading| loading.reveal(label, creation));
    if !first {
        return;
    }
    // The panel stays hidden while a presentation hides it.
    #[cfg(target_os = "macos")]
    if label == "main" && crate::presentation::is_hidden(app) {
        return;
    }
    // The floating window of a meeting shows without taking focus, and the app stays where it was.
    if label == crate::meetings::floating::LABEL {
        crate::meetings::floating::present(app);
        return;
    }
    if label == crate::launcher::LABEL {
        crate::launcher::ready(app);
        return;
    }
    // Whiteboard windows manage their own visibility, presentation privacy, pass-through, and focus via `whiteboard::host`.
    if crate::whiteboard::host::is_whiteboard_label(label) {
        return;
    }
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// After a system prompt that the person started from this window (Touch ID, the account password), brings it back
/// to the front on the main thread: the prompt took the focus, and macOS gives it to the previous regular app when it
/// closes, because this is a menu bar app. The caller only asks while the window had the focus, so a window that a
/// presentation hides is never shown here.
pub fn refocus(app: &AppHandle, label: &str) {
    let handle = app.clone();
    let label = label.to_owned();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = handle.get_webview_window(&label) {
            let _ = show(&window);
        }
    });
}

/// Shows and focuses a window, unless its page has not painted yet. Then it shows when it does.
pub fn show(window: &WebviewWindow) -> tauri::Result<()> {
    let may_show = window
        .state::<Reveal>()
        .0
        .lock()
        .map_or(true, |mut loading| loading.ask(window.label()));
    if !may_show {
        return Ok(());
    }
    // A panel the person minimized comes back from the Dock the same way it shows from the menu bar.
    if window.is_minimized().unwrap_or(false) {
        window.unminimize()?;
    }
    window.show()?;
    window.set_focus()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_window_waits_for_its_page_and_shows_once() {
        let mut loading = Loading::default();
        let creation = loading.created("main", true);
        // The tray asks to show it before it painted: the request waits.
        assert!(!loading.ask("main"));
        // The page painted: it shows now, and the fallback later shows nothing.
        assert!(loading.reveal("main", None));
        assert!(!loading.reveal("main", Some(creation)));
        // After that, every request shows it at once.
        assert!(loading.ask("main"));
    }

    #[test]
    fn the_fallback_shows_a_window_whose_page_never_reported() {
        let mut loading = Loading::default();
        let creation = loading.created("remote-a", true);
        assert!(loading.reveal("remote-a", Some(creation)));
        // The page reports late, or reloads: the window does not show again.
        assert!(!loading.reveal("remote-a", None));
        assert!(loading.ask("remote-a"));
    }

    #[test]
    fn the_fallback_of_a_closed_window_does_not_show_the_new_one() {
        let mut loading = Loading::default();
        let old = loading.created("remote-a", true);
        assert!(loading.reveal("remote-a", None));
        // The window closes and opens again before the old fallback runs out.
        let new = loading.created("remote-a", true);
        assert!(!loading.reveal("remote-a", Some(old)));
        assert!(!loading.ask("remote-a"));
        assert!(loading.reveal("remote-a", Some(new)));
    }

    #[test]
    fn each_window_waits_alone() {
        let mut loading = Loading::default();
        loading.created("main", true);
        loading.created("remote-a", true);
        assert!(loading.reveal("main", None));
        assert!(!loading.ask("remote-a"));
        // A window that is not recorded shows at once.
        assert!(loading.ask("other"));
        assert!(!loading.reveal("other", None));
    }

    #[test]
    fn a_window_that_starts_closed_shows_only_when_somebody_asks() {
        let mut loading = Loading::default();
        let creation = loading.created("main", false);
        assert!(!loading.reveal("main", None), "it painted, and nobody asked");
        assert!(!loading.reveal("main", Some(creation)), "its fallback shows nothing either");
        assert!(loading.ask("main"), "opening it later shows it at once");

        // Asked for while its page still loads: it shows when it has painted.
        loading.created("main", false);
        assert!(!loading.ask("main"));
        assert!(loading.reveal("main", None));
    }
}
