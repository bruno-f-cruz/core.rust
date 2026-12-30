use harp_protocol::decode_prefix;
use harp_protocol::{Error, MAX_FRAME_LEN, MessageKind, PayloadType, Timestamp, Value};

// Written out by hand from the protocol, independently of this crate's encoder.
const CASES: [(&str, &[u8]); 8] = [
    ("read_whoami", &[0x01, 0x04, 0x00, 0xff, 0x02, 0x06]),
    ("write_active", &[0x02, 0x05, 0x0a, 0xff, 0x01, 0xe5, 0xf6]),
    (
        "active_reply",
        &[
            0x02, 0x0b, 0x0a, 0xff, 0x11, 0x0e, 0x00, 0x00, 0x00, 0x01, 0x00, 0xe5, 0x1b,
        ],
    ),
    (
        "heartbeat",
        &[
            0x03, 0x0c, 0x12, 0xff, 0x12, 0x0e, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x43,
        ],
    ),
    (
        "forbidden_read_typed",
        &[
            0x09, 0x0a, 0x2a, 0xff, 0x11, 0x0e, 0x00, 0x00, 0x00, 0x01, 0x00, 0x5c,
        ],
    ),
    (
        "forbidden_read_timestamp_only",
        &[
            0x09, 0x0a, 0x2a, 0xff, 0x10, 0x0e, 0x00, 0x00, 0x00, 0x01, 0x00, 0x5b,
        ],
    ),
    (
        "signed_array",
        &[
            0x03, 0x10, 0x2c, 0xff, 0x92, 0x78, 0x2a, 0x00, 0x00, 0x74, 0x5a, 0x01, 0x00, 0x00,
            0x00, 0x02, 0x00, 0x43,
        ],
    ),
    ("max_u8", &MAX_U8),
];

/// The longest frame: 251 zero bytes after the header.
const MAX_U8: [u8; 257] = {
    let mut frame = [0; 257];
    let mut i = 0;
    while i < 5 {
        frame[i] = [0x03, 0xff, 0x20, 0xff, 0x01][i];
        i += 1;
    }
    frame[256] = 0x22;
    frame
};

fn fixtures() -> impl Iterator<Item = (&'static str, Vec<u8>)> {
    CASES.iter().map(|(name, bytes)| (*name, bytes.to_vec()))
}

#[test]
fn wire_examples_have_the_expected_meaning() {
    use MessageKind::{Event, Read, Write};
    use PayloadType::{S16, U8, U16};

    let expected = [
        ("read_whoami", Read, 0, Some(U16), None),
        ("write_active", Write, 10, Some(U8), None),
        ("active_reply", Write, 10, Some(U8), Some((14, 1))),
        ("heartbeat", Event, 18, Some(U16), Some((14, 0))),
        ("forbidden_read_typed", Read, 42, Some(U8), Some((14, 1))),
        (
            "forbidden_read_timestamp_only",
            Read,
            42,
            None,
            Some((14, 1)),
        ),
        ("signed_array", Event, 44, Some(S16), Some((10872, 23156))),
        ("max_u8", Event, 32, Some(U8), None),
    ];
    assert_eq!(fixtures().count(), expected.len());
    for (name, kind, address, ty, time) in expected {
        let (_, bytes) = fixtures().find(|(id, _)| *id == name).unwrap();
        let (frame, used) = decode_prefix(&bytes).unwrap();
        assert_eq!(used, bytes.len());
        assert_eq!(frame.port, 255);
        assert_eq!(frame.address, address);
        assert_eq!(frame.message_type.kind, kind);
        assert_eq!(frame.message_type.error, address == 42);
        assert_eq!(frame.payload.element_type(), ty);
        let timestamp = time.map(|(seconds, ticks)| Timestamp { seconds, ticks });
        assert_eq!(frame.timestamp, timestamp);
        let values: Vec<_> = frame.payload.values().collect();
        match name {
            "write_active" | "active_reply" => assert_eq!(values, [Value::U8(0xe5)]),
            "heartbeat" => assert_eq!(values, [Value::U16(3)]),
            "signed_array" => assert_eq!(values, [Value::S16(1), Value::S16(0), Value::S16(2)]),
            "max_u8" => assert_eq!(values, [Value::U8(0); 251]),
            _ => assert!(values.is_empty()),
        }
    }
}

#[test]
fn prefixes_and_back_to_back_frames_preserve_boundaries() {
    let mut stream = Vec::new();
    for (_, bytes) in fixtures() {
        for split in 0..bytes.len() {
            let needed = if split < 2 { 2 } else { bytes.len() };
            let result = decode_prefix(&bytes[..split]);
            assert_eq!(result, Err(Error::Incomplete { needed }));
        }
        stream.extend(bytes);
    }

    let mut remaining = stream.as_slice();
    for (_, bytes) in fixtures() {
        let (frame, used) = decode_prefix(remaining).unwrap();
        assert_eq!(used, bytes.len());
        let mut out = [0xa5; MAX_FRAME_LEN];
        for capacity in 0..used {
            let result = frame.encode(&mut out[..capacity]);
            assert_eq!(result, Err(Error::OutputTooShort { needed: used }));
            assert_eq!(out, [0xa5; MAX_FRAME_LEN]);
        }
        assert_eq!(frame.encode(&mut out), Ok(used));
        assert_eq!(&out[..used], bytes);
        assert!(out[used..].iter().all(|&b| b == 0xa5));
        remaining = &remaining[used..];
    }
    assert!(remaining.is_empty());
}

#[test]
fn single_bit_corruption_is_detected_within_a_fixed_frame() {
    for (_, mut bytes) in fixtures() {
        for i in 0..bytes.len() {
            // Changing Length can select a different frame boundary.
            if i == 1 {
                continue;
            }
            for bit in 0..8 {
                bytes[i] ^= 1 << bit;
                let result = decode_prefix(&bytes);
                assert!(matches!(result, Err(Error::Checksum { .. })));
                bytes[i] ^= 1 << bit;
            }
        }
    }
}

#[test]
fn timestamp_fields_survive_the_seconds_rollover_boundary() {
    // Last 32 us tick before u32 seconds wraps, then the first tick after.
    let before = [3, 11, 32, 255, 17, 255, 255, 255, 255, 17, 122, 0, 197];
    let after = [3, 11, 32, 255, 17, 0, 0, 0, 0, 0, 0, 0, 62];
    for (bytes, seconds, ticks) in [(before, u32::MAX, 31_249), (after, 0, 0)] {
        let (frame, _) = decode_prefix(&bytes).unwrap();
        assert_eq!(frame.timestamp, Some(Timestamp { seconds, ticks }));
        let mut out = [0; 13];
        assert_eq!(frame.encode(&mut out), Ok(13));
        assert_eq!(out, bytes);
    }
}
