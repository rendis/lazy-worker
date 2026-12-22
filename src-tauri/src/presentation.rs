//! Hides the panel, the menu bar item and the meeting windows while another program captures the screen.
//!
//! One watch of the capture signal (`platform::ScreenCover`, which reads it where the system shows it) serves two
//! settings: Settings, "hide while sharing" (`hide_while_sharing`: the panel and the menu bar item), and Meetings,
//! "hide if the screen is recorded" (`meetings.hide_on_capture`: the panel and the floating window, only while a
//! meeting is recorded). The real protection is hiding those windows when the signal shows. They also get
//! `set_content_protected` (`NSWindow.sharingType = .none`) as an extra layer only: Apple calls that value legacy and
//! says not to use it to hide content, and ScreenCaptureKit may ignore it (tauri-apps/tauri#14200), although the proof
//! of macOS 26 found it held. Never claim that it blocks a capture. The first frames can be taken before the signal
//! shows (`poc/meetings/p5-capture/RESULTS.md`), so this limits the exposure and cannot promise none.

use crate::{meetings::floating, panel, platform, tray, Controller};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

#[derive(Default)]
pub struct Presentation {
    watch: Option<Watch>,
    /// Another program captures the screen, as the last report said.
    hidden: bool,
    restore_panel: Option<bool>,
    /// What the settings ask for now.
    want: Want,
    own: OwnCapture,
    tray_hidden: bool,
    floating_hidden: bool,
    launcher_hidden: bool,
    whiteboard_hidden: bool,
    /// The panel is out of reach of the system's screen capture.
    main_protected: bool,
}

/// Which windows a capture covers.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Want {
    /// "Hide while sharing": the panel and the menu bar item.
    everything: bool,
    /// Meetings: the panel and the floating window, while a meeting is recorded.
    meetings: bool,
}

struct Watch {
    // Dropping it ends the watch.
    _guard: Box<dyn platform::Watching>,
    session: Arc<()>,
    /// The last thing told to the watch about this app's own capture.
    own: bool,
}

/// What of this app captures the screen now.
#[derive(Clone, Copy, Default)]
struct OwnCapture {
    meeting: bool,
    board: bool,
}

pub fn refresh(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || update(&handle));
}

fn update(app: &AppHandle) {
    let controller = app.state::<Controller>();
    let Ok(tools) = controller.try_lock() else {
        return;
    };
    let preferences = tools.activity.preferences();
    let recorder = tools.meetings.recorder();
    let recording = recorder.recording().is_some();
    let meeting = captures_itself(recorder.watching().is_some(), &preferences.meetings);
    drop(tools);
    let want = Want { everything: preferences.hide_while_sharing, meetings: preferences.meetings.hide_on_capture && recording };

    let state = app.state::<Mutex<Presentation>>();
    let Ok(mut presentation) = state.lock() else {
        return;
    };
    presentation.want = want;
    let protects = app.state::<platform::System>().screen_cover.protects_windows();
    if want == Want::default() || protects {
        presentation.watch.take();
        presentation.hidden = false;
    } else if presentation.watch.is_none() {
        match start(app) {
            Ok(watch) => presentation.watch = Some(watch),
            Err(error) => eprintln!("Could not start the presentation monitor: {error}"),
        }
    }
    // The item of the system cannot say who captures: while this app reads shared screens, it is ignored.
    presentation.own.meeting = meeting;
    presentation.tell_own_capture();
    // A meeting window that is not covered by the system either: its pictures never reach a capture of the screen.
    floating::protect(app, preferences.meetings.hide_on_capture);
    let protect = want.meetings || (protects && want.everything);
    if presentation.main_protected != protect {
        presentation.main_protected = protect;
        set_main_protected(app, protect);
    }
    presentation.update_visibility(app);
}

/// A capture of Boards begins or ends. The watch hears it at once, because the next update could come after the picture.
pub fn board_capture(app: &AppHandle, on: bool) {
    if let Ok(mut presentation) = app.state::<Mutex<Presentation>>().lock() {
        presentation.own.board = on;
        presentation.tell_own_capture();
    }
}

/// Ignoring the system's capture indicator only makes sense while this meeting
/// can watch its own window. Audio-only sources never start a screen helper.
fn captures_itself(watching: bool, settings: &crate::meetings::Settings) -> bool {
    watching && (settings.shared_screens || settings.propose_names)
}

/// Whether the panel is hidden or about to be. A page that paints then waits (`reveal`), and the tray does not show it.
pub fn is_hidden(app: &AppHandle) -> bool {
    app.state::<Mutex<Presentation>>()
        .try_lock()
        .map_or(true, |state| state.restore_panel.is_some() || state.covering())
}

pub fn stop(app: &AppHandle) {
    if let Ok(mut state) = app.state::<Mutex<Presentation>>().lock() {
        state.watch.take();
    }
}

