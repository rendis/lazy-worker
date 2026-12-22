//! Every window starts hidden and shows once its page has painted, so it never shows a page
//! without its styles. The page says so with `WindowReady`. A window that has not said so within
//! `FALLBACK` shows anyway, so it never stays invisible. The meeting preview has its own
//! deadline and reports failure to the person instead of showing a blank window.

use std::{collections::HashMap, sync::Mutex, thread, time::Duration};
use tauri::{AppHandle, Manager, WebviewWindow};

/// How long a new window waits for its page before it shows anyway.
const FALLBACK: Duration = Duration::from_secs(3);

/// The windows whose page has not painted yet.
#[derive(Default)]
pub struct Reveal(Mutex<Loading>);

/// Each waiting window by label, with the number of its creation. A window that closes and opens
/// again gets a new number, so the fallback of the old one cannot show the new one early.
#[derive(Default)]
struct Loading {
    waiting: HashMap<String, u64>,
    count: u64,
}

impl Loading {
    /// A window was made. It waits for its page. Answers the number of this creation.
    fn created(&mut self, label: &str) -> u64 {
        self.count += 1;
        self.waiting.insert(label.to_owned(), self.count);
        self.count
    }

    /// True when the window may show now: its page has painted, or it is not one that waits.
    fn may_show(&self, label: &str) -> bool {
        !self.waiting.contains_key(label)
    }

    /// The page painted (`None`), or the fallback of one creation ran out. True only the first
    /// time for that creation, which shows the window.
    fn reveal(&mut self, label: &str, creation: Option<u64>) -> bool {
        match (self.waiting.get(label), creation) {
            (Some(&waiting), Some(creation)) if waiting != creation => false,
            (Some(_), _) => self.waiting.remove(label).is_some(),
            (None, _) => false,
        }
    }
}

/// Records a window that is made hidden, and shows it after `FALLBACK` if its page never says it is ready.
/// Call it before the window is built, so a fast page cannot report before it is recorded.
pub fn created(app: &AppHandle, label: &str) {
    let Ok(creation) = app.state::<Reveal>().0.lock().map(|mut loading| loading.created(label)) else {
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
        .map_or(true, |loading| loading.may_show(window.label()));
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
        let creation = loading.created("main");
        // The tray asks to show it before it painted: the request waits.
        assert!(!loading.may_show("main"));
        // The page painted: it shows now, and the fallback later shows nothing.
        assert!(loading.reveal("main", None));
        assert!(!loading.reveal("main", Some(creation)));
        // After that, every request shows it at once.
        assert!(loading.may_show("main"));
    }

    #[test]
    fn the_fallback_shows_a_window_whose_page_never_reported() {
        let mut loading = Loading::default();
        let creation = loading.created("remote-a");
        assert!(loading.reveal("remote-a", Some(creation)));
        // The page reports late, or reloads: the window does not show again.
        assert!(!loading.reveal("remote-a", None));
        assert!(loading.may_show("remote-a"));
    }

    #[test]
    fn the_fallback_of_a_closed_window_does_not_show_the_new_one() {
        let mut loading = Loading::default();
        let old = loading.created("remote-a");
        assert!(loading.reveal("remote-a", None));
        // The window closes and opens again before the old fallback runs out.
        let new = loading.created("remote-a");
        assert!(!loading.reveal("remote-a", Some(old)));
        assert!(!loading.may_show("remote-a"));
        assert!(loading.reveal("remote-a", Some(new)));
    }

    #[test]
    fn each_window_waits_alone() {
        let mut loading = Loading::default();
        loading.created("main");
        loading.created("remote-a");
        assert!(loading.reveal("main", None));
        assert!(!loading.may_show("remote-a"));
        // A window that is not recorded shows at once.
        assert!(loading.may_show("other"));
        assert!(!loading.reveal("other", None));
    }
}
