#![no_std]

//! Shared verification device for the Pico and host serial transports.

use harp_device::identity::{Identity, SemanticVersion, Version};
pub use harp_device::runtime::Action;
use harp_device::runtime::{Application, State};
use harp_device::{Handlers, Register, device_registers};

#[derive(Default)]
pub struct Scratch(u16);

pub type Device = harp_device::runtime::Device<Scratch>;

static SCRATCH: Handlers<State<Scratch>, u16> = Handlers::new(
    Some(|state| state.app.0.into()),
    Some(|state, value| {
        state.app.0 = value;
        value.into()
    }),
);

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
    const REGISTERS: &'static [Register<'static, State<Self>>] =
        &device_registers![Register::new(32, &SCRATCH)];
}

#[cfg(test)]
mod tests;
