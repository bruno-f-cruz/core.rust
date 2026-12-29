use super::*;
use harp_device::timing::ClockRole;
use harp_protocol::{MessageKind, decode_prefix};

const READ_APP: [u8; 6] = [1, 4, 32, 255, 2, 38];
const WRITE_APP: [u8; 8] = [2, 6, 32, 255, 2, 0x34, 0x12, 0x6f];
const ACTIVE: [u8; 7] = [2, 5, 10, 255, 1, 0xe5, 0xf6];
const DUMP: [u8; 7] = [2, 5, 10, 255, 1, 0xed, 0xfe];

fn exchange<'a>(device: &'a mut Device, request: &[u8], now_us: u64) -> &'a [u8] {
    let (last, prefix) = request.split_last().unwrap();
    for &byte in prefix {
        assert!(device.receive(byte, now_us).is_none());
    }
    device.receive(*last, now_us).expect("complete reply")
}

#[test]
fn split_application_write_and_read_are_encoded_on_the_wire() {
    let mut device = Device::new(0);
    for &byte in &WRITE_APP[..4] {
        assert!(device.receive(byte, 0).is_none());
    }
    let reply = exchange(&mut device, &WRITE_APP[4..], 32);
    assert_eq!(
        reply,
        &[2, 12, 32, 255, 18, 0, 0, 0, 0, 1, 0, 0x34, 0x12, 0x86]
    );

    let reply = exchange(&mut device, &READ_APP, 64);
    assert_eq!(
        reply,
        &[1, 12, 32, 255, 18, 0, 0, 0, 0, 2, 0, 0x34, 0x12, 0x86]
    );
}

#[test]
fn bad_checksum_is_ignored_and_idle_discards_a_partial_frame() {
    let mut device = Device::new(0);
    let (initial, _) = decode_prefix(exchange(&mut device, &READ_APP, 0)).unwrap();
    let initial: [u8; 2] = initial.payload.as_bytes().try_into().unwrap();
    let mut corrupted = WRITE_APP;
    corrupted[7] ^= 1;
    for byte in corrupted {
        assert!(device.receive(byte, 0).is_none());
    }
    let (frame, _) = decode_prefix(exchange(&mut device, &READ_APP, 100_001)).unwrap();
    assert_eq!(frame.payload.as_bytes(), &initial);

    for &byte in &WRITE_APP[..4] {
        assert!(device.receive(byte, 100_100).is_none());
    }
    let (frame, _) = decode_prefix(exchange(&mut device, &READ_APP, 200_101)).unwrap();
    assert_eq!(frame.address, 32);
    assert_eq!(frame.payload.as_bytes(), &initial);
}

#[test]
fn dump_follows_the_write_reply_and_periodic_heartbeat_is_captured() {
    let mut device = Device::new(0);
    assert!(device.periodic(0).is_none());
    let (write, _) = decode_prefix(exchange(&mut device, &DUMP, 32)).unwrap();
    assert_eq!(write.message_type.kind, MessageKind::Write);
    assert_eq!(write.address, 10);
    assert_eq!(write.payload.as_bytes(), &[0xe5]);

    let mut previous = None;
    let mut seen = [false; 3];
    while let Some(reply) = device.next_dump(64) {
        let (frame, _) = decode_prefix(reply).unwrap();
        assert_eq!(frame.message_type.kind, MessageKind::Read);
        assert!(!frame.message_type.error);
        assert!(previous.is_none_or(|address| address < frame.address));
        previous = Some(frame.address);
        match frame.address {
            10 => {
                assert_eq!(frame.payload.as_bytes(), &[0xe5]);
                seen[0] = true;
            }
            18 => seen[1] = true,
            32 => seen[2] = true,
            _ => {}
        }
    }
    assert_eq!(seen, [true; 3]);

    assert!(device.periodic(999_999).is_none());
    let (event, _) = decode_prefix(device.periodic(1_000_032).unwrap()).unwrap();
    assert_eq!(event.address, 18);
    assert_eq!(event.message_type.kind, MessageKind::Event);
    assert_eq!(event.payload.as_bytes(), &[2, 0]);
    let timestamp = event.timestamp.unwrap();
    assert_eq!((timestamp.seconds, timestamp.ticks), (1, 0));
    assert!(device.periodic(1_000_064).is_none());
}

