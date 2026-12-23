//! The one service that this device announces: a pairing window that is open.
//!
//! While a window is open, this device registers `_lazyworker-pair._tcp` through the system
//! `dns_sd` API, so a device on the same network can fill in the account by itself. The record
//! carries the account name and the device id, which are no secret on the local network. It never
//! carries the code, and the 6-digit code that SPAKE2 checks is still needed to pair: a forged
//! record can at most fill a wrong account into a form, and it cannot pair. The registration ends
//! when the window ends, for any reason, because the `Registration` is dropped.

use super::{destination::valid_user, identity::DeviceId};
use crate::platform::ServiceKind;

/// The version of the record. A record of another version is not read.
const VERSION: &str = "1";
/// The version of the record of a device that dials the one where its code is typed. An app that only knows how
/// to dial does not read it, so it never offers a device that it cannot reach.
const VERSION_DIALS: &str = "2";
/// The longest name of a Bonjour service, in bytes.
const MAX_NAME: usize = 63;

/// What a pairing window announces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Advert {
    pub account: String,
    pub id: String,
    /// No other device can dial this one (`super::pair_held`).
    pub dials: bool,
}

/// The TXT record: `v=1`, `acct=<account>`, `id=<device id>`, each as one length-prefixed string.
pub fn encode_txt(advert: &Advert) -> Result<Vec<u8>, &'static str> {
    if !valid_user(&advert.account) || DeviceId::parse(&advert.id).is_err() {
        return Err("advertInvalid");
    }
    let mut out = Vec::new();
    for entry in [
        format!("v={}", if advert.dials { VERSION_DIALS } else { VERSION }),
        format!("acct={}", advert.account),
        format!("id={}", advert.id),
    ] {
        out.push(u8::try_from(entry.len()).map_err(|_| "advertInvalid")?);
        out.extend_from_slice(entry.as_bytes());
    }
    Ok(out)
}

/// Reads a TXT record that came from the network. It is nothing unless the version is 1 and the
/// account and the id are valid. A key that is not known is ignored, and a key that repeats is not valid.
pub fn decode_txt(bytes: &[u8]) -> Option<Advert> {
    let (mut version, mut account, mut id) = (None, None, None);
    let mut rest = bytes;
    while let Some((&length, tail)) = rest.split_first() {
        let entry = tail.get(..usize::from(length))?;
        rest = &tail[usize::from(length)..];
        let Ok(entry) = std::str::from_utf8(entry) else { return None };
        let Some((key, value)) = entry.split_once('=') else { continue };
        let slot = match key.to_ascii_lowercase().as_str() {
            "v" => &mut version,
            "acct" => &mut account,
            "id" => &mut id,
            _ => continue,
        };
        if slot.replace(value.to_owned()).is_some() {
            return None;
        }
    }
    let (account, id) = (account?, id?);
    let dials = match version.as_deref() {
        Some(VERSION) => false,
        Some(VERSION_DIALS) => true,
        _ => return None,
    };
    if !valid_user(&account) {
        return None;
    }
    DeviceId::parse(&id).ok()?;
    Some(Advert { account, id, dials })
}

/// A live registration. Dropping it deregisters the service.
pub type Registration = crate::platform::Announcement;

/// Registers the service. The system one goes through `platform::Discovery`, and a test replaces it.
pub trait Advertiser: Send + Sync {
    /// Registers the service under `name`, or returns nothing when that failed. The announcement
    /// is only a help, so a failure never stops a pairing window.
    fn register(&self, name: &str, advert: &Advert) -> Option<Registration>;
}

/// The advertiser of the system.
pub struct System;

impl Advertiser for System {
    fn register(&self, name: &str, advert: &Advert) -> Option<Registration> {
        let txt = encode_txt(advert).ok()?;
        crate::platform::discovery().announce(ServiceKind::Pairing, &instance_name(name), &txt)
    }
}

/// Announces that this device waits for the device `target`, whose code was typed here, and the account that it
/// connects as (`super::pair_held`). It ends when the registration drops.
pub fn wait_for(name: &str, account: &str, target: &DeviceId) -> Option<Registration> {
    let txt = encode_txt(&Advert { account: account.to_owned(), id: target.as_str().to_owned(), dials: false }).ok()?;
    crate::platform::discovery().announce(ServiceKind::Waiting, &instance_name(name), &txt)
}

