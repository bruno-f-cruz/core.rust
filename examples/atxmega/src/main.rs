#![no_std]
#![no_main]

use core::panic::PanicInfo;
use harp_device::runtime::Device;
use harp_fixture::Scratch;

#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    harp_atxmega::run(Device::<Scratch, 1>::new, |_, _| {});
}

#[panic_handler]
fn panic(_: &PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
