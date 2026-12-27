//! RP2040/RP2350 UART1 receiver for the Harp Synchronization Clock.

use core::cell::RefCell;

use embassy_rp::interrupt::typelevel::{Handler, UART1_IRQ};
use embassy_rp::interrupt::{Interrupt, InterruptExt, Priority};
use embassy_rp::pac;
use embassy_rp::peripherals::{PIN_5, UART1};
use embassy_rp::uart::{Blocking, Config, UartRx};
use embassy_rp::{Peri, bind_interrupts};
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, block_for};
use harp_device::runtime::{Application, Device};
use harp_device::sync::{BAUD_RATE, Decoder};

static DECODER: Mutex<CriticalSectionRawMutex, RefCell<Decoder>> =
    Mutex::new(RefCell::new(Decoder::new()));
static CAPTURE: Signal<CriticalSectionRawMutex, (u64, u32)> = Signal::new();

struct SyncInterrupt;

impl Handler<UART1_IRQ> for SyncInterrupt {
    unsafe fn on_interrupt() {
        let received_us = Instant::now().as_micros();
        let regs = pac::UART1;
        if regs.uartfr().read().rxfe() {
            return;
        }

        // With the FIFO disabled, reading the single byte clears the RX IRQ.
        let byte = regs.uartdr().read();
        if byte.oe() || byte.be() || byte.pe() || byte.fe() {
            DECODER.lock(|decoder| decoder.borrow_mut().reset());
            return;
        }
        let capture = DECODER.lock(|decoder| decoder.borrow_mut().push(byte.data(), received_us));
        if let Some(seconds) = capture {
            CAPTURE.signal((received_us, seconds));
        }
    }
}

bind_interrupts!(struct SyncIrqs {
    UART1_IRQ => SyncInterrupt;
});

struct Receiver {
    _uart: UartRx<'static, Blocking>,
}

impl Receiver {
    fn new(uart: Peri<'static, UART1>, pin: Peri<'static, PIN_5>) -> Self {
        let mut config = Config::default();
        config.baudrate = BAUD_RATE;
        let rx = UartRx::new_blocking(uart, pin, config);

        let regs = pac::UART1;
        regs.uartcr().write(|_| {});
        // Wait for any in-flight character before changing the line control.
        block_for(Duration::from_micros(15 * 1_000_000 / u64::from(BAUD_RATE)));
        // The isolated final byte must raise RX immediately on reception.
        regs.uartlcr_h().modify(|w| w.set_fen(false));
        if !regs.uartfr().read().rxfe() {
            let _ = regs.uartdr().read();
        }
        DECODER.lock(|decoder| decoder.borrow_mut().reset());
        CAPTURE.reset();

        Interrupt::UART1_IRQ.set_priority(Priority::P0);
        Interrupt::UART1_IRQ.unpend();
        regs.uartimsc().write(|w| w.set_rxim(true));
        // SAFETY: SyncIrqs binds UART1_IRQ, and its receive state is ready.
        unsafe { Interrupt::UART1_IRQ.enable() };
        regs.uartcr().write(|w| {
            w.set_uarten(true);
            w.set_rxe(true);
        });

        Self { _uart: rx }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        Interrupt::UART1_IRQ.disable();
        pac::UART1.uartimsc().write(|_| {});
        pac::UART1.uartcr().write(|_| {});
        CAPTURE.reset();
    }
}

/// Applies synchronization captures on the device task using their IRQ timestamps.
/// If the task is delayed, only the newest completed capture is needed.
pub async fn run<A: Application>(
    device: &RefCell<Device<A>>,
    uart: Peri<'static, UART1>,
    rx: Peri<'static, PIN_5>,
) {
    let _receiver = Receiver::new(uart, rx);
    loop {
        let (received_us, seconds) = CAPTURE.wait().await;
        device.borrow_mut().synchronize(received_us, seconds);
    }
}
