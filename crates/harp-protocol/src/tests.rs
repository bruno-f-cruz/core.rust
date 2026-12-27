use super::*;

#[test]
fn decodes_empty_typed_read_and_consumes_only_its_prefix() {
    let read = [0x01, 0x04, 0x00, 0xff, 0x02, 0x06];
    let mut buffer = [0; MIN_FRAME_LEN * 2];
    for chunk in buffer.chunks_exact_mut(read.len()) {
        chunk.copy_from_slice(&read);
    }

    let (frame, consumed) = decode_prefix(&buffer).unwrap();
    assert_eq!(consumed, read.len());
    assert_eq!(frame.message_type.kind, MessageKind::Read);
    assert!(!frame.message_type.error);
    assert_eq!(frame.address, 0);
    assert_eq!(frame.port, LOCAL_PORT);
    assert_eq!(frame.timestamp, None);
    assert_eq!(frame.payload.element_type(), Some(PayloadType::U16));
    assert!(frame.payload.is_empty());
    assert_eq!(frame.payload.len(), 0);
    assert_eq!(decode_prefix(&buffer[consumed..]), Ok((frame, consumed)));
}

#[test]
fn decodes_timestamp_only_error_reply() {
    let reply = [
        0x09, 0x0a, 0x2a, 0xff, 0x10, 0x0e, 0x00, 0x00, 0x00, 0x01, 0x00, 0x5b,
    ];
    let (frame, consumed) = decode_prefix(&reply).unwrap();
    assert_eq!(consumed, reply.len());
    assert_eq!(frame.message_type.kind, MessageKind::Read);
    assert!(frame.message_type.error);
    assert_eq!(
        frame.timestamp,
        Some(Timestamp {
            seconds: 14,
            ticks: 1
        })
    );
    assert_eq!(frame.payload.element_type(), None);
    assert!(frame.payload.is_empty());

    let mut output = [0; 12];
    assert_eq!(frame.encode(&mut output), Ok(reply.len()));
    assert_eq!(output, reply);
}

