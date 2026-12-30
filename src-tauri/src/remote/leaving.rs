//! The devices that this Mac stopped controlling while they were out of reach, and that still hold
//! its key. This Mac asks each one to take the key out (`leaveDevice`) when it reaches it again, so
//! the person removes a device in one place. The device never connects to this Mac to ask: this
//! Mac keeps the pending removal and opens the connection, as for any other request.
//!
//! An entry keeps what reaching the device needs: its addresses and user. The host key stays pinned
//! (`known_hosts`) until the device confirms, so only that device can take the request. Pairing the
//! device again drops its entry.

use super::{check_private_file, controlled::Controlled, read_small, write_atomic};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{Mutex, MutexGuard},
};

/// The most pending removals that are kept. A device beyond it keeps the key until the person
/// there removes it.
pub const MAX_LEAVING: usize = 64;

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    devices: Vec<Controlled>,
}

pub struct Leaving {
    path: PathBuf,
    data: Mutex<Data>,
}

impl Leaving {
    /// Reads the file. A missing file is an empty list.
    pub fn open(path: PathBuf) -> Result<Self, &'static str> {
        let data = match read_small(&path)? {
            None => Data::default(),
            Some(text) => {
                check_private_file(&path)?;
                serde_json::from_str(&text).map_err(|_| "remoteFileInvalid")?
            }
        };
        Ok(Self { path, data: Mutex::new(data) })
    }

    fn lock(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn change(&self, edit: impl FnOnce(&mut Vec<Controlled>)) -> Result<(), &'static str> {
        let mut data = self.lock();
        let mut next = data.devices.clone();
        edit(&mut next);
        let bytes = serde_json::to_vec_pretty(&Data { devices: next.clone() }).map_err(crate::journal::because("remoteIo"))?;
        write_atomic(&self.path, &bytes)?;
        data.devices = next;
        Ok(())
    }

    pub fn list(&self) -> Vec<Controlled> {
        self.lock().devices.clone()
    }

    /// Keeps a device to ask later, in the place of an older entry of it.
    pub fn add(&self, device: Controlled) -> Result<(), &'static str> {
        if self.lock().devices.len() >= MAX_LEAVING && !self.lock().devices.iter().any(|known| known.id == device.id) {
            return Err("devicesFull");
        }
        self.change(|devices| {
            devices.retain(|known| known.id != device.id);
            devices.push(device);
        })
    }

    pub fn remove(&self, id: &str) -> Result<(), &'static str> {
        if !self.lock().devices.iter().any(|known| known.id == id) {
            return Ok(());
        }
        self.change(|devices| devices.retain(|known| known.id != id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Kind;

    fn device(id: &str) -> Controlled {
        Controlled {
            id: id.into(),
            name: "Studio".into(),
            kind: Kind::Laptop,
            user: "ana".into(),
            host: "studio.local".into(),
            port: 22,
            last_address: Some("192.168.1.30".into()),
            tailnet_address: None,
            added: 1,
            pinned: Vec::new(),
            share: Default::default(),
            held: false,
        }
    }

    #[test]
    fn a_pending_removal_is_kept_across_launches_once_per_device_until_it_is_done() {
        let dir = crate::remote::testing::scratch("leaving");
        let path = dir.join("leaving.json");
        let leaving = Leaving::open(path.clone()).unwrap();
        assert!(leaving.list().is_empty());
        leaving.add(device("a")).unwrap();
        leaving.add(device("a")).unwrap();
        leaving.add(device("b")).unwrap();
        let again = Leaving::open(path.clone()).unwrap();
        assert_eq!(again.list().iter().map(|device| device.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        again.remove("a").unwrap();
        again.remove("missing").unwrap();
        assert_eq!(Leaving::open(path).unwrap().list().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
