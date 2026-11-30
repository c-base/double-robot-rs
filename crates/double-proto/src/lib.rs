//! Typed messages for the original Double robot, on top of [`drcom`].
//!
//! Only commands confirmed on hardware are exposed as [`Request`]s. Command
//! IDs for the rest are in [`command`], but their payloads are still unknown.

use std::fmt;

use drcom::{AckType, Packet};

/// DRCom command IDs, from the SDK disassembly.
///
/// Balance-constant and bootloader commands are left out on purpose. Sending
/// them can tip the robot over or reflash its firmware.
pub mod command {
    pub const REQUEST_STATUS: u8 = 0x1f;
    pub const STATUS: u8 = 0x20;
    pub const REQUEST_VERSION: u8 = 0x25;
    pub const VERSION: u8 = 0x26;

    pub const USER_DRIVE: u8 = 0x05;
    pub const START_GRAPH_DATA: u8 = 0x06;
    pub const STOP_GRAPH_DATA: u8 = 0x07;
    pub const POLE_COMMAND: u8 = 0x0b;
    pub const DEPLOY_KICKSTAND: u8 = 0x0c;
    pub const RETRACT_KICKSTAND: u8 = 0x0d;
    pub const TURN_BY_DEGREES: u8 = 0x28;
    pub const POLE_UP: u8 = 0x29;
    pub const POLE_DOWN: u8 = 0x2a;
    pub const POLE_STOP: u8 = 0x2b;
    pub const START_TRAVEL_DATA: u8 = 0x3c;
    pub const STOP_TRAVEL_DATA: u8 = 0x3d;
}

/// Something we can ask the robot for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Robot replies with [`Message::Status`].
    Status,
    /// Robot acks, then replies with [`Message::Version`].
    Version,
}

impl Request {
    #[must_use]
    pub fn packet(self) -> Packet {
        match self {
            Self::Status => Packet::new(AckType::FireAndForget, command::REQUEST_STATUS, vec![]),
            Self::Version => Packet::new(AckType::Request, command::REQUEST_VERSION, vec![]),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub battery_percent: u8,
    pub pole_percent: u8,
    /// Not yet mapped to the SDK's kickstand enum. 1 was seen while parked.
    pub kickstand_raw: u8,
    pub robot_charging: bool,
    pub ipad_charging: bool,
    /// The full payload, including the bytes we haven't decoded.
    pub raw: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub hardware: u8,
    pub firmware: u8,
    pub bootloader: u8,
    pub serial: String,
}

/// A packet from the robot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Acks one of our [`AckType::Request`] packets. `key` is that packet's checksum.
    Ack {
        command: u8,
        key: u8,
    },
    Status(Status),
    Version(Version),
    Other(Packet),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TooShort {
    pub command: u8,
    pub len: usize,
    pub min: usize,
}

impl fmt::Display for TooShort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "command {:#04x} has {} data bytes, expected at least {}",
            self.command, self.len, self.min
        )
    }
}

impl std::error::Error for TooShort {}

impl Message {
    /// # Errors
    ///
    /// If a known message has less data than it needs.
    pub fn parse(packet: &Packet) -> Result<Self, TooShort> {
        let data = &packet.data;
        let need = |min: usize| {
            if data.len() < min {
                Err(TooShort {
                    command: packet.command,
                    len: data.len(),
                    min,
                })
            } else {
                Ok(())
            }
        };

        if packet.ack_type == AckType::Ack {
            need(1)?;
            return Ok(Self::Ack {
                command: packet.command,
                key: data[0],
            });
        }

        match packet.command {
            command::STATUS => {
                need(5)?;
                Ok(Self::Status(Status {
                    battery_percent: data[0],
                    pole_percent: data[1],
                    kickstand_raw: data[2],
                    robot_charging: data[3] != 0,
                    ipad_charging: data[4] != 0,
                    raw: data.clone(),
                }))
            }
            command::VERSION => {
                need(3)?;
                Ok(Self::Version(Version {
                    hardware: data[0],
                    firmware: data[1],
                    bootloader: data[2],
                    serial: String::from_utf8_lossy(&data[3..]).into_owned(),
                }))
            }
            _ => Ok(Self::Other(packet.clone())),
        }
    }
}
