// ANCHOR: imports
use std::num::NonZeroU64;

use harp_device::identity::{Identity, SemanticVersion, Version};
use harp_device::runtime::{Application, Events, State};
use harp_device::{Applied, Handlers, Register, device_registers};
// ANCHOR_END: imports

// ANCHOR: message
use harp_device::events::Event;
use harp_device::runtime::Message;
use harp_protocol::{Error, Timestamp};

/// The events of this device, one variant per register.
enum SensorMessage {
    Level(u16),
    Axes([i16; 3]),
}

impl Message for SensorMessage {
    fn encode(self, timestamp: Timestamp, output: &mut [u8]) -> Result<usize, Error> {
        match self {
            Self::Level(value) => Event {
                address: 33,
                timestamp,
                value,
            }
            .encode(output),
            Self::Axes(value) => Event {
                address: 34,
                timestamp,
                value,
            }
            .encode(output),
        }
    }
}
// ANCHOR_END: message

// ANCHOR: registers
#[derive(Default)]
struct Sensor {
    gain: u8,
    level: u16,
    axes: [i16; 3],
    sampling: Option<Interval>,
}

/// Register 32: the gain, U8. Only 1, 2 and 4 are valid.
static GAIN: Handlers<State<Sensor>, u8> = Handlers::new(
    Some(|state| state.app.gain.into()),
    Some(|state, value| {
        if !matches!(value, 1 | 2 | 4) {
            return Applied::error();
        }
        state.app.gain = value;
        value.into()
    }),
);

/// Register 33: the latest level, U16, read-only.
static LEVEL: Handlers<State<Sensor>, u16> =
    Handlers::new(Some(|state| state.app.level.into()), None);

/// Register 34: the latest X, Y and Z values, three S16, read-only.
static AXES: Handlers<State<Sensor>, [i16; 3]> =
    Handlers::new(Some(|state| state.app.axes.into()), None);
// ANCHOR_END: registers

// ANCHOR: application
impl Application for Sensor {
    type Message = SensorMessage;

    const NAME: &'static str = "Sensor";
    const IDENTITY: Identity = Identity::new(
        0,
        Version::new(
            SemanticVersion::new(2, 0, 0),
            SemanticVersion::new(0, 1, 0),
            SemanticVersion::new(1, 0, 0),
            *b"RST",
        ),
    );
    const REGISTERS: &'static [Register<'static, State<Self>>] = &device_registers![
        Register::new(32, &GAIN),
        Register::new(33, &LEVEL),
        Register::new(34, &AXES),
    ];

    /// Sample only while the controller has the device in Active mode.
    fn mode_changed(&mut self, active: bool, now_us: u64) {
        self.sampling = active.then(|| Interval::new(now_us, 0, PERIOD_US));
    }
}
// ANCHOR_END: application

// ANCHOR: service
use harp_device::messages::{Interval, SendError};

const PERIOD_US: NonZeroU64 = NonZeroU64::new(10_000).unwrap();

impl Sensor {
    fn service(&mut self, events: &mut Events<'_, SensorMessage>) -> Result<(), SendError> {
        let due = self
            .sampling
            .as_mut()
            .is_some_and(|interval| interval.poll(events.now_us()));
        if due {
            self.level = read_level();
            self.axes = read_axes();
            events.send(SensorMessage::Level(self.level))?;
            // Send this one at least 500 us later, with the same timestamp.
            events.after(500).send(SensorMessage::Axes(self.axes))?;
        }
        Ok(())
    }
}
// ANCHOR_END: service

fn read_level() -> u16 {
    512
}

fn read_axes() -> [i16; 3] {
    [0, 0, 1000]
}

// ANCHOR: main
fn main() -> std::io::Result<()> {
    let port = harp_linux::Port::create(Some("/tmp/sensor".as_ref()))?;
    let stop = harp_linux::stop_on_signal()?;
    harp_linux::run(port, stop, |sensor: &mut Sensor, events| {
        // A full queue rejects the event and counts it in `dropped_events`.
        let _ = sensor.service(events);
    })
}
// ANCHOR_END: main

#[cfg(test)]
mod tests {
    use super::*;
    use harp_device::runtime::Device;
    use harp_protocol::decode_prefix;

    fn write(device: &mut Device<Sensor>, address: u8, value: u8, now_us: u64) -> Vec<u8> {
        let mut request = vec![2, 5, address, 255, 1, value];
        request.push(request.iter().copied().fold(0, u8::wrapping_add));
        let replies = request
            .iter()
            .filter_map(|&byte| device.receive(byte, now_us).map(<[u8]>::to_vec));
        replies.last().unwrap()
    }

    #[test]
    fn rejects_an_invalid_gain() {
        let mut device = Device::<Sensor>::new(0);
        for (gain, rejected) in [(2, false), (3, true)] {
            let reply = write(&mut device, 32, gain, 0);
            assert_eq!(
                decode_prefix(&reply).unwrap().0.message_type.error,
                rejected
            );
        }
        assert_eq!(device.app().gain, 2);
    }

    #[test]
    fn sends_both_events_with_the_sampling_time() {
        let mut device = Device::<Sensor>::new(0);
        device
            .service(500, |app, events| app.service(events))
            .unwrap();
        assert!(device.next_event(500).is_none(), "standby");
        write(&mut device, 10, 1, 1000);
        device
            .service(1600, |app, events| app.service(events))
            .unwrap();

        let (level, _) = decode_prefix(device.next_event(1600).unwrap()).unwrap();
        assert_eq!((level.address, level.timestamp.unwrap().ticks), (33, 50));
        assert!(device.next_event(2099).is_none(), "not due yet");
        let (axes, _) = decode_prefix(device.next_event(2100).unwrap()).unwrap();
        assert_eq!((axes.address, axes.timestamp.unwrap().ticks), (34, 50));
    }
}
