use harp_protocol::{MessageKind, PayloadType, decode_prefix};

use super::*;
use crate::events::EventQueue;

#[test]
fn defaults_and_writes_report_mode_and_flags() {
    let mut control = OperationControl::default();
    assert_eq!(control.read(), 0xe4);
    assert_eq!(control.mode(), OperationMode::Standby);
    assert!(!control.allows_events());
    assert!(!control.replies_muted());
    assert!(control.visual_indicators_enabled());
    assert!(control.operation_led_enabled());

    let applied = control.write(0x31).unwrap();
    assert_eq!(applied.value, 0x31);
    assert_eq!(control.read(), 0x31);
    assert_eq!(control.mode(), OperationMode::Active);
    assert!(control.allows_events());
    assert!(control.replies_muted());
    assert!(control.visual_indicators_enabled());
    assert!(!control.operation_led_enabled());
}

#[test]
fn reserved_and_speed_modes_leave_state_intact() {
    let mut control = OperationControl::new();
    control.write(0x05).unwrap();
    let before = control;
    for (value, mode) in [(0x1a, 2), (0x1b, 3)] {
        assert_eq!(control.write(value), Err(UnsupportedMode(mode)));
        assert_eq!(control, before);
    }
}

#[test]
fn each_dump_write_requests_one_action_without_latching_the_bit() {
    let mut control = OperationControl::new();
    let expected = AppliedOperation {
        value: 0x11,
        dump_requested: true,
        discard_events: false,
    };
    assert_eq!(control.write(0x19), Ok(expected));
    assert_eq!(control.read(), 0x11);
    assert_eq!(control.write(0x19), Ok(expected));
    assert!(!control.write(0x11).unwrap().dump_requested);
}

#[test]
fn standby_and_disconnect_disable_events() {
    let mut control = OperationControl::new();
    assert_eq!(control.heartbeat(false), 0);
    assert_eq!(control.heartbeat(true), 1);
    assert_eq!(control.periodic_event(14, true), None);

    assert!(!control.write(0xe5).unwrap().discard_events);
    assert_eq!(control.heartbeat(false), 2);
    assert_eq!(control.heartbeat(true), 3);
    assert!(control.write(0xe4).unwrap().discard_events);
    assert_eq!(control.periodic_event(15, true), None);
    assert!(!control.write(0xe4).unwrap().discard_events);

    control.write(0xf5).unwrap();
    control.disconnect();
    assert_eq!(control.mode(), OperationMode::Standby);
    assert_eq!(control.read(), 0xf4);
    assert!(!control.allows_events());
    assert_eq!(control.periodic_event(16, true), None);
    control.write(0x01).unwrap();
    assert_eq!(control.periodic_event(17, true), None);
}

#[test]
fn heartbeat_write_and_second_boundary_produce_the_golden_event() {
    let mut control = OperationControl::new();
    let (request, _) = decode_prefix(&[0x02, 0x05, 0x0a, 0xff, 0x01, 0xe5, 0xf6]).unwrap();
    assert_eq!(request.address, CONTROL_ADDRESS);
    assert_eq!(request.message_type.kind, MessageKind::Write);
    assert_eq!(request.payload.element_type(), Some(PayloadType::U8));
    assert_eq!(
        control.write(request.payload.as_bytes()[0]).unwrap().value,
        0xe5,
    );

    let mut events = EventQueue::<_, 1>::new();
    events
        .push(control.periodic_event(14, true).unwrap())
        .unwrap();
    let mut output = [0; 14];
    let len = events.front().unwrap().encode(&mut output).unwrap();
    assert_eq!(len, output.len());
    assert_eq!(
        output,
        [
            0x03, 0x0c, 0x12, 0xff, 0x12, 0x0e, 0, 0, 0, 0, 0, 0x03, 0, 0x43
        ],
    );
}

#[test]
fn periodic_flags_select_the_event_independently_of_reply_mute() {
    let mut control = OperationControl::new();
    control.write(0x15).unwrap();
    assert!(control.replies_muted());
    assert!(matches!(
        control.periodic_event(14, false),
        Some(PeriodicEvent::Heartbeat(Event { value: 2, .. }))
    ));

    control.write(0x81).unwrap();
    let event = control.periodic_event(u32::MAX, false).unwrap();
    assert!(matches!(event, PeriodicEvent::Alive(_)));
    let mut output = [0; 16];
    let len = event.encode(&mut output).unwrap();
    assert_eq!(len, output.len());
    assert_eq!(
        output,
        [
            3, 14, 8, 255, 20, 255, 255, 255, 255, 0, 0, 255, 255, 255, 255, 36
        ],
    );
}
