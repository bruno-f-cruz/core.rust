// ANCHOR: device
use harp_device::identity::{Identity, SemanticVersion, Version};
use harp_device::runtime::{Application, State};
use harp_device::{Handlers, Register, device_registers};

/// The state of the device.
#[derive(Default)]
struct Pump {
    speed: u16,
}

/// Register 32: the pump speed, U16, at most 1000.
static SPEED: Handlers<State<Pump>, u16> = Handlers::new(
    Some(|state| state.app.speed.into()),
    Some(|state, value| {
        state.app.speed = value.min(1000);
        // Reply with the value that was applied.
        state.app.speed.into()
    }),
);

impl Application for Pump {
    // This device sends no events of its own.
    type Message = core::convert::Infallible;

    const NAME: &'static str = "Pump";
    const IDENTITY: Identity = Identity::new(
        0, // WhoAmI. Zero means that none has been assigned.
        Version::new(
            SemanticVersion::new(2, 0, 0), // Harp protocol
            SemanticVersion::new(0, 1, 0), // firmware
            SemanticVersion::new(1, 0, 0), // hardware
            *b"RST",                       // core
        ),
    );
    const REGISTERS: &'static [Register<'static, State<Self>>] =
        &device_registers![Register::new(32, &SPEED)];
}
// ANCHOR_END: device

// ANCHOR: main
fn main() -> std::io::Result<()> {
    let port = harp_linux::Port::create(Some("/tmp/pump".as_ref()))?;
    let stop = harp_linux::stop_on_signal()?;
    harp_linux::run(port, stop, |_pump: &mut Pump, _events| {
        // Runs about once per millisecond.
    })
}
// ANCHOR_END: main

#[cfg(test)]
mod tests {
    use super::*;
    use harp_device::runtime::Device;
    use harp_protocol::decode_prefix;

    #[test]
    fn write_replies_with_the_applied_speed() {
        let mut device = Device::<Pump>::new(0);
        // Write 2000 (0x07D0) to register 32.
        let mut request = vec![2, 6, 32, 255, 2, 0xD0, 0x07];
        request.push(request.iter().copied().fold(0, u8::wrapping_add));
        let (last, first) = request.split_last().unwrap();
        for &byte in first {
            assert!(device.receive(byte, 0).is_none());
        }
        let (reply, _) = decode_prefix(device.receive(*last, 0).unwrap()).unwrap();
        assert!(!reply.message_type.error);
        assert_eq!(reply.payload.as_bytes(), 1000u16.to_le_bytes());
        assert_eq!(device.app().speed, 1000);
    }
}
