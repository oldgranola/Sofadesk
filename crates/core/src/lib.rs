//! SofaDesk core: the shared engine used by the PC service, the CLI, the
//! desktop app and (through UniFFI) the Android app.
//!
//! - [`identity`]: each device's permanent key, saved in its settings folder.
//! - [`message`]: what devices say to each other, and how it is framed on the wire.
//! - [`shortcut`]: keyboard shortcuts such as `alt+super+8`, as text and as data.
//! - [`presets`]: the default remote-control buttons.
//!
//! Planned next (see the design doc): discovery, pairing, connection (QUIC via
//! iroh), transfer, sync, cloud (OpenDAL).

pub mod identity;
pub mod message;
pub mod net;
pub mod presets;
pub mod save_rules;
pub mod shortcut;
pub mod trust;

/// The SofaDesk version, shared by every app.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_set() {
        assert!(!VERSION.is_empty());
    }
}
