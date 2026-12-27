#![no_std]
#![no_main]

use panic_halt as _;

#[rtic::app(device = embassy_rp::pac, peripherals = false, dispatchers = [SWI_IRQ_0])]
mod app {
    use core::cell::RefCell;
    use embassy_rp::interrupt::typelevel::{Binding, Handler, USBCTRL_IRQ};
    use embassy_rp::pac::{Interrupt, NVIC_PRIO_BITS};
    use embassy_rp::peripherals::USB;
    use embassy_rp::usb::{Driver, InterruptHandler};
    use embassy_time::Instant;
    use harp_fixture::Device;
    use harp_rp::SyncReceiver;

    struct UsbIrq;
    // SAFETY: RTIC binds USBCTRL_IRQ to usb_interrupt, which calls the HAL handler.
    unsafe impl Binding<USBCTRL_IRQ, InterruptHandler<USB>> for UsbIrq {}

    #[shared]
    struct Shared {}

    #[local]
    struct Local {
        usb: Option<Driver<'static, USB>>,
        clock: SyncReceiver,
    }

    #[init]
    fn init(mut cx: init::Context) -> (Shared, Local) {
        let p = embassy_rp::init(Default::default());
        let usb = Driver::new(p.USB, UsbIrq);
        let clock = SyncReceiver::new(p.UART1, p.PIN_5);
        // This fixture has no DMA transfers or GPIO interrupt sources.
        // Embassy enables these lines at init using its own priority encoding.
        embassy_rp::interrupt::InterruptExt::disable(Interrupt::DMA_IRQ_0);
        embassy_rp::interrupt::InterruptExt::disable(Interrupt::IO_IRQ_BANK0);

        // The HAL timer wakes the USB worker on its receive timeout.
        // Run at the same logical priority as USBCTRL_IRQ.
        #[cfg(feature = "rp2040")]
        let timer = Interrupt::TIMER_IRQ_0;
        #[cfg(feature = "rp2350")]
        let timer = Interrupt::TIMER0_IRQ_0;
        let priority = ((1_u8 << NVIC_PRIO_BITS) - 2) << (8 - NVIC_PRIO_BITS);
        // SAFETY: RTIC keeps interrupts disabled in init. The HAL owns this IRQ.
        unsafe { cx.core.NVIC.set_priority(timer, priority) };

        usb_worker::spawn().unwrap();
        (
            Shared {},
            Local {
                usb: Some(usb),
                clock,
            },
        )
    }

    #[task(binds = UART1_IRQ, priority = 3, local = [clock])]
    fn clock_interrupt(cx: clock_interrupt::Context) {
        cx.local.clock.on_interrupt();
    }

    #[task(binds = USBCTRL_IRQ, priority = 2)]
    fn usb_interrupt(_: usb_interrupt::Context) {
        // SAFETY: This function runs only as the bound USBCTRL_IRQ handler.
        unsafe { <InterruptHandler<USB> as Handler<USBCTRL_IRQ>>::on_interrupt() };
    }

    #[task(priority = 1, local = [usb])]
    async fn usb_worker(cx: usb_worker::Context) {
        let usb = cx.local.usb.take().unwrap();
        let device = RefCell::new(Device::new(Instant::now().as_micros()));
        harp_rp::run_usb(usb, &device).await;
    }
}
