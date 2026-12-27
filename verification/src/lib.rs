//! Bounded proofs for the public Harp codec.

#[cfg(kani)]
mod proofs {
    use harp_protocol::{
        Frame, MessageKind, MessageType, Payload, PayloadType, Timestamp, Value, decode_prefix,
    };

    // Every byte and the input length are symbolic. Successful decodes must
    // re-encode exactly, including the checksum, and all values must be readable.
    #[kani::proof]
    #[kani::unwind(18)]
    fn arbitrary_prefix_is_safe_and_canonical() {
        let bytes: [u8; 16] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= bytes.len());
        if let Ok((frame, used)) = decode_prefix(&bytes[..len]) {
            assert!(used <= len);
            let mut output = [0u8; 16];
            assert_eq!(frame.encode(&mut output), Ok(used));
            assert_eq!(&output[..used], &bytes[..used]);
            let mut count = 0;
            for value in frame.payload.values() {
                let width = match value {
                    Value::U8(_) | Value::S8(_) => 1,
                    Value::U16(_) | Value::S16(_) => 2,
                    Value::U32(_) | Value::S32(_) | Value::F32(_) => 4,
                    Value::U64(_) | Value::S64(_) => 8,
                };
                assert_eq!(
                    Some(width),
                    frame.payload.element_type().map(|ty| ty.width())
                );
                count += 1;
            }
            let width = frame.payload.element_type().map_or(1, |ty| ty.width());
            assert_eq!(count * width, frame.payload.as_bytes().len());
        }
    }

    // Exercise arbitrary timestamp fields and payload bytes in both directions.
    // The codec preserves the full u16 tick field; it does not normalize ticks.
    #[kani::proof]
    #[kani::unwind(18)]
    fn timestamp_and_small_payload_roundtrip() {
        let seconds: u32 = kani::any();
        let ticks: u16 = kani::any();
        let bytes: [u8; 4] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= bytes.len());
        let timestamp = Timestamp { seconds, ticks };
        let frame = Frame {
            message_type: MessageType {
                kind: MessageKind::Event,
                error: false,
            },
            address: kani::any(),
            port: kani::any(),
            timestamp: Some(timestamp),
            payload: Payload::new(Some(PayloadType::U8), &bytes[..len]).unwrap(),
        };
        let mut output = [0u8; 16];
        let written = frame.encode(&mut output).unwrap();
        assert_eq!(written, 12 + len);
        assert_eq!(&output[5..9], &seconds.to_le_bytes());
        assert_eq!(&output[9..11], &ticks.to_le_bytes());
        let (decoded, used) = decode_prefix(&output[..written]).unwrap();
        assert_eq!(used, written);
        assert_eq!(decoded, frame);
        // Conversion to microseconds fits in u64 for the complete wire range.
        let micros = u64::from(seconds) * 1_000_000 + u64::from(ticks) * 32;
        assert!(micros <= u64::from(u32::MAX) * 1_000_000 + u64::from(u16::MAX) * 32);
    }
}
