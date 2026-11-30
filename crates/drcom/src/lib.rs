//! Wire codec for DRCom, the packet protocol between the Double app and the
//! robot's controller board.
//!
//! A raw packet is `00 | len_hi len_lo | ack | cmd | data… | checksum`, where
//! `len` counts the whole raw packet and the checksum is the 8-bit sum of
//! every byte after the start byte. On the wire each raw byte becomes a pair:
//! `00 xx` for the start byte, `01 xx` for the rest. See
//! `docs/research/drcom-protocol.md`.

mod decoder;
mod packet;

pub use decoder::{DecodeError, Decoder};
pub use packet::{AckType, MAX_DATA_LEN, Packet, UnknownAckType};
