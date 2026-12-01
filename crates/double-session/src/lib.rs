//! Request/reply handling for the Double over any byte stream.
//!
//! The link is a plain [`Read`] + [`Write`]. Reads should not block forever:
//! return [`io::ErrorKind::TimedOut`] or [`io::ErrorKind::WouldBlock`] when no
//! data is waiting, the way a socket with a read timeout does. `Ok(0)` means
//! the link closed.
//!
//! The session acks every type 2 packet the robot sends, and resends our own
//! type 2 packets until the robot acks them.

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use double_proto::{Message, Request, Status, TooShort, Version};
use drcom::{AckType, DecodeError, Decoder, Packet};

/// How long to wait for an ack before resending a type 2 packet.
const RETRY_AFTER: Duration = Duration::from_millis(500);
/// Sends of a type 2 packet before giving up on its ack.
const MAX_SENDS: u32 = 4;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Closed,
    Timeout,
    /// The robot never acked a type 2 packet.
    NoAck {
        command: u8,
    },
    Decode(DecodeError),
    Parse(TooShort),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "link error: {e}"),
            Self::Closed => f.write_str("link closed"),
            Self::Timeout => f.write_str("timed out waiting for the robot"),
            Self::NoAck { command } => write!(f, "robot never acked command {command:#04x}"),
            Self::Decode(e) => write!(f, "bad packet: {e}"),
            Self::Parse(e) => write!(f, "bad message: {e}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Decode(e) => Some(e),
            Self::Parse(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

struct Pending {
    packet: Packet,
    key: u8,
    last_sent: Instant,
    sends: u32,
}

pub struct Session<L> {
    link: L,
    decoder: Decoder,
    inbox: VecDeque<Result<Packet, DecodeError>>,
    pending: Vec<Pending>,
}

impl<L: Read + Write> Session<L> {
    pub fn new(link: L) -> Self {
        Self {
            link,
            decoder: Decoder::new(),
            inbox: VecDeque::new(),
            pending: Vec::new(),
        }
    }

    pub fn into_inner(self) -> L {
        self.link
    }

    /// Sends a packet. Type 2 packets are resent from [`Session::recv`] until acked.
    ///
    /// # Errors
    ///
    /// If the link write fails.
    pub fn send(&mut self, packet: Packet) -> Result<(), Error> {
        self.write(&packet)?;
        if packet.ack_type == AckType::Request {
            self.pending.push(Pending {
                key: packet.checksum(),
                packet,
                last_sent: Instant::now(),
                sends: 1,
            });
        }
        Ok(())
    }

    /// Waits up to `timeout` for the next message from the robot. Acks are
    /// handled here and never returned.
    ///
    /// # Errors
    ///
    /// [`Error::Timeout`] if nothing arrives in time, plus link, decode and
    /// parse errors. Decode and parse errors only drop the bad packet; the
    /// session stays usable.
    pub fn recv(&mut self, timeout: Duration) -> Result<Message, Error> {
        let deadline = Instant::now() + timeout;
        loop {
            while let Some(result) = self.inbox.pop_front() {
                let packet = result.map_err(Error::Decode)?;
                if let Some(message) = self.handle(&packet)? {
                    return Ok(message);
                }
            }
            if Instant::now() >= deadline {
                return Err(Error::Timeout);
            }
            self.retry_pending()?;
            self.fill_inbox()?;
        }
    }

    /// # Errors
    ///
    /// See [`Session::recv`].
    pub fn request_status(&mut self, timeout: Duration) -> Result<Status, Error> {
        self.send(Request::Status.packet())?;
        self.wait_for(timeout, |m| match m {
            Message::Status(s) => Some(s),
            _ => None,
        })
    }

    /// # Errors
    ///
    /// See [`Session::recv`].
    pub fn request_version(&mut self, timeout: Duration) -> Result<Version, Error> {
        self.send(Request::Version.packet())?;
        self.wait_for(timeout, |m| match m {
            Message::Version(v) => Some(v),
            _ => None,
        })
    }

    /// Handles incoming packets (acks, retries) for `duration`, dropping any
    /// messages. Use between drive ticks.
    ///
    /// # Errors
    ///
    /// Link errors, a closed link, or a type 2 packet the robot never acked.
    pub fn pump(&mut self, duration: Duration) -> Result<(), Error> {
        let deadline = Instant::now() + duration;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.recv(left) {
                Ok(_) | Err(Error::Decode(_) | Error::Parse(_)) => {}
                Err(Error::Timeout) => return Ok(()),
                Err(e) => return Err(e),
            }
        }
    }

    /// Receives until `pick` accepts a message, dropping everything else.
    fn wait_for<T>(
        &mut self,
        timeout: Duration,
        mut pick: impl FnMut(Message) -> Option<T>,
    ) -> Result<T, Error> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.recv(left) {
                Ok(message) => {
                    if let Some(found) = pick(message) {
                        return Ok(found);
                    }
                }
                Err(Error::Decode(_) | Error::Parse(_)) => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// Acks and bookkeeping. Returns the message if the caller should see it.
    fn handle(&mut self, packet: &Packet) -> Result<Option<Message>, Error> {
        if packet.ack_type == AckType::Request {
            self.write(&packet.ack())?;
        }
        match Message::parse(packet).map_err(Error::Parse)? {
            Message::Ack { command, key } => {
                self.pending
                    .retain(|p| !(p.packet.command == command && p.key == key));
                Ok(None)
            }
            message => Ok(Some(message)),
        }
    }

    fn retry_pending(&mut self) -> Result<(), Error> {
        let now = Instant::now();
        for i in 0..self.pending.len() {
            let p = &self.pending[i];
            if now.duration_since(p.last_sent) < RETRY_AFTER {
                continue;
            }
            if p.sends >= MAX_SENDS {
                let command = p.packet.command;
                self.pending.remove(i);
                return Err(Error::NoAck { command });
            }
            let packet = p.packet.clone();
            self.write(&packet)?;
            let p = &mut self.pending[i];
            p.last_sent = now;
            p.sends += 1;
        }
        Ok(())
    }

    fn fill_inbox(&mut self) -> Result<(), Error> {
        let mut buf = [0u8; 256];
        match self.link.read(&mut buf) {
            Ok(0) => Err(Error::Closed),
            Ok(n) => {
                self.inbox.extend(self.decoder.push(&buf[..n]));
                Ok(())
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(())
            }
            Err(e) => Err(e.into()),
        }
    }

    fn write(&mut self, packet: &Packet) -> Result<(), Error> {
        self.link.write_all(&packet.encode())?;
        self.link.flush()?;
        Ok(())
    }
}
