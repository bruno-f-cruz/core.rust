use esp_hal::gpio::{Level, Output, OutputConfig, OutputPin};
use harp_device::time_code::{PACKET_BITS, TimeCode};

/// Optional Harp Time Code paced by the foreground device loop.
pub struct TimeCodeOutput {
    pin: Output<'static>,
    packet: Option<TimeCode>,
    bits: u64,
    index: u32,
    deadline: u64,
}

impl TimeCodeOutput {
    /// Creates the output in its idle-high state.
    pub fn new(pin: impl OutputPin + 'static) -> Self {
        Self {
            pin: Output::new(pin, Level::High, OutputConfig::default()),
            packet: None,
            bits: 0,
            index: 0,
            deadline: 0,
        }
    }

    pub(crate) fn publish(&mut self, packet: Option<TimeCode>) {
        if self.index != 0 || self.packet == packet {
            return;
        }
        self.packet = packet;
        if let Some(packet) = self.packet {
            self.bits = packet.line_bits();
            self.deadline = packet.start_us;
        }
    }

    pub(crate) fn poll(&mut self, now: u64) {
        let Some(packet) = self.packet else { return };
        let late = now.wrapping_sub(self.deadline) as i64;
        if late < 0 {
            return;
        }

        // Drop a stale packet rather than emitting a compressed bit stream.
        if self.index == PACKET_BITS || late as u64 >= u64::from(1_000_000 / packet.baud_rate / 2) {
            self.pin.set_high();
            self.index = 0;
            self.packet = None;
            return;
        }
        self.pin.set_level(Level::from(self.bits & 1 != 0));
        self.bits >>= 1;
        self.index += 1;
        let offset = self.index * 1_000_000 / packet.baud_rate;
        self.deadline = packet.start_us.wrapping_add(u64::from(offset));
    }
}

impl Drop for TimeCodeOutput {
    fn drop(&mut self) {
        self.pin.set_high();
    }
}
