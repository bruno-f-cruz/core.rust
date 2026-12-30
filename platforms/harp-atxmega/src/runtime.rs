use harp_device::runtime::{Action, Application, Device, Events};
use harp_device::sync::Decoder;
use harp_protocol::MAX_FRAME_LEN;

#[cfg(feature = "time-code")]
use harp_device::time_code::TimeCode;
#[cfg(feature = "clock-output")]
use harp_device::{sync::ClockFrame, timing::ClockRole};

unsafe extern "C" {
    fn harp_avr_init();
    fn harp_avr_now(result: *mut u64);
    fn harp_avr_sync_read(now: *mut u64) -> i16;
    fn harp_avr_host_read() -> i16;
    fn harp_avr_host_ready() -> u8;
    fn harp_avr_host_clear(closed: bool);
    fn harp_avr_host_write(byte: u8) -> u8;
    fn harp_avr_host_idle() -> u8;
    fn harp_avr_reset(bootloader: u8) -> !;
    #[cfg(feature = "clock-output")]
    fn harp_avr_clock_role(role: u8);
    #[cfg(feature = "clock-output")]
    fn harp_avr_clock_cancel();
    #[cfg(feature = "clock-output")]
    fn harp_avr_clock_arm(start_us: *const u64, bytes: *const u8) -> u8;
    #[cfg(feature = "time-code")]
    fn harp_avr_code_cancel();
    #[cfg(feature = "time-code")]
    fn harp_avr_code_arm(start_us: *const u64, second: u32, baud: u16) -> u8;
}

#[derive(Default)]
struct Outputs {
    #[cfg(feature = "clock-output")]
    clock: Option<ClockFrame>,
    #[cfg(feature = "clock-output")]
    clock_armed: bool,
    #[cfg(feature = "time-code")]
    code: Option<TimeCode>,
    #[cfg(feature = "time-code")]
    code_armed: bool,
}

impl Outputs {
    fn refresh<A: Application, const N: usize>(&mut self, _device: &Device<A, N>, _now: u64) {
        #[cfg(feature = "clock-output")]
        {
            let role = match _device.clock_role() {
                Some(ClockRole::Repeat) => 1,
                Some(ClockRole::Generate) => 2,
                _ => 0,
            };
            // SAFETY: Only this loop configures the clock output.
            unsafe { harp_avr_clock_role(role) };
            let clock = _device.next_clock_frame(_now);
            if self.clock != clock {
                self.clock = clock;
                // SAFETY: The peripheral copies the bytes before returning.
                unsafe {
                    harp_avr_clock_cancel();
                }
                self.clock_armed = false;
            }
        }
        #[cfg(feature = "time-code")]
        {
            let code = _device.next_time_code(_now);
            if self.code != code {
                self.code = code;
                // SAFETY: Only this loop configures the time code output.
                unsafe { harp_avr_code_cancel() };
                self.code_armed = false;
            }
        }
    }

    fn arm(&mut self, _now: u64) {
        #[cfg(feature = "clock-output")]
        if let Some(clock) = self.clock
            && !self.clock_armed
            && (25..8_000).contains(&clock.start_us.wrapping_sub(_now))
        {
            // SAFETY: The peripheral copies all six bytes before returning.
            self.clock_armed =
                unsafe { harp_avr_clock_arm(&clock.start_us, clock.bytes.as_ptr()) != 0 };
        }
        #[cfg(feature = "time-code")]
        if let Some(code) = self.code
            && !self.code_armed
            && (25..8_000).contains(&code.start_us.wrapping_sub(_now))
        {
            // SAFETY: The rate is validated by the shared core and the
            // peripheral updates its compare register with interrupts masked.
            self.code_armed = unsafe {
                harp_avr_code_arm(
                    &code.start_us,
                    code.second,
                    crate::baud::divisor(code.baud_rate),
                ) != 0
            };
        }
    }
}

