//! Optional Harp Time Code output: the current whole second, sent slowly
//! enough for non-Harp acquisition systems to record.
//!
//! It is unrelated to the [synchronization clock](crate::sync) and has no
//! role. While enabled it follows the device's Harp clock, whether or not that
//! clock is synchronized or generating.
//!
//! The core assigns no register for it. A device can add its own to change the
//! baud rate or turn the output off, at an address of its choice:
//!
//! ```
//! use harp_device::runtime::State;
//! use harp_device::{Applied, Handlers};
//!
//! /// Time code baud rate, U32. Zero turns the output off.
//! fn time_code_baud<A>() -> Handlers<State<A>, u32> {
//!     Handlers::new(
//!         Some(|state| state.time_code_baud_rate().into()),
//!         Some(|state, rate| match state.set_time_code_baud_rate(rate) {
//!             Ok(()) => rate.into(),
//!             Err(_) => Applied::error(),
//!         }),
//!     )
//! }
//! ```
//!
//! Bind the handlers in the device's table with `Register::new(address, ..)`.

use core::ops::RangeInclusive;

/// Baud rate of a newly enabled output.
pub const DEFAULT_BAUD_RATE: u32 = 1_000;

/// Supported baud rates, besides zero. At the lowest rate a packet takes
/// 400 ms, so the line idles for more than half of each second.
pub const BAUD_RATES: RangeInclusive<u32> = 100..=10_000;

/// Four 8N1 bytes.
pub const PACKET_BITS: u32 = 40;

/// The rate is neither zero nor in [`BAUD_RATES`], or there is no output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsupportedBaudRate;

/// A packet whose first falling edge marks the start of the encoded second, at
/// a monotonic time in microseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeCode {
    /// When the first start bit begins.
    pub start_us: u64,
    /// The encoded Harp second.
    pub second: u32,
    /// The rate of this packet, never zero.
    pub baud_rate: u32,
}

impl TimeCode {
    /// The line levels of the packet, with the first bit to send in bit 0.
    pub fn line_bits(&self) -> u64 {
        self.second.to_le_bytes().iter().rev().fold(0, |bits, &b| {
            // A low start bit, the data and a high stop bit.
            (bits << 10) | (1 << 9) | (u64::from(b) << 1)
        })
    }

    /// Time to reserve for the packet, including at least one idle bit.
    pub fn duration_us(&self) -> u32 {
        (PACKET_BITS + 1) * 1_000_000 / self.baud_rate
    }
}
