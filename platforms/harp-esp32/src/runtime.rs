use core::cell::Cell;

use critical_section::Mutex;
use esp_hal::{
    Blocking,
    gpio::{InputPin, OutputPin},
    peripherals::{LPWR, UART0},
    time::Instant,
    uart::{Config, ConfigError, Uart},
};
use harp_device::runtime::{Action, Application, Device, Events};
use harp_protocol::MAX_FRAME_LEN;

use crate::{SyncInput, counter::Counter};

static COUNTER: Mutex<Cell<Counter>> = Mutex::new(Cell::new(Counter::new()));

/// Read monotonic microseconds after initializing `esp-hal`.
pub fn now_us() -> u64 {
    critical_section::with(|cs| {
        let counter = COUNTER.borrow(cs);
        let mut state = counter.get();
        let now = state.sample(Instant::now().duration_since_epoch().as_micros());
        counter.set(state);
        now
    })
}

/// Open the ESP32-C3's controller UART at 1 Mbit/s, 8N1.
pub fn host_uart(
    uart: UART0<'static>,
    rx: impl InputPin + 'static,
    tx: impl OutputPin + 'static,
) -> Result<Uart<'static, Blocking>, ConfigError> {
    Ok(Uart::new(uart, Config::default().with_baudrate(1_000_000))?
        .with_rx(rx)
        .with_tx(tx))
}

/// Optional physical output drivers.
#[derive(Default)]
pub struct Outputs {
    /// Optional Harp synchronization output.
    #[cfg(feature = "clock-output")]
    pub clock: Option<crate::ClockOutput>,
    /// Optional Harp Time Code output.
    #[cfg(feature = "time-code")]
    pub time_code: Option<crate::TimeCodeOutput>,
}

impl Outputs {
    fn init<A: Application, const N: usize>(&self, _device: &mut Device<A, N>) {
        #[cfg(feature = "clock-output")]
        if self.clock.is_some() {
            _device.enable_clock_output(harp_device::timing::ClockRole::Off);
        }
        #[cfg(feature = "time-code")]
        if self.time_code.is_some() {
            _device.enable_time_code();
        }
    }

    fn poll(&mut self, _now: u64) {
        #[cfg(feature = "clock-output")]
        if let Some(clock) = &mut self.clock {
            clock.poll(_now);
        }
        #[cfg(feature = "time-code")]
        if let Some(time_code) = &mut self.time_code {
            time_code.poll(_now);
        }
    }

    fn publish<A: Application, const N: usize>(&mut self, _device: &Device<A, N>, _now: u64) {
        #[cfg(feature = "clock-output")]
        if let Some(clock) = &mut self.clock {
            clock.publish(_device.clock_role(), _device.next_clock_frame(_now), _now);
        }
        #[cfg(feature = "time-code")]
        if let Some(time_code) = &mut self.time_code {
            time_code.publish(_device.next_time_code(_now));
        }
    }
}

/// Run the Harp UART and service callbacks until the MCU is reset.
///
/// Create the device with a reading from [`now_us`]. Use a controller that
/// waits for each reply before sending the next request. Keep the service
/// callback brief so the UART FIFOs are polled promptly.
pub fn run<A: Application, const N: usize>(
    mut host: Uart<'static, Blocking>,
    mut sync: SyncInput,
    rtc: LPWR<'static>,
    mut device: Device<A, N>,
    mut outputs: Outputs,
    mut service: impl FnMut(&mut A, &mut Events<'_, A::Message, N>),
) -> ! {
    outputs.init(&mut device);
    let mut reply = [0; MAX_FRAME_LEN];
    let mut sent = 0;
    let mut len = 0;
    let mut action = None;
    let mut last_service = now_us();

    loop {
        let sync_capture = sync.take();
        let now = now_us();
        if let Some((received, second)) = sync_capture {
            device.synchronize(received, second);
            outputs.publish(&device, now);
        }
        outputs.poll(now);
        let mut replan = false;
        if sent < len {
            if host.write_ready() {
                sent += host.write(&reply[sent..len]).expect("UART0 write");
            }
        } else if let Some(action) = action.take() {
            host.flush().expect("UART0 drain");
            reset(action, &rtc);
        } else {
            let mut byte = [0];
            match host.read_buffered(&mut byte) {
                Ok(1) => {
                    replan = true;
                    if let Some(frame) = device.receive(byte[0], now) {
                        len = frame.len();
                        sent = 0;
                        reply[..len].copy_from_slice(frame);
                    }
                    action = device.take_action();
                }
                Ok(_) => {}
                Err(_) => {
                    let _ = host.read_buffered(&mut [0; 128]);
                    device.disconnect_at(now);
                }
            }
        }

        if now.wrapping_sub(last_service) >= 500 {
            last_service = now;
            device.service(now, &mut service);
            replan = true;
            if sent == len && action.is_none() {
                sent = 0;
                len = copy_frame(device.next_dump(now), &mut reply)
                    .or_else(|| copy_frame(device.periodic(now), &mut reply))
                    .or_else(|| copy_frame(device.next_event(now), &mut reply))
                    .unwrap_or(0);
            }
        }
        if replan {
            outputs.publish(&device, now);
        }
    }
}

fn copy_frame(frame: Option<&[u8]>, reply: &mut [u8]) -> Option<usize> {
    let frame = frame?;
    reply[..frame.len()].copy_from_slice(frame);
    Some(frame.len())
}

fn reset(action: Action, rtc: &LPWR<'_>) -> ! {
    if action == Action::Bootloader {
        rtc.register_block()
            .option1()
            .modify(|_, w| w.force_download_boot().set_bit());
    }
    esp_hal::system::software_reset()
}
