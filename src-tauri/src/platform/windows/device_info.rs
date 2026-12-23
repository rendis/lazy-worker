//! The Windows adapter of `DeviceInfo`.

use crate::platform::{DeviceInfo, DeviceKind, Interface};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    ptr::{null, null_mut},
    sync::Arc,
};
use windows_sys::Win32::{
    Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR},
    Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME},
    NetworkManagement::{
        IpHelper::{
            GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IF_TYPE_PPP,
            IF_TYPE_PROP_VIRTUAL, IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH,
        },
        Ndis::IfOperStatusUp,
    },
    Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6},
    System::{
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        SystemInformation::{ComputerNamePhysicalDnsHostname, GetComputerNameExW},
        WindowsProgramming::GetUserNameW,
    },
};

pub fn adapter() -> Arc<dyn DeviceInfo> {
    Arc::new(Windows)
}

struct Windows;

/// `BatteryFlag` of a device with no battery, and of one that does not say.
const NO_BATTERY: u8 = 128;
const UNKNOWN_BATTERY: u8 = 255;

fn text(units: &[u16]) -> Option<String> {
    let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
    let text = String::from_utf16_lossy(&units[..end]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// The words of a list where each one ends with a NUL and an empty one ends the list.
fn list(units: &[u16]) -> Vec<String> {
    units.split(|&unit| unit == 0).take_while(|word| !word.is_empty()).map(String::from_utf16_lossy).collect()
}

impl DeviceInfo for Windows {
    /// The name in Settings, System. The short NetBIOS name would lose its end and its case.
    fn name(&self) -> Option<String> {
        let mut buffer = [0u16; 256];
        let mut length = buffer.len() as u32;
        // SAFETY: the buffer is valid for the length that the call is told.
        let read = unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, buffer.as_mut_ptr(), &mut length) };
        (read != 0).then(|| text(&buffer)).flatten()
    }

    fn kind(&self) -> DeviceKind {
        // SAFETY: the struct holds plain numbers and the call fills it.
        let mut power: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
        // SAFETY: a pointer to a live struct.
        let known = unsafe { GetSystemPowerStatus(&mut power) } != 0;
        if known && power.BatteryFlag != UNKNOWN_BATTERY && power.BatteryFlag & NO_BATTERY == 0 {
            DeviceKind::Laptop
        } else {
            DeviceKind::Desktop
        }
    }

    fn local_hostname(&self) -> Option<String> {
        self.name()
    }

    fn interfaces(&self) -> Vec<Interface> {
        const FLAGS: u32 = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut length = 16 * 1024u32;
        // The list can grow between two calls, so a short buffer is tried again with the size the system asks for.
        for _ in 0..4 {
            // `u64` keeps the buffer aligned for the list.
            let mut buffer = vec![0u64; length.div_ceil(8) as usize];
            let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            // SAFETY: the buffer is valid for `length` bytes.
            match unsafe { GetAdaptersAddresses(u32::from(AF_UNSPEC), FLAGS, null(), first, &mut length) } {
                // SAFETY: the call filled the buffer with a list whose pointers all lead into it.
                NO_ERROR => return unsafe { read_interfaces(first) },
                ERROR_BUFFER_OVERFLOW => {}
                _ => break,
            }
        }
        Vec::new()
    }

    fn languages(&self) -> Vec<String> {
        let (mut count, mut length) = (0u32, 0u32);
        // SAFETY: with no buffer, the call answers the length it needs.
        if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, null_mut(), &mut length) } == 0 {
            return Vec::new();
        }
        let mut buffer = vec![0u16; length as usize];
        // SAFETY: the buffer is valid for the length that the call is told.
        if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buffer.as_mut_ptr(), &mut length) } == 0 {
            return Vec::new();
        }
        list(&buffer)
    }

    fn current_user(&self) -> Option<String> {
        let mut buffer = [0u16; 257];
        let mut length = buffer.len() as u32;
        // SAFETY: the buffer is valid for the length that the call is told.
        let read = unsafe { GetUserNameW(buffer.as_mut_ptr(), &mut length) };
        (read != 0).then(|| text(&buffer)).flatten()
    }

    /// Only the guides to the settings of macOS ask for it.
    fn system_major(&self) -> Option<u32> {
        None
    }
}

/// # Safety
/// `first` starts a list of `GetAdaptersAddresses`, or is null.
unsafe fn read_interfaces(first: *const IP_ADAPTER_ADDRESSES_LH) -> Vec<Interface> {
    let mut found = Vec::new();
    let mut next = first;
    while let Some(adapter) = next.as_ref() {
        next = adapter.Next;
        if adapter.OperStatus != IfOperStatusUp {
            continue;
        }
        // Tailscale and WireGuard are virtual adapters, and the VPN of Windows is one of PPP.
        let tunnel = [IF_TYPE_PROP_VIRTUAL, IF_TYPE_TUNNEL, IF_TYPE_PPP].contains(&adapter.IfType);
        let mut unicast = adapter.FirstUnicastAddress;
        while let Some(entry) = unicast.as_ref() {
            unicast = entry.Next;
            let Some(socket) = entry.Address.lpSockaddr.as_ref() else { continue };
            let address = match socket.sa_family {
                AF_INET => {
                    let v4 = &*entry.Address.lpSockaddr.cast::<SOCKADDR_IN>();
                    IpAddr::V4(Ipv4Addr::from(u32::from_be(v4.sin_addr.S_un.S_addr)))
                }
                AF_INET6 => {
                    let v6 = &*entry.Address.lpSockaddr.cast::<SOCKADDR_IN6>();
                    IpAddr::V6(Ipv6Addr::from(v6.sin6_addr.u.Byte))
                }
                _ => continue,
            };
            found.push(Interface { address, tunnel });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_device_has_a_name_a_user_a_language_and_the_loopback_address() {
        let device = adapter();
        assert!(device.name().is_some_and(|name| !name.contains('\0')));
        assert!(device.current_user().is_some());
        assert!(device.languages().iter().all(|tag| tag.len() >= 2 && !tag.contains('\0')));
        assert!(!device.languages().is_empty());
        let addresses = device.interfaces();
        assert!(addresses.contains(&Interface { address: Ipv4Addr::LOCALHOST.into(), tunnel: false }), "{addresses:?}");
    }

    #[test]
    fn a_list_ends_at_its_empty_word() {
        let units: Vec<u16> = "es-CL\0en-US\0\0rest\0".encode_utf16().collect();
        assert_eq!(list(&units), ["es-CL", "en-US"]);
        assert!(list(&[0, 0]).is_empty());
    }
}
