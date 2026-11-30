//! Replies captured from the robot, see `docs/research/drcom-protocol.md`.

use double_proto::{Message, Request, Status, Version};
use drcom::{AckType, Packet};

#[test]
fn parses_captured_status_reply() {
    let packet = Packet::new(
        AckType::Request,
        0x20,
        vec![
            0x18, 0x00, 0x01, 0x01, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0x01, 0,
        ],
    );
    let Message::Status(status) = Message::parse(&packet).unwrap() else {
        panic!("not a status reply");
    };
    assert_eq!(
        status,
        Status {
            battery_percent: 24,
            pole_percent: 0,
            kickstand_raw: 1,
            robot_charging: true,
            ipad_charging: true,
            raw: packet.data.clone(),
        }
    );
}

#[test]
fn parses_captured_version_reply() {
    let packet = Packet::new(AckType::Request, 0x26, b"\x04\x16\x0310-004982".to_vec());
    assert_eq!(
        Message::parse(&packet).unwrap(),
        Message::Version(Version {
            hardware: 4,
            firmware: 22,
            bootloader: 3,
            serial: "10-004982".into(),
        })
    );
}

#[test]
fn parses_ack() {
    let packet = Packet::new(AckType::Ack, 0x25, vec![0x2d]);
    assert_eq!(
        Message::parse(&packet).unwrap(),
        Message::Ack {
            command: 0x25,
            key: 0x2d
        }
    );
}

#[test]
fn requests_encode_like_the_hardware_tests() {
    assert_eq!(
        Request::Status.packet().encode(),
        [
            0x00, 0x00, 0x01, 0x00, 0x01, 0x06, 0x01, 0x01, 0x01, 0x1f, 0x01, 0x26
        ]
    );
    assert_eq!(
        Request::Version.packet().encode(),
        [
            0x00, 0x00, 0x01, 0x00, 0x01, 0x06, 0x01, 0x02, 0x01, 0x25, 0x01, 0x2d
        ]
    );
}
