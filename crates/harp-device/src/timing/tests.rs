use harp_protocol::{
    Frame, LOCAL_PORT, MessageKind, MessageType, Payload, PayloadType, decode_prefix,
};

use super::*;
use crate::{Dispatcher, Response};

struct Device {
    clock: ClockRegisters,
    counter_us: u64,
}

impl HasClock for Device {
    fn clock(&mut self) -> &mut ClockRegisters {
        &mut self.clock
    }

    fn counter_us(&self) -> u64 {
        self.counter_us
    }
}

fn at(seconds: u32, ticks: u16) -> Timestamp {
    Timestamp { seconds, ticks }
}

fn reply<'a>(
    device: &mut Device,
    address: u8,
    element: PayloadType,
    value: &[u8],
    output: &'a mut [u8],
) -> Frame<'a> {
    let kind = if value.is_empty() {
        MessageKind::Read
    } else {
        MessageKind::Write
    };
    let request = Frame {
        message_type: MessageType { kind, error: false },
        port: LOCAL_PORT,
        address,
        timestamp: None,
        payload: Payload::new(Some(element), value).unwrap(),
    };
    let definitions = registers();
    let dispatcher = Dispatcher::new(&definitions).unwrap();
    let fallback = at(999, 0);
    let response = dispatcher
        .dispatch(request, device, || fallback, false, output)
        .unwrap();
    let Response::Reply(bytes) = response else {
        panic!("request did not produce a reply");
    };
    let (frame, consumed) = decode_prefix(bytes).unwrap();
    assert_eq!(consumed, bytes.len());
    assert_eq!(frame.message_type.kind, kind);
    assert_eq!(frame.address, address);
    assert_eq!(frame.payload.element_type(), Some(element));
    frame
}

#[test]
fn timestamp_reads_and_seconds_write_capture_the_applied_value() {
    let mut device = Device {
        clock: ClockRegisters::new(100),
        counter_us: 1_000_099,
    };
    let mut output = [0; 16];

    let read = reply(&mut device, 8, PayloadType::U32, &[], &mut output);
    let timestamp = at(0, 31_249);
    assert!(!read.message_type.error);
    assert_eq!(read.payload.as_bytes(), &0u32.to_le_bytes());
    assert_eq!(read.timestamp, Some(timestamp));

    let read = reply(&mut device, 9, PayloadType::U16, &[], &mut output);
    assert!(!read.message_type.error);
    assert_eq!(read.payload.as_bytes(), &31_249u16.to_le_bytes());
    assert_eq!(read.timestamp, Some(timestamp));

    let write = reply(&mut device, 9, PayloadType::U16, &[0, 0], &mut output);
    assert!(write.message_type.error);
    assert!(write.payload.is_empty());
    assert_eq!(device.clock.capture(1_000_100), at(1, 0));

    let value = 42u32.to_le_bytes();
    let write = reply(&mut device, 8, PayloadType::U32, &value, &mut output);
    assert!(!write.message_type.error);
    assert_eq!(write.payload.as_bytes(), &value);
    assert_eq!(write.timestamp, Some(at(42, 0)));
    assert_eq!(device.clock.capture(device.counter_us + 32), at(42, 1));
}

#[test]
fn clock_configuration_controls_seconds_writes_without_routing() {
    let mut device = Device {
        clock: ClockRegisters::new(0),
        counter_us: 1_000_032,
    };
    let mut output = [0; 16];
    let read = reply(&mut device, 14, PayloadType::U8, &[], &mut output);
    assert_eq!(read.payload.as_bytes(), &[CLK_UNLOCK]);
    let timestamp = at(1, 1);
    assert_eq!(read.timestamp, Some(timestamp));

    let write = reply(
        &mut device,
        14,
        PayloadType::U8,
        &[CLK_LOCK | 0x3f],
        &mut output,
    );
    assert_eq!(write.payload.as_bytes(), &[CLK_LOCK]);
    assert_eq!(write.timestamp, Some(timestamp));
    assert!(device.clock.is_locked());

    for requested in [0, CLK_LOCK | CLK_UNLOCK, 0x3f] {
        let write = reply(&mut device, 14, PayloadType::U8, &[requested], &mut output);
        assert_eq!(write.payload.as_bytes(), &[CLK_LOCK]);
        assert!(device.clock.is_locked());
    }

    let value = 42u32.to_le_bytes();
    let write = reply(&mut device, 8, PayloadType::U32, &value, &mut output);
    assert!(!write.message_type.error);
    assert_eq!(write.payload.as_bytes(), &1u32.to_le_bytes());
    assert_eq!(write.timestamp, Some(timestamp));
    assert_eq!(device.clock.capture(device.counter_us + 32), at(1, 2));

    let write = reply(&mut device, 14, PayloadType::U8, &[CLK_UNLOCK], &mut output);
    assert_eq!(write.payload.as_bytes(), &[CLK_UNLOCK]);
    assert!(!device.clock.is_locked());
    let write = reply(&mut device, 8, PayloadType::U32, &value, &mut output);
    assert_eq!(write.payload.as_bytes(), &value);
}

#[test]
fn synchronization_works_while_controller_writes_are_locked() {
    let mut clock = ClockRegisters::new(0);
    clock.write_config(CLK_LOCK);
    let received_at = u64::MAX - 581;
    clock.synchronize(received_at, u32::MAX);
    assert!(clock.is_locked());
    assert_eq!(clock.capture(received_at), at(u32::MAX, 31_231));
    assert_eq!(clock.capture(u64::MAX), at(u32::MAX, 31_249));
    assert_eq!(clock.capture(0), at(0, 0));
}

#[test]
fn clock_output_roles_follow_configuration_writes() {
    const ABLE: u8 = REP_ABLE | GEN_ABLE;
    let mut clock = ClockRegisters::new(0);
    assert_eq!(clock.write_config(CLK_GEN), CLK_UNLOCK);
    assert_eq!(clock.role(), None);

    clock.enable_output(ClockRole::Off);
    assert_eq!(clock.config(), ABLE | CLK_UNLOCK);
    for (requested, applied) in [
        (CLK_GEN | CLK_LOCK, CLK_GEN | CLK_LOCK),
        // Both role bits preserve the role, and capability bits are read-only.
        (CLK_GEN | CLK_REP, CLK_GEN | CLK_LOCK),
        (CLK_GEN | ABLE, CLK_GEN | CLK_LOCK),
        // Repeating unlocks timestamp writes unless the request locks them.
        (CLK_REP, CLK_REP | CLK_UNLOCK),
        (CLK_REP | CLK_LOCK, CLK_REP | CLK_LOCK),
        (0, CLK_LOCK),
        (CLK_UNLOCK, CLK_UNLOCK),
    ] {
        assert_eq!(clock.write_config(requested), applied | ABLE);
        assert_eq!(clock.config(), applied | ABLE);
    }
}

#[test]
fn only_a_generator_ignores_external_time_codes() {
    for role in [ClockRole::Off, ClockRole::Repeat, ClockRole::Generate] {
        let mut clock = ClockRegisters::new(0);
        clock.enable_output(role);
        clock.synchronize(0, 41);
        let expected = if role == ClockRole::Generate { 0 } else { 42 };
        assert_eq!(clock.capture(582).seconds, expected);
    }
}
