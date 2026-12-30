//! Outputs of the RP platform.

// ANCHOR: clock
use harp_device::runtime::{Application, Device};
use harp_rp::hal::{self, fugit::HertzU32, gpio, pac::PIO0, pio};
use harp_rp::{ClockOutput, ClockRole, SyncReceiver};

pub type Clock = ClockOutput<PIO0, pio::SM0, hal::timer::Alarm1>;

pub fn clock_output<A: Application>(
    device: &mut Device<A>,
    sync: &SyncReceiver, // a repeater copies the pin of this receiver
    pio: &mut pio::PIO<PIO0>,
    state_machine: pio::UninitStateMachine<(PIO0, pio::SM0)>,
    pin: gpio::Pin<gpio::bank0::Gpio8, gpio::FunctionNull, gpio::PullDown>,
    alarm: hal::timer::Alarm1,
    system_clock: HertzU32,
) -> Clock {
    ClockOutput::new(
        device,
        ClockRole::Generate, // at power-up: Off, Repeat or Generate
        sync,
        pio,
        state_machine,
        pin,
        alarm,
        system_clock,
    )
}
// ANCHOR_END: clock

// ANCHOR: time_code
use harp_rp::TimeCodeOutput;

pub type TimeCode = TimeCodeOutput<PIO0, pio::SM1, hal::timer::Alarm2>;

pub fn time_code_output<A: Application>(
    device: &mut Device<A>,
    pio: &mut pio::PIO<PIO0>,
    state_machine: pio::UninitStateMachine<(PIO0, pio::SM1)>,
    pin: gpio::Pin<gpio::bank0::Gpio9, gpio::FunctionNull, gpio::PullDown>,
    alarm: hal::timer::Alarm2,
    system_clock: HertzU32,
) -> TimeCode {
    let output = TimeCodeOutput::new(device, pio, state_machine, pin, alarm, system_clock);
    // Optional: start at another rate, or with 0 to start turned off.
    device
        .set_time_code_baud_rate(4800)
        .expect("a supported rate");
    output
}
// ANCHOR_END: time_code

// ANCHOR: sync
use hal::pac::{RESETS, UART1};

pub fn clock_input(
    uart: UART1,
    pin: gpio::Pin<gpio::bank0::Gpio5, gpio::FunctionNull, gpio::PullDown>,
    peripheral_clock: HertzU32,
    resets: &mut RESETS,
) -> SyncReceiver {
    SyncReceiver::new(uart, pin, peripheral_clock, resets)
}
// ANCHOR_END: sync

// ANCHOR: service
/// Call this from the task that also polls the USB transport.
pub fn service<A: Application>(device: &mut Device<A>) {
    let now_us = harp_rp::synchronize_now(device);
    device.service(now_us, |_app, _events| {
        // Read inputs and send events here.
    });
}
// ANCHOR_END: service
