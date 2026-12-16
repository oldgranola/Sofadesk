//! Device identity: a permanent Ed25519 key pair made on first run.
//!
//! The same key is the device's address on the network: connections are
//! encrypted to it and authenticated by it (see [`crate::net`]).
//!
//! The public half is the device's ID, which nobody else can fake. The secret
//! half stays in the settings folder (`identity.key`, readable only by the
//! user on Linux and macOS) and never leaves the device.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// File name of the secret key inside the settings folder.
pub const KEY_FILE: &str = "identity.key";

/// Errors while loading or saving an identity.
#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("could not read or write the identity file {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("the identity file {path} is damaged (expected 32 bytes, found {len})")]
    Damaged { path: PathBuf, len: usize },
    #[error("the system random number generator failed: {0}")]
    Random(String),
    #[error("no settings folder could be found for this user")]
    NoSettingsFolder,
}

/// This device's permanent identity.
#[derive(Clone)]
pub struct DeviceIdentity {
    secret: iroh::SecretKey,
}

impl std::fmt::Debug for DeviceIdentity {
    // Never print the secret key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceIdentity")
            .field("id", &self.id())
            .finish_non_exhaustive()
    }
}

impl DeviceIdentity {
    /// Makes a brand-new random identity.
    pub fn generate() -> Result<Self, IdentityError> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|e| IdentityError::Random(e.to_string()))?;
        Ok(Self::from_secret_bytes(seed))
    }

    /// Rebuilds an identity from its 32 secret bytes.
    pub fn from_secret_bytes(bytes: [u8; 32]) -> Self {
        Self {
            secret: iroh::SecretKey::from_bytes(&bytes),
        }
    }

    /// The 32 secret bytes. Handle with care.
    pub fn secret_bytes(&self) -> [u8; 32] {
        self.secret.to_bytes()
    }

    /// The secret key in the form the network layer uses.
    pub fn secret_key(&self) -> &iroh::SecretKey {
        &self.secret
    }

    /// The device ID (the public key).
    pub fn id(&self) -> DeviceId {
        DeviceId(*self.secret.public().as_bytes())
    }

    /// Loads the identity from `dir`, or makes and saves a new one if there is none.
    pub fn load_or_create(dir: &Path) -> Result<Self, IdentityError> {
        let path = dir.join(KEY_FILE);
        match fs::read(&path) {
            Ok(bytes) => {
                let seed: [u8; 32] =
                    bytes
                        .as_slice()
                        .try_into()
                        .map_err(|_| IdentityError::Damaged {
                            path: path.clone(),
                            len: bytes.len(),
                        })?;
                Ok(Self::from_secret_bytes(seed))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let identity = Self::generate()?;
                identity.save(dir)?;
                Ok(identity)
            }
            Err(source) => Err(IdentityError::Io { path, source }),
        }
    }

    /// Loads or creates the identity in the user's standard settings folder
    /// (for example `~/.config/sofadesk` on Linux).
    pub fn load_or_create_default() -> Result<Self, IdentityError> {
        Self::load_or_create(&default_settings_dir()?)
    }

    fn save(&self, dir: &Path) -> Result<(), IdentityError> {
        let io_err = |path: &Path| {
            let path = path.to_path_buf();
            move |source| IdentityError::Io { path, source }
        };
        fs::create_dir_all(dir).map_err(io_err(dir))?;
        let path = dir.join(KEY_FILE);
        let tmp = dir.join(format!("{KEY_FILE}.tmp"));
        write_private(&tmp, &self.secret_bytes()).map_err(io_err(&tmp))?;
        fs::rename(&tmp, &path).map_err(io_err(&path))?;
        Ok(())
    }
}

/// The user's standard SofaDesk settings folder.
pub fn default_settings_dir() -> Result<PathBuf, IdentityError> {
    directories::ProjectDirs::from("", "", "sofadesk")
        .map(|d| d.config_dir().to_path_buf())
        .ok_or(IdentityError::NoSettingsFolder)
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(path, bytes)
}

/// A device's public ID.
#[derive(Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DeviceId(pub [u8; 32]);

impl DeviceId {
    /// The network layer's form of this ID.
    pub fn to_public_key(&self) -> Option<iroh::PublicKey> {
        iroh::PublicKey::from_bytes(&self.0).ok()
    }

    /// Reads an ID written as 64 hexadecimal characters.
    pub fn from_hex(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.len() != 64 || !s.is_ascii() {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(Self(out))
    }

    /// A short form for showing to people, such as `3f2a-9c1e`.
    pub fn short(&self) -> String {
        let h = self.to_string();
        format!("{}-{}", &h[0..4], &h[4..8])
    }
}

impl From<iroh::PublicKey> for DeviceId {
    fn from(key: iroh::PublicKey) -> Self {
        Self(*key.as_bytes())
    }
}

impl std::fmt::Display for DeviceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for b in self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl std::fmt::Debug for DeviceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DeviceId({})", self.short())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_then_reloads_the_same_identity() {
        let dir = tempfile::tempdir().unwrap();
        let first = DeviceIdentity::load_or_create(dir.path()).unwrap();
        let second = DeviceIdentity::load_or_create(dir.path()).unwrap();
        assert_eq!(first.id(), second.id());
        assert!(!dir.path().join(format!("{KEY_FILE}.tmp")).exists());
    }

    #[test]
    fn two_new_identities_differ() {
        let a = DeviceIdentity::generate().unwrap();
        let b = DeviceIdentity::generate().unwrap();
        assert_ne!(a.id(), b.id());
    }

    #[test]
    fn damaged_file_is_reported_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(KEY_FILE), b"too short").unwrap();
        let err = DeviceIdentity::load_or_create(dir.path()).unwrap_err();
        assert!(matches!(err, IdentityError::Damaged { len: 9, .. }));
        assert_eq!(fs::read(dir.path().join(KEY_FILE)).unwrap(), b"too short");
    }

    #[cfg(unix)]
    #[test]
    fn key_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        DeviceIdentity::load_or_create(dir.path()).unwrap();
        let mode = fs::metadata(dir.path().join(KEY_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn id_formats() {
        let id = DeviceId([0xab; 32]);
        assert_eq!(id.to_string().len(), 64);
        assert_eq!(id.short(), "abab-abab");
        let identity = DeviceIdentity::from_secret_bytes([1; 32]);
        let debug = format!("{identity:?}");
        assert!(!debug.contains("secret"));
        let id = identity.id();
        assert_eq!(DeviceId::from_hex(&id.to_string()), Some(id));
        assert_eq!(DeviceId::from(id.to_public_key().unwrap()), id);
        assert_eq!(DeviceId::from_hex("xyz"), None);
    }
}
