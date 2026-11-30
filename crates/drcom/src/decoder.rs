use std::fmt;

use crate::packet::{AckType, Packet, UnknownAckType};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    Checksum {
        expected: u8,
        actual: u8,
    },
    /// Length field below the 6-byte minimum.
    BadLength(u16),
    UnknownAckType(UnknownAckType),
    /// A new packet started before the current one was complete.
    Truncated,
    /// A pair had a marker byte other than `00` or `01`, so the stream lost
    /// alignment. The decoder drops the partial packet and waits for `00 00`.
    Desync,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Checksum { expected, actual } => {
                write!(
                    f,
                    "checksum mismatch: expected {expected:#04x}, got {actual:#04x}"
                )
            }
            Self::BadLength(len) => write!(f, "length field {len} is below the minimum of 6"),
            Self::UnknownAckType(e) => e.fmt(f),
            Self::Truncated => f.write_str("packet cut short by a new start marker"),
            Self::Desync => f.write_str("lost pair alignment"),
        }
    }
}

impl std::error::Error for DecodeError {}

#[derive(Debug)]
enum State {
    /// Looking for the `00 00` start pair.
    Hunting { prev_zero: bool },
    /// Inside a packet. `raw` holds the raw bytes after the start byte.
    InPacket { expect_marker: bool, raw: Vec<u8> },
}

/// Streaming decoder. Feed it bytes as they arrive, in chunks of any size.
#[derive(Debug)]
pub struct Decoder {
    state: State,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: State::Hunting { prev_zero: false },
        }
    }

    /// Feeds `bytes` and returns every packet or error they complete.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Result<Packet, DecodeError>> {
        bytes.iter().filter_map(|b| self.push_byte(*b)).collect()
    }

    pub fn push_byte(&mut self, byte: u8) -> Option<Result<Packet, DecodeError>> {
        match &mut self.state {
            State::Hunting { prev_zero } => {
                if *prev_zero && byte == 0 {
                    self.start_packet();
                } else {
                    *prev_zero = byte == 0;
                }
                None
            }
            State::InPacket {
                expect_marker: expect_marker @ true,
                raw,
            } => match byte {
                0x01 => {
                    *expect_marker = false;
                    None
                }
                // A zero right after the start pair means that pair was really
                // a trailing `00` value plus the start marker. Stay put.
                0x00 if raw.is_empty() => None,
                0x00 => {
                    self.state = State::Hunting { prev_zero: true };
                    Some(Err(DecodeError::Truncated))
                }
                _ => {
                    let had_data = !raw.is_empty();
                    self.state = State::Hunting { prev_zero: false };
                    had_data.then_some(Err(DecodeError::Desync))
                }
            },
            State::InPacket {
                expect_marker: expect_marker @ false,
                raw,
            } => {
                *expect_marker = true;
                raw.push(byte);
                self.check_complete()
            }
        }
    }

    fn start_packet(&mut self) {
        self.state = State::InPacket {
            expect_marker: true,
            raw: Vec::new(),
        };
    }

    fn check_complete(&mut self) -> Option<Result<Packet, DecodeError>> {
        let State::InPacket { raw, .. } = &self.state else {
            return None;
        };
        if raw.len() < 2 {
            return None;
        }
        let len = u16::from_be_bytes([raw[0], raw[1]]);
        if len < 6 {
            self.state = State::Hunting { prev_zero: false };
            return Some(Err(DecodeError::BadLength(len)));
        }
        // `raw` excludes the start byte.
        if raw.len() < usize::from(len) - 1 {
            return None;
        }
        let State::InPacket { raw, .. } =
            std::mem::replace(&mut self.state, State::Hunting { prev_zero: false })
        else {
            unreachable!()
        };
        Some(finish(&raw))
    }
}

/// `raw` is everything after the start byte: length, ack, command, data, checksum.
fn finish(raw: &[u8]) -> Result<Packet, DecodeError> {
    let (body, &[actual]) = raw.split_at(raw.len() - 1) else {
        unreachable!("split_at leaves one byte")
    };
    let expected = body.iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
    if expected != actual {
        return Err(DecodeError::Checksum { expected, actual });
    }
    let ack_type = AckType::try_from(body[2]).map_err(DecodeError::UnknownAckType)?;
    Ok(Packet::new(ack_type, body[3], body[4..].to_vec()))
}
