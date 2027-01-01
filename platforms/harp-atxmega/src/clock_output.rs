//! Generate or repeat the Harp Synchronization Clock.

use crate::timer::can_arm;
use harp_device::runtime::{Application, Device};
use harp_device::{sync::ClockFrame, timing::ClockRole};

unsafe extern "C" {
    fn harp_avr_clock_role(role: u8);
    fn harp_avr_clock_cancel();
    fn harp_avr_clock_arm(start_us: *const u64, bytes: *const u8) -> u8;
}

#[derive(Default)]
pub(crate) struct ClockOutput {
    pending: Option<ClockFrame>,
    armed: bool,
}

impl ClockOutput {
    pub(crate) fn refresh<A: Application, const N: usize, const Q: usize>(
        &mut self,
        device: &Device<A, N, Q>,
        now: u64,
    ) {
        let role = match device.clock_role() {
            Some(ClockRole::Repeat) => 1,
            Some(ClockRole::Generate) => 2,
            _ => 0,
        };
        // SAFETY: The runtime exclusively configures the clock output.
        unsafe { harp_avr_clock_role(role) };
        let clock = device.next_clock_frame(now);
        if self.pending != clock {
            self.pending = clock;
            // SAFETY: The runtime exclusively owns the clock compare channel.
            unsafe { harp_avr_clock_cancel() };
            self.armed = false;
        }
    }

    pub(crate) fn arm(&mut self, now: u64) {
        if let Some(clock) = self.pending
            && !self.armed
            && can_arm(clock.start_us, now)
        {
            // SAFETY: The peripheral copies all six bytes before returning.
            self.armed = unsafe { harp_avr_clock_arm(&clock.start_us, clock.bytes.as_ptr()) != 0 };
        }
    }
}
