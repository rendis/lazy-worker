//! No process watch on this platform: a session cannot wait for a process.

pub struct ProcessExit;

impl ProcessExit {
    pub fn watch(_pid: u32) -> Result<Self, &'static str> {
        Err("runForProcessUnavailable")
    }

    pub fn is_running(&self) -> Result<bool, &'static str> {
        Ok(false)
    }
}
