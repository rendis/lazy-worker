//! Hides the panel, the menu bar item and the meeting windows while another program captures the screen.
//!
//! One setting asks for it, `hide_while_sharing`, over one watch of the capture signal (`platform::ScreenCover`, which
//! reads it where the system shows it). It hides what shows by itself. What the person opens on purpose has its own
//! exception: the launcher (`launcher_while_sharing`) and the drawing and boards (`boards_while_sharing`), both on by
//! default. The launcher and the bar of the drawing are then left out of the picture where the system allows it, and the
//! marks and boards are in it, because they are there to be seen.
//! The real protection is hiding the windows when the signal shows. They also get
//! `set_content_protected` (`NSWindow.sharingType = .none`) as an extra layer only: Apple calls that value legacy and
//! says not to use it to hide content, and ScreenCaptureKit may ignore it (tauri-apps/tauri#14200), although the proof
//! of macOS 26 found it held. Never claim that it blocks a capture. The first frames can be taken before the signal
//! shows (`poc/meetings/p5-capture/RESULTS.md`), so this limits the exposure and cannot promise none.

use crate::{meetings::floating, panel, platform, tray, Controller};
use std::{
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};

/// The panel cannot open: it hides from a capture of the screen.
const PANEL_HIDDEN: &str = "panelHiddenWhileSharing";
const MAIN_THREAD_WAIT: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Presentation {
    watch: Option<Watch>,
    /// Another program captures the screen, as the last report said.
    hidden: bool,
    restore_panel: Option<bool>,
    /// What the settings ask for now.
    want: Want,
    /// The system leaves a protected window out of every capture (`ScreenCover::protects_windows`), so nothing is watched
    /// and nothing hides.
    protects: bool,
    own: OwnCapture,
    tray_hidden: bool,
    floating_hidden: bool,
    launcher: Reach,
    boards: Reach,
    /// The panel is out of reach of the system's screen capture.
    main_protected: bool,
}

/// What the person chose about a capture.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Want {
    hide: bool,
    launcher: bool,
    boards: bool,
}

/// How a capture reaches a part of the app that has an exception.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Reach {
    /// A capture runs, or could run unseen where the system protects windows, and Lazy Worker hides from it.
    exposed: bool,
    /// This part hides too: its exception is off.
    hidden: bool,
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
    let want = Want {
        hide: preferences.hide_while_sharing,
        launcher: preferences.launcher_while_sharing,
        boards: preferences.boards_while_sharing,
    };

    let state = app.state::<Mutex<Presentation>>();
    let Ok(mut presentation) = state.lock() else {
        return;
    };
    presentation.want = want;
    let system = app.state::<platform::System>();
    presentation.protects = system.screen_cover.protects_windows();
    if !want.hide || presentation.protects || !system.capabilities.capture_signal {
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
    floating::protect(app, want.hide);
    let protect_main = want.hide && (recording || presentation.protects);
    if presentation.main_protected != protect_main {
        presentation.main_protected = protect_main;
        set_main_protected(app, protect_main);
    }
    presentation.update_visibility(app);
}

/// Shows what a capture hides, for a person who just turned the setting off, and waits until it is back. The panel hears it,
/// as the launcher may have turned it off.
pub fn stop_hiding(app: &AppHandle) -> Result<(), &'static str> {
    let handle = app.clone();
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        if let Ok(mut presentation) = handle.state::<Mutex<Presentation>>().lock() {
            presentation.want.hide = false;
            presentation.watch.take();
            presentation.hidden = false;
            presentation.update_visibility(&handle);
        }
        let _ = tx.send(());
    })
    .map_err(crate::journal::because("workerUnavailable"))?;
    rx.recv_timeout(MAIN_THREAD_WAIT).map_err(crate::journal::because("workerUnavailable"))?;
    let _ = app.emit_to("main", "stopped-hiding", ());
    Ok(())
}

