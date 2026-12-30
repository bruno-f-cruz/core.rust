//! Operating mode and periodic event policy for Harp devices.
//!
//! The caller supplies link state and Harp second boundaries. Check
//! [`OperationControl::allows_events`] when admitting and sending events.
//! Discard queued events and pending event transmissions on disconnect or
//! when [`AppliedOperation::discard_events`] is set, before accepting events
//! for another Active session. The caller supplies synchronization between
//! the policy, event queue, and transport.

use harp_protocol::{Error, Timestamp};

use crate::events::Event;

/// Address of the U8 operation control register.
pub const CONTROL_ADDRESS: u8 = 10;
/// Address of the U16 heartbeat register.
pub const HEARTBEAT_ADDRESS: u8 = 18;

const TIMESTAMP_SECONDS_ADDRESS: u8 = 8;
const MODE_MASK: u8 = 0x03;
const HEARTBEAT_EN: u8 = 0x04;
const DUMP: u8 = 0x08;
const MUTE_RPL: u8 = 0x10;
const VISUAL_EN: u8 = 0x20;
const OPLED_EN: u8 = 0x40;
const ALIVE_EN: u8 = 0x80;

/// The supported Harp operating modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OperationMode {
    /// Replies to requests and sends no events.
    Standby = 0,
    /// Replies to requests and sends events.
    Active = 1,
}

/// The masked mode bits from a write requesting an unsupported mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsupportedMode(pub u8);

/// The stored value and actions requested by a valid operation control write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppliedOperation {
    /// The current register value with the DUMP action bit cleared.
    pub value: u8,
    /// The request set DUMP. The caller handles the reply and dump sequence.
    pub dump_requested: bool,
    /// The write changed Active to Standby. Discard pending events.
    pub discard_events: bool,
}

/// The synchronous state of `R_OPERATION_CTRL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperationControl {
    value: u8,
}

impl Default for OperationControl {
    fn default() -> Self {
        Self::new()
    }
}

impl OperationControl {
    /// Boots in Standby with heartbeat, Alive, and both visual flags enabled.
    pub const fn new() -> Self {
        Self {
            value: HEARTBEAT_EN | VISUAL_EN | OPLED_EN | ALIVE_EN,
        }
    }

    /// Returns the register readback value.
    pub const fn read(&self) -> u8 {
        self.value
    }

    /// Applies a write from the connected controller.
    ///
    /// Reserved and deprecated Speed modes yield an error and leave all
    /// settings intact. Each valid write with DUMP set requests a dump.
    pub fn write(&mut self, value: u8) -> Result<AppliedOperation, UnsupportedMode> {
        let mode = value & MODE_MASK;
        if mode > OperationMode::Active as u8 {
            return Err(UnsupportedMode(mode));
        }

        let discard_events = self.allows_events() && mode == OperationMode::Standby as u8;
        self.value = value & !DUMP;
        Ok(AppliedOperation {
            value: self.value,
            dump_requested: value & DUMP != 0,
            discard_events,
        })
    }

    /// The current operating mode.
    pub const fn mode(&self) -> OperationMode {
        if self.allows_events() {
            OperationMode::Active
        } else {
            OperationMode::Standby
        }
    }

    /// Immediately enters Standby and preserves the configured flags. The
    /// caller discards queued and pending events for the disconnected link.
    /// A reconnect starts in Standby until the controller sets Active.
    pub fn disconnect(&mut self) {
        self.value &= !MODE_MASK;
    }

    /// Whether the mode permits events. Application-specific event settings
    /// may further restrict which events are sent.
    pub const fn allows_events(&self) -> bool {
        self.value & MODE_MASK == OperationMode::Active as u8
    }

    /// Whether the controller asked for no replies.
    pub const fn replies_muted(&self) -> bool {
        self.value & MUTE_RPL != 0
    }

    /// Whether the controller allows the device's visual indicators.
    pub const fn visual_indicators_enabled(&self) -> bool {
        self.value & VISUAL_EN != 0
    }

    /// Whether the controller allows the operation LED.
    pub const fn operation_led_enabled(&self) -> bool {
        self.value & OPLED_EN != 0
    }

    /// Returns the `R_HEARTBEAT` value. Set `synchronized` when locked to an
    /// external Harp clock or when the device generates that clock.
    pub const fn heartbeat(&self, synchronized: bool) -> u16 {
        ((self.allows_events() as u16) << 1) | synchronized as u16
    }

    /// Captures the periodic event for the given Harp second boundary.
    ///
    /// Call once at each second boundary with the new seconds value and
    /// synchronization state. Heartbeat takes precedence over legacy Alive.
    /// The returned event retains the boundary timestamp during delivery.
    pub fn periodic_event(&self, seconds: u32, synchronized: bool) -> Option<PeriodicEvent> {
        if !self.allows_events() {
            return None;
        }
        let timestamp = Timestamp { seconds, ticks: 0 };
        if self.value & HEARTBEAT_EN != 0 {
            Some(PeriodicEvent::Heartbeat(Event {
                address: HEARTBEAT_ADDRESS,
                timestamp,
                value: self.heartbeat(synchronized),
            }))
        } else if self.value & ALIVE_EN != 0 {
            Some(PeriodicEvent::Alive(Event {
                address: TIMESTAMP_SECONDS_ADDRESS,
                timestamp,
                value: seconds,
            }))
        } else {
            None
        }
    }
}

/// A captured Heartbeat or legacy Alive event suitable for queueing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PeriodicEvent {
    /// The `R_HEARTBEAT` event.
    Heartbeat(Event<u16>),
    /// The legacy `R_TIMESTAMP_SECOND` event.
    Alive(Event<u32>),
}

impl PeriodicEvent {
    /// Encodes the captured event into the caller's buffer.
    pub fn encode(&self, output: &mut [u8]) -> Result<usize, Error> {
        match self {
            Self::Heartbeat(event) => event.encode(output),
            Self::Alive(event) => event.encode(output),
        }
    }
}

#[cfg(test)]
mod tests;
