#![no_std]
#![no_main]

use core::panic::PanicInfo;
use harp_device::runtime::Device;
use harp_fixture::Scratch;

// Reserve one queued frame to leave stack space on the 4 KiB ATxmega32A4U.
const SCHEDULED_CAPACITY: usize = 1;

#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    harp_atxmega::run(Device::<Scratch, 1, SCHEDULED_CAPACITY>::new, |_, _| {});
}

#[panic_handler]
fn panic(_: &PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
