use harp_protocol::{
    Frame, LOCAL_PORT, MessageKind, MessageType, Payload, PayloadType, Timestamp, decode_prefix,
};

use super::*;
use crate::{Dispatcher, Response};

const NOW: Timestamp = Timestamp {
    seconds: 14,
    ticks: 1,
};
const VERSION: Version = Version::new(
    SemanticVersion::new(2, 1, 3),
    SemanticVersion::new(4, 5, 6),
    SemanticVersion::new(7, 8, 9),
    *b"PIC",
);
const IDENTITY: Identity = Identity {
    who_am_i: 0x1234,
    assembly_version: 10,
    uid: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    tag: *b"fw-build",
    version: Version {
        interface_hash: [
            16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35,
        ],
        ..VERSION
    },
};
const EXPECTED: [(u8, PayloadType, &[u8]); REGISTER_COUNT] = [
    (0, PayloadType::U16, &[0x34, 0x12]),
    (1, PayloadType::U8, &[7]),
    (2, PayloadType::U8, &[8]),
    (3, PayloadType::U8, &[10]),
    (4, PayloadType::U8, &[2]),
    (5, PayloadType::U8, &[1]),
    (6, PayloadType::U8, &[4]),
    (7, PayloadType::U8, &[5]),
    (15, PayloadType::U8, &[0]),
    (
        16,
        PayloadType::U8,
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    ),
    (17, PayloadType::U8, b"fw-build"),
    (
        19,
        PayloadType::U8,
        &[
            2, 1, 3, 4, 5, 6, 7, 8, 9, 80, 73, 67, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27,
            28, 29, 30, 31, 32, 33, 34, 35,
        ],
    ),
];

fn request(kind: MessageKind, address: u8, element_type: PayloadType, data: &[u8]) -> Frame<'_> {
    Frame {
        message_type: MessageType { kind, error: false },
        address,
        port: LOCAL_PORT,
        timestamp: None,
        payload: Payload::new(Some(element_type), data).unwrap(),
    }
}

fn dispatch<'a>(
    dispatcher: &Dispatcher<'_, Identity>,
    frame: Frame<'_>,
    state: &mut Identity,
    output: &'a mut [u8],
) -> &'a [u8] {
    let response = dispatcher
        .dispatch(frame, state, || NOW, false, output)
        .unwrap();
    let Response::Reply(bytes) = response else {
        panic!("expected an encoded reply");
    };
    bytes
}

#[test]
fn reads_return_the_specified_payloads_and_mirrors() {
    let registers = registers();
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = IDENTITY;
    let mut output = [0; 44];
    for (address, element_type, data) in EXPECTED {
        let frame = request(MessageKind::Read, address, element_type, &[]);
        let bytes = dispatch(&dispatcher, frame, &mut state, &mut output);
        let (reply, used) = decode_prefix(bytes).unwrap();
        assert_eq!(used, bytes.len());
        assert_eq!(reply.message_type, frame.message_type);
        assert_eq!(reply.address, address);
        assert_eq!(reply.port, LOCAL_PORT);
        assert_eq!(reply.timestamp, Some(NOW));
        assert_eq!(reply.payload.element_type(), Some(element_type));
        assert_eq!(reply.payload.as_bytes(), data);
    }
    assert_eq!(state, IDENTITY);
}

#[test]
fn who_am_i_and_version_have_the_expected_wire_encoding() {
    let registers = registers();
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = IDENTITY;
    let mut output = [0; 44];
    let (who_am_i, _) = decode_prefix(&[1, 4, 0, 255, 2, 6]).unwrap();
    assert_eq!(
        dispatch(&dispatcher, who_am_i, &mut state, &mut output),
        [1, 12, 0, 255, 18, 14, 0, 0, 0, 1, 0, 52, 18, 115],
    );
    let (version, _) = decode_prefix(&[1, 4, 19, 255, 1, 24]).unwrap();
    assert_eq!(
        dispatch(&dispatcher, version, &mut state, &mut output),
        [
            1, 42, 19, 255, 17, 14, 0, 0, 0, 1, 0, 2, 1, 3, 4, 5, 6, 7, 8, 9, 80, 73, 67, 16, 17,
            18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 100,
        ],
    );
}

#[test]
fn optional_and_deprecated_defaults_preserve_shape() {
    let registers = registers();
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = Identity::new(0, VERSION);
    let mut output = [0; 44];
    for (address, element_type, len) in [
        (0, PayloadType::U16, 2),
        (3, PayloadType::U8, 1),
        (16, PayloadType::U8, 16),
        (17, PayloadType::U8, 8),
    ] {
        let frame = request(MessageKind::Read, address, element_type, &[]);
        let bytes = dispatch(&dispatcher, frame, &mut state, &mut output);
        let (reply, _) = decode_prefix(bytes).unwrap();
        assert_eq!(reply.message_type, frame.message_type);
        assert_eq!(reply.payload.as_bytes(), &[0; 16][..len]);
    }
    let version = request(MessageKind::Read, 19, PayloadType::U8, &[]);
    let bytes = dispatch(&dispatcher, version, &mut state, &mut output);
    let (reply, _) = decode_prefix(bytes).unwrap();
    assert_eq!(reply.payload.as_bytes()[12..], [0; 20]);
}

#[test]
fn writes_return_timestamped_errors_without_changing_identity() {
    let registers = registers();
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = IDENTITY;
    let mut output = [0; 12];
    for (address, element_type, data) in EXPECTED {
        let frame = request(
            MessageKind::Write,
            address,
            element_type,
            &[255; 32][..data.len()],
        );
        let bytes = dispatch(&dispatcher, frame, &mut state, &mut output);
        let (reply, used) = decode_prefix(bytes).unwrap();
        assert_eq!(used, bytes.len());
        assert_eq!(reply.message_type.kind, MessageKind::Write);
        assert!(reply.message_type.error);
        assert_eq!(reply.address, address);
        assert_eq!(reply.timestamp, Some(NOW));
        assert_eq!(reply.payload.element_type(), Some(element_type));
        assert!(reply.payload.is_empty());
    }
    assert_eq!(state, IDENTITY);
}
