use std::convert::Infallible;

use harp_device::device_registers;
use harp_device::identity::{Identity, SemanticVersion, Version};
use harp_device::runtime::{Application, Device, State};
use harp_device::{Handlers, Register};
use harp_protocol::{
    Frame, LOCAL_PORT, MessageKind, MessageType, Payload, PayloadType, Timestamp, cancellation,
    decode_prefix,
};

const LABEL: u8 = 32;

#[derive(Default)]
struct App {
    label: [u8; 25],
}

impl Application for App {
    type Message = Infallible;
    const NAME: &'static str = "Initial";
    const IDENTITY: Identity = Identity::new(
        364,
        Version::new(
            SemanticVersion::new(2, 0, 0),
            SemanticVersion::new(1, 0, 0),
            SemanticVersion::new(1, 0, 0),
            *b"TST",
        ),
    );
    const REGISTERS: &'static [Register<'static, State<Self>>] = &device_registers!(Register::new(
        LABEL,
        const {
            &Handlers::new(
                Some(|state: &mut State<Self>| state.app.label.into()),
                Some(|state: &mut State<Self>, value| {
                    state.app.label = value;
                    value.into()
                }),
            )
        }
    ));
}

fn feed<const Q: usize>(device: &mut Device<App, 64, Q>, bytes: &[u8], now: u64) -> Vec<Vec<u8>> {
    bytes
        .iter()
        .filter_map(|&byte| device.receive(byte, now).map(<[u8]>::to_vec))
        .collect()
}

fn ordinary(
    kind: MessageKind,
    address: u8,
    stamp: Option<Timestamp>,
    body: &[u8],
    cancel: bool,
) -> Vec<u8> {
    let frame = Frame {
        message_type: MessageType { kind, error: false },
        address,
        port: LOCAL_PORT,
        timestamp: stamp,
        payload: Payload::new(Some(PayloadType::U8), body).unwrap(),
    };
    let mut bytes = [0; 257];
    let used = if cancel {
        cancellation::encode(&frame, &mut bytes)
    } else {
        frame.encode(&mut bytes)
    }
    .unwrap();
    bytes[..used].into()
}

fn stamp(ticks: u16) -> Option<Timestamp> {
    Some(Timestamp { seconds: 0, ticks })
}

#[test]
fn scheduled_write_burst_is_bounded_and_applies_only_at_deadline() {
    let mut device = Device::<App, 64, 2>::new(0);
    let future =
        |ticks, name| ordinary(MessageKind::Write, LABEL, stamp(ticks), &[name; 25], false);
    let burst = [future(100, b'A'), future(120, b'B'), future(140, b'C')].concat();
    let replies = feed(&mut device, &burst, 0);
    assert_eq!(replies.len(), 1);
    assert!(decode_prefix(&replies[0]).unwrap().0.message_type.error);
    let read = ordinary(MessageKind::Read, LABEL, None, &[], false);
    let replies = feed(&mut device, &read, 1);
    assert!(
        decode_prefix(&replies[0])
            .unwrap()
            .0
            .payload
            .as_bytes()
            .iter()
            .all(|&byte| byte == 0)
    );

    assert!(device.next_response(3199).is_none());
    let reply = decode_prefix(device.next_response(3200).unwrap())
        .unwrap()
        .0;
    assert_eq!(reply.timestamp, stamp(100));
    assert_eq!(reply.payload.as_bytes(), &[b'A'; 25]);

    let cancel = ordinary(MessageKind::Write, LABEL, stamp(120), &[b'B'; 25], true);
    let replies = feed(&mut device, &cancel, 3300);
    let mut scratch = [0; 257];
    let len = cancellation::decode(&replies[0], &mut scratch).unwrap();
    assert!(!decode_prefix(&scratch[..len]).unwrap().0.message_type.error);
    assert!(device.next_response(5000).is_none());
    let replies = feed(&mut device, &read, 5000);
    assert_eq!(
        decode_prefix(&replies[0]).unwrap().0.payload.as_bytes(),
        &[b'A'; 25]
    );
}
