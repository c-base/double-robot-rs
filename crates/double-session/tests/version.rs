use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::time::Duration;

use double_session::Session;
use drcom::{AckType, Packet};

/// Replays canned robot bytes once the first write arrives, records writes.
#[derive(Default)]
struct FakeLink {
    reply: Vec<u8>,
    rx: VecDeque<u8>,
    tx: Vec<u8>,
}

impl Read for FakeLink {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.rx.is_empty() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let n = buf.len().min(self.rx.len());
        for (dst, src) in buf.iter_mut().zip(self.rx.drain(..n)) {
            *dst = src;
        }
        Ok(n)
    }
}

impl Write for FakeLink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.tx.extend_from_slice(buf);
        self.rx.extend(self.reply.drain(..));
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

#[test]
fn version_request_returns_reply_and_acks_it() {
    // Captured: robot acks our 0x25, then sends the version reply as type 2.
    let link = FakeLink {
        reply: hex("
            00 00 01 00 01 07 01 03 01 25 01 2d 01 5c
            00 00 01 00 01 12 01 02 01 26 01 04 01 16 01 03 01 31 01 30
            01 2d 01 30 01 30 01 34 01 39 01 38 01 32 01 1c"),
        ..FakeLink::default()
    };
    let mut session = Session::new(link);

    let version = session.request_version(Duration::from_millis(50)).unwrap();
    assert_eq!(version.firmware, 22);
    assert_eq!(version.serial, "10-004982");

    let mut expected_tx = hex("00 00 01 00 01 06 01 02 01 25 01 2d");
    // Ack for the version reply: cmd 0x26, key = its checksum byte 0x1c.
    expected_tx.extend(Packet::new(AckType::Ack, 0x26, vec![0x1c]).encode());
    assert_eq!(session.into_inner().tx, expected_tx);
}
