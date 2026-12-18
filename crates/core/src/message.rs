//! What SofaDesk devices say to each other, and how it is framed on the wire.
//!
//! Every message travels inside an [`Envelope`] that carries the protocol
//! version, encoded as CBOR (a compact binary form of JSON). On a stream, each
//! envelope is sent as a frame: 4 bytes giving its length (big-endian), then
//! the CBOR bytes. File contents do not go in messages; they travel on their
//! own streams after a [`Message::FileOffer`] is accepted.

use serde::{Deserialize, Serialize};

use crate::shortcut::{Modifiers, Shortcut};

/// Protocol version. Devices with a different version refuse to talk and say why.
pub const PROTOCOL_VERSION: u16 = 1;

/// Largest frame accepted, in bytes (1 MiB). Stops a bad peer from making us
/// allocate huge buffers.
pub const MAX_FRAME_LEN: usize = 1024 * 1024;

/// What kind of device this is, for icons and defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceKind {
    Desktop,
    Laptop,
    Phone,
    Tablet,
}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// What to do with a mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonAction {
    Click,
    DoubleClick,
    /// Hold down (for dragging).
    Press,
    Release,
}

/// Mouse and keyboard input for the PC to perform.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum InputEvent {
    /// Move the pointer by this many pixels (already scaled by the phone's acceleration).
    MouseMove { dx: f32, dy: f32 },
    MouseButton {
        button: MouseButton,
        action: ButtonAction,
    },
    /// Scroll; positive `dy` scrolls down, positive `dx` scrolls right.
    Scroll { dx: f32, dy: f32 },
    /// Press a key with modifiers, such as a button's shortcut.
    Shortcut(Shortcut),
    /// Hold or release modifiers on their own (for modifier-click).
    Modifiers(Modifiers),
    /// Type this text as if on a keyboard.
    Text(String),
    /// Control the PC's screen magnifier directly (the Lens and zoom buttons).
    Magnifier(MagnifierAction),
}

/// What to do with the PC's screen magnifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MagnifierAction {
    /// Turn the magnifier (lens) on, or off if it is on.
    Toggle,
    /// Magnify more.
    ZoomIn,
    /// Magnify less.
    ZoomOut,
}

/// One message between two paired devices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Message {
    /// First message after connecting.
    Hello {
        device_name: String,
        device_kind: DeviceKind,
        app_version: String,
    },
    /// Check the connection; the other side answers with `Pong` and the same number.
    Ping(u64),
    Pong(u64),
    /// Ask to pair. Both screens show the same 6-digit code (see
    /// [`crate::net::pairing_code`]); the other side answers with
    /// `PairAccept` or `PairReject` once its user decides.
    PairRequest,
    PairAccept,
    PairReject {
        reason: String,
    },
    Input(InputEvent),
    /// Open this web address in the PC's default browser.
    OpenUrl(String),
    /// Offer a file. `blake3` is the file's checksum as 64 hex characters.
    FileOffer {
        transfer_id: u64,
        name: String,
        size: u64,
        blake3: String,
    },
    FileAccept {
        transfer_id: u64,
    },
    FileReject {
        transfer_id: u64,
        reason: String,
    },
    /// The receiver checked the file: `ok` is false if the checksum did not match.
    FileDone {
        transfer_id: u64,
        ok: bool,
    },
}

/// A message plus the protocol version it was written with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub version: u16,
    pub message: Message,
}

/// Problems reading or writing messages.
#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("could not encode the message: {0}")]
    Encode(String),
    #[error("could not decode the message: {0}")]
    Decode(String),
    #[error(
        "the other device speaks protocol version {theirs}, this one speaks {ours}; update both apps"
    )]
    Version { theirs: u16, ours: u16 },
    #[error("a frame of {0} bytes is larger than the {MAX_FRAME_LEN}-byte limit")]
    TooLarge(usize),
}

