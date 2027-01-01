#![no_std]

//! Shared verification device for the Linux, Pico and ATxmega examples.

use harp_device::identity::{Identity, SemanticVersion, Version};
pub use harp_device::runtime::Action;
use harp_device::runtime::{Application, ExtendedRegister, State};
use harp_device::{Applied, Handlers, Register, device_registers};
use harp_protocol::PayloadType;

/// Largest payload accepted by the extended scratch register.
pub const EXTENDED_CAPACITY: u32 = 1024;

// <extended_state>
/// The scratch value and the staged and committed extended byte runs.
#[derive(Default)]
pub struct Scratch {
    value: u16,
    extended: ByteRun,
    staging: ByteRun,
}

// A run of identical bytes exercises large transfers with constant fixture RAM.
#[derive(Clone, Copy, Default)]
struct ByteRun {
    length: u32,
    byte: Option<u8>,
}
// </extended_state>

// <scheduled_device>
/// Number of scheduled reads or writes supported by the host and Pico examples.
pub const SCHEDULED_CAPACITY: usize = 2;

/// The test device, ready for a transport.
pub type Device = harp_device::runtime::Device<Scratch, 64, SCHEDULED_CAPACITY>;
// </scheduled_device>

static SCRATCH: Handlers<State<Scratch>, u16> = Handlers::new(
    Some(|state| state.app.value.into()),
    Some(|state, value| {
        state.app.value = value;
        value.into()
    }),
);

// <time_code_baud>
/// Harp Time Code baud rate. Zero turns the output off, and is the only value
/// reported by a build without the output.
static TIME_CODE_BAUD: Handlers<State<Scratch>, u32> = Handlers::new(
    Some(|state| state.time_code_baud_rate().into()),
    Some(|state, rate| match state.set_time_code_baud_rate(rate) {
        Ok(()) => rate.into(),
        Err(_) => Applied::error(),
    }),
);
// </time_code_baud>

impl Application for Scratch {
    type Message = core::convert::Infallible;

    const NAME: &'static str = "core.rust.fixture";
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
        Register::new(32, &SCRATCH),
        Register::new(33, &TIME_CODE_BAUD),
    ];

    // <extended_register>
    const EXTENDED_REGISTERS: &'static [ExtendedRegister] = &[ExtendedRegister {
        address: 34,
        element_type: PayloadType::U8,
        max_bytes: EXTENDED_CAPACITY,
        readable: true,
        writable: true,
    }];

    fn begin_extended_write(&mut self, _: u8, length: u32) -> bool {
        self.staging = ByteRun { length, byte: None };
        true
    }

    fn write_extended_chunk(&mut self, _: u8, bytes: &[u8]) -> bool {
        if let Some((&first, rest)) = bytes.split_first() {
            let byte = *self.staging.byte.get_or_insert(first);
            return first == byte && rest.iter().all(|&value| value == byte);
        }
        true
    }

    fn commit_extended_write(&mut self, _: u8) -> bool {
        self.extended = self.staging;
        true
    }

    fn begin_extended_read(&mut self, _: u8) -> Option<u32> {
        Some(self.extended.length)
    }

    fn read_extended_chunk(&mut self, _: u8, _: u32, output: &mut [u8]) {
        output.fill(self.extended.byte.unwrap_or_default());
    }
    // </extended_register>
}

#[cfg(test)]
mod tests;
