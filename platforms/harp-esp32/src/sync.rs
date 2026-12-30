use core::cell::RefCell;

use critical_section::Mutex;
use esp_hal::{
    Blocking,
    gpio::{Input, InputConfig, InputPin, Pull},
    peripherals::UART1,
    uart::{Config, ConfigError, Uart},
};
use harp_device::sync::{BAUD_RATE, Decoder};

use crate::now_us;

pub(crate) static RECEIVER: Mutex<RefCell<Option<Receiver>>> = Mutex::new(RefCell::new(None));

pub(crate) struct Receiver {
    #[cfg(feature = "clock-output")]
    pub(crate) input: Input<'static>,
    pub(crate) uart: Uart<'static, Blocking>,
    decoder: Decoder,
}

/// Owns UART1 and receives 100 kbit/s, 8N1 Harp synchronization frames.
pub struct SyncInput {
    _private: (),
}

impl SyncInput {
    /// Start receiving on a GPIO connected to the board's Harp clock receiver.
    pub fn new(uart: UART1<'static>, pin: impl InputPin + 'static) -> Result<Self, ConfigError> {
        let input = Input::new(pin, InputConfig::default().with_pull(Pull::Up));
        let config = Config::default().with_baudrate(BAUD_RATE);
        #[cfg(feature = "clock-output")]
        let rx = input.peripheral_input();
        #[cfg(not(feature = "clock-output"))]
        let rx = input;
        let uart = Uart::new(uart, config)?.with_rx(rx);
        critical_section::with(|cs| {
            RECEIVER.borrow_ref_mut(cs).replace(Receiver {
                #[cfg(feature = "clock-output")]
                input,
                uart,
                decoder: Decoder::new(),
            });
        });
        Ok(Self { _private: () })
    }

    pub(crate) fn take(&mut self) -> Option<(u64, u32)> {
        critical_section::with(|cs| {
            let mut slot = RECEIVER.borrow_ref_mut(cs);
            let receiver = slot.as_mut().unwrap();
            let mut bytes = [0; 8];
            match receiver.uart.read_buffered(&mut bytes) {
                Ok(0) => None,
                Ok(count) => {
                    let captured = now_us();
                    let mut latest = None;
                    for &byte in &bytes[..count] {
                        if let Some(second) = receiver.decoder.push(byte, captured) {
                            latest = Some((captured, second));
                        }
                    }
                    latest
                }
                Err(_) => {
                    receiver.decoder.reset();
                    let _ = receiver.uart.read_buffered(&mut [0; 128]);
                    None
                }
            }
        })
    }
}

impl Drop for SyncInput {
    fn drop(&mut self) {
        critical_section::with(|cs| {
            RECEIVER.borrow_ref_mut(cs).take();
        });
    }
}
