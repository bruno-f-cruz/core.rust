use harp_device::{Applied, Dispatcher, Handlers, Register, Response};
use harp_protocol::{
    Error, Frame, MessageKind, MessageType, Payload, PayloadType, Timestamp, decode_prefix,
};

const NOW: Timestamp = Timestamp {
    seconds: 7,
    ticks: 3,
};

struct State {
    value: u8,
    calls: usize,
}

fn write(state: &mut State, value: u8) -> Applied<u8> {
    state.calls += 1;
    state.value = value;
    value.into()
}

#[test]
fn malformed_and_valid_dispatch_combinations_preserve_state_and_boundaries() {
    let handlers = Handlers::new(None, Some(write));
    let registers = [Register::new(42, &handlers)];
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let data = [0x34, 0x12];
    let payloads = [
        Payload::new(None, &[]).unwrap(),
        Payload::new(Some(PayloadType::U8), &[]).unwrap(),
        Payload::new(Some(PayloadType::U8), &data[..1]).unwrap(),
        Payload::new(Some(PayloadType::U8), &data).unwrap(),
        Payload::new(Some(PayloadType::U16), &data).unwrap(),
    ];
    for kind in [MessageKind::Read, MessageKind::Write, MessageKind::Event] {
        for error in [false, true] {
            for address in [42, 41] {
                for port in [255, 0] {
                    for payload in payloads {
                        let request = Frame {
                            message_type: MessageType { kind, error },
                            address,
                            port,
                            timestamp: payload.element_type().is_none().then_some(NOW),
                            payload,
                        };
                        check_request(&dispatcher, request);
                    }
                }
            }
        }
    }
}

fn check_request(dispatcher: &Dispatcher<'_, State>, request: Frame<'_>) {
    let kind = request.message_type.kind;
    let ignored = request.port != 255 || request.message_type.error || kind == MessageKind::Event;
    let accepted = !ignored
        && request.address == 42
        && kind == MessageKind::Write
        && request.payload.element_type() == Some(PayloadType::U8)
        && request.payload.len() == 1;
    let applied = if accepted {
        request.payload.as_bytes()[0]
    } else {
        9
    };
    let needed = if accepted { 13 } else { 12 };
    for muted in [false, true] {
        for capacity in 0..=15 {
            let executes = accepted && (muted || capacity >= needed);
            let mut state = State { value: 9, calls: 0 };
            let mut output = [0xa5; 15];
            let buffer = &mut output[..capacity];
            let result = dispatcher.dispatch(request, &mut state, || NOW, muted, buffer);
            assert_eq!(state.calls, usize::from(executes));
            assert_eq!(state.value, if executes { applied } else { 9 });
            if ignored {
                assert_eq!(result, Ok(Response::Ignored));
            } else if muted {
                assert_eq!(result, Ok(Response::Muted));
            } else if capacity < needed {
                assert_eq!(result, Err(Error::OutputTooShort { needed }));
            } else {
                let Ok(Response::Reply(bytes)) = result else {
                    panic!("expected reply for {request:?}");
                };
                let (reply, used) = decode_prefix(bytes).unwrap();
                assert_eq!(used, needed);
                assert_eq!(used, bytes.len());
                assert_eq!(reply.message_type.error, !accepted);
                assert_eq!(reply.message_type.kind, kind);
                assert_eq!(reply.address, request.address);
                assert_eq!(reply.timestamp, Some(NOW));
                let expected: &[u8] = if accepted { &[applied] } else { &[] };
                assert_eq!(reply.payload.as_bytes(), expected);
                assert!(output[needed..].iter().all(|&b| b == 0xa5));
                continue;
            }
            assert_eq!(output, [0xa5; 15]);
        }
    }
}

#[test]
fn seeded_mutations_of_decoded_requests() {
    let handlers = Handlers::new(None, Some(write));
    let registers = [Register::new(42, &handlers)];
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut seed = 0xa4e1_2345_u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as u8
    };
    for _ in 0..4096 {
        // Start with a local U8 write. Perturb a header or data field and
        // repair the checksum to exercise dispatch beyond codec validation.
        let mut bytes = [2, 5, 42, 255, 1, next(), 0];
        let index = usize::from(next()) % 6;
        bytes[index] ^= next();
        bytes[6] = bytes[..6].iter().copied().fold(0, u8::wrapping_add);
        if let Ok((request, _)) = decode_prefix(&bytes) {
            check_request(&dispatcher, request);
        }
    }
}
