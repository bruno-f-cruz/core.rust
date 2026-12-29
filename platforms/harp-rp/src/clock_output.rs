//! Optional Harp Synchronization Clock output on any GPIO, sent by PIO.

use core::cell::Cell;

use critical_section::Mutex;
use harp_device::runtime::{Application, Device};
use harp_device::sync::{BAUD_RATE, ClockFrame};
use harp_device::timing::ClockRole;

use crate::hal::{
    fugit::HertzU32,
    gpio::{Function, Pin, PinId, PullNone, PullType, ValidFunction},
    pio::{
        Buffers, PIO, PIOBuilder, PIOExt, PinDir, PinState, Running, StateMachine,
        StateMachineIndex, Tx, UninitStateMachine,
    },
    timer::{Alarm, Instant},
};
use crate::now_us;

/// The latest frame published by the task that owns the device.
static NEXT: Mutex<Cell<Option<ClockFrame>>> = Mutex::new(Cell::new(None));

/// How often the interrupt looks for a new frame or a changed start time.
const REFRESH_US: u64 = 10_000;
/// Wake this early and wait, so interrupt latency does not delay the frame.
const WAKE_EARLY_US: u64 = 10;
/// Starts closer than this are awaited, since an alarm could be set too late.
const MAX_WAIT_US: i64 = 20;
/// Skip a frame rather than misalign its receivers by more than this.
const MAX_LATE_US: i64 = 20;

/// State machine cycles per serial bit in the PIO program.
const CYCLES_PER_BIT: u32 = 32;

/// Sends Harp time codes on a chosen pin, as a clock generator or repeater.
///
/// The output is optional. A device that does not construct it uses no PIO,
/// alarm or pin for it and reports no clock output in `R_CLOCK_CONFIG`.
///
/// The pin drives the logic level of a 100 kbaud, 8N1 UART and idles high.
pub struct ClockOutput<P: PIOExt, SM: StateMachineIndex, A: Alarm> {
    tx: Tx<(P, SM)>,
    _state_machine: StateMachine<(P, SM), Running>,
    alarm: A,
}

impl<P: PIOExt, SM: StateMachineIndex, A: Alarm> ClockOutput<P, SM, A> {
    /// Configure the output and declare it on `device` with a starting role.
    ///
    /// The controller can change the role through `R_CLOCK_CONFIG`. Use GPIO0
    /// to GPIO31, one free state machine and five free PIO instructions.
    /// `system_clock` is the current system clock frequency.
    ///
    /// Bind the alarm's interrupt to [`Self::on_interrupt`] at higher priority
    /// than the task that owns the device. The alarm must belong to the timer
    /// read by [`now_us`], initialized at 1 MHz. Poll
    /// [`UsbTransport`](crate::UsbTransport) or call
    /// [`synchronize_now`](crate::synchronize_now) at least every 10 ms, since
    /// they supply the next frame. Create at most one output.
    pub fn new<App, I, F, D>(
        device: &mut Device<App>,
        role: ClockRole,
        pio: &mut PIO<P>,
        state_machine: UninitStateMachine<(P, SM)>,
        pin: Pin<I, F, D>,
        mut alarm: A,
        system_clock: HertzU32,
    ) -> Self
    where
        App: Application,
        I: PinId + ValidFunction<P::PinFunction>,
        F: Function,
        D: PullType,
    {
        // Each bit takes 32 cycles. The next byte waits in the FIFO, so the
        // stop bit includes the two instructions that load it.
        let program = pio::pio_asm!(
            ".wrap_target",
            "    pull block",
            "    set x, 7",
            "    set pins, 0 [31]",
            "bit:",
            "    out pins, 1 [30]",
            "    jmp x-- bit",
            "    set pins, 1 [29]",
            ".wrap",
        )
        .program;
        let program = pio
            .install(&program)
            .expect("free PIO instruction memory for the clock output");

        let number = pin.id().num;
        assert!(number < 32, "the clock output needs GPIO0 to GPIO31");
        let bit_clock = u64::from(BAUD_RATE * CYCLES_PER_BIT);
        // The divider has eight fractional bits.
        let divisor = (u64::from(system_clock.to_Hz()) * 256 + bit_clock / 2) / bit_clock;
        assert!(
            (256..=0xff_ffff).contains(&divisor),
            "system clock is outside the clock output divisor range"
        );
        let (mut state_machine, _, tx) = PIOBuilder::from_installed_program(program)
            .set_pins(number, 1)
            .out_pins(number, 1)
            .buffers(Buffers::OnlyTx)
            .clock_divisor_fixed_point((divisor >> 8) as u16, divisor as u8)
            .build(state_machine);
        // Drive the idle level before connecting the pin to the PIO.
        state_machine.set_pins([(number, PinState::High)]);
        state_machine.set_pindirs([(number, PinDir::Output)]);
        let _pin: Pin<I, P::PinFunction, PullNone> = pin.into_pull_type().into_function();

        device.enable_clock_output(role);
        publish(device, now_us());
        schedule(&mut alarm, now_us() + REFRESH_US);
        alarm.enable_interrupt();

        Self {
            tx,
            _state_machine: state_machine.start(),
            alarm,
        }
    }

    /// Send a frame when it is due and schedule the next wake-up. Returns true
    /// when a frame was started.
    pub fn on_interrupt(&mut self) -> bool {
        self.alarm.clear_interrupt();
        let next = critical_section::with(|cs| NEXT.borrow(cs).get());
        let now = now_us();
        let mut wake_us = now + REFRESH_US;
        let mut sent = false;
        if let Some(frame) = next {
            let wait_us = frame.start_us.wrapping_sub(now) as i64;
            if (-MAX_LATE_US..=MAX_WAIT_US).contains(&wait_us) {
                while (frame.start_us.wrapping_sub(now_us()) as i64) > 0 {
                    core::hint::spin_loop();
                }
                // The joined FIFO holds eight entries, more than one frame.
                for byte in frame.bytes {
                    self.tx.write(u32::from(byte));
                }
                sent = true;
            } else if wait_us > 0 {
                wake_us = wake_us.min(frame.start_us - WAKE_EARLY_US);
            }
        }
        // By the next refresh the device task has replaced a sent frame. If it
        // has not, the old frame is too late and is skipped.
        schedule(&mut self.alarm, wake_us);
        sent
    }
}

pub(crate) fn schedule(alarm: &mut impl Alarm, at_us: u64) {
    // Wake-ups are at most 10 ms ahead, within the alarm's range.
    let _ = alarm.schedule_at(Instant::from_ticks(at_us));
}

/// Make the next frame available to the interrupt.
pub(crate) fn publish<A: Application>(device: &Device<A>, now_us: u64) {
    if device.clock_role().is_some() {
        let next = device.next_clock_frame(now_us);
        critical_section::with(|cs| NEXT.borrow(cs).set(next));
    }
}
