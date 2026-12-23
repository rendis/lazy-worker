//! A normal application quit must wait for the Board webview's outstanding writes.
//! Screen is ephemeral and never participates in this handshake.
use super::host::{open_board, Host, LABEL_BOARD};
use crate::preferences::{language_now, speaks_spanish};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, RESTART_EXIT_CODE};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tokio::sync::oneshot;

/// What the app does once the Board saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Exit(i32),
    /// Nothing here: `saved` goes on, and the app keeps running if what follows fails.
    Tell,
}

#[derive(Default)]
pub(super) struct Gate {
    serial: u32,
    pending: Option<(u32, After)>,
    /// Who waits in `saved`. Dropping it says that the Board did not save.
    waiter: Option<oneshot::Sender<bool>>,
    ready: bool,
}

impl Gate {
    fn begin(&mut self, after: After) -> Option<u32> {
        if self.pending.is_some() {
            return None;
        }
        self.serial = self.serial.wrapping_add(1);
        self.pending = Some((self.serial, after));
        Some(self.serial)
    }

    /// Once the warning opens, a late webview reply cannot override Cancel.
    fn offer_manual_exit(&mut self, serial: u32) -> Option<u32> {
        let (expected, after) = self.pending?;
        if expected != serial {
            return None;
        }
        self.pending = None;
        self.begin(after)
    }

    fn complete(&mut self, serial: u32, saved: bool) -> Option<After> {
        let (expected, after) = self.pending?;
        if expected != serial {
            return None;
        }
        self.pending = None;
        self.ready = saved && after != After::Tell;
        if let Some(waiter) = self.waiter.take() {
            let _ = waiter.send(saved);
        }
        saved.then_some(after)
    }
}

/// Returns true when the caller must defer quitting. Never wait on the event loop:
/// the Board needs the loop for both IPC and the asynchronous storage write.
pub fn defer(app: &AppHandle, code: i32) -> bool {
    hold(app, After::Exit(code), None)
}

/// Waits until the Board saved, without quitting: for an update whose installer ends the app at once. False when it did
/// not save and the person kept the app open, or when a quit already waits for it.
pub async fn saved(app: &AppHandle) -> bool {
    let (waiter, answer) = oneshot::channel();
    if !hold(app, After::Tell, Some(waiter)) {
        return true;
    }
    answer.await.unwrap_or(false)
}

/// Asks the Board to save, then does `after`. False when there is nothing to wait for.
fn hold(app: &AppHandle, after: After, waiter: Option<oneshot::Sender<bool>>) -> bool {
    if app.get_webview_window(LABEL_BOARD).is_none() {
        return false;
    }
    let serial = {
        let host = app.state::<Host>();
        let mut gate = host.exit.lock().expect("board exit gate");
        if gate.ready {
            return false;
        }
        let Some(serial) = gate.begin(after) else {
            return true;
        };
        gate.waiter = waiter;
        serial
    };
    let sent = app
        .emit_to(LABEL_BOARD, "whiteboard-before-quit", serial)
        .is_ok();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if sent {
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
        let prompt = handle
            .state::<Host>()
            .exit
            .lock()
            .expect("board exit gate")
            .offer_manual_exit(serial);
        let Some(prompt) = prompt else {
            return;
        };
        // A stalled or reloading webview must neither strand the app nor silently lose edits.
        let (message, quit, cancel) = if speaks_spanish(language_now()) {
            ("La pizarra no ha confirmado el guardado. Si sales ahora podrías perder los últimos cambios.", "Salir de todos modos", "Cancelar")
        } else {
            (
                "The board has not confirmed saving. Quitting now could lose your latest changes.",
                "Quit anyway",
                "Cancel",
            )
        };
        let dialog = handle
            .dialog()
            .message(message)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                quit.into(),
                cancel.into(),
            ));
        dialog.show(move |force| {
            complete(&handle, prompt, force);
        });
    });
    true
}

fn waiting(app: &AppHandle, serial: u32) -> bool {
    app.state::<Host>()
        .exit
        .lock()
        .expect("board exit gate")
        .pending
        .is_some_and(|(s, _)| s == serial)
}

fn complete(app: &AppHandle, serial: u32, saved: bool) {
    let after = app
        .state::<Host>()
        .exit
        .lock()
        .expect("board exit gate")
        .complete(serial, saved);
    match after {
        Some(After::Exit(RESTART_EXIT_CODE)) => app.request_restart(),
        Some(After::Exit(code)) => app.exit(code),
        Some(After::Tell) | None => {}
    }
}

pub fn reply(app: &AppHandle, serial: u32, saved: bool) {
    if !saved && waiting(app, serial) {
        // A parked board may have failed to save. Reveal its existing retry dialog.
        let _ = open_board(app, true, None);
    }
    complete(app, serial, saved);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unresponsive_board_allows_cancel_and_retry_without_accepting_a_late_save() {
        let mut gate = Gate::default();
        let stalled = gate.begin(After::Exit(0)).unwrap();
        let prompt = gate.offer_manual_exit(stalled).unwrap();
        assert_eq!(gate.complete(stalled, true), None);
        assert_eq!(gate.complete(prompt, false), None);
        assert!(!gate.ready);
        let retry = gate.begin(After::Exit(0)).unwrap();
        let force = gate.offer_manual_exit(retry).unwrap();
        assert_eq!(gate.complete(force, true), Some(After::Exit(0)));
    }

    #[test]
    fn an_update_hears_whether_the_board_saved_and_a_later_quit_still_waits_for_it() {
        let mut gate = Gate::default();
        for saved in [false, true] {
            let serial = gate.begin(After::Tell).unwrap();
            let (waiter, mut answer) = oneshot::channel();
            gate.waiter = Some(waiter);
            assert_eq!(gate.complete(serial, saved), saved.then_some(After::Tell));
            assert_eq!(answer.try_recv(), Ok(saved));
            assert!(!gate.ready);
        }
    }

    #[test]
    fn an_exit_requires_one_matching_success_and_preserves_restart_intent() {
        let mut gate = Gate::default();
        let failed = gate.begin(After::Exit(0)).unwrap();
        assert!(gate.begin(After::Exit(0)).is_none());
        assert_eq!(gate.complete(failed, false), None);
        assert!(!gate.ready);
        let next = gate.begin(After::Exit(RESTART_EXIT_CODE)).unwrap();
        assert_eq!(gate.complete(failed, true), None);
        assert!(!gate.ready);
        assert_eq!(gate.complete(next, true), Some(After::Exit(RESTART_EXIT_CODE)));
        assert!(gate.ready);
        assert_eq!(gate.complete(next, true), None);
    }
}
