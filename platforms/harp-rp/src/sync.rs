//! RP2040/RP2350 UART1 receiver for the Harp Synchronization Clock.

use core::cell::RefCell;

use embassy_rp::Peri;
use embassy_rp::Peri;
#[cfg(not(feature = "rtic"))]
use embassy_rp::bind_interrupts;
#[cfg(not(feature = "rtic"))]
use embassy_rp::interrupt::typelevel::{Handler, UART1_IRQ};
#[cfg(not(feature = "rtic"))]
use embassy_rp::interrupt::Priority;
use embassy_rp::interrupt::{Interrupt, InterruptExt};
use embassy_rp::pac;
use embassy_rp::peripherals::{PIN_5, UART1};
use embassy_rp::uart::{Blocking, Config, UartRx};
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use embassy_time::{Duration, Instant, block_for};
use harp_device::runtime::{Application, Device};
use harp_device::sync::{BAUD_RATE, Decoder};

static DECODER: Mutex<CriticalSectionRawMutex, RefCell<Decoder>> =
    Mutex::new(RefCell::new(Decoder::new()));
static CAPTURE: Mutex<CriticalSectionRawMutex, RefCell<Option<(u64, u32)>>> =
    Mutex::new(RefCell::new(None));

fn receive() {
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
        CAPTURE.lock(|pending| *pending.borrow_mut() = Some((received_us, seconds)));
    }
}

#[cfg(not(feature = "rtic"))]
struct SyncInterrupt;

#[cfg(not(feature = "rtic"))]
impl Handler<UART1_IRQ> for SyncInterrupt {
    unsafe fn on_interrupt() {
        receive();
    }
}

#[cfg(not(feature = "rtic"))]
bind_interrupts!(struct SyncIrqs {
    UART1_IRQ => SyncInterrupt;
});

/// UART1 receiver for Harp clock time codes on GPIO5.
pub struct Receiver {
    _uart: UartRx<'static, Blocking>,
}

impl Receiver {
    /// Configure UART1 for clock reception. With RTIC, call this in init
    /// and bind UART1_IRQ to `Self::on_interrupt` in the application.
    pub fn new(uart: Peri<'static, UART1>, pin: Peri<'static, PIN_5>) -> Self {
        let mut config = Config::default();
        config.baudrate = BAUD_RATE;
        let rx = UartRx::new_blocking(uart, pin, config);
        // Keep the input at the UART idle level without a clock attached.
        pac::PADS_BANK0.gpio(5).modify(|w| {
            w.set_pue(true);
            w.set_pde(false);
        });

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
        CAPTURE.lock(|pending| *pending.borrow_mut() = None);

        #[cfg(not(feature = "rtic"))]
        Interrupt::UART1_IRQ.set_priority(Priority::P0);
        Interrupt::UART1_IRQ.unpend();
        regs.uartimsc().write(|w| w.set_rxim(true));
        // SAFETY: SyncIrqs binds UART1_IRQ, and its receive state is ready.
        #[cfg(not(feature = "rtic"))]
        unsafe {
            Interrupt::UART1_IRQ.enable()
        };
        regs.uartcr().write(|w| {
            w.set_uarten(true);
            w.set_rxe(true);
        });

        Self { _uart: rx }
    }

    /// Process one UART byte and publish a completed clock capture, if any.
    #[cfg(feature = "rtic")]
    pub fn on_interrupt(&mut self) {
        receive();
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        Interrupt::UART1_IRQ.disable();
        pac::UART1.uartimsc().write(|_| {});
        pac::UART1.uartcr().write(|_| {});
        CAPTURE.lock(|pending| *pending.borrow_mut() = None);
    }
}

/// Establish a single ordering point between the IRQ and the counter read.
/// Clock arithmetic and application code run after interrupts are restored.
pub(crate) fn snapshot<A: Application>(device: &RefCell<Device<A>>) -> u64 {
    let (now, capture) = CAPTURE.lock(|pending| {
        let now = Instant::now().as_micros();
        (now, pending.borrow_mut().take())
    });
    if let Some((received_us, seconds)) = capture {
        device.borrow_mut().synchronize(received_us, seconds);
    }
    now
}
