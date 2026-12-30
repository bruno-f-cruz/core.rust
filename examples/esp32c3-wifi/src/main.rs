#![no_std]
#![no_main]

mod config;

use embassy_executor::Spawner;
use embassy_net::{Runner, StackResources};
use embassy_time::Timer;
use esp_hal::{clock::CpuClock, ram, rng::Rng, timer::timg::TimerGroup};
use esp_radio::wifi::{
    AuthenticationMethodConfig, Config, ControllerConfig, Interface, WifiController,
    sta::StationConfig,
};
use harp_device::runtime::{Action, Device};
use harp_fixture::Scratch;
use static_cell::StaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface>) -> ! {
    runner.run().await
}

#[embassy_executor::task]
async fn join_task(mut radio: WifiController<'static>) -> ! {
    loop {
        if radio.connect_async().await.is_ok() {
            let _ = radio.wait_for_disconnect_async().await;
        }
        Timer::after_secs(2).await;
    }
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: esp_bootloader_esp_idf::RECLAIMED_MEMORY_SIZE);
    esp_alloc::heap_allocator!(size: 36 * 1024);
    esp_rtos::start(TimerGroup::new(p.TIMG0).timer0);
    let station = StationConfig::default()
        .with_ssid(config::SSID.try_into().unwrap())
        .with_authentication(AuthenticationMethodConfig::Wpa2Personal(
            config::PASSWORD.try_into().unwrap(),
        ));
    let radio = WifiController::new(
        p.WIFI,
        ControllerConfig::default().with_initial_config(Config::Station(station)),
    )
    .unwrap();
    let rng = Rng::new();
    let seed = u64::from(rng.random()) << 32 | u64::from(rng.random());
    static NET: StaticCell<StackResources<2>> = StaticCell::new();
    let (stack, runner) = embassy_net::new(
        Interface::station(),
        embassy_net::Config::dhcpv4(Default::default()),
        NET.init(StackResources::new()),
        seed,
    );
    spawner.spawn(net_task(runner).unwrap());
    spawner.spawn(join_task(radio).unwrap());
    let mut device = Device::<Scratch>::new(harp_net::now_us());
    let action = harp_net::serve(
        stack,
        &mut device,
        &mut [0; harp_net::SOCKET_BUFFER],
        &mut [0; harp_net::SOCKET_BUFFER],
        |_, _| {},
    )
    .await;
    if action == Action::Bootloader {
        p.LPWR
            .register_block()
            .option1()
            .modify(|_, w| w.force_download_boot().set_bit());
    }
    esp_hal::system::software_reset()
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
