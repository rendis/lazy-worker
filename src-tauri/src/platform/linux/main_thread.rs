//! Work that only the main thread may do, where GTK is.

use gtk::glib;
use std::{sync::mpsc::sync_channel, time::Duration};

/// How long the main thread has to do a piece of work.
const LIMIT: Duration = Duration::from_secs(5);

/// Runs `work` on the main thread and waits for what it gives. Nothing when that thread does not come to it, as in a
/// program without windows.
pub fn run<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    if gtk::is_initialized_main_thread() {
        return Some(work());
    }
    let (done, answer) = sync_channel(1);
    glib::idle_add_once(move || drop(done.send(work())));
    answer.recv_timeout(LIMIT).ok()
}
