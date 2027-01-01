//! Coordinate the transport and clock peripherals from one foreground loop.

use crate::{sync::SyncReceiver, timer::now_us, uart::UartTransport};
use harp_device::runtime::{Action, Application, Device, Events};

unsafe extern "C" {
    fn harp_avr_init();
    fn harp_avr_reset(bootloader: u8) -> !;
}

pub(crate) fn reset(action: &Action) -> ! {
    // SAFETY: The transport has drained the last reply before reset.
    unsafe { harp_avr_reset(u8::from(*action == Action::Bootloader)) }
}

/// Initialize the MCU and run the Harp device over the upstream host USART.
///
/// Call exactly once from the AVR application's entry point. The initializer
/// receives the first reading of the monotonic microsecond counter; use it to
/// construct the device and set any application-specific initial state. When
/// enabled by features, this runtime starts the clock output in Off and the
/// Time Code output at 1 kbaud. The service callback runs about every 500 us
/// and should finish quickly enough for the host receive queue to drain.
pub fn run<A: Application, const N: usize, const Q: usize>(
    init: impl FnOnce(u64) -> Device<A, N, Q>,
    mut service: impl FnMut(&mut A, &mut Events<'_, A::Message, N>),
) -> ! {
    // SAFETY: The platform holds exclusive ownership of these peripherals.
    unsafe { harp_avr_init() };
    let mut device = init(now_us());
    let mut sync = SyncReceiver::new();
    let mut host = UartTransport::new();
    let mut next_service = 0;

    #[cfg(feature = "clock-output")]
    let mut clock = {
        device.enable_clock_output(harp_device::timing::ClockRole::Off);
        crate::clock_output::ClockOutput::default()
    };
    #[cfg(feature = "time-code")]
    let mut time_code = {
        device.enable_time_code();
        crate::time_code::TimeCodeOutput::default()
    };

    loop {
        let mut dirty = sync.poll(&mut device);
        let now = now_us();
        #[cfg(feature = "clock-output")]
        clock.arm(now);
        #[cfg(feature = "time-code")]
        time_code.arm(now);

        let service_due = now >= next_service;
        if service_due {
            host.check_connection(&mut device, now);
        }
        dirty |= host.poll(&mut device, now);

        // Bound service latency even with continuous host traffic.
        if service_due {
            next_service = now + 500;
            dirty = true;
            device.service(now, &mut service);
            host.queue_events(&mut device, now);
        }
        if dirty {
            #[cfg(feature = "clock-output")]
            clock.refresh(&device, now);
            #[cfg(feature = "time-code")]
            time_code.refresh(&device, now);
        }
    }
}
