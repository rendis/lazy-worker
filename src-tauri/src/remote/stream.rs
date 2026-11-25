//! Streams: one byte stream from a paired Lazy Worker to a service of this one, over SSH, for a
//! device with Control here. The services are a provider server (`provider:<id>`) and the
//! Pass-through (`passthrough`).
//!
//! The Pass-through takes the same path. Its step 3 checks that the Pass-through is on here
//! (`passThroughOff` otherwise), and step 4 serves the connection as the Pass-through does
//! (`proxy::Streams::serve`): one CONNECT tunnel or one plain HTTP request, to the public internet
//! only, on ports 443 and 80. The controller's side is a loopback listener of one launch, which
//! takes only connections with the proxy key of that launch (`providers::pass_through`).
//!
//! # The path of one stream
//!
//! 1. The controller runs `ssh <peer> -- stream provider:<server id>` (`ssh::stream_command`) over the
//!    master connection of that peer, so a new stream costs a channel, not a handshake.
//! 2. sshd runs the forced command of the peer's `authorized_keys` line, `<app> remote --peer <id>`,
//!    which stays as it is: `restrict` keeps every kind of forwarding off. The helper reads
//!    `SSH_ORIGINAL_COMMAND` and accepts exactly `stream provider:<id>`, with a slug id
//!    (`StreamName::from_command`). Anything else is refused before the app hears of it.
//! 3. The helper opens the app socket after the usual checks that it is ours, and says
//!    `{"hello":{"peer":"<id>","stream":"provider:<server>"}}`. The app checks, in this order, that
//!    the caller is this app's own program, that the peer is paired and has Control, and that the
//!    server's gateway is on here: a server that is off serves nobody (`providerOff`). It lists the connection, so a revoke, an expiry, a removal, or
//!    Cut all ends it, and reads the grant again. A refusal is a security event.
//! 4. The app answers `{"ok":"stream"}` and serves that same socket connection as a gateway does
//!    (`providers::Providers::serve_stream`): listed paths only, the caller's credentials dropped, the
//!    key of this Mac put in, the answer streamed back, no redirect, and a log with no header or body.
//! 5. The helper copies the status line to ssh, and then bytes both ways until either side closes.
//!
//! No TCP port is opened for a stream, and no port number ever comes from the peer. The device is
//! known by its SSH key, which `authorized_keys` binds to its id, and by the grant that only the
//! person here sets. The key never leaves this Mac, and the token of a launch on the controller
//! never leaves that Mac: its gateway drops it before the request goes out (`providers::relay`).

use super::{
    client,
    destination::Destination,
    identity::DeviceId,
    ssh, Layout,
};
use crate::providers::{DeviceStream, DeviceStreams, StreamEnd, StreamTarget};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// The word of a stream in the remote command.
pub const WORD: &str = "stream";
const PROVIDER: &str = "provider:";
const PASS_THROUGH: &str = "passthrough";

/// The service that a stream reaches. Every name is checked here, on both sides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamName {
    /// A provider server, by its id.
    Provider(String),
    /// The Pass-through.
    PassThrough,
}

impl StreamName {
    pub fn provider(server: &str) -> Result<Self, &'static str> {
        if crate::providers::is_slug(server) {
            Ok(Self::Provider(server.to_owned()))
        } else {
            Err("streamInvalid")
        }
    }

    /// Reads a remote command: exactly `stream provider:<id>`, with one space and nothing after it.
    pub fn from_command(original: &str) -> Option<Self> {
        Self::parse(original.strip_prefix(WORD)?.strip_prefix(' ')?)
    }

    /// Reads a name alone: `provider:<id>` or `passthrough`.
    pub fn parse(text: &str) -> Option<Self> {
        if text == PASS_THROUGH {
            return Some(Self::PassThrough);
        }
        Self::provider(text.strip_prefix(PROVIDER)?).ok()
    }

    /// The name as the remote command and the hello carry it.
    pub fn argument(&self) -> String {
        match self {
            Self::Provider(server) => format!("{PROVIDER}{server}"),
            Self::PassThrough => PASS_THROUGH.to_owned(),
        }
    }

    fn of(target: StreamTarget) -> Result<Self, &'static str> {
        match target {
            StreamTarget::Provider(server) => Self::provider(server),
            StreamTarget::PassThrough => Ok(Self::PassThrough),
        }
    }
}

/// Ends the ssh of one stream.
struct SshStreamEnd(Arc<dyn client::End>);

impl StreamEnd for SshStreamEnd {
    fn close(&self) {
        self.0.close();
    }
}

/// Finds where a controlled device answers now.
pub type Addresses = dyn Fn(&str) -> Result<Destination, &'static str> + Send + Sync;

/// Streams to the services of devices that this one controls, over the system ssh.
pub struct SshStreams {
    layout: Layout,
    addresses: Box<Addresses>,
    configured: AtomicBool,
}

impl SshStreams {
    pub fn new(layout: Layout, addresses: Box<Addresses>) -> Self {
        Self { layout, addresses, configured: AtomicBool::new(false) }
    }
}

impl DeviceStreams for SshStreams {
    fn open(&self, device: &str, target: StreamTarget) -> Result<DeviceStream, &'static str> {
        let name = StreamName::of(target)?;
        let peer = DeviceId::parse(device)?;
        if !self.configured.load(Ordering::Acquire) {
            ssh::write_config(&self.layout)?;
            self.configured.store(true, Ordering::Release);
        }
        let destination = (self.addresses)(device)?;
        let pipes = client::spawn(ssh::stream_command(&self.layout, &destination, &peer, &name)?)?;
        Ok(DeviceStream { reader: pipes.reader, writer: pipes.writer, end: Arc::new(SshStreamEnd(pipes.end)) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_provider_stream_with_a_slug_id_is_a_name() {
        let name = StreamName::from_command("stream provider:p-0a1b2c3d4e5f").unwrap();
        assert_eq!(name, StreamName::Provider("p-0a1b2c3d4e5f".into()));
        assert_eq!(name.argument(), "provider:p-0a1b2c3d4e5f");
        assert_eq!(StreamName::parse(&name.argument()), Some(name));
        for bad in [
            "stream",
            "stream ",
            "stream provider:",
            "stream  provider:p-a",
            "stream provider:p-a ",
            "stream provider:p-a\n",
            "stream provider:P-A",
            "stream provider:../key",
            "stream provider:p a",
            "stream provider:p-a;id",
            "stream provider:p-a provider:p-b",
            "stream proxy:p-a",
            "stream Provider:p-a",
            "Stream provider:p-a",
            "stream:provider:p-a",
            "dispatch",
        ] {
            assert_eq!(StreamName::from_command(bad), None, "{bad:?}");
        }
        assert_eq!(StreamName::from_command(&format!("stream provider:{}", "a".repeat(65))), None);
        assert!(StreamName::from_command(&format!("stream provider:{}", "a".repeat(64))).is_some());
        assert_eq!(StreamName::provider("p/x").err(), Some("streamInvalid"));
    }

    #[test]
    fn the_pass_through_is_one_exact_name() {
        assert_eq!(StreamName::from_command("stream passthrough"), Some(StreamName::PassThrough));
        assert_eq!(StreamName::PassThrough.argument(), "passthrough");
        for bad in [
            "stream passthrough ", "stream  passthrough", "stream Passthrough", "stream passthrough:443",
            "stream passthrough\n", "stream pass-through", "stream passthrough provider:p-a", "passthrough",
        ] {
            assert_eq!(StreamName::from_command(bad), None, "{bad:?}");
        }
    }
}
