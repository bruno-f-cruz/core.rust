use super::*;
use harp_device::time_code::{BAUD_RATES, PACKET_BITS, TimeCode};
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
fn repeater_follows_the_input_and_generates_no_frames() {
    let mut device = Device::new(0);
    device.enable_clock_output(ClockRole::Repeat);
    device.synchronize(100, 42);
    assert_eq!(device.capture(682).seconds, 43);
    assert!(device.next_clock_frame(700).is_none());
}

#[test]
fn clock_frames_wrap_with_the_counter_and_harp_second() {
    let mut device = Device::new(u64::MAX - 999_999);
    device.synchronize(u64::MAX - 581, u32::MAX - 1);
    device.enable_clock_output(ClockRole::Generate);
    assert_eq!(
        clock_frame(&device, u64::MAX),
        (1_000_000 - 1_172, u32::MAX)
    );
    assert_eq!(clock_frame(&device, 998_828), (2_000_000 - 1_172, 0));
}

fn time_code(device: &Device, now_us: u64) -> (u64, u32, u32) {
    let code = device.next_time_code(now_us).unwrap();
    (code.start_us, code.second, code.baud_rate)
}

/// Write the fixture's baud rate register. Returns the reply value, or `None`
/// for an error reply.
fn write_baud(device: &mut Device, rate: u32, now_us: u64) -> Option<u32> {
    let mut request = [2, 8, 33, 255, 4, 0, 0, 0, 0, 0];
    request[5..9].copy_from_slice(&rate.to_le_bytes());
    request[9] = request.iter().fold(0, |sum: u8, &b| sum.wrapping_add(b));
    baud_reply(exchange(device, &request, now_us))
}

fn read_baud(device: &mut Device, now_us: u64) -> u32 {
    baud_reply(exchange(device, &[1, 4, 33, 255, 4, 41], now_us)).unwrap()
}

fn baud_reply(reply: &[u8]) -> Option<u32> {
    let (frame, _) = decode_prefix(reply).unwrap();
    assert_eq!(frame.address, 33);
    let value = frame.payload.as_bytes().try_into().ok();
    assert_eq!(frame.message_type.error, value.is_none());
    value.map(u32::from_le_bytes)
}

#[test]
fn devices_send_no_time_code_by_default() {
    let mut device = Device::new(0);
    assert!(device.next_time_code(0).is_none());
    assert_eq!(read_baud(&mut device, 0), 0);
    assert_eq!(write_baud(&mut device, 1_000, 0), None);
    assert!(device.next_time_code(0).is_none());
}

#[test]
fn time_code_bits_are_four_contiguous_8n1_bytes() {
    let mut device = Device::new(0);
    device.enable_time_code();
    for second in [0, 14, 0x1234_5678, 0xAA55_00FF, u32::MAX] {
        device.synchronize(0, second.wrapping_sub(1));
        let code = device.next_time_code(0).unwrap();
        assert_eq!(code.second, second);
        let bits = code.line_bits();
        assert_eq!(bits >> PACKET_BITS, 0);
        for (index, byte) in second.to_le_bytes().into_iter().enumerate() {
            let character = bits >> (10 * index) & 0x3ff;
            assert_eq!(character & 1, 0, "start bit");
            assert_eq!(character >> 1 & 0xff, u64::from(byte));
            assert_eq!(character >> 9, 1, "stop bit");
        }
    }
}

#[test]
fn time_code_starts_with_each_second_without_synchronization() {
    let mut device = Device::new(0);
    device.enable_time_code();
    assert_eq!(time_code(&device, 0), (1_000_000, 1, 1_000));
    assert_eq!(time_code(&device, 999_999), (1_000_000, 1, 1_000));
    assert_eq!(time_code(&device, 1_000_000), (2_000_000, 2, 1_000));
    let (start_us, second, _) = time_code(&device, 5_300_000);
    let timestamp = device.capture(start_us);
    assert_eq!((timestamp.seconds, timestamp.ticks), (second, 0));

    // The clock output does not change it.
    device.enable_clock_output(ClockRole::Generate);
    assert_eq!(time_code(&device, 5_300_000), (start_us, second, 1_000));
}

#[test]
fn time_code_wraps_with_the_counter_and_harp_second() {
    let mut device = Device::new(u64::MAX - 999_999);
    device.enable_time_code();
    device.synchronize(u64::MAX - 581, u32::MAX - 1);
    assert_eq!(time_code(&device, u64::MAX), (0, u32::MAX, 1_000));
    assert_eq!(time_code(&device, 0), (1_000_000, 0, 1_000));
}