/// Extra layer, best effort: the system may leave the panel out of a capture while a meeting is recorded and the setting is on.
fn set_main_protected(app: &AppHandle, protected: bool) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_content_protected(protected);
    }
}

fn start(app: &AppHandle) -> Result<Watch, platform::Code> {
    let session = Arc::new(());
    let (reader_session, handle) = (session.clone(), app.clone());
    let guard = app.state::<platform::System>().screen_cover.watch(Box::new(move |event| {
        let hidden = event.map(|cover| cover == platform::Cover::Covered);
        dispatch(&handle, &reader_session, hidden);
    }))?;
    Ok(Watch { _guard: guard, session, own: false })
}

fn dispatch(app: &AppHandle, session: &Arc<()>, hidden: Option<bool>) {
    let handle = app.clone();
    let session = session.clone();
    let _ = app.run_on_main_thread(move || {
        let state = handle.state::<Mutex<Presentation>>();
        let Ok(mut presentation) = state.lock() else {
            return;
        };
        if !presentation
            .watch
            .as_ref()
            .is_some_and(|watch| Arc::ptr_eq(&watch.session, &session))
        {
            return;
        }
        if hidden.is_none() {
            presentation.watch.take();
        }
        presentation.hidden = hidden.unwrap_or(false);
        presentation.update_visibility(&handle);
    });
}

impl Presentation {
    /// A capture that something asked to cover is running.
    fn covering(&self) -> bool {
        self.hidden && (self.want.everything || self.want.meetings)
    }

    fn tell_own_capture(&mut self) {
        let own = self.own.meeting || self.own.board;
        if let Some(watch) = self.watch.as_mut().filter(|watch| watch.own != own) {
            watch._guard.own_capture(own);
            watch.own = own;
        }
    }

    fn update_visibility(&mut self, app: &AppHandle) {
        if let Err(error) = self.apply_visibility(app) {
            eprintln!("Could not change presentation visibility: {error}");
        }
    }

    fn apply_visibility(&mut self, app: &AppHandle) -> tauri::Result<()> {
        let want_tray = self.hidden && self.want.everything;
        let want_floating = self.hidden && self.want.meetings;
        if want_tray != self.tray_hidden {
            tray::set_visible(app, !want_tray)?;
            self.tray_hidden = want_tray;
        }
        match (self.covering(), self.restore_panel) {
            (true, None) => match panel::hide_for_presentation(app) {
                Ok(was_visible) => self.restore_panel = Some(was_visible),
                Err(error) => {
                    if self.tray_hidden {
                        let _ = tray::set_visible(app, true);
                        self.tray_hidden = false;
                    }
                    return Err(error);
                }
            },
            (false, Some(was_visible)) => {
                if was_visible {
                    panel::restore_after_presentation(app)?;
                }
                self.restore_panel = None;
            }
            _ => {}
        }
        if want_floating != self.floating_hidden {
            floating::cover(app, want_floating);
            self.floating_hidden = want_floating;
        }
        let want_launcher = self.covering();
        if want_launcher != self.launcher_hidden {
            crate::launcher::cover(app, want_launcher);
            self.launcher_hidden = want_launcher;
        }
        let want_whiteboard = self.covering();
        if want_whiteboard != self.whiteboard_hidden {
            crate::whiteboard::host::cover(app, want_whiteboard);
            self.whiteboard_hidden = want_whiteboard;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_covers_only_what_the_settings_ask() {
        let mut state = Presentation { hidden: true, ..Presentation::default() };
        assert!(!state.covering());
        state.want = Want { everything: false, meetings: true };
        assert!(state.covering());
        state.want = Want { everything: true, meetings: false };
        assert!(state.covering());
        state.hidden = false;
        assert!(!state.covering());
    }

    #[test]
    fn a_board_capture_and_a_meeting_capture_hold_the_watch_together() {
        struct Told(Arc<Mutex<Vec<bool>>>);
        impl platform::Watching for Told {
            fn own_capture(&self, on: bool) {
                self.0.lock().unwrap().push(on);
            }
        }
        let told = Arc::new(Mutex::new(Vec::new()));
        let mut state = Presentation {
            watch: Some(Watch { _guard: Box::new(Told(told.clone())), session: Arc::new(()), own: false }),
            ..Presentation::default()
        };
        for (meeting, board) in [(false, true), (true, true), (true, false), (false, false)] {
            state.own = OwnCapture { meeting, board };
            state.tell_own_capture();
        }
        assert_eq!(*told.lock().unwrap(), [true, false], "told once when it begins and once when both ended");
    }

    #[test]
    fn the_app_reads_its_own_capture_only_while_a_meeting_records_with_screens_on() {
        let on = crate::meetings::Settings { shared_screens: true, propose_names: false, ..Default::default() };
        let off = crate::meetings::Settings { shared_screens: false, propose_names: false, ..Default::default() };
        assert!(captures_itself(true, &on));
        assert!(!captures_itself(false, &on));
        assert!(!captures_itself(true, &off));
    }
}