/// An advertiser that announces nothing.
#[cfg(test)]
pub struct Silent;

#[cfg(test)]
impl Advertiser for Silent {
    fn register(&self, _: &str, _: &Advert) -> Option<Registration> {
        None
    }
}

/// The name as a Bonjour instance name: at most 63 bytes, cut at a character.
fn instance_name(name: &str) -> String {
    let mut end = name.len().min(MAX_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef";

    fn advert(account: &str) -> Advert {
        Advert { account: account.into(), id: ID.into(), dials: false }
    }

    #[test]
    fn the_record_has_three_strings_and_nothing_secret() {
        let bytes = encode_txt(&advert("rey")).unwrap();
        let mut expected = Vec::new();
        for entry in ["v=1", "acct=rey", &format!("id={ID}")] {
            expected.push(entry.len() as u8);
            expected.extend_from_slice(entry.as_bytes());
        }
        assert_eq!(bytes, expected);
        assert_eq!(decode_txt(&bytes), Some(advert("rey")));
    }

    #[test]
    fn an_account_or_id_that_is_not_valid_is_not_encoded() {
        assert!(encode_txt(&advert("")).is_err());
        assert!(encode_txt(&advert("a b")).is_err());
        assert!(encode_txt(&advert("-oProxyCommand")).is_err());
        assert!(encode_txt(&Advert { account: "rey".into(), id: "abc".into(), dials: false }).is_err());
    }

    fn record(entries: &[&str]) -> Vec<u8> {
        entries.iter().flat_map(|e| std::iter::once(e.len() as u8).chain(e.bytes())).collect()
    }

    #[test]
    fn a_record_from_the_network_is_checked() {
        let id = format!("id={ID}");
        assert_eq!(decode_txt(&record(&["v=1", "acct=rey", &id])), Some(advert("rey")));
        // Another key is ignored, and the order does not matter.
        assert_eq!(decode_txt(&record(&[&id, "x=1", "acct=rey", "v=1", "flag"])), Some(advert("rey")));
        // Version, account and id must be there and valid.
        assert_eq!(decode_txt(&record(&["acct=rey", &id])), None);
        assert_eq!(decode_txt(&record(&["v=2", "acct=rey", &id])), Some(Advert { dials: true, ..advert("rey") }));
        assert_eq!(decode_txt(&record(&["v=3", "acct=rey", &id])), None);
        assert_eq!(decode_txt(&record(&["v=1", &id])), None);
        assert_eq!(decode_txt(&record(&["v=1", "acct=rey"])), None);
        assert_eq!(decode_txt(&record(&["v=1", "acct=re y", &id])), None);
        assert_eq!(decode_txt(&record(&["v=1", "acct=-rey", &id])), None);
        assert_eq!(decode_txt(&record(&["v=1", "acct=rey", "id=ZZ"])), None);
        assert_eq!(decode_txt(&record(&["v=1", "acct=rey", &format!("id={}", ID.to_uppercase())])), None);
        // A repeated key is not valid.
        assert_eq!(decode_txt(&record(&["v=1", "acct=rey", "acct=root", &id])), None);
        // A string that is cut short, or not UTF-8, is not valid.
        assert_eq!(decode_txt(&[9, b'v', b'=']), None);
        assert_eq!(decode_txt(&[2, 0xff, 0xfe]), None);
        assert_eq!(decode_txt(&[]), None);
    }

    #[test]
    fn the_instance_name_is_cut_at_a_character() {
        assert_eq!(instance_name("Studio"), "Studio");
        let long = "é".repeat(60);
        let cut = instance_name(&long);
        assert!(cut.len() <= MAX_NAME && cut.chars().all(|c| c == 'é'));
    }

    /// A manual check on this Mac, with `dns-sd -B _lazyworker-pair._tcp local.` open in another
    /// terminal: `cargo test advert_manual -- --ignored --nocapture`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn advert_manual() {
        let registration = System.register("Lazy Worker manual check", &advert("rey"));
        println!("registered: {}", registration.is_some());
        assert!(registration.is_some());
        std::thread::sleep(std::time::Duration::from_secs(
            std::env::var("ADVERT_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(6),
        ));
        drop(registration);
        println!("deregistered");
        std::thread::sleep(std::time::Duration::from_secs(
            std::env::var("ADVERT_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(6),
        ));
    }
}
