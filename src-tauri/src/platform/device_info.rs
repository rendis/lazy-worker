//! Facts about this device and the person who uses it.

use std::net::IpAddr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Laptop,
    Desktop,
}

/// One address of this device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interface {
    pub address: IpAddr,
    /// The address belongs to a tunnel of an overlay network or a VPN, not to a network card.
    pub tunnel: bool,
}

pub trait DeviceInfo: Send + Sync {
    /// The name the person gave this device.
    fn name(&self) -> Option<String>;
    fn kind(&self) -> DeviceKind;
    /// The name of this device on the local network, without its domain.
    fn local_hostname(&self) -> Option<String>;
    /// The addresses of this device.
    fn interfaces(&self) -> Vec<Interface>;
    /// The preferred languages of the person, first one first.
    fn languages(&self) -> Vec<String>;
    /// The login name of the person who runs the app.
    fn current_user(&self) -> Option<String>;
    /// The major version of the system, which decides what a settings guide shows.
    fn system_major(&self) -> Option<u32>;
}