#[test]
fn decodes_each_element_type_in_little_endian_order() {
    let cases: &[(PayloadType, &[u8], Value)] = &[
        (PayloadType::U8, &[0xab], Value::U8(0xab)),
        (PayloadType::U16, &[0x34, 0x12], Value::U16(0x1234)),
        (
            PayloadType::U32,
            &[0x78, 0x56, 0x34, 0x12],
            Value::U32(0x1234_5678),
        ),
        (
            PayloadType::U64,
            &[0xf0, 0xde, 0xbc, 0x9a, 0x78, 0x56, 0x34, 0x12],
            Value::U64(0x1234_5678_9abc_def0),
        ),
        (PayloadType::S8, &[0xff], Value::S8(-1)),
        (PayloadType::S16, &[0xfe, 0xff], Value::S16(-2)),
        (PayloadType::S32, &[0xfd, 0xff, 0xff, 0xff], Value::S32(-3)),
        (
            PayloadType::S64,
            &[0xfc, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            Value::S64(-4),
        ),
        (PayloadType::F32, &[0, 0, 0xc0, 0x3f], Value::F32(1.5)),
    ];

    for &(element_type, bytes, expected) in cases {
        let mut data = [0; 16];
        data[..bytes.len()].copy_from_slice(bytes);
        let frame = event(Payload::new(Some(element_type), &data[..bytes.len() * 2]).unwrap());
        let mut output = [0; MAX_FRAME_LEN];
        let len = frame.encode(&mut output).unwrap();
        let (decoded, consumed) = decode_prefix(&output).unwrap();
        assert_eq!(consumed, len);
        assert_eq!(decoded, frame);
        assert_eq!(decoded.payload.len(), 2);
        let mut values = decoded.payload.values();
        assert_eq!(values.next(), Some(expected));
        assert!(values.next().is_some());
        assert_eq!(values.next(), None);
    }
}

#[test]
fn reports_total_needed_for_short_inputs() {
    let bytes = [0x01, 0x04, 0x00, 0xff, 0x02, 0x06];
    for split in 0..bytes.len() {
        let needed = if split < 2 { 2 } else { bytes.len() };
        assert_eq!(
            decode_prefix(&bytes[..split]),
            Err(Error::Incomplete { needed })
        );
    }

    let deficient_timestamp = [0x03, 0x04, 0x00, 0xff, 0x10, 0x16];
    assert_eq!(
        decode_prefix(&deficient_timestamp),
        Err(Error::InvalidLength(4))
    );
    assert_eq!(decode_prefix(&[0x01, 0x03]), Err(Error::InvalidLength(3)));
}

#[test]
fn rejects_reserved_bits_unknown_types_and_inconsistent_payloads() {
    for byte in [0, 4, 8, 0x10, 0x20, 0x40, 0x80] {
        let mut frame = [byte, 4, 0, LOCAL_PORT, 1, 0];
        frame[5] = checksum(&frame[..5]);
        assert_eq!(decode_prefix(&frame), Err(Error::InvalidMessageType(byte)));
    }

    for byte in [0, 3, 0x21, 0x41, 0x42, 0x48, 0xc4] {
        let mut frame = [1, 4, 0, LOCAL_PORT, byte, 0];
        frame[5] = checksum(&frame[..5]);
        assert_eq!(decode_prefix(&frame), Err(Error::InvalidPayloadType(byte)));
    }

    let partial_u16 = [0x02, 0x05, 0x0a, 0xff, 0x02, 0xe5, 0xf7];
    assert_eq!(
        decode_prefix(&partial_u16),
        Err(Error::InvalidPayloadLength)
    );
    assert_eq!(Payload::new(None, &[0]), Err(Error::InvalidPayloadLength));
}

#[test]
fn rejects_bad_checksum() {
    assert_eq!(
        decode_prefix(&[0x01, 0x04, 0x00, 0xff, 0x02, 0x07]),
        Err(Error::Checksum {
            expected: 6,
            actual: 7
        })
    );
}

#[test]
fn encodes_maximum_length_and_preserves_output_suffix() {
    let payload = [0; MAX_FRAME_LEN - MIN_FRAME_LEN];
    let frame = event(Payload::new(Some(PayloadType::U8), &payload).unwrap());
    let mut output = [0xa5; MAX_FRAME_LEN + 1];

    assert_eq!(frame.encoded_len(), Ok(MAX_FRAME_LEN));
    assert_eq!(frame.encode(&mut output), Ok(MAX_FRAME_LEN));
    assert_eq!(&output[..5], &[0x03, 0xff, 0x20, 0xff, 0x01]);
    assert_eq!(&output[5..MAX_FRAME_LEN - 1], &payload);
    assert_eq!(output[MAX_FRAME_LEN - 1], 0x22);
    assert_eq!(output[MAX_FRAME_LEN], 0xa5);
    assert_eq!(decode_prefix(&output), Ok((frame, MAX_FRAME_LEN)));
}

#[test]
fn preserves_output_if_encoding_fails() {
    let mut output = [0xa5; MIN_FRAME_LEN];
    let frame = event(Payload::new(Some(PayloadType::U8), &[42]).unwrap());
    assert_eq!(
        frame.encode(&mut output),
        Err(Error::OutputTooShort { needed: 7 })
    );
    assert_eq!(output, [0xa5; MIN_FRAME_LEN]);

    let bytes = [0; MAX_FRAME_LEN - MIN_FRAME_LEN + 1];
    let oversized = event(Payload::new(Some(PayloadType::U8), &bytes).unwrap());
    assert_eq!(oversized.encode(&mut output), Err(Error::FrameTooLong));
    assert_eq!(output, [0xa5; MIN_FRAME_LEN]);

    let untyped = event(Payload::new(None, &[]).unwrap());
    assert_eq!(untyped.encode(&mut output), Err(Error::MissingTimestamp));
    assert_eq!(output, [0xa5; MIN_FRAME_LEN]);
}

fn event(payload: Payload<'_>) -> Frame<'_> {
    Frame {
        message_type: MessageType {
            kind: MessageKind::Event,
            error: false,
        },
        address: 0x20,
        port: LOCAL_PORT,
        timestamp: None,
        payload,
    }
}
