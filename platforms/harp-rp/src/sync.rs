//! RP2040/RP2350 UART1 receiver for the Harp Synchronization Clock.

use core::cell::Cell;

use critical_section::Mutex;
use harp_device::runtime::{Application, Device};
use harp_device::sync::{BAUD_RATE, Decoder};

use crate::hal::{
    fugit::HertzU32,
    gpio::{Function, FunctionUart, Pin, PinId, PullType, PullUp, ValidFunction, bank0::Gpio5},
    pac,
    uart::ValidPinRx,
};

static CAPTURE: Mutex<Cell<Option<(u64, u32)>>> = Mutex::new(Cell::new(None));

/// UART1 receiver for the Harp clock, by default on GPIO5.
pub struct Receiver<I: PinId = Gpio5> {
    uart: pac::UART1,
    pin: Pin<I, FunctionUart, PullUp>,
    decoder: Decoder,
}

impl<I> Receiver<I>
where
    I: PinId + ValidFunction<FunctionUart>,
    Pin<I, FunctionUart, PullUp>: ValidPinRx<pac::UART1>,
{
    /// Configure GPIO5, GPIO9, GPIO21 or GPIO25 and UART1 for reception at 100 kbaud, 8N1.
    ///
    /// Bind UART1_IRQ to [`Self::on_interrupt`] at high priority. Initialize
    /// the hardware timer at 1 MHz before enabling the interrupt.
    pub fn new<F: Function, P: PullType>(
        uart: pac::UART1,
        pin: Pin<I, F, P>,
        peripheral_clock: HertzU32,
        resets: &mut pac::RESETS,
    ) -> Self {
        // UART idle is high, including when the clock is disconnected.
        let pin = pin.into_pull_type().into_function();

        resets.reset().modify(|_, w| w.uart1().set_bit());
        resets.reset().modify(|_, w| w.uart1().clear_bit());
        while resets.reset_done().read().uart1().bit_is_clear() {
            core::hint::spin_loop();
        }

        // The PL011 divisor is clk_peri / (16 * baud), with six fractional bits.
        let divisor = (4 * u64::from(peripheral_clock.to_Hz()) + u64::from(BAUD_RATE / 2))
            / u64::from(BAUD_RATE);
        assert!(
            (64..=(u64::from(u16::MAX) * 64 + 63)).contains(&divisor),
            "peripheral clock is outside the UART baud divisor range"
        );
        // SAFETY: The range check bounds the integer divider, and the mask
        // bounds the fractional divider to its six-bit field.
        uart.uartibrd()
            .write(|w| unsafe { w.baud_divint().bits((divisor >> 6) as u16) });
        uart.uartfbrd()
            .write(|w| unsafe { w.baud_divfrac().bits((divisor & 63) as u8) });
        // The line-control write latches the divisors. Keep the FIFO disabled
        // so the isolated final byte raises the RX interrupt immediately.
        // SAFETY: WLEN=3 is the PL011 encoding for eight data bits.
        uart.uartlcr_h().write(|w| unsafe { w.wlen().bits(3) });
        cortex_m::peripheral::NVIC::unpend(pac::Interrupt::UART1_IRQ);
        uart.uartimsc().write(|w| w.rxim().set_bit());
        uart.uartcr()
            .write(|w| w.uarten().set_bit().rxe().set_bit().txe().clear_bit());

        Self {
            uart,
            pin,
            decoder: Decoder::new(),
        }
    }

    /// Process one UART byte. Returns true when a complete clock capture is
    /// published.
    pub fn on_interrupt(&mut self) -> bool {
        let received_us = now_us();
        if self.uart.uartfr().read().rxfe().bit_is_set() {
            return false;
        }

        // Reading the one-byte holding register clears the RX interrupt.
        let byte = self.uart.uartdr().read();
        if byte.oe().bit_is_set()
            || byte.be().bit_is_set()
            || byte.pe().bit_is_set()
            || byte.fe().bit_is_set()
        {
            // A write to UARTRSR/UARTECR clears the sticky receive errors.
            self.uart.uartrsr().reset();
            self.decoder.reset();
            return false;
        }
        let Some(seconds) = self.decoder.push(byte.data().bits(), received_us) else {
            return false;
        };
        critical_section::with(|cs| CAPTURE.borrow(cs).set(Some((received_us, seconds))));
        true
    }
}

impl<I: PinId> Receiver<I> {
    /// The GPIO number of the clock input.
    pub(crate) fn pin_number(&self) -> u8 {
        self.pin.id().num
    }
}

impl<I: PinId> Drop for Receiver<I> {
    fn drop(&mut self) {
        self.uart.uartimsc().reset();
        self.uart
            .uartcr()
            .write(|w| w.uarten().clear_bit().rxe().clear_bit().txe().clear_bit());
        critical_section::with(|cs| CAPTURE.borrow(cs).set(None));
    }
}

/// Read the free-running RP timer in microseconds.
///
/// Initialize the HAL timer (TIMER on RP2040, TIMER0 on RP2350) at 1 MHz
/// before using this function.
pub fn now_us() -> u64 {
    // SAFETY: These read-only registers have no latching or other side
    // effects and can be read alongside the HAL timer or its alarms.
    #[cfg(feature = "rp2040")]
    let timer = unsafe { &*pac::TIMER::ptr() };
    #[cfg(feature = "rp2350")]
    let timer = unsafe { &*pac::TIMER0::ptr() };

    let mut high = timer.timerawh().read().bits();
    loop {
        let low = timer.timerawl().read().bits();
        let next_high = timer.timerawh().read().bits();
        if high == next_high {
            return (u64::from(high) << 32) | u64::from(low);
        }
        high = next_high;
    }
}

/// Establish a single ordering point between the IRQ and the counter read.
/// Clock arithmetic and application code run after interrupts are restored.
pub(crate) fn snapshot<A: Application, const Q: usize>(device: &mut Device<A, 64, Q>) -> u64 {
    let (now, capture) = critical_section::with(|cs| (now_us(), CAPTURE.borrow(cs).take()));
    if let Some((received_us, seconds)) = capture {
        device.synchronize(received_us, seconds);
    }
    crate::clock_output::publish(device, now);
    crate::time_code::publish(device, now);
    now
}
