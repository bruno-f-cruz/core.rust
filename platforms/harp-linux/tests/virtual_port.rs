//! Drive a virtual device through its port, as a Harp client does.
#![cfg(target_os = "linux")]

use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::IntoRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use harp_device::events::Event;
use harp_device::identity::{Identity, SemanticVersion, Version};
use harp_device::runtime::{Application, ExtendedRegister, Message, State};
use harp_device::{Handlers, Register, device_registers};
use harp_linux::{Port, run_with_schedule};
use harp_protocol::extended::{Crc32, Header};
use harp_protocol::{Error, MessageKind, MessageType, PayloadType, Timestamp, decode_prefix};
use nix::fcntl::OFlag;
use serialport::TTYPort;

const ACTIVE: u8 = 0x01;
const HEARTBEAT: u8 = 0x04;
const DUMP: u8 = 0x08;
const COUNTER: u8 = 32;
const DELAYED: u8 = 33;
const STREAM: u8 = 83;
const DELAY: Duration = Duration::from_millis(200);

/// Writing the counter sends one event now and one after a delay.
#[derive(Default)]
struct App {
    counter: u16,
    changed: bool,
    staged_bytes: u32,
}

struct Sample(u8, u16);

impl Message for Sample {
    fn encode(self, timestamp: Timestamp, output: &mut [u8]) -> Result<usize, Error> {
        Event {
            address: self.0,
            timestamp,
            value: self.1,
        }
        .encode(output)
    }
}

static COUNTER_HANDLERS: Handlers<State<App>, u16> = Handlers::new(
    Some(|state| state.app.counter.into()),
    Some(|state, value| {
        state.app.counter = value;
        state.app.changed = true;
        value.into()
    }),
);

impl Application for App {
    type Message = Sample;
    const NAME: &'static str = "Test device";
    const IDENTITY: Identity = Identity::new(
        1234,
        Version::new(
            SemanticVersion::new(2, 0, 0),
            SemanticVersion::new(0, 1, 0),
            SemanticVersion::new(1, 0, 0),
            *b"RST",
        ),
    );
    const REGISTERS: &'static [Register<'static, State<Self>>] =
        &device_registers![Register::new(COUNTER, &COUNTER_HANDLERS)];
    const EXTENDED_REGISTERS: &'static [ExtendedRegister] = &[ExtendedRegister {
        address: STREAM,
        element_type: PayloadType::U8,
        max_bytes: 2048,
        readable: false,
        writable: true,
    }];

    fn begin_extended_write(&mut self, _: u8, _: u32) -> bool {
        self.staged_bytes = 0;
        true
    }

    fn write_extended_chunk(&mut self, _: u8, chunk: &[u8]) -> bool {
        self.staged_bytes += chunk.len() as u32;
        true
    }

    fn commit_extended_write(&mut self, _: u8) -> bool {
        self.counter = self.staged_bytes as u16;
        true
    }
}

