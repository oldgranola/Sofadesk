//! SofaDesk core: the shared engine used by the PC service, the CLI, the
//! desktop app and (through UniFFI) the Android app.
//!
//! Planned modules (see the design doc): identity, discovery, pairing,
//! connection (QUIC via iroh), messages, transfer, sync, cloud (OpenDAL).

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
