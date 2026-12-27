use core::cell::Cell;

use harp_protocol::{MessageType, decode_prefix};

use super::*;

const PROCESSING_TIME: Timestamp = Timestamp {
    seconds: 14,
    ticks: 1,
};
const ACTION_START: Timestamp = Timestamp {
    seconds: 13,
    ticks: 31_249,
};

#[derive(Default)]
struct State {
    reads: usize,
    writes: usize,
    limit: u16,
    output: [i16; 3],
}

fn read_limit(state: &mut State) -> Applied<u16> {
    state.reads += 1;
    state.limit.into()
}

fn write_limit(state: &mut State, value: u16) -> Applied<u16> {
    state.writes += 1;
    state.limit = value.min(100);
    state.limit.into()
}

fn start(state: &mut State, value: [i16; 3]) -> Applied<[i16; 3]> {
    state.writes += 1;
    state.output = value;
    Applied::at(value, ACTION_START)
}

fn request(kind: MessageKind, address: u8, element_type: PayloadType, bytes: &[u8]) -> Frame<'_> {
    Frame {
        message_type: MessageType { kind, error: false },
        address,
        port: LOCAL_PORT,
        timestamp: None,
        payload: Payload::new(Some(element_type), bytes).unwrap(),
    }
}

fn reply(response: Response<'_>) -> &[u8] {
    match response {
        Response::Reply(bytes) => bytes,
        _ => panic!("expected encoded reply"),
    }
}

#[test]
fn typed_reads_and_transformed_writes_return_current_value() {
    let handlers = Handlers::new(Some(read_limit), Some(write_limit));
    let registers = [Register::new(32, &handlers)];
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = State::default();
    let mut output = [0; MAX_FRAME_LEN];

    let value = 125_u16.to_le_bytes();
    let write = request(MessageKind::Write, 32, PayloadType::U16, &value);
    let bytes = reply(
        dispatcher
            .dispatch(write, &mut state, || PROCESSING_TIME, false, &mut output)
            .unwrap(),
    );
    assert_eq!(
        bytes,
        [2, 12, 32, 255, 0x12, 14, 0, 0, 0, 1, 0, 100, 0, 178]
    );
    assert_eq!(state.writes, 1);

    let read = request(MessageKind::Read, 32, PayloadType::U16, &[]);
    let bytes = reply(
        dispatcher
            .dispatch(read, &mut state, || PROCESSING_TIME, false, &mut output)
            .unwrap(),
    );
    assert_eq!(
        bytes,
        [1, 12, 32, 255, 0x12, 14, 0, 0, 0, 1, 0, 100, 0, 177]
    );
    assert_eq!((state.limit, state.reads, state.writes), (100, 1, 1));
}

#[test]
fn write_only_array_replies_with_applied_value_and_explicit_start_time() {
    let handlers = Handlers::new(None, Some(start));
    let registers = [Register::new(42, &handlers)];
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = State::default();
    let mut output = [0; 18];
    let value = [0x00, 0x80, 0xff, 0xff, 0x00, 0x01];
    let mut request = request(MessageKind::Write, 42, PayloadType::S16, &value);
    request.timestamp = Some(PROCESSING_TIME);

    let bytes = reply(
        dispatcher
            .dispatch(
                request,
                &mut state,
                || panic!("handler supplied the start time"),
                false,
                &mut output,
            )
            .unwrap(),
    );
    let (frame, used) = decode_prefix(bytes).unwrap();
    assert_eq!(used, bytes.len());
    assert_eq!(frame.timestamp, Some(ACTION_START));
    assert_eq!(frame.payload.element_type(), Some(PayloadType::S16));
    assert_eq!(frame.payload.as_bytes(), &value);
    assert_eq!(state.output, [i16::MIN, -1, 256]);
    assert_eq!(state.writes, 1);
}