struct VirtualDevice {
    path: PathBuf,
    /// Events the application sends on every pass.
    flood: Arc<Mutex<u16>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl VirtualDevice {
    fn start(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("harp-{name}-{}", std::process::id()));
        let port = Port::create(Some(&path)).unwrap();
        assert_eq!(port.name(), path.to_str().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let flood = Arc::new(Mutex::new(0));
        let (stopped, count) = (stop.clone(), flood.clone());
        let thread = thread::spawn(move || {
            run_with_schedule::<App, 2>(port, stopped, |app, events| {
                if std::mem::take(&mut app.changed) {
                    let _ = events.send(Sample(COUNTER, app.counter));
                    let delay = DELAY.as_micros() as u64;
                    let _ = events.after(delay).send(Sample(DELAYED, app.counter));
                }
                for value in 0..*count.lock().unwrap() {
                    let _ = events.send(Sample(COUNTER, value));
                }
            })
            .unwrap();
        });
        Self {
            path,
            flood,
            stop,
            thread: Some(thread),
        }
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

impl Drop for VirtualDevice {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Received {
    kind: MessageKind,
    address: u8,
    /// Harp time in microseconds.
    time_us: u64,
    payload: Vec<u8>,
}

struct Client {
    port: File,
    buffer: Vec<u8>,
}

impl Client {
    fn open(path: &Path) -> Self {
        let port = File::options()
            .read(true)
            .write(true)
            .custom_flags((OFlag::O_NOCTTY | OFlag::O_NONBLOCK).bits())
            .open(path)
            .unwrap();
        Self {
            port,
            buffer: Vec::new(),
        }
    }

    /// Return the next message, or `None` after `timeout`.
    fn next(&mut self, timeout: Duration) -> Option<Received> {
        let deadline = Instant::now() + timeout;
        loop {
            let length = self.buffer.get(1).map_or(2, |&length| length as usize + 2);
            if self.buffer.len() >= length {
                let bytes: Vec<u8> = self.buffer.drain(..length).collect();
                let (frame, _) = decode_prefix(&bytes).unwrap();
                assert!(!frame.message_type.error);
                let time = frame.timestamp.unwrap();
                return Some(Received {
                    kind: frame.message_type.kind,
                    address: frame.address,
                    time_us: u64::from(time.seconds) * 1_000_000 + u64::from(time.ticks) * 32,
                    payload: frame.payload.as_bytes().to_vec(),
                });
            }
            let mut chunk = [0; 512];
            match self.port.read(&mut chunk) {
                Ok(count) => self.buffer.extend(&chunk[..count]),
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return None;
                    }
                    thread::sleep(Duration::from_micros(200));
                }
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn event(&mut self, address: u8) -> Received {
        loop {
            let message = self.next(Duration::from_secs(3)).expect("an event");
            if message.kind == MessageKind::Event && message.address == address {
                return message;
            }
        }
    }

    fn send(&mut self, kind: u8, address: u8, payload_type: u8, payload: &[u8]) {
        let mut frame = vec![kind, payload.len() as u8 + 4, address, 255, payload_type];
        frame.extend(payload);
        frame.push(
            frame
                .iter()
                .fold(0, |sum: u8, byte| sum.wrapping_add(*byte)),
        );
        self.port.write_all(&frame).unwrap();
    }

    /// Return the reply, skipping any events before it.
    fn request(&mut self, kind: u8, address: u8, payload_type: u8, payload: &[u8]) -> Received {
        self.send(kind, address, payload_type, payload);
        loop {
            let reply = self.next(Duration::from_secs(2)).expect("a reply");
            if reply.kind != MessageKind::Event {
                assert_eq!(reply.address, address);
                return reply;
            }
        }
    }

    fn read_u8(&mut self, address: u8) -> u8 {
        self.request(1, address, 1, &[]).payload[0]
    }

    fn write_u8(&mut self, address: u8, value: u8) {
        self.request(2, address, 1, &[value]);
    }
}

fn wait_for(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn scheduled_write_runs_while_the_serial_port_is_idle() {
    let device = VirtualDevice::start("scheduled-write");
    let mut client = Client::open(&device.path);
    let now = client.request(1, COUNTER, 2, &[]).time_us;
    let target = (now + 150_000).next_multiple_of(32);
    let mut payload = Vec::from(((target / 1_000_000) as u32).to_le_bytes());
    payload.extend(((target % 1_000_000 / 32) as u16).to_le_bytes());
    payload.extend(71_u16.to_le_bytes());
    client.send(2, COUNTER, 0x12, &payload);
    assert_eq!(client.request(1, COUNTER, 2, &[]).payload, [0, 0]);
    let reply = client
        .next(Duration::from_secs(2))
        .expect("scheduled reply");
    assert_eq!(reply.kind, MessageKind::Write);
    assert_eq!(reply.address, COUNTER);
    assert_eq!(reply.payload, [71, 0]);
    assert!(reply.time_us >= target);
}

#[test]
fn extended_upload_and_following_read_share_the_serial_stream() {
    let device = VirtualDevice::start("extended-write");
    let mut client = Client::open(&device.path);
    let header = Header {
        message_type: MessageType {
            kind: MessageKind::Write,
            error: false,
        },
        address: STREAM,
        port: 255,
        element_type: PayloadType::U8,
        timestamp: None,
        payload_len: 900,
    };
    let mut bytes = vec![0; 8];
    header.encode(&mut bytes).unwrap();
    bytes.resize(908, 0x12);
    let mut crc = Crc32::default();
    crc.update(&bytes);
    bytes.extend(crc.value().to_le_bytes());
    bytes.extend([1, 4, COUNTER, 255, 2, 38]);
    client.port.write_all(&bytes).unwrap();
    let receipt = client.next(Duration::from_secs(2)).unwrap();
    assert_eq!(
        (receipt.kind, receipt.address),
        (MessageKind::Write, STREAM)
    );
    assert_eq!(receipt.payload, crc.value().to_le_bytes());
    let read = client.next(Duration::from_secs(2)).unwrap();
    assert_eq!((read.kind, read.address), (MessageKind::Read, COUNTER));
    assert_eq!(read.payload, 900_u16.to_le_bytes());
}

#[test]
fn registers_round_trip() {
    let device = VirtualDevice::start("round-trip");
    let mut client = Client::open(&device.path);
    assert_eq!(client.request(1, 0, 2, &[]).payload, 1234_u16.to_le_bytes());
    assert_eq!(client.request(2, COUNTER, 2, &[7, 1]).payload, [7, 1]);
    assert_eq!(client.request(1, COUNTER, 2, &[]).payload, [7, 1]);
    // No clock output or input: unlocked, with neither capability.
    let clock_config = client.read_u8(14);
    assert_eq!(clock_config & 0x1f, 0);
}

#[test]
fn heartbeat_is_sent_each_second_only_in_active() {
    let device = VirtualDevice::start("heartbeat");
    let mut client = Client::open(&device.path);
    client.request(1, 0, 2, &[]);
    assert!(client.next(Duration::from_millis(1200)).is_none());

    client.write_u8(10, ACTIVE | HEARTBEAT);
    let first = client.event(18);
    let received = Instant::now();
    let second = client.event(18);
    let gap = received.elapsed();
    assert_eq!(first.payload, [2, 0]);
    assert_eq!(first.time_us % 1_000_000, 0);
    assert_eq!(second.time_us - first.time_us, 1_000_000);
    assert!((700..1300).contains(&gap.as_millis()), "{gap:?}");
}

#[test]
fn application_events_keep_their_capture_time() {
    let device = VirtualDevice::start("events");
    let mut client = Client::open(&device.path);
    client.write_u8(10, ACTIVE);
    let reply = client.request(2, COUNTER, 2, &[5, 0]);
    let sent = Instant::now();
    let immediate = client.event(COUNTER);
    let delayed = client.event(DELAYED);
    let waited = sent.elapsed();
    assert_eq!(
        (&*immediate.payload, &*delayed.payload),
        (&[5, 0][..], &[5, 0][..])
    );
    assert_eq!(immediate.time_us, delayed.time_us);
    let latency = immediate.time_us - reply.time_us;
    assert!(latency < 100_000, "{latency} us");
    assert!(waited >= DELAY - Duration::from_millis(20), "{waited:?}");
}

#[test]
fn events_are_sent_faster_than_the_poll_interval() {
    let device = VirtualDevice::start("rate");
    let mut client = Client::open(&device.path);
    client.write_u8(10, ACTIVE);
    *device.flood.lock().unwrap() = 20;
    let start = Instant::now();
    for _ in 0..5_000 {
        client.event(COUNTER);
    }
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
}

#[test]
fn dump_follows_its_reply_with_every_register() {
    let device = VirtualDevice::start("dump");
    let mut client = Client::open(&device.path);
    client.write_u8(10, DUMP);
    let mut addresses = Vec::new();
    while let Some(message) = client.next(Duration::from_millis(100)) {
        assert_eq!(message.kind, MessageKind::Read);
        addresses.push(message.address);
    }
    addresses.sort();
    let expected: Vec<u8> = (0..=19).chain([COUNTER]).collect();
    assert_eq!(addresses, expected);
}

#[test]
fn closing_returns_to_standby_and_drops_stale_data() {
    let device = VirtualDevice::start("reconnect");
    let target = fs::read_link(&device.path).unwrap();
    for _ in 0..3 {
        let mut client = Client::open(&device.path);
        assert!(client.next(Duration::from_millis(20)).is_none());
        assert_eq!(client.read_u8(10) & 3, 0);
        assert!(client.next(Duration::from_millis(20)).is_none());
        client.write_u8(10, ACTIVE | HEARTBEAT);
        assert_eq!(client.read_u8(10) & 3, ACTIVE);
        // Leave a dump unread and half a request unfinished.
        client.send(2, 10, 1, &[ACTIVE | DUMP]);
        thread::sleep(Duration::from_millis(20));
        client.port.write_all(&[1, 4, 0]).unwrap();
        drop(client);
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fs::read_link(&device.path).unwrap(), target);
}

#[test]
fn a_killed_client_that_locked_the_port_does_not_block_the_next_one() {
    let device = VirtualDevice::start("lock");
    let target = fs::read_link(&device.path).unwrap();
    let port = TTYPort::open(&serialport::new(device.path.to_str().unwrap(), 115_200)).unwrap();
    // Let the device see the client before it goes.
    thread::sleep(Duration::from_millis(20));
    // Close the port as the kernel does, without the unlock on drop.
    nix::unistd::close(port.into_raw_fd()).unwrap();
    wait_for(|| fs::read_link(&device.path).is_ok_and(|new| new != target));
    let mut client = Client::open(&device.path);
    assert_eq!(client.request(1, 0, 2, &[]).payload, 1234_u16.to_le_bytes());
}

#[test]
fn reset_restarts_the_device_after_the_reply() {
    let device = VirtualDevice::start("reset");
    let mut client = Client::open(&device.path);
    client.request(2, COUNTER, 2, &[9, 0]);
    client.request(2, 8, 4, &1_000_u32.to_le_bytes());
    client.write_u8(10, ACTIVE);
    // RST_DEF
    let reply = client.request(2, 11, 1, &[1]);
    assert!(reply.time_us >= 1_000_000_000);
    let counter = client.request(1, COUNTER, 2, &[]);
    assert_eq!(counter.payload, [0, 0]);
    assert!(counter.time_us < 1_000_000);
    assert_eq!(client.read_u8(10) & 3, 0);
}

#[test]
fn a_client_that_does_not_read_blocks_neither_the_device_nor_its_exit() {
    let mut device = VirtualDevice::start("backpressure");
    let mut client = Client::open(&device.path);
    client.write_u8(10, ACTIVE);
    *device.flood.lock().unwrap() = 64;
    thread::sleep(Duration::from_millis(300));
    *device.flood.lock().unwrap() = 0;
    // Every message is whole, although writes were cut short.
    let mut count = 0;
    while client.next(Duration::from_millis(100)).is_some() {
        count += 1;
    }
    assert!(count > 64, "{count}");
    assert_eq!(client.read_u8(10) & 3, ACTIVE);

    *device.flood.lock().unwrap() = 64;
    thread::sleep(Duration::from_millis(300));
    let start = Instant::now();
    device.stop();
    assert!(start.elapsed() < Duration::from_millis(500));
}

#[test]
fn the_link_replaces_only_a_stale_one_and_is_removed() {
    let mut device = VirtualDevice::start("link");
    device.stop();
    assert!(fs::symlink_metadata(&device.path).is_err());

    std::os::unix::fs::symlink("/dev/pts/999999", &device.path).unwrap();
    let port = Port::create(Some(&device.path)).unwrap();
    assert_ne!(
        fs::read_link(&device.path).unwrap(),
        Path::new("/dev/pts/999999")
    );
    drop(port);

    fs::write(&device.path, "keep").unwrap();
    assert!(Port::create(Some(&device.path)).is_err());
    assert_eq!(fs::read_to_string(&device.path).unwrap(), "keep");
    fs::remove_file(&device.path).unwrap();
}