#[test]
fn time_code_follows_clock_steps() {
    let mut device = Device::new(0);
    device.enable_time_code();
    device.synchronize(300_000, 41);
    assert_eq!(time_code(&device, 300_000), (300_582, 42, 1_000));

    // An accepted seconds write restarts the second.
    let request = [2, 8, 8, 255, 4, 90, 0, 0, 0, 111];
    exchange(&mut device, &request, 400_000);
    assert_eq!(time_code(&device, 400_000), (1_400_000, 91, 1_000));
}

#[test]
fn every_time_code_rate_leaves_the_line_idle_before_the_next_second() {
    for baud_rate in BAUD_RATES {
        let code = TimeCode {
            start_us: 0,
            second: 0,
            baud_rate,
        };
        let packet_us = (PACKET_BITS * 1_000_000).div_ceil(baud_rate);
        assert!((packet_us + 1..500_000).contains(&code.duration_us()));
    }
}

#[test]
fn a_register_handler_changes_the_time_code_rate() {
    let mut device = Device::new(0);
    device.enable_time_code();
    assert_eq!(read_baud(&mut device, 0), 1_000);
    for rate in [100, 9_600, 10_000] {
        assert_eq!(write_baud(&mut device, rate, 0), Some(rate));
        assert_eq!(read_baud(&mut device, 0), rate);
        assert_eq!(time_code(&device, 0), (1_000_000, 1, rate));
    }
    for rate in [1, 99, 10_001, u32::MAX] {
        assert_eq!(write_baud(&mut device, rate, 0), None);
        assert_eq!(read_baud(&mut device, 0), 10_000);
        assert_eq!(time_code(&device, 0), (1_000_000, 1, 10_000));
    }
}

#[test]
fn a_zero_rate_turns_the_time_code_off_until_the_next_second_after_a_new_rate() {
    let mut device = Device::new(0);
    device.enable_time_code();
    assert_eq!(write_baud(&mut device, 0, 100), Some(0));
    assert_eq!(read_baud(&mut device, 200), 0);
    assert!(device.next_time_code(200).is_none());
    assert_eq!(write_baud(&mut device, 5, 300), None);
    assert_eq!(read_baud(&mut device, 400), 0);

    assert_eq!(write_baud(&mut device, 2_400, 3_400_000), Some(2_400));
    assert_eq!(time_code(&device, 3_400_000), (4_000_000, 4, 2_400));

    // A device can also start with the output off.
    let mut device = Device::new(0);
    device.enable_time_code();
    device.set_time_code_baud_rate(0).unwrap();
    assert!(device.next_time_code(0).is_none());
}

#[test]
fn fixture_schedules_a_write_and_round_trips_a_large_upload() {
    use harp_protocol::extended::{Crc32, Header};

    let mut device = Device::new(0);
    // Timestamped U16 write to the scratch register at tick one.
    let mut scheduled = [2u8, 12, 32, 255, 0x12, 0, 0, 0, 0, 1, 0, 0x34, 0x12, 0];
    scheduled[13] = scheduled[..13]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
    for byte in scheduled {
        assert!(device.receive(byte, 0).is_none());
    }
    assert!(device.next_response(31).is_none());
    let (reply, _) = decode_prefix(device.next_response(32).unwrap()).unwrap();
    assert_eq!(reply.payload.as_bytes(), &[0x34, 0x12]);

    fn upload(device: &mut Device, first: u8, rest: u8) -> u32 {
        let header = [0x12, 7, 2, 0, 0, 34, 255, 1];
        let mut crc = Crc32::default();
        crc.update(&header);
        for byte in header {
            assert!(device.receive(byte, 64).is_none());
        }
        for byte in core::iter::once(first).chain([rest; 511]) {
            crc.update(&[byte]);
            assert!(device.receive(byte, 64).is_none());
        }
        let receipt = exchange(device, &crc.value().to_le_bytes(), 64);
        let (reply, _) = decode_prefix(receipt).unwrap();
        assert_eq!(reply.message_type.error, first != rest);
        u32::from_le_bytes(reply.payload.as_bytes().try_into().unwrap())
    }

    assert_ne!(upload(&mut device, 0x5a, 0x5a), 0);
    assert_eq!(upload(&mut device, 0x5a, 0x5b), 0);
    let read_header = exchange(&mut device, &[1, 4, 34, 255, 1, 39], 96);
    let header = Header::decode(read_header).unwrap();
    assert_eq!(header.payload_len, 512);
    let mut bytes = 0;
    while bytes < 512 {
        let chunk = device.next_response(96).unwrap();
        assert!(chunk.iter().all(|&byte| byte == 0x5a));
        bytes += chunk.len();
    }
    assert_eq!(bytes, 512);
    assert_eq!(device.next_response(96).unwrap().len(), 4);
}
