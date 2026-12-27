use harp_protocol::decode_prefix;
use harp_protocol::{Error, MAX_FRAME_LEN, MessageKind, PayloadType, Timestamp, Value};

const CASES: &str = include_str!("../../../tests/fixtures/frames.tsv");

fn fixtures() -> impl Iterator<Item = (&'static str, Vec<u8>)> {
    CASES.lines().map(|line| {
        let (name, hex) = line.split_once('\t').unwrap();
        assert!(hex.is_ascii() && hex.len().is_multiple_of(2));
        let bytes = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        (name, bytes)
    })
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
