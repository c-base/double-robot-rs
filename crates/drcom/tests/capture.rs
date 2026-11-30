//! Fixtures from the RFCOMM capture in `docs/research/drcom-protocol.md`.

use drcom::{AckType, Decoder, Packet};

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

const RX: &str = "
    00 00 01 00 01 07 01 03 01 25 01 2d 01 5c
    00 00 01 00 01 12 01 02 01 26 01 04 01 16 01 03 01 31 01 30
    01 2d 01 30 01 30 01 34 01 39 01 38 01 32 01 1c
    00 00 01 00 01 15 01 02 01 20 01 18 01 00 01 01 01 01 01 01
    01 00 01 00 01 00 01 00 01 00 01 00 01 00 01 00 01 01 01 00
    01 53";

fn expected_rx() -> Vec<Packet> {
    vec![
        Packet::new(AckType::Ack, 0x25, vec![0x2d]),
        Packet::new(AckType::Request, 0x26, b"\x04\x16\x0310-004982".to_vec()),
        Packet::new(
            AckType::Request,
            0x20,
            hex("18 00 01 01 01 00 00 00 00 00 00 00 00 01 00"),
        ),
    ]
}

#[test]
fn encodes_requests_like_the_reference_encoder() {
    assert_eq!(
        Packet::new(AckType::FireAndForget, 0x1f, vec![]).encode(),
        hex("00 00 01 00 01 06 01 01 01 1f 01 26"),
    );
    assert_eq!(
        Packet::new(AckType::Request, 0x25, vec![]).encode(),
        hex("00 00 01 00 01 06 01 02 01 25 01 2d"),
    );
}

#[test]
fn decodes_capture_split_at_any_offset() {
    let wire = hex(RX);
    for split in 0..=wire.len() {
        let mut decoder = Decoder::new();
        let mut got = decoder.push(&wire[..split]);
        got.extend(decoder.push(&wire[split..]));
        let got: Vec<Packet> = got.into_iter().map(Result::unwrap).collect();
        assert_eq!(got, expected_rx(), "split at {split}");
    }
}

#[test]
fn decodes_capture_byte_by_byte() {
    let mut decoder = Decoder::new();
    let got: Vec<Packet> = hex(RX)
        .iter()
        .flat_map(|b| decoder.push(&[*b]))
        .map(Result::unwrap)
        .collect();
    assert_eq!(got, expected_rx());
}

#[test]
fn ack_matches_the_robots_ack_for_our_version_request() {
    let request = Packet::new(AckType::Request, 0x25, vec![]);
    assert_eq!(request.ack(), expected_rx()[0]);
}

#[test]
fn rejects_corrupt_checksum_and_recovers_on_next_packet() {
    let mut wire = hex("00 00 01 00 01 06 01 01 01 1f 01 27");
    wire.extend(hex("00 00 01 00 01 06 01 02 01 25 01 2d"));
    let got = Decoder::new().push(&wire);
    assert_eq!(got.len(), 2);
    assert!(got[0].is_err());
    assert_eq!(
        got[1].as_ref().unwrap(),
        &Packet::new(AckType::Request, 0x25, vec![])
    );
}

#[test]
fn resyncs_after_a_dropped_byte() {
    // First packet loses one byte mid-stream, so pairs go out of alignment.
    let mut wire = hex("00 00 01 00 01 06 01 01 1f 01 26");
    wire.extend(hex("00 00 01 00 01 06 01 02 01 25 01 2d"));
    let got: Vec<Packet> = Decoder::new()
        .push(&wire)
        .into_iter()
        .filter_map(Result::ok)
        .collect();
    assert_eq!(got, vec![Packet::new(AckType::Request, 0x25, vec![])]);
}