#[test]
fn direction_port_access_type_and_shape_are_checked_before_handlers() {
    let read_only = Handlers::new(Some(read_limit), None);
    let write_only = Handlers::new(None, Some(write_limit));
    let event_only = Handlers::<State, u8>::new(None, None);
    let registers = [
        Register::new(32, &read_only),
        Register::new(33, &write_only),
        Register::new(34, &event_only),
    ];
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = State::default();
    let mut output = [0; 12];
    let calls = Cell::new(0);
    let clock = || {
        calls.set(calls.get() + 1);
        PROCESSING_TIME
    };

    let typed_read = request(MessageKind::Read, 32, PayloadType::U16, &[]);
    let mut error_flagged = typed_read;
    error_flagged.message_type.error = true;
    let mut nonlocal = typed_read;
    nonlocal.port = 1;
    let event = request(MessageKind::Event, 32, PayloadType::U16, &[1, 0]);
    for frame in [error_flagged, nonlocal, event] {
        assert_eq!(
            dispatcher.dispatch(frame, &mut state, clock, false, &mut output),
            Ok(Response::Ignored)
        );
    }
    assert_eq!(calls.get(), 0);

    let mut timestamp_only_read = typed_read;
    timestamp_only_read.timestamp = Some(PROCESSING_TIME);
    timestamp_only_read.payload = Payload::new(None, &[]).unwrap();
    let rejected = [
        request(MessageKind::Read, 33, PayloadType::U16, &[]),
        request(MessageKind::Write, 32, PayloadType::U16, &[1, 0]),
        request(MessageKind::Read, 34, PayloadType::U8, &[]),
        request(MessageKind::Read, 35, PayloadType::U8, &[]),
        request(MessageKind::Read, 32, PayloadType::S16, &[]),
        request(MessageKind::Read, 32, PayloadType::U16, &[1, 0]),
        request(MessageKind::Write, 33, PayloadType::U8, &[1, 2]),
        request(MessageKind::Write, 33, PayloadType::U16, &[]),
        request(MessageKind::Write, 33, PayloadType::U16, &[1, 0, 2, 0]),
        timestamp_only_read,
    ];
    for frame in rejected {
        let bytes = reply(
            dispatcher
                .dispatch(frame, &mut state, clock, false, &mut output)
                .unwrap(),
        );
        let (encoded, used) = decode_prefix(bytes).unwrap();
        assert_eq!(used, 12);
        assert!(encoded.message_type.error);
        assert_eq!(encoded.message_type.kind, frame.message_type.kind);
        assert_eq!(encoded.address, frame.address);
        assert_eq!(encoded.port, LOCAL_PORT);
        assert_eq!(encoded.timestamp, Some(PROCESSING_TIME));
        assert_eq!(encoded.payload.element_type(), frame.payload.element_type());
        assert!(encoded.payload.is_empty());
    }
    assert_eq!(calls.get(), rejected.len());
    assert_eq!((state.reads, state.writes), (0, 0));
}

#[test]
fn mute_suppresses_success_and_error_replies_but_executes_valid_requests() {
    let handlers = Handlers::new(Some(read_limit), Some(write_limit));
    let registers = [Register::new(32, &handlers)];
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = State::default();

    for frame in [
        request(MessageKind::Write, 32, PayloadType::U16, &[99, 0]),
        request(MessageKind::Read, 32, PayloadType::U16, &[]),
        request(MessageKind::Write, 32, PayloadType::U16, &[]),
    ] {
        assert_eq!(
            dispatcher.dispatch(
                frame,
                &mut state,
                || panic!("muted replies do not need a timestamp"),
                true,
                &mut [],
            ),
            Ok(Response::Muted),
        );
    }
    assert_eq!((state.limit, state.reads, state.writes), (99, 1, 1));
}

#[test]
fn forbidden_read_uses_the_typed_empty_error_frame() {
    let handlers = Handlers::<State, u8>::new(None, Some(|_, value| value.into()));
    let registers = [Register::new(42, &handlers)];
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = State::default();
    let mut output = [0xff; 12];
    let read = request(MessageKind::Read, 42, PayloadType::U8, &[]);

    assert_eq!(
        dispatcher.dispatch(
            read,
            &mut state,
            || panic!("no capacity to reply"),
            false,
            &mut output[..11],
        ),
        Err(Error::OutputTooShort { needed: 12 }),
    );
    assert_eq!(output, [0xff; 12]);

    let bytes = reply(
        dispatcher
            .dispatch(read, &mut state, || PROCESSING_TIME, false, &mut output)
            .unwrap(),
    );
    assert_eq!(bytes, [9, 10, 42, 255, 0x11, 14, 0, 0, 0, 1, 0, 0x5c]);
}

