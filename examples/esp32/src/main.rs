#![no_std]
#![no_main]

use harp_device::runtime::Device;
use harp_fixture::Scratch;
esp_bootloader_esp_idf::esp_app_desc!();

#[esp_hal::main]
fn main() -> ! {
    let peripherals =
        esp_hal::init(esp_hal::Config::default().with_cpu_clock(esp_hal::clock::CpuClock::max()));
    let host = harp_esp32::host_uart(peripherals.UART0, peripherals.GPIO20, peripherals.GPIO21)
        .expect("UART0 supports 1 Mbit/s");
    let sync = harp_esp32::SyncInput::new(peripherals.UART1, peripherals.GPIO4)
        .expect("UART1 supports 100 kbit/s");
    let outputs = harp_esp32::Outputs {
        #[cfg(feature = "clock-output")]
        clock: Some(harp_esp32::ClockOutput::new(
            esp_hal::gpio::Io::new(peripherals.IO_MUX),
            peripherals.GPIO5,
        )),
        #[cfg(feature = "time-code")]
        time_code: Some(harp_esp32::TimeCodeOutput::new(peripherals.GPIO6)),
    };
    let device = Device::<Scratch>::new(harp_esp32::now_us());
    harp_esp32::run(host, sync, peripherals.LPWR, device, outputs, |_, _| {});
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
