//! The addresses of this device.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Each address with the name of its interface, such as `en0` or `utun4`.
pub fn own() -> Vec<(String, IpAddr)> {
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `getifaddrs` fills the pointer with a list that `freeifaddrs` releases below.
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return Vec::new();
    }
    let mut addresses = Vec::new();
    let mut current = first;
    while !current.is_null() {
        // SAFETY: each node of the list is valid until `freeifaddrs`.
        let node = unsafe { &*current };
        if !node.ifa_addr.is_null() {
            // SAFETY: `ifa_addr` points to a socket address whose family says its type.
            let address = match i32::from(unsafe { (*node.ifa_addr).sa_family }) {
                libc::AF_INET => {
                    let address = unsafe { &*(node.ifa_addr as *const libc::sockaddr_in) };
                    Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr))))
                }
                libc::AF_INET6 => {
                    let address = unsafe { &*(node.ifa_addr as *const libc::sockaddr_in6) };
                    Some(IpAddr::V6(Ipv6Addr::from(address.sin6_addr.s6_addr)))
                }
                _ => None,
            };
            if let Some(address) = address {
                // SAFETY: `ifa_name` is a C string that lives as long as the node.
                let name = unsafe { std::ffi::CStr::from_ptr(node.ifa_name) };
                addresses.push((name.to_string_lossy().into_owned(), address));
            }
        }
        current = node.ifa_next;
    }
    // SAFETY: the list came from `getifaddrs` and is released once.
    unsafe { libc::freeifaddrs(first) };
    addresses
}
