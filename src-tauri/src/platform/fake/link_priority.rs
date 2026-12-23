use crate::platform::{self, link_priority::LINK_PRIORITY_FAILED, Code, LINK_PRIORITY_CANCELED};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

/// Records each `authorize` and counts the holds that are live now and the ones that ever started.
pub struct LinkPriority {
    pub ready: AtomicBool,
    /// What `authorize` does: make the device ready, or refuse.
    pub allow: AtomicBool,
    pub authorized: AtomicUsize,
    pub live: Arc<AtomicUsize>,
    pub started: AtomicUsize,
}

impl Default for LinkPriority {
    fn default() -> Self {
        Self {
            ready: AtomicBool::new(true),
            allow: AtomicBool::new(true),
            authorized: AtomicUsize::new(0),
            live: Arc::default(),
            started: AtomicUsize::new(0),
        }
    }
}

struct Hold(Arc<AtomicUsize>);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl platform::LinkPriority for LinkPriority {
    fn ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    fn authorize(&self) -> Result<(), Code> {
        self.authorized.fetch_add(1, Ordering::SeqCst);
        if self.allow.load(Ordering::SeqCst) {
            self.ready.store(true, Ordering::SeqCst);
            Ok(())
        } else {
            Err(LINK_PRIORITY_CANCELED)
        }
    }

    fn hold(&self) -> Result<Box<dyn Send>, Code> {
        if !self.ready() {
            return Err(LINK_PRIORITY_FAILED);
        }
        self.started.fetch_add(1, Ordering::SeqCst);
        self.live.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Hold(self.live.clone())))
    }
}