/// Initialize the MCU and run the Harp device over the upstream host USART.
///
/// Call exactly once from the AVR application's entry point. The initializer
/// receives the first reading of the monotonic microsecond counter; use it to
/// construct the device and set any application-specific initial state. When
/// enabled by features, this runtime starts the clock output in Off and the
/// Time Code output at 1 kbaud. The service callback runs about every 500 us
/// and should finish quickly enough for the host receive queue to drain.
pub fn run<A: Application, const N: usize>(
    init: impl FnOnce(u64) -> Device<A, N>,
    mut service: impl FnMut(&mut A, &mut Events<'_, A::Message, N>),
) -> ! {
    // SAFETY: The platform holds exclusive ownership of these peripherals.
    unsafe { harp_avr_init() };
    let mut device = init(now_us());
    #[cfg(feature = "clock-output")]
    device.enable_clock_output(ClockRole::Off);
    #[cfg(feature = "time-code")]
    device.enable_time_code();

    let mut decoder = Decoder::new();
    let mut outputs = Outputs::default();
    let mut reply = [0; MAX_FRAME_LEN];
    let mut sent = 0;
    let mut len = 0;
    let mut transmitting = false;
    let mut action = None;
    let mut next_service = 0;
    let mut blocked_since = None;
    let mut closed = false;

    loop {
        let mut dirty = false;
        loop {
            let mut captured = 0;
            // SAFETY: The out pointer is writable for one u64.
            match unsafe { harp_avr_sync_read(&mut captured) } {
                -1 => break,
                -2 => decoder.reset(),
                byte => {
                    if let Some(second) = decoder.push(byte as u8, captured) {
                        device.synchronize(captured, second);
                        dirty = true;
                    }
                }
            }
        }
        let now = now_us();
        outputs.arm(now);

        let service_due = now >= next_service;
        if service_due {
            // SAFETY: These calls sample CTS and reset only the host RX queue.
            if unsafe { harp_avr_host_ready() } != 0 {
                blocked_since = None;
                if closed {
                    unsafe { harp_avr_host_clear(false) };
                    closed = false;
                }
            } else if !closed && now - *blocked_since.get_or_insert(now) >= 3_000_000 {
                device.disconnect_at(now);
                len = sent;
                action = None;
                unsafe { harp_avr_host_clear(true) };
                closed = true;
            }
        }

        if closed {
            // Keep the session in Standby until the bridge can accept data.
        } else if sent < len {
            // SAFETY: The shim tests CTS and the TX data register.
            if unsafe { harp_avr_host_write(reply[sent]) } != 0 {
                sent += 1;
                transmitting = true;
            }
        } else if let Some(action) = &action {
            // The last write must leave the shift register before RESET.
            // SAFETY: Reset hands control to the resident AVR boot code.
            if !transmitting || unsafe { harp_avr_host_idle() } != 0 {
                unsafe { harp_avr_reset(u8::from(*action == Action::Bootloader)) };
            }
        } else {
            // SAFETY: The shim synchronizes the interrupt-owned receive queue.
            let byte = unsafe { harp_avr_host_read() };
            let frame = match byte {
                -2 => {
                    device.disconnect_at(now);
                    None
                }
                -1 => None,
                byte => {
                    dirty = true;
                    device.receive(byte as u8, now)
                }
            };
            if let Some(frame) = frame {
                sent = 0;
                len = frame.len();
                reply[..len].copy_from_slice(frame);
            }
            action = device.take_action();
        }

        // Service events, heartbeat and dump at a bounded rate even during
        // continuous host traffic. Keep an already queued reply first.
        if service_due {
            next_service = now + 500;
            dirty = true;
            device.service(now, &mut service);
            if !closed && sent == len && action.is_none() {
                sent = 0;
                len = copy_frame(device.next_dump(now), &mut reply)
                    .or_else(|| copy_frame(device.periodic(now), &mut reply))
                    .or_else(|| copy_frame(device.next_event(now), &mut reply))
                    .unwrap_or(0);
            }
        }
        if dirty {
            outputs.refresh(&device, now);
        }
    }
}

fn now_us() -> u64 {
    let mut result = 0;
    // SAFETY: The out pointer is writable for one u64. Both toolchains
    // exchange the counter through memory.
    unsafe { harp_avr_now(&mut result) };
    result
}

fn copy_frame(frame: Option<&[u8]>, reply: &mut [u8]) -> Option<usize> {
    let frame = frame?;
    reply[..frame.len()].copy_from_slice(frame);
    Some(frame.len())
}
