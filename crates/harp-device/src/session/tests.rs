use harp_protocol::decode_prefix;

use super::*;
use crate::operation::OperationMode;
use crate::{Applied, Handlers};

const TIME: Timestamp = Timestamp {
    seconds: 14,
    ticks: 1,
};

fn request(kind: MessageKind, address: u8, ty: PayloadType, bytes: &[u8]) -> Frame<'_> {
    Frame {
        message_type: MessageType { kind, error: false },
        address,
        port: LOCAL_PORT,
        timestamp: None,
        payload: Payload::new(Some(ty), bytes).unwrap(),
    }
}

fn reply(response: Response<'_>) -> Frame<'_> {
    let Response::Reply(bytes) = response else {
        panic!("expected a reply");
    };
    let (frame, len) = decode_prefix(bytes).unwrap();
    assert_eq!(len, bytes.len());
    assert_eq!(frame.timestamp, Some(TIME));
    frame
}

#[test]
fn active_request_matches_the_wire_fixture_and_standby_discards_events() {
    let request_bytes = [0x02, 0x05, 0x0a, 0xff, 0x01, 0xe5, 0xf6];
    let reply_bytes = [
        0x02, 0x0b, 0x0a, 0xff, 0x11, 0x0e, 0, 0, 0, 1, 0, 0xe5, 0x1b,
    ];
    let mut session = Session::new(&[]).unwrap();
    let mut output = [0xa5; 16];
    let (active, _) = decode_prefix(&request_bytes).unwrap();
    let outcome = session
        .dispatch(active, &mut (), || TIME, true, &mut output)
        .unwrap();
    assert_eq!(outcome.response, Response::Reply(&reply_bytes));
    assert_eq!(outcome.events, EventDisposition::Keep);
    assert_eq!(output[13..], [0xa5; 3]);
    assert_eq!(session.operation().mode(), OperationMode::Active);
    assert!(session.operation().allows_events());

    let standby = request(
        MessageKind::Write,
        CONTROL_ADDRESS,
        PayloadType::U8,
        &[0xe4],
    );
    let outcome = session
        .dispatch(standby, &mut (), || TIME, true, &mut output)
        .unwrap();
    assert_eq!(outcome.events, EventDisposition::Discard);
    assert_eq!(reply(outcome.response).payload.as_bytes(), &[0xe4]);
    assert_eq!(session.operation().mode(), OperationMode::Standby);
    assert!(!session.operation().allows_events());
}

#[test]
fn dump_follows_its_write_and_reads_only_available_registers_in_address_order() {
    let read_core = Handlers::new(Some(|_: &mut u8| Applied::from(0x130du16)), None);
    let read_app = Handlers::new(
        Some(|reads: &mut u8| {
            *reads += 1;
            Applied::from([*reads, 4, 5])
        }),
        None,
    );
    let write_only = Handlers::new(None, Some(|_: &mut u8, value: u8| value.into()));
    let event_only = Handlers::<u8, u8>::new(None, None);
    let registers = [
        Register::new(255, &read_app),
        Register::new(33, &write_only),
        Register::new(0, &read_core),
        Register::new(42, &event_only),
    ];
    let mut session = Session::new(&registers).unwrap();
    let mut reads = 0;
    let mut output = [0xa5; 16];
    let dump = request(
        MessageKind::Write,
        CONTROL_ADDRESS,
        PayloadType::U8,
        &[0xed],
    );
    assert_eq!(
        session.dispatch(
            dump,
            &mut reads,
            || panic!("short output"),
            true,
            &mut output[..12],
        ),
        Err(Error::OutputTooShort { needed: 13 }),
    );
    assert_eq!(output, [0xa5; 16]);
    assert_eq!(session.operation().read(), 0xe4);
    assert_eq!(
        session.next_dump_reply(&mut reads, || TIME, true, &mut output),
        Ok(None)
    );

    let outcome = session
        .dispatch(dump, &mut reads, || TIME, true, &mut output)
        .unwrap();
    let written = reply(outcome.response);
    assert_eq!(written.message_type.kind, MessageKind::Write);
    assert_eq!(written.payload.as_bytes(), &[0xe5]);
    assert_eq!(reads, 0);

    for (address, ty, value) in [
        (0, PayloadType::U16, &[0x0d, 0x13][..]),
        (10, PayloadType::U8, &[0xe5][..]),
        (18, PayloadType::U16, &[3, 0][..]),
        (255, PayloadType::U8, &[1, 4, 5][..]),
    ] {
        let needed = REPLY_HEADER_AND_CHECKSUM + value.len();
        output.fill(0xa5);
        assert_eq!(
            session.next_dump_reply(
                &mut reads,
                || panic!("short output"),
                true,
                &mut output[..needed - 1],
            ),
            Err(Error::OutputTooShort { needed }),
        );
        assert_eq!(output, [0xa5; 16]);
        assert_eq!(reads, 0);
        let encoded = session
            .next_dump_reply(&mut reads, || TIME, true, &mut output)
            .unwrap()
            .unwrap();
        let next = reply(Response::Reply(encoded));
        assert!(!next.message_type.error);
        assert_eq!(next.message_type.kind, MessageKind::Read);
        assert_eq!(next.address, address);
        assert_eq!(next.payload.element_type(), Some(ty));
        assert_eq!(next.payload.as_bytes(), value);
    }
    assert_eq!(reads, 1);
    assert_eq!(
        session.next_dump_reply(&mut reads, || TIME, true, &mut output),
        Ok(None)
    );
    assert_eq!(reads, 1);
}

#[test]
fn mute_at_entry_gates_the_write_and_the_entire_dump() {
    let write = Handlers::new(
        None,
        Some(|state: &mut u8, value: u8| {
            *state = value;
            value.into()
        }),
    );
    let registers = [Register::new(32, &write)];
    let mut session = Session::new(&registers).unwrap();
    let mut state = 0;
    let mut output = [0; 14];

    let mute_dump = request(
        MessageKind::Write,
        CONTROL_ADDRESS,
        PayloadType::U8,
        &[0x1d],
    );
    let outcome = session
        .dispatch(mute_dump, &mut state, || TIME, false, &mut output)
        .unwrap();
    assert_eq!(reply(outcome.response).payload.as_bytes(), &[0x15]);
    assert!(session.operation().replies_muted());
    for address in [CONTROL_ADDRESS, HEARTBEAT_ADDRESS] {
        let bytes = session
            .next_dump_reply(&mut state, || TIME, false, &mut output)
            .unwrap()
            .unwrap();
        assert_eq!(reply(Response::Reply(bytes)).address, address);
    }
    assert_eq!(
        session.next_dump_reply(&mut state, || TIME, false, &mut output),
        Ok(None)
    );

    let write = request(MessageKind::Write, 32, PayloadType::U8, &[42]);
    let outcome = session
        .dispatch(write, &mut state, || panic!("muted"), false, &mut [])
        .unwrap();
    assert_eq!(outcome.response, Response::Muted);
    assert_eq!(state, 42);

    let unmute_dump = request(
        MessageKind::Write,
        CONTROL_ADDRESS,
        PayloadType::U8,
        &[0x0c],
    );
    let outcome = session
        .dispatch(unmute_dump, &mut state, || panic!("muted"), false, &mut [])
        .unwrap();
    assert_eq!(outcome.response, Response::Muted);
    assert_eq!(outcome.events, EventDisposition::Discard);
    assert!(!session.operation().replies_muted());
    assert_eq!(
        session.next_dump_reply(&mut state, || TIME, false, &mut output),
        Ok(None)
    );

    let read = request(MessageKind::Read, CONTROL_ADDRESS, PayloadType::U8, &[]);
    let outcome = session
        .dispatch(read, &mut state, || TIME, false, &mut output)
        .unwrap();
    assert_eq!(reply(outcome.response).payload.as_bytes(), &[0x04]);
}

#[test]
fn heartbeat_errors_filters_and_disconnect_preserve_session_contract() {
    let mut session = Session::new(&[]).unwrap();
    let mut output = [0; 14];
    let heartbeat = request(MessageKind::Read, HEARTBEAT_ADDRESS, PayloadType::U16, &[]);
    let outcome = session
        .dispatch(heartbeat, &mut (), || TIME, true, &mut output)
        .unwrap();
    assert_eq!(reply(outcome.response).payload.as_bytes(), &[1, 0]);

    for invalid in [
        request(
            MessageKind::Write,
            CONTROL_ADDRESS,
            PayloadType::U8,
            &[0x1a],
        ),
        request(
            MessageKind::Write,
            CONTROL_ADDRESS,
            PayloadType::U8,
            &[0x1b],
        ),
        request(
            MessageKind::Write,
            CONTROL_ADDRESS,
            PayloadType::U8,
            &[0, 1],
        ),
        request(MessageKind::Read, CONTROL_ADDRESS, PayloadType::U8, &[1]),
        request(
            MessageKind::Write,
            HEARTBEAT_ADDRESS,
            PayloadType::U16,
            &[0, 0],
        ),
        request(MessageKind::Read, HEARTBEAT_ADDRESS, PayloadType::U8, &[]),
    ] {
        let outcome = session
            .dispatch(invalid, &mut (), || TIME, false, &mut output)
            .unwrap();
        let rejected = reply(outcome.response);
        assert!(rejected.message_type.error);
        assert_eq!(rejected.message_type.kind, invalid.message_type.kind);
        assert_eq!(rejected.address, invalid.address);
        assert_eq!(
            rejected.payload.element_type(),
            invalid.payload.element_type()
        );
        assert!(rejected.payload.is_empty());
        assert_eq!(session.operation().read(), 0xe4);
    }
    assert_eq!(
        session.next_dump_reply(&mut (), || TIME, true, &mut output),
        Ok(None)
    );

    let active = request(
        MessageKind::Write,
        CONTROL_ADDRESS,
        PayloadType::U8,
        &[0xe5],
    );
    for ignored in [
        Frame { port: 0, ..active },
        Frame {
            message_type: MessageType {
                kind: MessageKind::Write,
                error: true,
            },
            ..active
        },
        Frame {
            message_type: MessageType {
                kind: MessageKind::Event,
                error: false,
            },
            ..active
        },
    ] {
        let outcome = session
            .dispatch(ignored, &mut (), || panic!("ignored"), true, &mut [])
            .unwrap();
        assert_eq!(outcome.response, Response::Ignored);
        assert_eq!(session.operation().mode(), OperationMode::Standby);
    }

    let outcome = session
        .dispatch(active, &mut (), || TIME, false, &mut output)
        .unwrap();
    assert_eq!(reply(outcome.response).payload.as_bytes(), &[0xe5]);
    let outcome = session
        .dispatch(heartbeat, &mut (), || TIME, false, &mut output)
        .unwrap();
    assert_eq!(reply(outcome.response).payload.as_bytes(), &[2, 0]);
    let dump = request(
        MessageKind::Write,
        CONTROL_ADDRESS,
        PayloadType::U8,
        &[0xed],
    );
    let outcome = session
        .dispatch(dump, &mut (), || TIME, false, &mut output)
        .unwrap();
    assert_eq!(reply(outcome.response).payload.as_bytes(), &[0xe5]);
    assert_eq!(session.disconnect(), EventDisposition::Discard);
    assert_eq!(session.operation().read(), 0xe4);
    assert_eq!(
        session.next_dump_reply(&mut (), || TIME, true, &mut output),
        Ok(None)
    );
}

#[test]
fn session_rejects_collisions_with_builtin_addresses() {
    let handlers = Handlers::<(), u8>::new(None, None);
    for address in [CONTROL_ADDRESS, HEARTBEAT_ADDRESS] {
        let registers = [Register::new(address, &handlers)];
        assert!(matches!(
            Session::new(&registers),
            Err(DefinitionError::DuplicateAddress(conflict)) if conflict == address
        ));
    }
}

// The pinned Toolkit dump test checks only its embedded map through address 14.
#[test]
fn identity_dump_includes_all_four_v2_registers_and_legacy_mirrors() {
    use crate::identity::{self, Identity, SemanticVersion, Version};

    let protocol = SemanticVersion::new(2, 0, 0);
    let firmware = SemanticVersion::new(1, 2, 3);
    let hardware = SemanticVersion::new(4, 5, 6);
    let version = Version::new(protocol, firmware, hardware, *b"DEV");
    let mut state = Identity::new(1411, version);
    let registers = identity::registers();
    let mut session = Session::new(&registers).unwrap();
    let mut output = [0; 44];
    let dump = request(
        MessageKind::Write,
        CONTROL_ADDRESS,
        PayloadType::U8,
        &[0xed],
    );
    let outcome = session
        .dispatch(dump, &mut state, || TIME, true, &mut output)
        .unwrap();
    assert_eq!(
        reply(outcome.response).message_type.kind,
        MessageKind::Write
    );

    for address in [0, 1, 2, 3, 4, 5, 6, 7, 10, 15, 16, 17, 18, 19] {
        let bytes = session
            .next_dump_reply(&mut state, || TIME, true, &mut output)
            .unwrap()
            .unwrap();
        let frame = reply(Response::Reply(bytes));
        assert_eq!(frame.address, address);
        assert_eq!(frame.message_type.kind, MessageKind::Read);
        assert!(!frame.message_type.error);
        let payload = frame.payload.as_bytes();
        match address {
            15 => assert_eq!(payload, &[0]),
            16 => assert_eq!(payload, &[0; 16]),
            17 => assert_eq!(payload, &[0; 8]),
            18 => assert_eq!(payload, &[3, 0]),
            19 => assert_eq!(payload, &version.to_bytes()),
            _ => {}
        }
    }
    let end = session.next_dump_reply(&mut state, || TIME, true, &mut output);
    assert_eq!(end, Ok(None));
}
