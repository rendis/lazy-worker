//! How a session reaches a device that this one controls.
//!
//! Most devices are dialed over SSH, at the address that answers now. A device that no other one can dial
//! keeps a link open here itself, and a session is a stream in it (`super::control_link`). Both start with
//! the same first line and carry the same bytes, so nothing above this file knows which one it is.

use super::{
    client::{self, Pipes},
    control_link,
    controlled::{Controlled, Store},
    destination::Destination,
    hub_channels::HubChannels,
    identity::DeviceId,
    ssh::{self, RemoteCommand},
    wire::Opening,
    Layout,
};
use std::sync::Arc;

#[derive(Clone)]
pub enum Route {
    /// This device opens an SSH session to that address.
    Dial(Destination),
    /// The device keeps a link open here.
    Held(Arc<HubChannels>),
}

impl Route {
    /// The way to `device`. `store` chooses the address that answers; without it, it is the first one.
    pub fn to(device: &Controlled, store: Option<&Store>, channels: &Arc<HubChannels>) -> Result<Self, &'static str> {
        if device.held {
            return Ok(Self::Held(channels.clone()));
        }
        match store {
            Some(store) => store.address(device),
            None => device.destination(),
        }
        .map(Self::Dial)
    }

    /// Opens one session on `device`, past its first line. The SSH settings of this app are written already.
    pub fn open(&self, layout: &Layout, device: &DeviceId, opening: &Opening) -> Result<Pipes, &'static str> {
        let destination = match self {
            Self::Dial(destination) => destination,
            Self::Held(channels) => return control_link::open(channels, device.as_str(), opening),
        };
        client::spawn(match opening {
            Opening::Dispatch => ssh::command(layout, destination, device, RemoteCommand::Dispatch)?,
            Opening::Shell => ssh::shell_command(layout, destination, device)?,
            Opening::Stream(name) => ssh::stream_command(layout, destination, device, name)?,
            // A pairing has a key and a host file of its own (`super::pair_client`).
            Opening::Pair | Opening::PairHeld => return Err("commandNotAllowed"),
        })
    }
}
