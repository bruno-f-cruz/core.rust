//! Run a Harp device on an RP2040 or RP2350.
//!
//! Select the chip with the `rp2040` or `rp2350` feature. Exactly one is
//! required.
//!
//! - [`UsbTransport`] connects a [`Device`] to a computer over USB.
//! - [`SyncReceiver`] follows an external Harp clock.
//! - [`ClockOutput`] generates or repeats the Harp clock. It is optional.
//! - [`TimeCodeOutput`] sends the Harp Time Code. It is optional.
//!
//! The firmware owns the chip setup, the pins and the interrupts. Call
//! [`init_runtime`] first and poll the transport from one task. The `pico`
//! example in this repository is a complete program.

#![no_std]

#[cfg(not(any(feature = "rp2040", feature = "rp2350")))]
compile_error!("select the chip with the `rp2040` or `rp2350` feature");

use harp_device::runtime::{Action, Application, Device};

#[cfg(feature = "rp2350")]
pub use rp235x_hal as hal;
#[cfg(feature = "rp2040")]
pub use rp2040_hal as hal;

mod clock_output;
mod sync;
mod time_code;
mod usb;

pub use clock_output::ClockOutput;
pub use hal::usb::UsbBus;
pub use harp_device::timing::ClockRole;
pub use sync::{Receiver as SyncReceiver, now_us};
pub use time_code::TimeCodeOutput;
pub use usb::UsbTransport;
pub use usb_device::bus::UsbBusAllocator;

/// Initialize the HAL startup state before taking locks or using peripherals.
///
/// # Safety
///
/// Call exactly once after reset on core 0, before starting core 1,
/// enabling interrupts, or using atomics backed by hardware spinlocks.
pub unsafe fn init_runtime() {
    // SAFETY: The caller establishes exclusive startup ownership.
    unsafe { hal::sio::spinlock_reset() };
    #[cfg(feature = "rp2350")]
    {
        // Match the RP235x HAL entry setup for its GPIO and double coprocessors.
        let cpacr = 0xe000_ed88 as *mut u32;
        // SAFETY: This is the core-local CPACR in privileged startup code.
        unsafe {
            let enabled = cpacr.read_volatile() | (0b11 << 8) | 0b11;
            cpacr.write_volatile(enabled);
        }
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
    }
}

/// Access a device briefly, for example through an RTIC resource lock.
pub trait DeviceAccess<A: Application, const Q: usize = 0> {
    /// Run `f` with exclusive access to the device.
    fn with<R>(&mut self, f: impl FnOnce(&mut Device<A, 64, Q>) -> R) -> R;
}

impl<A: Application, const Q: usize> DeviceAccess<A, Q> for Device<A, 64, Q> {
    fn with<R>(&mut self, f: impl FnOnce(&mut Device<A, 64, Q>) -> R) -> R {
        f(self)
    }
}

/// Apply the latest pending Harp clock capture before reading the counter.
pub fn synchronize_now<A: Application, const Q: usize>(device: &mut Device<A, 64, Q>) -> u64 {
    sync::snapshot(device)
}

/// Execute a reset action returned by the transport.
pub fn reset(action: Action) -> ! {
    match action {
        #[cfg(feature = "rp2040")]
        Action::Reboot => hal::reset(),
        #[cfg(feature = "rp2350")]
        Action::Reboot => hal::reboot::reboot(
            hal::reboot::RebootKind::Normal,
            hal::reboot::RebootArch::Normal,
        ),
        #[cfg(feature = "rp2040")]
        Action::Bootloader => hal::rom_data::reset_to_usb_boot(0, 0),
        #[cfg(feature = "rp2350")]
        Action::Bootloader => hal::reboot::reboot(
            hal::reboot::RebootKind::BootSel {
                picoboot_disabled: false,
                msd_disabled: false,
            },
            hal::reboot::RebootArch::Normal,
        ),
    }
}