#[test]
fn reset_and_bootloader_actions_are_taken_once_after_the_reply() {
    let mut device = Device::new(0);
    assert!(device.take_action().is_none());
    for (command, expected) in [(1u8, Action::Reboot), (32, Action::Bootloader)] {
        let request = [2, 5, 11, 255, 1, command, 18 + command];
        for &byte in &request[..6] {
            assert!(device.receive(byte, 32).is_none());
            assert!(device.take_action().is_none());
        }
        let reply = device.receive(request[6], 32).unwrap();
        let (frame, _) = decode_prefix(reply).unwrap();
        assert_eq!(frame.address, 11);
        assert_eq!(frame.message_type.kind, MessageKind::Write);
        assert!(!frame.message_type.error);
        assert!(matches!(
            (device.take_action(), expected),
            (Some(Action::Reboot), Action::Reboot) | (Some(Action::Bootloader), Action::Bootloader)
        ));
        assert!(device.take_action().is_none());
    }
}

#[test]
fn disconnect_abandons_dump_and_partial_input_and_enters_standby() {
    let mut device = Device::new(0);
    exchange(&mut device, &DUMP, 0);
    for &byte in &WRITE_APP[..4] {
        assert!(device.receive(byte, 1).is_none());
    }
    device.disconnect();
    assert!(device.next_dump(1).is_none());
    let (frame, _) = decode_prefix(exchange(&mut device, &READ_APP, 1)).unwrap();
    assert_eq!(frame.address, 32);
    assert!(device.periodic(1_000_000).is_none());
    exchange(&mut device, &ACTIVE, 1_000_002);
    assert!(device.periodic(2_000_000).is_some());
}

#[test]
fn generated_client_reads_accept_zero_placeholders_without_writing() {
    let mut device = Device::new(0);
    exchange(&mut device, &WRITE_APP, 0);
    exchange(&mut device, &ACTIVE, 0);
    // Bonsai.Harp 3.6.1 FromPayload(Read, default) emits these first two frames.
    let cases: &[(&[u8], &[u8])] = &[
        (&[1, 6, 0, 255, 2, 0, 0, 8], &[0, 0]),
        (&[1, 8, 8, 255, 4, 0, 0, 0, 0, 20], &[42, 0, 0, 0]),
        (&[1, 6, 32, 255, 2, 0, 0, 40], &[0x34, 0x12]),
        (&[1, 5, 10, 255, 1, 0, 16], &[0xe5]),
        (&[1, 6, 18, 255, 2, 0, 0, 26], &[2, 0]),
    ];
    for &(request, expected) in cases {
        let bytes = exchange(&mut device, request, 42_000_000);
        let (frame, _) = decode_prefix(bytes).unwrap();
        assert!(!frame.message_type.error);
        assert_eq!(frame.message_type.kind, MessageKind::Read);
        assert_eq!(frame.payload.as_bytes(), expected);
    }
}

#[test]
fn external_sync_expires_and_changes_heartbeat_status() {
    let mut device = Device::new(0);
    exchange(&mut device, &ACTIVE, 0);
    device.synchronize(100, 42);
    let heartbeat = device.periodic(682).unwrap();
    let (frame, _) = decode_prefix(heartbeat).unwrap();
    assert_eq!(frame.timestamp.unwrap().seconds, 43);
    assert_eq!(frame.payload.as_bytes(), &[3, 0]);
    let heartbeat = device.periodic(2_000_682).unwrap();
    let (frame, _) = decode_prefix(heartbeat).unwrap();
    assert_eq!(frame.payload.as_bytes(), &[2, 0]);
}

