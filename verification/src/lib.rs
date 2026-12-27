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

#[cfg(kani)]
mod dispatch_proof {
    use harp_device::{Applied, Dispatcher, Handlers, Register, Response};
    use harp_protocol::{Error, Frame, MessageKind, MessageType, Payload, PayloadType, Timestamp};

    struct State {
        value: u8,
        reads: u8,
        writes: u8,
    }

    fn read(state: &mut State) -> Applied<u8> {
        state.reads += 1;
        state.value.into()
    }

    fn write(state: &mut State, value: u8) -> Applied<u8> {
        state.writes += 1;
        state.value = value;
        value.into()
    }

    const NOW: Timestamp = Timestamp {
        seconds: 0,
        ticks: 0,
    };

    #[kani::proof]
    #[kani::unwind(18)]
    fn dispatch_rejects_invalid_requests_and_invokes_once() {
        let readable: bool = kani::any();
        let writable: bool = kani::any();
        let handlers = Handlers::new(readable.then_some(read), writable.then_some(write));
        let registers = [Register::new(42, &handlers)];
        let dispatcher = Dispatcher::new(&registers).unwrap();
        let address: u8 = kani::any();
        let port: u8 = kani::any();
        let error: bool = kani::any();
        let kind = match kani::any::<u8>() % 3 {
            0 => MessageKind::Read,
            1 => MessageKind::Write,
            _ => MessageKind::Event,
        };
        let typed: bool = kani::any();
        let payload_len = usize::from(kani::any::<bool>());
        let data = [kani::any::<u8>()];
        let payload = if typed {
            Payload::new(Some(PayloadType::U8), &data[..payload_len]).unwrap()
        } else {
            Payload::new(None, &[]).unwrap()
        };
        let request = Frame {
            message_type: MessageType { kind, error },
            address,
            port,
            timestamp: (!typed).then_some(NOW),
            payload,
        };
        let muted: bool = kani::any();
        let capacity: usize = kani::any();
        kani::assume(capacity <= 13);
        let mut output = [0xa5; 13];
        let mut state = State {
            value: kani::any(),
            reads: 0,
            writes: 0,
        };
        let initial = state.value;
        let ignored = port != 255 || error || kind == MessageKind::Event;
        let valid = !ignored && address == 42 && typed;
        let read_shape = payload_len == 0 || data[0] == 0;
        let reads = valid && kind == MessageKind::Read && readable && read_shape;
        let writes = valid && kind == MessageKind::Write && writable && payload_len == 1;
        let needed = if reads || writes { 13 } else { 12 };
        let ready = muted || capacity >= needed;
        let result =
            dispatcher.dispatch(request, &mut state, || NOW, muted, &mut output[..capacity]);
        assert_eq!(state.reads, u8::from(reads && ready));
        assert_eq!(state.writes, u8::from(writes && ready));
        let expected = if writes && ready { data[0] } else { initial };
        assert_eq!(state.value, expected);
        if ignored {
            assert_eq!(result, Ok(Response::Ignored));
        } else if muted {
            assert_eq!(result, Ok(Response::Muted));
        } else if !ready {
            assert_eq!(result, Err(Error::OutputTooShort { needed }));
        } else {
            let Ok(Response::Reply(bytes)) = result else {
                panic!("missing reply");
            };
            assert_eq!(bytes.len(), needed);
            assert_eq!(bytes[0] & 8 != 0, !(reads || writes));
            return;
        }
        assert_eq!(output, [0xa5; 13]);
    }
}