/// A capture of Boards begins or ends. The watch hears it at once, because the next update could come after the picture.
pub fn board_capture(app: &AppHandle, on: bool) {
    if let Ok(mut presentation) = app.state::<Mutex<Presentation>>().lock() {
        presentation.set_board_capture(on);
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

/// The answer to a request that needs one of the windows a capture hides. Requests run off the main thread, so this waits
/// for a change in progress instead of guessing like `is_hidden`.
pub fn require_visible(app: &AppHandle) -> Result<(), &'static str> {
    let hidden = app
        .state::<Mutex<Presentation>>()
        .lock()
        .map_or(true, |state| state.restore_panel.is_some() || state.covering());
    if hidden { Err(PANEL_HIDDEN) } else { Ok(()) }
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
    /// A capture runs, and the person wants Lazy Worker out of it.
    fn covering(&self) -> bool {
        self.hidden && self.want.hide
    }

    fn reach(&self, exception: bool) -> Reach {
        Reach { exposed: self.covering() || (self.protects && self.want.hide), hidden: self.covering() && !exception }
    }

    /// While another program already captures, a picture of ours changes nothing. Telling the watch would make it ignore
    /// the item of the system for some seconds, and everything would show in the middle of that capture.
    fn set_board_capture(&mut self, on: bool) {
        self.own.board = on && !self.hidden;
        self.tell_own_capture();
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
        let covering = self.covering();
        if covering != self.tray_hidden {
            tray::set_visible(app, !covering)?;
            self.tray_hidden = covering;
        }
        match (covering, self.restore_panel) {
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
        if covering != self.floating_hidden {
            floating::cover(app, covering);
            self.floating_hidden = covering;
        }
        let launcher = self.reach(self.want.launcher);
        if launcher != self.launcher {
            crate::launcher::cover(app, launcher.exposed, launcher.hidden);
            self.launcher = launcher;
        }
        let boards = self.reach(self.want.boards);
        if boards != self.boards {
            crate::whiteboard::host::cover(app, boards.exposed, boards.hidden);
            self.boards = boards;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_hides_the_app_and_each_exception_keeps_its_own_part() {
        let open = Reach { exposed: true, hidden: false };
        let closed = Reach { exposed: true, hidden: true };
        let mut state = Presentation { hidden: true, ..Presentation::default() };
        assert!(!state.covering(), "the setting is off");
        assert_eq!(state.reach(false), Reach::default(), "an exception means nothing while nothing hides");

        state.want = Want { hide: true, launcher: true, boards: false };
        assert!(state.covering());
        assert_eq!((state.reach(state.want.launcher), state.reach(state.want.boards)), (open, closed));

        state.hidden = false;
        assert!(!state.covering());
        assert_eq!(state.reach(false), Reach::default(), "no capture runs");

        state.protects = true;
        assert_eq!(state.reach(false), open, "a system that protects windows gives no signal, so they are always protected");
        state.want.hide = false;
        assert_eq!(state.reach(false), Reach::default(), "the setting is off");
    }

    #[test]
    fn a_board_picture_during_a_capture_of_another_program_leaves_the_watch_alone() {
        struct Told(Arc<Mutex<Vec<bool>>>);
        impl platform::Watching for Told {
            fn own_capture(&self, on: bool) {
                self.0.lock().unwrap().push(on);
            }
        }
        let told = Arc::new(Mutex::new(Vec::new()));
        let watch = Watch { _guard: Box::new(Told(told.clone())), session: Arc::new(()), own: false };
        let mut state = Presentation { watch: Some(watch), hidden: true, ..Presentation::default() };
        state.set_board_capture(true);
        state.set_board_capture(false);
        assert!(told.lock().unwrap().is_empty());
        state.hidden = false;
        state.set_board_capture(true);
        state.set_board_capture(false);
        assert_eq!(*told.lock().unwrap(), [true, false]);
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