#[test]
fn late_sync_does_not_duplicate_a_heartbeat() {
    let mut device = Device::new(0);
    exchange(&mut device, &ACTIVE, 0);
    device.synchronize(100, 42);
    assert!(device.periodic(682).is_some());
    assert!(device.periodic(1_000_682).is_some());
    device.synchronize(1_000_900, 43);
    assert!(device.periodic(1_001_000).is_none());
    assert!(device.periodic(1_001_482).is_none());
    assert!(device.periodic(2_001_482).is_some());
}

fn clock_frame(device: &Device, now_us: u64) -> (u64, u32) {
    let code = device.next_clock_frame(now_us).unwrap();
    assert_eq!(code.bytes[..2], [0xAA, 0xAF]);
    let second = u32::from_le_bytes(code.bytes[2..].try_into().unwrap());
    (code.start_us, second)
}

#[test]
fn devices_send_no_clock_by_default() {
    let mut device = Device::new(0);
    device.synchronize(100, 42);
    assert_eq!(device.clock_role(), None);
    assert!(device.next_clock_frame(200).is_none());
    device.enable_clock_output(ClockRole::Off);
    assert!(device.next_clock_frame(200).is_none());
}

#[test]
fn generator_sends_each_elapsing_second_once() {
    let mut device = Device::new(0);
    device.enable_clock_output(ClockRole::Generate);
    let start = 1_000_000 - 1_172;
    assert_eq!(clock_frame(&device, 0), (start, 0));
    assert_eq!(clock_frame(&device, start - 1), (start, 0));
    assert_eq!(clock_frame(&device, start), (start + 1_000_000, 1));
    assert_eq!(clock_frame(&device, 1_000_000), (start + 1_000_000, 1));

    // External time codes are ignored and the heartbeat reports sync.
    device.synchronize(1_000_100, 90);
    assert_eq!(clock_frame(&device, 1_000_200), (start + 1_000_000, 1));
    exchange(&mut device, &ACTIVE, 1_000_300);
    let (frame, _) = decode_prefix(device.periodic(9_000_000).unwrap()).unwrap();
    assert_eq!(frame.payload.as_bytes(), &[3, 0]);
}

#[test]
fn a_receiver_of_generated_frames_matches_the_generator() {
    let mut generator = Device::new(123);
    generator.enable_clock_output(ClockRole::Generate);
    let mut receiver = Device::new(0);
    let (start_us, second) = clock_frame(&generator, 5_000_000);
    // The final byte starts after five characters. Its RX interrupt is 90 us in.
    receiver.synchronize(start_us + 500 + 90, second);
    for now_us in [start_us + 600, start_us + 1_172, start_us + 900_000] {
        assert_eq!(receiver.capture(now_us), generator.capture(now_us));
    }
}

#[test]
fn repeater_sends_only_while_synchronized() {
    let mut device = Device::new(0);
    device.enable_clock_output(ClockRole::Repeat);
    assert!(device.next_clock_frame(0).is_none());
    device.synchronize(100, 42);
    assert_eq!(clock_frame(&device, 100), (1_000_682 - 1_172, 43));
    assert!(device.next_clock_frame(2_000_099).is_some());
    assert!(device.next_clock_frame(2_000_100).is_none());
}

#[test]
fn clock_frames_wrap_with_the_counter_and_harp_second() {
    let mut device = Device::new(u64::MAX - 999_999);
    device.enable_clock_output(ClockRole::Repeat);
    device.synchronize(u64::MAX - 581, u32::MAX - 1);
    assert_eq!(
        clock_frame(&device, u64::MAX),
        (1_000_000 - 1_172, u32::MAX)
    );
    assert_eq!(clock_frame(&device, 998_828), (2_000_000 - 1_172, 0));
}
