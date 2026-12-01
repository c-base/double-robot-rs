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

/// Commands that move the robot.
///
/// The SDK sends [`Motion::Drive`] every 200 ms and resets to stop before each
/// tick, so the robot likely expects a steady stream. Keep sending it while
/// moving, then send a stop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Motion {
    /// `drive` is -1.0 (backward) to 1.0 (forward). `turn` is -1.0 to 1.0,
    /// positive clockwise seen from above, same as the SDK's `drive:turn:`.
    /// Both 0.0 is stop. The robot ignores drive while the kickstands are
    /// deployed.
    Drive {
        drive: f32,
        turn: f32,
    },
    PoleUp,
    PoleDown,
    PoleStop,
    /// Lifts the kickstands. The robot stands up and starts balancing. The
    /// SDK never does this on its own; drive packets alone don't retract.
    RetractKickstand,
    /// Lowers the kickstands so the robot parks.
    DeployKickstand,
}

/// Neutral drive and turn byte.
pub const AXIS_CENTER: u8 = 127;

impl Motion {
    pub const STOP: Self = Self::Drive {
        drive: 0.0,
        turn: 0.0,
    };

    #[must_use]
    pub fn packet(self) -> Packet {
        match self {
            // From -[DRDouble fireDriveTimer]: turn is negated before conversion.
            Self::Drive { drive, turn } => Packet::new(
                AckType::FireAndForget,
                command::USER_DRIVE,
                vec![axis_byte(drive), axis_byte(-turn)],
            ),
            Self::PoleUp => Packet::new(AckType::Request, command::POLE_UP, vec![]),
            Self::PoleDown => Packet::new(AckType::Request, command::POLE_DOWN, vec![]),
            Self::PoleStop => Packet::new(AckType::Request, command::POLE_STOP, vec![]),
            Self::RetractKickstand => {
                Packet::new(AckType::Request, command::RETRACT_KICKSTAND, vec![])
            }
            Self::DeployKickstand => {
                Packet::new(AckType::Request, command::DEPLOY_KICKSTAND, vec![])
            }
        }
    }
}

/// `127 + floor(v * 127)`, clamped to 1..=254, computed in f64 like the SDK.
/// NaN counts as 0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 1..=254 first"
)]
fn axis_byte(v: f32) -> u8 {
    let v = if v.is_nan() { 0.0 } else { f64::from(v) };
    let center = f64::from(AXIS_CENTER);
    (center + (v * center).floor()).clamp(1.0, 254.0) as u8
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub battery_percent: u8,
    pub pole_percent: u8,
    /// Raw kickstand byte. [`Status::kickstand`] maps it to a state.
    pub kickstand_raw: u8,
    pub robot_charging: bool,
    pub ipad_charging: bool,
    /// The full payload, including the bytes we haven't decoded.
    pub raw: Vec<u8>,
}

impl Status {
    #[must_use]
    pub fn kickstand(&self) -> Kickstand {
        Kickstand::from_raw(self.kickstand_raw)
    }
}

/// Kickstand state, as the SDK's `DRKickstandState` sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kickstand {
    Unknown,
    /// Parked on the kickstands.
    Deployed,
    /// Standing and balancing.
    Retracted,
    Deploying,
    Retracting,
}

impl Kickstand {
    /// The robot reports finer-grained phases than the SDK exposes: 2 and 3
    /// are retracted, 4 to 6 deploying, 7 to 11 retracting. From the
    /// `lJTI31_2` jump table in `-[DCBetty processByte:]`.
    #[must_use]
    pub fn from_raw(raw: u8) -> Self {
        match raw {
            1 => Self::Deployed,
            2..=3 => Self::Retracted,
            4..=6 => Self::Deploying,
            7..=11 => Self::Retracting,
            _ => Self::Unknown,
        }
    }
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
