//! Send the Harp Time Code as four USART characters.

use crate::timer::can_arm;
use harp_device::runtime::{Application, Device};
use harp_device::time_code::TimeCode;

unsafe extern "C" {
    fn harp_avr_code_cancel();
    fn harp_avr_code_arm(start_us: *const u64, second: u32, baud: u16) -> u8;
}

#[derive(Default)]
pub(crate) struct TimeCodeOutput {
    pending: Option<TimeCode>,
    armed: bool,
}

impl TimeCodeOutput {
    pub(crate) fn refresh<A: Application, const N: usize, const Q: usize>(
        &mut self,
        device: &Device<A, N, Q>,
        now: u64,
    ) {
        let code = device.next_time_code(now);
        if self.pending != code {
            self.pending = code;
            // SAFETY: The runtime exclusively configures the time code output.
            unsafe { harp_avr_code_cancel() };
            self.armed = false;
        }
    }

    pub(crate) fn arm(&mut self, now: u64) {
        if let Some(code) = self.pending
            && !self.armed
            && can_arm(code.start_us, now)
        {
            // SAFETY: The rate is validated by the shared core and the
            // peripheral updates its compare register with interrupts masked.
            self.armed = unsafe {
                harp_avr_code_arm(
                    &code.start_us,
                    code.second,
                    crate::baud::divisor(code.baud_rate),
                ) != 0
            };
        }
    }
}
