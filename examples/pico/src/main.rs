#![no_std]
#![no_main]
// RTIC 2.2 generates unsafe bodies inside unsafe functions from this macro.
#![allow(unsafe_op_in_unsafe_fn)]

use panic_halt as _;

// RP2040 boot ROM configures the board's QSPI flash through this boot stage.
#[cfg(feature = "rp2040")]
#[unsafe(link_section = ".boot2")]
#[used]
static BOOT2: [u8; 256] = rp2040_boot2::BOOT_LOADER_W25Q080;

#[cfg(feature = "rp2350")]
#[unsafe(link_section = ".start_block")]
#[used]
static IMAGE_DEF: harp_rp::hal::block::ImageDef = harp_rp::hal::block::ImageDef::secure_exe();

// The PAC names the timer interrupt differently on the two chip families.
macro_rules! firmware {
    ($timer_irq:ident, $alarm:ty, $clock_irq:ident, $clock_alarm:ty, $code_irq:ident, $code_alarm:ty, $timer:ident, $timer_init:ident, $usb:ident, $dpram:ident) => {
        #[rtic::app(device = harp_rp::hal::pac)]
        mod app {
            use fugit::ExtU32;
            use harp_fixture::Device;
            use harp_rp::hal::{self, clocks::Clock, pio::PIOExt, timer::Alarm};
            use harp_rp::{
                ClockOutput, ClockRole, SyncReceiver, TimeCodeOutput, UsbBus, UsbBusAllocator,
                UsbTransport,
            };
            use static_cell::StaticCell;

            static USB_BUS: StaticCell<UsbBusAllocator<UsbBus>> = StaticCell::new();

            #[shared]
            struct Shared {}

            #[local]
            struct Local {
                sync: SyncReceiver,
                usb: UsbTransport<'static>,
                device: Device,
                alarm: $alarm,
                clock_output: Option<ClockOutput<hal::pac::PIO0, hal::pio::SM0, $clock_alarm>>,
                time_code: Option<TimeCodeOutput<hal::pac::PIO0, hal::pio::SM1, $code_alarm>>,
            }

            #[init]
            fn init(cx: init::Context) -> (Shared, Local) {
                // SAFETY: RTIC init runs on core 0 with interrupts masked.
                unsafe { harp_rp::init_runtime() };
                let mut p = cx.device;
                let mut watchdog = hal::Watchdog::new(p.WATCHDOG);
                let clocks = hal::clocks::init_clocks_and_plls(
                    12_000_000,
                    p.XOSC,
                    p.CLOCKS,
                    p.PLL_SYS,
                    p.PLL_USB,
                    &mut p.RESETS,
                    &mut watchdog,
                )
                .ok()
                .unwrap();
                let mut timer = hal::Timer::$timer_init(p.$timer, &mut p.RESETS, &clocks);
                let sio = hal::Sio::new(p.SIO);
                let pins =
                    hal::gpio::Pins::new(p.IO_BANK0, p.PADS_BANK0, sio.gpio_bank0, &mut p.RESETS);
                let sync = SyncReceiver::new(
                    p.UART1,
                    pins.gpio5,
                    clocks.peripheral_clock.freq(),
                    &mut p.RESETS,
                );
                let bus = USB_BUS.init(UsbBusAllocator::new(UsbBus::new(
                    p.$usb,
                    p.$dpram,
                    clocks.usb_clock,
                    true,
                    &mut p.RESETS,
                )));
                let usb = UsbTransport::new::<harp_fixture::Scratch>(bus);
                let mut alarm = timer.alarm_0().unwrap();
                alarm.schedule(200.micros()).unwrap();
                alarm.enable_interrupt();
                let mut device = Device::new(harp_rp::now_us());
                let (mut pio, sm0, sm1, _, _) = p.PIO0.split(&mut p.RESETS);
                let clock_output = if cfg!(feature = "clock-output") {
                    Some(ClockOutput::new(
                        &mut device,
                        ClockRole::Generate,
                        &sync,
                        &mut pio,
                        sm0,
                        pins.gpio8,
                        timer.alarm_1().unwrap(),
                        clocks.system_clock.freq(),
                    ))
                } else {
                    None
                };
                let time_code = if cfg!(feature = "time-code") {
                    Some(TimeCodeOutput::new(
                        &mut device,
                        &mut pio,
                        sm1,
                        pins.gpio9,
                        timer.alarm_2().unwrap(),
                        clocks.system_clock.freq(),
                    ))
                } else {
                    None
                };
                (
                    Shared {},
                    Local {
                        sync,
                        usb,
                        alarm,
                        device,
                        clock_output,
                        time_code,
                    },
                )
            }

            #[task(binds = UART1_IRQ, priority = 3, local = [sync])]
            fn clock_interrupt(cx: clock_interrupt::Context) {
                cx.local.sync.on_interrupt();
            }

            #[task(binds = $clock_irq, priority = 3, local = [clock_output])]
            fn clock_output_interrupt(cx: clock_output_interrupt::Context) {
                if let Some(output) = cx.local.clock_output {
                    output.on_interrupt();
                }
            }

            // Below the sync clock interrupts, so it cannot delay them.
            #[task(binds = $code_irq, priority = 2, local = [time_code])]
            fn time_code_interrupt(cx: time_code_interrupt::Context) {
                if let Some(output) = cx.local.time_code {
                    output.on_interrupt();
                }
            }

            // Periodic service is bounded even when USB retains an unread OUT packet.
            #[task(binds = $timer_irq, priority = 1, local = [alarm, usb, device])]
            fn usb_service(cx: usb_service::Context) {
                cx.local.alarm.clear_interrupt();
                cx.local.alarm.schedule(200.micros()).unwrap();
                if let Some(action) = cx.local.usb.poll(cx.local.device) {
                    harp_rp::reset(action);
                }
            }
        }
    };
}

#[cfg(feature = "rp2040")]
firmware!(
    TIMER_IRQ_0,
    hal::timer::Alarm0,
    TIMER_IRQ_1,
    hal::timer::Alarm1,
    TIMER_IRQ_2,
    hal::timer::Alarm2,
    TIMER,
    new,
    USBCTRL_REGS,
    USBCTRL_DPRAM
);
#[cfg(feature = "rp2350")]
firmware!(
    TIMER0_IRQ_0,
    hal::timer::Alarm0<hal::timer::CopyableTimer0>,
    TIMER0_IRQ_1,
    hal::timer::Alarm1<hal::timer::CopyableTimer0>,
    TIMER0_IRQ_2,
    hal::timer::Alarm2<hal::timer::CopyableTimer0>,
    TIMER0,
    new_timer0,
    USB,
    USB_DPRAM
);
