//! Launches of applications on a system that tells a program of none: it looks again and again.

use super::{AppId, Code, ProcessId, UNSUPPORTED};
use std::{
    collections::HashMap,
    sync::{
        mpsc::{channel, RecvTimeoutError, Sender},
        Arc,
    },
    thread,
    time::Duration,
};

const EVERY: Duration = Duration::from_secs(1);

/// Ends its thread when it is dropped.
struct Watch(#[allow(dead_code)] Sender<()>);

/// Calls `on_launch` for each application whose process is a new one in what `look` finds. One that runs already was not
/// launched now.
pub fn start(
    look: impl Fn() -> HashMap<AppId, ProcessId> + Send + 'static,
    on_launch: Arc<dyn Fn(AppId, ProcessId) + Send + Sync>,
) -> Result<Box<dyn Send + Sync>, Code> {
    let (keep, ended) = channel();
    let mut before = look();
    thread::Builder::new()
        .name("app-launches".into())
        .spawn(move || {
            while ended.recv_timeout(EVERY) == Err(RecvTimeoutError::Timeout) {
                let now = look();
                for (app, pid) in now.iter().filter(|(app, pid)| before.get(app) != Some(pid)) {
                    on_launch(app.clone(), *pid);
                }
                before = now;
            }
        })
        .map_err(|_| UNSUPPORTED)?;
    Ok(Box::new(Watch(keep)))
}
