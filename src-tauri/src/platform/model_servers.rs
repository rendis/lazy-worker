//! The person's own model servers on this device (Ollama, LM Studio): start one that does not run, and stop it again.
//! The app starts a server only for a job of the person, and stops only one that it started (`meetings::engine::own`).

use super::Code;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelServer {
    Ollama,
    LmStudio,
}

/// This device has no such server installed.
pub const SERVER_NOT_INSTALLED: Code = "meetingsOwnNotInstalled";

/// A server that this app started. Dropping it leaves it running; `stop` ends it.
pub trait StartedServer: Send {
    fn stop(&mut self);
}

pub trait ModelServers: Send + Sync {
    /// Starts the server's own program on this device, listening on `port` of 127.0.0.1 (the address the person set for it).
    /// `SERVER_NOT_INSTALLED` when this device has none.
    fn start(&self, server: ModelServer, port: u16) -> Result<Box<dyn StartedServer>, Code>;
}
