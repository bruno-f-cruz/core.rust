#![no_std]
#![no_main]

mod config;

use cyw43_pio::{PioSpi, RM2_CLOCK_DIVIDER};
use embassy_executor::Spawner;
use embassy_net::{Runner, StackResources};
use embassy_rp::{
    bind_interrupts, dma,
    gpio::{Level, Output},
    peripherals::{DMA_CH0, PIO0},
    pio::{InterruptHandler, Pio},
};
use embassy_time::Timer;
use harp_device::runtime::{Action, Device};
use harp_fixture::Scratch;
use panic_halt as _;
use static_cell::StaticCell;

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>;
});

type RadioRunner = cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, PioSpi<'static, PIO0, 0>>>;

#[embassy_executor::task]
async fn radio_task(runner: RadioRunner) -> ! {
    runner.run().await
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, cyw43::NetDriver<'static>>) -> ! {
    runner.run().await
}

#[embassy_executor::task]
async fn join_task(mut radio: cyw43::Control<'static>, stack: embassy_net::Stack<'static>) -> ! {
    loop {
        if radio
            .join(
                config::SSID,
                cyw43::JoinOptions::new(config::PASSWORD.as_bytes()),
            )
            .await
            .is_ok()
        {
            while stack.is_link_up() {
                Timer::after_secs(1).await;
            }
        }
        Timer::after_secs(2).await;
    }
}

#[embassy_executor::main(
    executor = "embassy_rp::executor::Executor",
    entry = "cortex_m_rt::entry"
)]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    let mut pio = Pio::new(p.PIO0, Irqs);
    let spi = PioSpi::new(
        &mut pio.common,
        pio.sm0,
        RM2_CLOCK_DIVIDER,
        pio.irq0,
        Output::new(p.PIN_25, Level::High),
        p.PIN_24,
        p.PIN_29,
        dma::Channel::new(p.DMA_CH0, Irqs),
    );
    static RADIO: StaticCell<cyw43::State> = StaticCell::new();
    let (adapter, mut radio, runner) = cyw43::new(
        RADIO.init(cyw43::State::new()),
        Output::new(p.PIN_23, Level::Low),
        spi,
        cyw43::aligned_bytes!("../firmware/43439A0.bin"),
        cyw43::aligned_bytes!("../firmware/nvram_rp2040.bin"),
    )
    .await;
    spawner.spawn(radio_task(runner).unwrap());
    radio
        .init(cyw43::aligned_bytes!("../firmware/43439A0_clm.bin"))
        .await;

    let seed = u64::from(embassy_rp::clocks::RoscRng.next_u32()) << 32
        | u64::from(embassy_rp::clocks::RoscRng.next_u32());
    static NET: StaticCell<StackResources<2>> = StaticCell::new();
    let (stack, runner) = embassy_net::new(
        adapter,
        embassy_net::Config::dhcpv4(Default::default()),
        NET.init(StackResources::new()),
        seed,
    );
    spawner.spawn(net_task(runner).unwrap());
    spawner.spawn(join_task(radio, stack).unwrap());
    let mut device = Device::<Scratch>::new(harp_net::now_us());
    let action = harp_net::serve(
        stack,
        &mut device,
        &mut [0; harp_net::SOCKET_BUFFER],
        &mut [0; harp_net::SOCKET_BUFFER],
        |_, _| {},
    )
    .await;
    match action {
        Action::Reboot => cortex_m::peripheral::SCB::sys_reset(),
        Action::Bootloader => {
            embassy_rp::rom_data::reset_to_usb_boot(0, 0);
        }
    }
}
