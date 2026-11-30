use std::fmt;

/// Bytes in a raw packet besides the data: start, two length, ack, command, checksum.
const OVERHEAD: usize = 6;

/// Largest data payload that fits the 16-bit length field.
pub const MAX_DATA_LEN: usize = u16::MAX as usize - OVERHEAD;

/// How the receiver should acknowledge a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum AckType {
    /// No ack expected.
    FireAndForget = 1,
    /// The sender retries until it gets an [`AckType::Ack`] back.
    Request = 2,
    /// This packet acknowledges an [`AckType::Request`] packet.
    Ack = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownAckType(pub u8);

impl fmt::Display for UnknownAckType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown ack type {}", self.0)
    }
}

impl std::error::Error for UnknownAckType {}

impl TryFrom<u8> for AckType {
    type Error = UnknownAckType;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::FireAndForget),
            2 => Ok(Self::Request),
            3 => Ok(Self::Ack),
            other => Err(UnknownAckType(other)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Packet {
    pub ack_type: AckType,
    pub command: u8,
    pub data: Vec<u8>,
}

impl Packet {
    /// # Panics
    ///
    /// If `data` is longer than [`MAX_DATA_LEN`].
    #[must_use]
    pub fn new(ack_type: AckType, command: u8, data: Vec<u8>) -> Self {
        assert!(data.len() <= MAX_DATA_LEN, "DRCom data too long");
        Self {
            ack_type,
            command,
            data,
        }
    }

    /// Length of the raw packet, as written in its length field.
    #[must_use]
    #[expect(clippy::missing_panics_doc, reason = "Packet::new bounds data.len()")]
    pub fn raw_len(&self) -> u16 {
        u16::try_from(self.data.len() + OVERHEAD).expect("checked in Packet::new")
    }

    #[must_use]
    pub fn checksum(&self) -> u8 {
        self.header()
            .iter()
            .chain(&self.data)
            .fold(0u8, |sum, b| sum.wrapping_add(*b))
    }

    /// The ack the receiver sends back for this packet: same command, one
    /// data byte holding this packet's checksum.
    #[must_use]
    pub fn ack(&self) -> Packet {
        Packet::new(AckType::Ack, self.command, vec![self.checksum()])
    }

    /// Wire bytes, ready to write to the link.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut wire = Vec::with_capacity(usize::from(self.raw_len()) * 2);
        wire.extend([0x00, 0x00]);
        for b in self
            .header()
            .iter()
            .chain(&self.data)
            .chain(&[self.checksum()])
        {
            wire.extend([0x01, *b]);
        }
        wire
    }

    /// Raw bytes 1 to 4: length, ack type, command.
    fn header(&self) -> [u8; 4] {
        let [hi, lo] = self.raw_len().to_be_bytes();
        [hi, lo, self.ack_type as u8, self.command]
    }
}
