//! A normal application quit must wait for the Board webview's outstanding writes.
//! Screen is ephemeral and never participates in this handshake.
use super::host::{open_board, Host, LABEL_BOARD};
use crate::preferences::{language_now, speaks_spanish};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, RESTART_EXIT_CODE};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

#[derive(Default)]
pub(super) struct Gate {
    serial: u32,
    pending: Option<(u32, i32)>,
    ready: bool,
}

impl Gate {
    fn begin(&mut self, code: i32) -> Option<u32> {
        if self.pending.is_some() {
            return None;
        }
        self.serial = self.serial.wrapping_add(1);
        self.pending = Some((self.serial, code));
        Some(self.serial)
    }

    /// Once the warning opens, a late webview reply cannot override Cancel.
    fn offer_manual_exit(&mut self, serial: u32) -> Option<u32> {
        let (expected, code) = self.pending?;
        if expected != serial {
            return None;
        }
        self.pending = None;
        self.begin(code)
    }

    fn complete(&mut self, serial: u32, saved: bool) -> Option<i32> {
        let (expected, code) = self.pending?;
        if expected != serial {
            return None;
        }
        self.pending = None;
        self.ready = saved;
        saved.then_some(code)
    }
}

/// Returns true when the caller must defer quitting. Never wait on the event loop:
/// the Board needs the loop for both IPC and the asynchronous storage write.
pub fn defer(app: &AppHandle, code: i32) -> bool {
    if app.get_webview_window(LABEL_BOARD).is_none() {
        return false;
    }
    let serial = {
        let host = app.state::<Host>();
        let mut gate = host.exit.lock().expect("board exit gate");
        if gate.ready {
            return false;
        }
        let Some(serial) = gate.begin(code) else {
            return true;
        };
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
    let code = app
        .state::<Host>()
        .exit
        .lock()
        .expect("board exit gate")
        .complete(serial, saved);
    match code {
        Some(RESTART_EXIT_CODE) => app.request_restart(),
        Some(code) => app.exit(code),
        None => {}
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
        let stalled = gate.begin(0).unwrap();
        let prompt = gate.offer_manual_exit(stalled).unwrap();
        assert_eq!(gate.complete(stalled, true), None);
        assert_eq!(gate.complete(prompt, false), None);
        assert!(!gate.ready);
        let retry = gate.begin(0).unwrap();
        let force = gate.offer_manual_exit(retry).unwrap();
        assert_eq!(gate.complete(force, true), Some(0));
    }

    #[test]
    fn an_exit_requires_one_matching_success_and_preserves_restart_intent() {
        let mut gate = Gate::default();
        let failed = gate.begin(0).unwrap();
        assert!(gate.begin(0).is_none());
        assert_eq!(gate.complete(failed, false), None);
        assert!(!gate.ready);
        let next = gate.begin(RESTART_EXIT_CODE).unwrap();
        assert_eq!(gate.complete(failed, true), None);
        assert!(!gate.ready);
        assert_eq!(gate.complete(next, true), Some(RESTART_EXIT_CODE));
        assert!(gate.ready);
        assert_eq!(gate.complete(next, true), None);
    }
}