impl Message {
    /// Encodes this message as one frame: 4-byte length, then CBOR.
    pub fn to_frame(&self) -> Result<Vec<u8>, CodecError> {
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            message: self.clone(),
        };
        let mut body = Vec::new();
        ciborium::into_writer(&envelope, &mut body)
            .map_err(|e| CodecError::Encode(e.to_string()))?;
        if body.len() > MAX_FRAME_LEN {
            return Err(CodecError::TooLarge(body.len()));
        }
        let mut frame = Vec::with_capacity(4 + body.len());
        frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
        frame.extend_from_slice(&body);
        Ok(frame)
    }

    /// Reads the body length from a frame's 4-byte header, refusing oversized frames.
    pub fn frame_len(header: [u8; 4]) -> Result<usize, CodecError> {
        let len = u32::from_be_bytes(header) as usize;
        if len > MAX_FRAME_LEN {
            return Err(CodecError::TooLarge(len));
        }
        Ok(len)
    }

    /// Decodes a frame body (the bytes after the 4-byte header).
    pub fn from_body(body: &[u8]) -> Result<Self, CodecError> {
        let envelope: Envelope =
            ciborium::from_reader(body).map_err(|e| CodecError::Decode(e.to_string()))?;
        if envelope.version != PROTOCOL_VERSION {
            return Err(CodecError::Version {
                theirs: envelope.version,
                ours: PROTOCOL_VERSION,
            });
        }
        Ok(envelope.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(m: Message) {
        let frame = m.to_frame().unwrap();
        let len = Message::frame_len(frame[..4].try_into().unwrap()).unwrap();
        assert_eq!(len, frame.len() - 4);
        assert_eq!(Message::from_body(&frame[4..]).unwrap(), m);
    }

    #[test]
    fn every_kind_of_message_round_trips() {
        round_trip(Message::Hello {
            device_name: "Sofa phone".into(),
            device_kind: DeviceKind::Phone,
            app_version: crate::VERSION.into(),
        });
        round_trip(Message::Ping(7));
        round_trip(Message::Pong(7));
        round_trip(Message::PairRequest);
        round_trip(Message::PairAccept);
        round_trip(Message::PairReject {
            reason: "declined".into(),
        });
        round_trip(Message::Input(InputEvent::MouseMove { dx: 5.0, dy: -3.5 }));
        round_trip(Message::Input(InputEvent::MouseButton {
            button: MouseButton::Left,
            action: ButtonAction::DoubleClick,
        }));
        round_trip(Message::Input(InputEvent::Scroll { dx: 0.0, dy: 2.0 }));
        round_trip(Message::Input(InputEvent::Shortcut(
            "alt+super+8".parse().unwrap(),
        )));
        round_trip(Message::Input(InputEvent::Modifiers(Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        })));
        round_trip(Message::Input(InputEvent::Text("héllo wörld".into())));
        round_trip(Message::OpenUrl("https://example.com/".into()));
        round_trip(Message::FileOffer {
            transfer_id: 1,
            name: "photo.jpg".into(),
            size: 12345,
            blake3: "ab".repeat(32),
        });
        round_trip(Message::FileAccept { transfer_id: 1 });
        round_trip(Message::FileReject {
            transfer_id: 1,
            reason: "no space".into(),
        });
        round_trip(Message::FileDone {
            transfer_id: 1,
            ok: true,
        });
    }

    #[test]
    fn mouse_moves_are_small() {
        // Mouse moves are sent many times a second, so they should stay tiny.
        let frame = Message::Input(InputEvent::MouseMove { dx: 5.0, dy: -3.0 })
            .to_frame()
            .unwrap();
        assert!(frame.len() < 64, "frame was {} bytes", frame.len());
    }

    #[test]
    fn other_protocol_versions_are_refused() {
        let envelope = Envelope {
            version: PROTOCOL_VERSION + 1,
            message: Message::Ping(1),
        };
        let mut body = Vec::new();
        ciborium::into_writer(&envelope, &mut body).unwrap();
        assert!(matches!(
            Message::from_body(&body),
            Err(CodecError::Version { theirs, ours }) if theirs == PROTOCOL_VERSION + 1 && ours == PROTOCOL_VERSION
        ));
    }

    #[test]
    fn oversized_and_garbage_frames_are_refused() {
        let huge = ((MAX_FRAME_LEN + 1) as u32).to_be_bytes();
        assert!(matches!(
            Message::frame_len(huge),
            Err(CodecError::TooLarge(_))
        ));
        assert!(matches!(
            Message::from_body(b"not cbor at all"),
            Err(CodecError::Decode(_))
        ));
    }
}
