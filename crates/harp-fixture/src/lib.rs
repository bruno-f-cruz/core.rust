#![no_std]

//! Shared verification device for the Pico and host serial transports.

use harp_device::identity::{Identity, SemanticVersion, Version};
pub use harp_device::runtime::Action;
use harp_device::runtime::{Application, State};
use harp_device::{Applied, Handlers, Register, device_registers};

/// A device with a volatile U16 scratch register at address 32 and the time code
/// baud rate at address 33. It sends no events of its own.
#[derive(Default)]
pub struct Scratch(u16);

/// The test device, ready for a transport.
pub type Device = harp_device::runtime::Device<Scratch>;

static SCRATCH: Handlers<State<Scratch>, u16> = Handlers::new(
    Some(|state| state.app.0.into()),
    Some(|state, value| {
        state.app.0 = value;
        value.into()
    }),
);

// ANCHOR: time_code_baud
/// Harp Time Code baud rate. Zero turns the output off, and is the only value
/// reported by a build without the output.
static TIME_CODE_BAUD: Handlers<State<Scratch>, u32> = Handlers::new(
    Some(|state| state.time_code_baud_rate().into()),
    Some(|state, rate| match state.set_time_code_baud_rate(rate) {
        Ok(()) => rate.into(),
        Err(_) => Applied::error(),
    }),
);
// ANCHOR_END: time_code_baud

impl Application for Scratch {
    type Message = core::convert::Infallible;

    const NAME: &'static str = "Harp Pico";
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
}

#[cfg(test)]
mod tests;
