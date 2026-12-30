//! Timestamp and clock configuration registers for a device with a
//! free-running microsecond counter.
//!
//! Implement [`HasClock`] on the device state and add [`registers`] to its
//! dispatcher table. Use [`ClockRegisters::capture`] for application replies
//! and events that share the same Harp clock.

use harp_protocol::Timestamp;

use crate::clock::Clock;
use crate::{Applied, Handlers, Register};

const CLK_REP: u8 = 1 << 0;
const CLK_GEN: u8 = 1 << 1;
const REP_ABLE: u8 = 1 << 3;
const GEN_ABLE: u8 = 1 << 4;
const CLK_UNLOCK: u8 = 1 << 6;
const CLK_LOCK: u8 = 1 << 7;
const LOCK_MASK: u8 = CLK_UNLOCK | CLK_LOCK;

/// What a device with a clock output sends on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockRole {
    /// Send nothing.
    Off,
    /// Copy the clock input to the output.
    Repeat,
    /// Send the device's own Harp time and ignore the external clock.
    Generate,
}

/// State shared by the timestamp registers and application time captures.
///
/// Counter readings must come from the same free-running source. They may wrap
/// at `u64::MAX`. Captures must occur within one counter cycle of the last
/// clock update.
#[derive(Debug, Clone, Copy)]
pub struct ClockRegisters {
    clock: Clock,
    locked: bool,
    role: Option<ClockRole>,
}

impl ClockRegisters {
    /// Starts Harp time at zero with writes to timestamp seconds enabled.
    pub const fn new(counter_us: u64) -> Self {
        Self {
            clock: Clock::new(counter_us, 0, 0).unwrap(),
            locked: false,
            role: None,
        }
    }

    /// Declares a clock output and its starting role. Without this call the
    /// configuration register reports no capability and ignores role writes.
    pub const fn enable_output(&mut self, role: ClockRole) {
        self.role = Some(role);
    }

    /// The current role, or `None` for a device without a clock output.
    pub const fn role(&self) -> Option<ClockRole> {
        self.role
    }

    /// Captures the Harp timestamp at this counter reading.
    pub fn capture(&self, counter_us: u64) -> Timestamp {
        self.clock.capture(counter_us)
    }

    pub(crate) fn next_second(&self, counter_us: u64) -> (u32, u64) {
        self.clock.next_second(counter_us)
    }

    /// Aligns the next Harp second 582 µs after receipt of the final
    /// synchronization byte. The lock applies to controller writes only. A
    /// clock generator ignores external time codes.
    pub fn synchronize(&mut self, counter_us: u64, encoded_second: u32) {
        if self.role != Some(ClockRole::Generate) {
            self.clock.synchronize(counter_us, encoded_second);
        }
    }

    /// Whether controller writes to timestamp seconds are disabled.
    pub const fn is_locked(&self) -> bool {
        self.locked
    }

    fn write_seconds(&mut self, counter_us: u64, seconds: u32) -> Timestamp {
        if !self.locked {
            self.clock = Clock::new(counter_us, seconds, 0).unwrap();
        }
        self.capture(counter_us)
    }

    fn config(&self) -> u8 {
        let lock = if self.locked { CLK_LOCK } else { CLK_UNLOCK };
        let output = match self.role {
            None => 0,
            Some(ClockRole::Off) => REP_ABLE | GEN_ABLE,
            Some(ClockRole::Repeat) => REP_ABLE | GEN_ABLE | CLK_REP,
            Some(ClockRole::Generate) => REP_ABLE | GEN_ABLE | CLK_GEN,
        };
        lock | output
    }

    fn write_config(&mut self, requested: u8) -> u8 {
        if let Some(role) = &mut self.role {
            match requested & (CLK_REP | CLK_GEN) {
                0 => *role = ClockRole::Off,
                CLK_REP => {
                    *role = ClockRole::Repeat;
                    // The protocol couples repeating to timestamp writes. An
                    // explicit lock in the same request still wins below.
                    self.locked = false;
                }
                CLK_GEN => *role = ClockRole::Generate,
                _ => {}
            }
        }
        match requested & LOCK_MASK {
            CLK_LOCK => self.locked = true,
            CLK_UNLOCK => self.locked = false,
            _ => {}
        }
        self.config()
    }
}

/// Supplies clock state and a reading from its associated microsecond counter.
pub trait HasClock {
    /// The state used by [`registers`].
    fn clock(&mut self) -> &mut ClockRegisters;
    /// The current reading of the free-running microsecond counter.
    fn counter_us(&self) -> u64;
}

/// The number of register definitions returned by [`registers`].
pub const REGISTER_COUNT: usize = 3;

/// Defines `R_TIMESTAMP_SECOND`, `R_TIMESTAMP_MICRO` and `R_CLOCK_CONFIG`.
///
/// An accepted seconds write starts the requested second at zero ticks. A
/// locked write replies with the current seconds. Configuration reports the
/// applied lock state. Writing both lock bits or neither preserves the lock.
///
/// Role and capability bits are zero until [`ClockRegisters::enable_output`].
/// After it, writing `CLK_REP` or `CLK_GEN` selects that role, neither turns
/// the output off and both preserve the role. `CLK_REP` also unlocks seconds
/// writes unless the same request sets `CLK_LOCK`.
pub const fn registers<'a, D: HasClock>() -> [Register<'a, D>; REGISTER_COUNT] {
    [
        Register::new(
            8,
            const { &Handlers::new(Some(read_seconds::<D>), Some(write_seconds::<D>)) },
        ),
        Register::new(9, const { &Handlers::new(Some(read_ticks::<D>), None) }),
        Register::new(
            14,
            const { &Handlers::new(Some(read_config::<D>), Some(write_config::<D>)) },
        ),
    ]
}

fn read_seconds<D: HasClock>(device: &mut D) -> Applied<u32> {
    let counter_us = device.counter_us();
    let timestamp = device.clock().capture(counter_us);
    Applied::at(timestamp.seconds, timestamp)
}

fn write_seconds<D: HasClock>(device: &mut D, seconds: u32) -> Applied<u32> {
    let counter_us = device.counter_us();
    let timestamp = device.clock().write_seconds(counter_us, seconds);
    Applied::at(timestamp.seconds, timestamp)
}

fn read_ticks<D: HasClock>(device: &mut D) -> Applied<u16> {
    let counter_us = device.counter_us();
    let timestamp = device.clock().capture(counter_us);
    Applied::at(timestamp.ticks, timestamp)
}

fn read_config<D: HasClock>(device: &mut D) -> Applied<u8> {
    let counter_us = device.counter_us();
    let clock = device.clock();
    Applied::at(clock.config(), clock.capture(counter_us))
}

fn write_config<D: HasClock>(device: &mut D, requested: u8) -> Applied<u8> {
    let counter_us = device.counter_us();
    let clock = device.clock();
    Applied::at(clock.write_config(requested), clock.capture(counter_us))
}

#[cfg(test)]
mod tests;
