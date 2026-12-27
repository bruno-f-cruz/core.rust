#![no_std]

use core::cell::RefCell;

use cortex_m::peripheral::SCB;
use harp_device::runtime::{Action, Application, Device};

#[cfg(feature = "rp2040")]
pub use rp2040_hal as hal;
#[cfg(feature = "rp2350")]
pub use rp235x_hal as hal;

mod sync;
mod usb;

pub use hal::usb::UsbBus;
pub use sync::{Receiver as SyncReceiver, now_us};
pub use usb::UsbTransport;
pub use usb_device::bus::UsbBusAllocator;

/// Access a device briefly, for example through an RTIC resource lock.
pub trait DeviceAccess<A: Application> {
    fn with<R>(&mut self, f: impl FnOnce(&mut Device<A>) -> R) -> R;
}

impl<A: Application> DeviceAccess<A> for &mut Device<A> {
    fn with<R>(&mut self, f: impl FnOnce(&mut Device<A>) -> R) -> R {
        f(self)
    }
}

impl<A: Application> DeviceAccess<A> for &RefCell<Device<A>> {
    fn with<R>(&mut self, f: impl FnOnce(&mut Device<A>) -> R) -> R {
        f(&mut self.borrow_mut())
    }
}

/// Apply the latest pending Harp clock capture before reading the counter.
pub fn synchronize_now<A: Application>(device: &mut Device<A>) -> u64 {
    sync::snapshot(device)
}

/// Execute a reset action returned by the transport.
pub fn reset(action: Action) -> ! {
    match action {
        Action::Reboot => SCB::sys_reset(),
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
