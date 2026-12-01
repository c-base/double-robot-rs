//! Replies captured from the robot, see `docs/research/drcom-protocol.md`.

use double_proto::{Message, Motion, Request, Status, Version};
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

/// Expected bytes worked by hand from `-[DRDouble fireDriveTimer]`:
/// drive byte = 127 + floor(drive * 127), turn byte = 127 + floor(turn * -127),
/// both clamped to 1..=254.
#[test]
fn drive_packets_match_the_sdk_conversion() {
    let data = |drive, turn| Motion::Drive { drive, turn }.packet().data;
    assert_eq!(data(0.0, 0.0), [127, 127]);
    assert_eq!(data(1.0, 0.0), [254, 127]);
    assert_eq!(data(-1.0, 0.0), [1, 127]);
    assert_eq!(data(0.0, 1.0), [127, 1]);
    assert_eq!(data(0.0, -1.0), [127, 254]);
    assert_eq!(data(0.5, 0.5), [190, 63]);
    assert_eq!(data(5.0, f32::NAN), [254, 127]);

    let packet = Motion::Drive {
        drive: 0.0,
        turn: 0.0,
    }
    .packet();
    assert_eq!(
        (packet.ack_type, packet.command),
        (AckType::FireAndForget, 0x05)
    );
}

/// From the SDK's `lJTI31_2` jump table in `-[DCBetty processByte:]`.
#[test]
fn kickstand_raw_values_map_like_the_sdk() {
    use double_proto::Kickstand::{Deployed, Deploying, Retracted, Retracting, Unknown};
    let expected = [
        Unknown, Deployed, Retracted, Retracted, Deploying, Deploying, Deploying, Retracting,
        Retracting, Retracting, Retracting, Retracting, Unknown,
    ];
    for (raw, want) in expected.into_iter().enumerate() {
        let raw = u8::try_from(raw).unwrap();
        assert_eq!(double_proto::Kickstand::from_raw(raw), want, "raw {raw}");
    }
}