#[test]
fn insufficient_capacity_prevents_effects_and_transport_resumes_from_encoded_bytes() {
    let handlers = Handlers::new(Some(read_limit), Some(write_limit));
    let registers = [Register::new(32, &handlers)];
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = State::default();
    let write = request(MessageKind::Write, 32, PayloadType::U16, &[7, 0]);
    let mut short_buffer = [0xff; 13];
    let calls = Cell::new(0);
    let clock = || {
        calls.set(calls.get() + 1);
        PROCESSING_TIME
    };

    assert_eq!(
        dispatcher.dispatch(write, &mut state, clock, false, &mut short_buffer),
        Err(Error::OutputTooShort { needed: 14 }),
    );
    assert_eq!(short_buffer, [0xff; 13]);
    assert_eq!((state.limit, state.writes, calls.get()), (0, 0, 0));

    let mut output = [0xff; 15];
    let bytes = reply(
        dispatcher
            .dispatch(write, &mut state, clock, false, &mut output)
            .unwrap(),
    );
    let mut received = [0; 14];
    received[..4].copy_from_slice(&bytes[..4]); // First partial transfer.
    received[4..].copy_from_slice(&bytes[4..]); // Resume after transport recovers.
    assert_eq!(
        decode_prefix(&received).unwrap().0.payload.as_bytes(),
        &[7, 0]
    );
    assert_eq!(output[14], 0xff);
    assert_eq!((state.limit, state.writes, calls.get()), (7, 1, 1));
}

#[test]
fn table_rejects_duplicates_and_unencodable_fixed_shapes() {
    let u8_handlers = Handlers::<State, u8>::new(None, None);
    let empty = Handlers::<State, [u8; 0]>::new(None, None);
    let too_large = Handlers::<State, [u16; 123]>::new(None, None);
    let duplicates = [
        Register::new(32, &u8_handlers),
        Register::new(32, &u8_handlers),
    ];
    assert!(matches!(
        Dispatcher::new(&duplicates),
        Err(DefinitionError::DuplicateAddress(32))
    ));
    assert!(matches!(
        Dispatcher::new(&[Register::new(32, &empty)]),
        Err(DefinitionError::InvalidCount(32))
    ));
    assert!(matches!(
        Dispatcher::new(&[Register::new(32, &too_large)]),
        Err(DefinitionError::InvalidCount(32))
    ));
}

#[test]
fn maximum_timestamped_reply_fits_exactly() {
    let handlers = Handlers::new(None, Some(|_, bytes: [u8; 245]| bytes.into()));
    let registers = [Register::new(32, &handlers)];
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut output = [0; MAX_FRAME_LEN];
    let input = [0x81; 245];
    let write = request(MessageKind::Write, 32, PayloadType::U8, &input);

    let bytes = reply(
        dispatcher
            .dispatch(write, &mut (), || PROCESSING_TIME, false, &mut output)
            .unwrap(),
    );
    assert_eq!(bytes.len(), MAX_FRAME_LEN);
    let (frame, _) = decode_prefix(bytes).unwrap();
    assert_eq!(frame.payload.as_bytes(), &input);
}

#[test]
fn rejected_write_returns_empty_typed_error_once() {
    let handlers = Handlers::new(
        None,
        Some(|state: &mut State, _: u16| {
            state.writes += 1;
            Applied::error()
        }),
    );
    let registers = [Register::new(32, &handlers)];
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = State::default();
    let mut output = [0; MAX_FRAME_LEN];
    let write = request(MessageKind::Write, 32, PayloadType::U16, &[1, 0]);
    let bytes = reply(
        dispatcher
            .dispatch(write, &mut state, || PROCESSING_TIME, false, &mut output)
            .unwrap(),
    );
    let (frame, _) = decode_prefix(bytes).unwrap();
    assert!(frame.message_type.error);
    assert_eq!(frame.timestamp, Some(PROCESSING_TIME));
    assert_eq!(frame.payload.element_type(), Some(PayloadType::U16));
    assert!(frame.payload.is_empty());
    assert_eq!(state.writes, 1);
}

#[test]
fn reset_is_deferred_until_the_caller_handles_the_reply() {
    let registers = settings::registers();
    let dispatcher = Dispatcher::new(&registers).unwrap();
    let mut state = settings::Settings::fixed([0; 25], 0);
    let mut output = [0; MAX_FRAME_LEN];
    let write = request(
        MessageKind::Write,
        11,
        PayloadType::U8,
        &[settings::RST_DEF],
    );
    let bytes = reply(
        dispatcher
            .dispatch(write, &mut state, || PROCESSING_TIME, false, &mut output)
            .unwrap(),
    );
    let (frame, _) = decode_prefix(bytes).unwrap();
    assert!(!frame.message_type.error);
    assert_eq!(frame.payload.as_bytes(), &[settings::RST_DEF]);
    assert_eq!(state.take_action(), Some(settings::Action::Reboot));
    assert_eq!(state.take_action(), None);
}
