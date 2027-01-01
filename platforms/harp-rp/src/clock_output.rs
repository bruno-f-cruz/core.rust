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
use crate::{SyncReceiver, now_us};

/// What the pin should carry.
#[derive(Clone, Copy)]
enum Signal {
    Idle,
    Frame(ClockFrame),
    /// The level of the clock input.
    Input,
}

/// The latest signal published by the task that owns the device.
static NEXT: Mutex<Cell<Signal>> = Mutex::new(Cell::new(Signal::Idle));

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
/// Offset of the instruction that drives the idle level and waits for a frame.
const IDLE: u8 = 5;
/// Offset of the loop that copies the clock input to the output.
const COPY: u8 = 6;

/// Sends the Harp clock on a chosen pin, as a generator or repeater.
///
/// The output is optional. A device that does not construct it uses no PIO,
/// alarm or pin for it and reports no clock output in `R_CLOCK_CONFIG`.
///
/// A repeater copies the input pin of the [`SyncReceiver`] within about 1 us,
/// whether or not the device is synchronized. Noise on the input is copied too.
/// Starting to repeat during an input frame passes on the rest of that frame.
///
/// The pin drives the logic level of a 100 kbaud, 8N1 UART and idles high.
#[must_use = "the clock output stops when this value is dropped"]
pub struct ClockOutput<P: PIOExt, SM: StateMachineIndex, A: Alarm> {
    tx: Tx<(P, SM)>,
    state_machine: StateMachine<(P, SM), Running>,
    program_offset: u8,
    copying: bool,
    alarm: A,
}

impl<P: PIOExt, SM: StateMachineIndex, A: Alarm> ClockOutput<P, SM, A> {
    /// Configure the output and declare it on `device` with a starting role.
    ///
    /// The controller can change the role through `R_CLOCK_CONFIG`. Use GPIO0
    /// to GPIO31, one free state machine and eight free PIO instructions.
    /// `input` is the clock input to copy as a repeater.
    /// `system_clock` is the current system clock frequency.
    ///
    /// Bind the alarm's interrupt to [`Self::on_interrupt`] at higher priority
    /// than the task that owns the device. The alarm must belong to the timer
    /// read by [`now_us`], initialized at 1 MHz. Poll
    /// [`UsbTransport`](crate::UsbTransport) or call
    /// [`synchronize_now`](crate::synchronize_now) at least every 10 ms, since
    /// they supply the next frame. Create at most one output.
    #[allow(clippy::too_many_arguments)]
    pub fn new<App, I, F, D, In, const Q: usize>(
        device: &mut Device<App, 64, Q>,
        role: ClockRole,
        input: &SyncReceiver<In>,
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
        In: PinId,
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
            "copy:",
            "    mov pins, pins",
            "    jmp copy",
        )
        .program;
        let program = pio
            .install(&program)
            .expect("free PIO instruction memory for the clock output");

        let number = pin.id().num;
        assert!(number < 32, "the clock output needs GPIO0 to GPIO31");
        let program_offset = program.offset();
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
            .in_pin_base(input.pin_number())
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
            state_machine: state_machine.start(),
            program_offset,
            copying: false,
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
        // The last frame has ended, since a wake-up follows it by 10 ms.
        let copy = matches!(next, Signal::Input);
        if copy != self.copying {
            self.copying = copy;
            self.jump(if copy { COPY } else { IDLE });
        }
        if let Signal::Frame(frame) = next {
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

    fn jump(&mut self, instruction: u8) {
        self.state_machine.exec_instruction(pio::Instruction {
            operands: pio::InstructionOperands::JMP {
                condition: pio::JmpCondition::Always,
                address: self.program_offset + instruction,
            },
            delay: 0,
            side_set: None,
        });
    }
}

pub(crate) fn schedule(alarm: &mut impl Alarm, mut at_us: u64) {
    loop {
        // Wake-ups are at most 10 ms ahead, within the alarm's range.
        let _ = alarm.schedule_at(Instant::from_ticks(at_us));
        // The alarm fires when the timer equals its target. If a delay made
        // that time arrive while it was being set, it could otherwise stay
        // silent until the 32-bit timer wraps after 71 minutes.
        if now_us() < at_us || alarm.finished() {
            return;
        }
        at_us = now_us() + WAKE_EARLY_US;
    }
}

/// Make the next signal available to the interrupt.
pub(crate) fn publish<A: Application, const Q: usize>(device: &Device<A, 64, Q>, now_us: u64) {
    if let Some(role) = device.clock_role() {
        let next = match device.next_clock_frame(now_us) {
            Some(frame) => Signal::Frame(frame),
            None if role == ClockRole::Repeat => Signal::Input,
            None => Signal::Idle,
        };
        critical_section::with(|cs| NEXT.borrow(cs).set(next));
    }
}
