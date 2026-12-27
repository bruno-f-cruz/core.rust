#![no_std]
#![no_main]

use core::cell::RefCell;
use embassy_executor::Spawner;
use embassy_time::Instant;
use harp_fixture::Device;
use panic_halt as _;

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let peripherals = embassy_rp::init(Default::default());
    let device = RefCell::new(Device::new(Instant::now().as_micros()));
    harp_pico::run(peripherals.USB, &device).await;
}
