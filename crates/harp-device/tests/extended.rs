use std::convert::Infallible;

use harp_device::Register;
use harp_device::device_registers;
use harp_device::identity::{Identity, SemanticVersion, Version};
use harp_device::runtime::{Application, Device, ExtendedRegister, State};
use harp_protocol::extended::{Crc32, Header};
use harp_protocol::{
    Frame, LOCAL_PORT, MessageKind, MessageType, Payload, PayloadType, Timestamp, decode_prefix,
};

const UPLOAD: u8 = 83;
const NAME: u8 = 12;

#[derive(Default)]
struct App {
    stage: Option<Vec<u8>>,
    stored: Vec<u8>,
    aborts: usize,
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
    const REGISTERS: &'static [Register<'static, State<Self>>] = &device_registers!();
    const EXTENDED_REGISTERS: &'static [ExtendedRegister] = &[ExtendedRegister {
        address: UPLOAD,
        element_type: PayloadType::U8,
        max_bytes: 1024,
        readable: true,
        writable: true,
    }];

    fn begin_extended_write(&mut self, _: u8, _: u32) -> bool {
        self.stage = Some(Vec::new());
        true
    }

    fn write_extended_chunk(&mut self, _: u8, bytes: &[u8]) -> bool {
        self.stage.as_mut().unwrap().extend(bytes);
        true
    }

    fn commit_extended_write(&mut self, _: u8) -> bool {
        self.stored = self.stage.take().unwrap();
        true
    }

    fn abort_extended_write(&mut self, _: u8) {
        self.stage = None;
        self.aborts += 1;
    }

    fn begin_extended_read(&mut self, _: u8) -> Option<u32> {
        Some(self.stored.len() as u32)
    }

    fn read_extended_chunk(&mut self, _: u8, offset: u32, output: &mut [u8]) {
        let start = offset as usize;
        output.copy_from_slice(&self.stored[start..start + output.len()]);
    }
}

fn feed<const Q: usize>(device: &mut Device<App, 64, Q>, bytes: &[u8], now: u64) -> Vec<Vec<u8>> {
    bytes
        .iter()
        .filter_map(|&byte| device.receive(byte, now).map(<[u8]>::to_vec))
        .collect()
}

fn ordinary(kind: MessageKind, address: u8, stamp: Option<Timestamp>, body: &[u8]) -> Vec<u8> {
    let frame = Frame {
        message_type: MessageType { kind, error: false },
        address,
        port: LOCAL_PORT,
        timestamp: stamp,
        payload: Payload::new(Some(PayloadType::U8), body).unwrap(),
    };
    let mut bytes = [0; 257];
    let used = frame.encode(&mut bytes).unwrap();
    bytes[..used].into()
}

fn stamp(ticks: u16) -> Option<Timestamp> {
    Some(Timestamp { seconds: 0, ticks })
}

fn upload(payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0x12];
    bytes.extend((payload.len() as u32 + 7).to_le_bytes());
    bytes.extend([UPLOAD, 255, 1]);
    bytes.extend(payload);
    let mut crc = Crc32::default();
    crc.update(&bytes);
    bytes.extend(crc.value().to_le_bytes());
    bytes
}

#[test]
fn extended_upload_commits_after_crc_and_read_streams_with_its_own_crc() {
    let mut device = Device::<App>::new(0);
    let payload: Vec<_> = (0..900).map(|i| i as u8).collect();
    let bytes = upload(&payload);
    let length = bytes.len();
    assert!(feed(&mut device, &bytes[..length - 1], 0).is_empty());
    assert!(device.app().stored.is_empty());
    let replies = feed(&mut device, &bytes[length - 1..], 32);
    assert_eq!(device.app().stored, payload);
    let receipt = decode_prefix(&replies[0]).unwrap().0;
    assert_eq!(receipt.timestamp, stamp(1));
    assert_eq!(receipt.payload.element_type(), Some(PayloadType::U32));
    assert_eq!(receipt.payload.as_bytes(), &bytes[length - 4..]);

    let mut bad = upload(&[42; 300]);
    *bad.last_mut().unwrap() ^= 1;
    let replies = feed(&mut device, &bad, 64);
    let err = decode_prefix(&replies[0]).unwrap().0;
    assert!(err.message_type.error);
    assert_eq!(err.payload.as_bytes(), &[0; 4]);
    assert_eq!(device.app().aborts, 1);
    assert_eq!(device.app().stored, payload);

    let read = ordinary(MessageKind::Read, UPLOAD, None, &[]);
    let mut bytes = feed(&mut device, &read, 96).concat();
    while let Some(chunk) = device.next_response(96) {
        bytes.extend(chunk);
    }
    let header = Header::decode(&bytes).unwrap();
    assert_eq!(header.timestamp, stamp(3));
    assert_eq!(header.payload_len, 900);
    let (body, trailer) = bytes.split_at(bytes.len() - 4);
    assert_eq!(&body[14..], payload);
    let mut crc = Crc32::default();
    crc.update(body);
    assert_eq!(trailer, crc.value().to_le_bytes());
}

#[test]
fn extended_rejection_drains_body_and_timeout_aborts_staging() {
    let mut device = Device::<App>::new(0);
    let first = upload(&[0x12; 1200]);
    let read = ordinary(MessageKind::Read, NAME, None, &[]);
    let replies = feed(&mut device, &[first, read.clone()].concat(), 0);
    assert_eq!(replies.len(), 2);
    assert!(decode_prefix(&replies[0]).unwrap().0.message_type.error);
    assert!(!decode_prefix(&replies[1]).unwrap().0.message_type.error);
    let cut = upload(&[7; 400]);
    assert!(feed(&mut device, &cut[..100], 32).is_empty());
    let reply = device.next_response(100_032).unwrap();
    assert!(decode_prefix(reply).unwrap().0.message_type.error);
    assert_eq!(device.app().aborts, 1);
    assert!(device.app().stored.is_empty());
    assert_eq!(feed(&mut device, &read, 100_048).len(), 1);
}

#[test]
fn published_crc_check_value() {
    let mut crc = Crc32::default();
    crc.update(b"1234");
    crc.update(b"56789");
    assert_eq!(crc.value(), 0xcbf4_3926);
}
