//! The list of paired (trusted) devices, kept in `paired.json` in the
//! settings folder.
//!
//! Only devices on this list may send input, files or links. Pairing adds a
//! device; unpairing removes it.

use std::fs;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::identity::DeviceId;
use crate::message::DeviceKind;

/// File name of the paired-device list inside the settings folder.
pub const TRUST_FILE: &str = "paired.json";

/// One paired device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairedDevice {
    /// Device ID as 64 hex characters.
    pub id: String,
    pub name: String,
    pub kind: Option<DeviceKind>,
    /// When it was paired, in seconds since 1970.
    pub paired_at: u64,
    /// Network addresses it was last seen at, to reconnect without searching.
    #[serde(default)]
    pub last_addrs: Vec<SocketAddr>,
}

impl PairedDevice {
    pub fn device_id(&self) -> Option<DeviceId> {
        DeviceId::from_hex(&self.id)
    }
}

/// Problems reading or saving the paired-device list.
#[derive(Debug, thiserror::Error)]
pub enum TrustError {
    #[error("could not read or write {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{path} is damaged: {message}")]
    Damaged { path: PathBuf, message: String },
}

/// The paired-device list, loaded from and saved to one file.
#[derive(Debug)]
pub struct TrustStore {
    path: PathBuf,
    devices: Vec<PairedDevice>,
}

#[derive(Serialize, Deserialize)]
struct TrustFile {
    devices: Vec<PairedDevice>,
}

impl TrustStore {
    /// Loads the list from `dir`, or starts an empty one if there is no file yet.
    pub fn load(dir: &Path) -> Result<Self, TrustError> {
        let path = dir.join(TRUST_FILE);
        let devices = match fs::read(&path) {
            Ok(bytes) => {
                let file: TrustFile =
                    serde_json::from_slice(&bytes).map_err(|e| TrustError::Damaged {
                        path: path.clone(),
                        message: e.to_string(),
                    })?;
                file.devices
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(source) => return Err(TrustError::Io { path, source }),
        };
        Ok(Self { path, devices })
    }

    pub fn devices(&self) -> &[PairedDevice] {
        &self.devices
    }

    pub fn get(&self, id: &DeviceId) -> Option<&PairedDevice> {
        let hex = id.to_string();
        self.devices.iter().find(|d| d.id == hex)
    }

    pub fn is_paired(&self, id: &DeviceId) -> bool {
        self.get(id).is_some()
    }

    /// Adds or updates a paired device and saves the list.
    pub fn add(
        &mut self,
        id: &DeviceId,
        name: &str,
        kind: Option<DeviceKind>,
        addrs: Vec<SocketAddr>,
    ) -> Result<(), TrustError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let hex = id.to_string();
        self.devices.retain(|d| d.id != hex);
        self.devices.push(PairedDevice {
            id: hex,
            name: name.to_string(),
            kind,
            paired_at: now,
            last_addrs: addrs,
        });
        self.save()
    }

    /// Records where a paired device was last seen. Does nothing for unpaired devices.
    pub fn update_addrs(
        &mut self,
        id: &DeviceId,
        addrs: Vec<SocketAddr>,
    ) -> Result<(), TrustError> {
        let hex = id.to_string();
        match self.devices.iter_mut().find(|d| d.id == hex) {
            Some(d) if !addrs.is_empty() && d.last_addrs != addrs => {
                d.last_addrs = addrs;
                self.save()
            }
            _ => Ok(()),
        }
    }

    /// Removes a device. Returns whether it was on the list.
    pub fn remove(&mut self, id: &DeviceId) -> Result<bool, TrustError> {
        let hex = id.to_string();
        let before = self.devices.len();
        self.devices.retain(|d| d.id != hex);
        let removed = self.devices.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    fn save(&self) -> Result<(), TrustError> {
        let io_err = |path: &Path| {
            let path = path.to_path_buf();
            move |source| TrustError::Io { path, source }
        };
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(io_err(dir))?;
        }
        let json = serde_json::to_vec_pretty(&TrustFile {
            devices: self.devices.clone(),
        })
        .expect("paired list always serializes");
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(io_err(&tmp))?;
        fs::rename(&tmp, &self.path).map_err(io_err(&self.path))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_reload_update_remove() {
        let dir = tempfile::tempdir().unwrap();
        let id = DeviceId([7; 32]);
        let addr: SocketAddr = "192.168.1.20:47020".parse().unwrap();

        let mut store = TrustStore::load(dir.path()).unwrap();
        assert!(!store.is_paired(&id));
        store
            .add(&id, "Sofa phone", Some(DeviceKind::Phone), vec![addr])
            .unwrap();

        let mut store = TrustStore::load(dir.path()).unwrap();
        assert!(store.is_paired(&id));
        assert_eq!(store.get(&id).unwrap().name, "Sofa phone");
        assert_eq!(store.get(&id).unwrap().last_addrs, vec![addr]);

        let new_addr: SocketAddr = "192.168.1.21:47020".parse().unwrap();
        store.update_addrs(&id, vec![new_addr]).unwrap();
        let mut store = TrustStore::load(dir.path()).unwrap();
        assert_eq!(store.get(&id).unwrap().last_addrs, vec![new_addr]);

        assert!(store.remove(&id).unwrap());
        assert!(!store.remove(&id).unwrap());
        assert!(!TrustStore::load(dir.path()).unwrap().is_paired(&id));
    }

    #[test]
    fn damaged_file_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(TRUST_FILE), b"{ not json").unwrap();
        assert!(matches!(
            TrustStore::load(dir.path()),
            Err(TrustError::Damaged { .. })
        ));
    }
}
