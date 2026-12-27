use harp_protocol::{
    Frame, MAX_FRAME_LEN, MessageKind, MessageType, Payload, PayloadType, Timestamp, decode_prefix,
};

// Fixed seed keeps failures reproducible without an external random dependency.
fn next(state: &mut u64) -> u8 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state as u8
}

fn check(bytes: &[u8]) {
    if let Ok((frame, used)) = decode_prefix(bytes) {
        assert!(used <= bytes.len());
        let mut count = 0;
        for value in frame.payload.values() {
            std::hint::black_box(value);
            count += 1;
        }
        assert_eq!(count, frame.payload.len());
        let mut output = [0xa5; MAX_FRAME_LEN];
        if used > 0 {
            assert!(frame.encode(&mut output[..used - 1]).is_err());
            assert_eq!(output, [0xa5; MAX_FRAME_LEN]);
        }
        assert_eq!(frame.encode(&mut output), Ok(used));
        assert_eq!(&output[..used], &bytes[..used]);
        assert!(output[used..].iter().all(|&byte| byte == 0xa5));
    }
}

#[test]
fn seeded_arbitrary_and_mutated_frames_are_safe_and_roundtrip() {
    let mut state = 0x8f34_51a2_b607_c9d3;
    let types = [
        PayloadType::U8,
        PayloadType::U16,
        PayloadType::U32,
        PayloadType::U64,
        PayloadType::S8,
        PayloadType::S16,
        PayloadType::S32,
        PayloadType::S64,
        PayloadType::F32,
    ];
    for iteration in 0..10_000 {
        let mut arbitrary = [0u8; MAX_FRAME_LEN];
        for byte in &mut arbitrary {
            *byte = next(&mut state);
        }
        let len = iteration % (MAX_FRAME_LEN + 1);
        check(&arbitrary[..len]);

        let ty = types[iteration % types.len()];
        let timestamp = (iteration % 2 == 0).then(|| Timestamp {
            seconds: u32::from_le_bytes(std::array::from_fn(|_| next(&mut state))),
            ticks: u16::from_le_bytes([next(&mut state), next(&mut state)]),
        });
        let max_payload = MAX_FRAME_LEN - 6 - if timestamp.is_some() { 6 } else { 0 };
        let count = usize::from(next(&mut state)) % (max_payload / ty.width() + 1);
        let payload_len = count * ty.width();
        let kinds = [MessageKind::Read, MessageKind::Write, MessageKind::Event];
        let frame = Frame {
            message_type: MessageType {
                kind: kinds[iteration / types.len() % kinds.len()],
                error: next(&mut state) & 1 != 0,
            },
            address: next(&mut state),
            port: next(&mut state),
            timestamp,
            payload: Payload::new(Some(ty), &arbitrary[..payload_len]).unwrap(),
        };
        let mut encoded = [0u8; MAX_FRAME_LEN];
        let used = frame.encode(&mut encoded).unwrap();
        let (decoded, consumed) = decode_prefix(&encoded[..used]).unwrap();
        assert_eq!(consumed, used);
        assert_eq!(decoded, frame);
        check(&encoded[..used]);
        let index = iteration % used;
        encoded[index] ^= 1 << (next(&mut state) % 8);
        check(&encoded[..used]);
        // Repair the checksum in half of the mutations to reach semantic parsing.
        if iteration % 2 == 0 {
            encoded[used - 1] = encoded[..used - 1]
                .iter()
                .copied()
                .fold(0u8, u8::wrapping_add);
            check(&encoded[..used]);
        }
    }
}
