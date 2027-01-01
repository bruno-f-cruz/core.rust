//! Optional Harp Time Code output on any GPIO, sent by PIO.

use core::cell::Cell;

use critical_section::Mutex;
use harp_device::runtime::{Application, Device};
use harp_device::time_code::{PACKET_BITS, TimeCode};

use crate::clock_output::schedule;
use crate::hal::{
    fugit::HertzU32,
    gpio::{Function, Pin, PinId, PullNone, PullType, ValidFunction},
    pio::{
        Buffers, PIO, PIOBuilder, PIOExt, PinDir, PinState, Running, ShiftDirection, StateMachine,
        StateMachineIndex, Tx, UninitStateMachine,
    },
    timer::Alarm,
};
use crate::now_us;

/// The latest packet published by the task that owns the device.
static NEXT: Mutex<Cell<Option<TimeCode>>> = Mutex::new(Cell::new(None));

/// How often the interrupt looks for a new packet or a changed start time.
const REFRESH_US: u64 = 10_000;
/// Starts closer than this are awaited, since an alarm could be set too late.
const MAX_WAIT_US: i64 = 20;
/// Skip a packet rather than mark its second later than this.
const MAX_LATE_US: i64 = 20;

/// PIO cycles per bit in addition to the delay count sent with each packet.
const BIT_OVERHEAD: u32 = 4;

/// Sends the current Harp second on a chosen pin at the start of each second.
///
/// The output is optional. A device that does not construct it uses no PIO,
/// alarm or pin for it. It follows the device's Harp clock whether or not that
/// clock is synchronized or generating.
///
/// The pin drives the logic level of an 8N1 UART and idles high, including
/// while the output is turned off. The rate starts at 1000 baud.
///
/// To change the rate or turn the output off at run time, call
/// [`State::set_time_code_baud_rate`](harp_device::runtime::State::set_time_code_baud_rate)
/// from a device-specific register handler, as shown in
/// [`harp_device::time_code`]. To start with another setting, call
/// [`Device::set_time_code_baud_rate`] after [`Self::new`].
///
/// A clock step can make a packet due while another is being sent. The new
/// packet is then skipped and sending resumes at the next free second.
#[must_use = "the time code output stops when this value is dropped"]
pub struct TimeCodeOutput<P: PIOExt, SM: StateMachineIndex, A: Alarm> {
    tx: Tx<(P, SM)>,
    _state_machine: StateMachine<(P, SM), Running>,
    alarm: A,
    system_clock_hz: u32,
    /// When the last packet has left the pin.
    idle_us: u64,
}

impl<P: PIOExt, SM: StateMachineIndex, A: Alarm> TimeCodeOutput<P, SM, A> {
    /// Configure the output and declare it on `device` at the default rate.
    ///
    /// Use GPIO0 to GPIO31, one free state machine and seven free PIO
    /// instructions. The PIO block can be shared with a
    /// [`ClockOutput`](crate::ClockOutput). `system_clock` is the current
    /// system clock frequency.
    ///
    /// Bind the alarm's interrupt to [`Self::on_interrupt`] at higher priority
    /// than the task that owns the device, and lower priority than the
    /// interrupts of [`ClockOutput`](crate::ClockOutput) and
    /// [`SyncReceiver`](crate::SyncReceiver). The alarm must belong to the
    /// timer read by [`now_us`], initialized at 1 MHz.
    ///
    /// Poll [`UsbTransport`](crate::UsbTransport) or call
    /// [`synchronize_now`](crate::synchronize_now) at least every 10 ms, since
    /// they supply the next packet. Every 200 us also applies each clock
    /// correction before the second it precedes. Create at most one output.
    pub fn new<App, I, F, D, const Q: usize>(
        device: &mut Device<App, 64, Q>,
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
        // Each packet carries its own bit time, so a rate change cannot affect
        // one that is being sent. The state machine runs at the system clock,
        // which keeps the start within a few cycles of the FIFO write.
        let program = pio::pio_asm!(
            ".wrap_target",
            "    out isr, 32", // delay count per bit
            "    out y, 32",   // bits in the packet, minus one
            "bit:",
            "    out pins, 1",
            "    mov x, isr",
            "delay:",
            "    jmp x-- delay",
            "    jmp y-- bit",
            "    out null, 24", // rest of the second data word
            ".wrap",
        )
        .program;
        let program = pio
            .install(&program)
            .expect("free PIO instruction memory for the time code output");

        let number = pin.id().num;
        assert!(number < 32, "the time code output needs GPIO0 to GPIO31");
        let (mut state_machine, _, tx) = PIOBuilder::from_installed_program(program)
            .out_pins(number, 1)
            .out_shift_direction(ShiftDirection::Right)
            .autopull(true)
            .buffers(Buffers::OnlyTx)
            .clock_divisor_fixed_point(1, 0)
            .build(state_machine);
        // Drive the idle level before connecting the pin to the PIO.
        state_machine.set_pins([(number, PinState::High)]);
        state_machine.set_pindirs([(number, PinDir::Output)]);
        let _pin: Pin<I, P::PinFunction, PullNone> = pin.into_pull_type().into_function();

        device.enable_time_code();
        let now = now_us();
        publish(device, now);
        schedule(&mut alarm, now + REFRESH_US);
        alarm.enable_interrupt();

        Self {
            tx,
            _state_machine: state_machine.start(),
            alarm,
            system_clock_hz: system_clock.to_Hz(),
            idle_us: now,
        }
    }

    /// Send a packet when it is due and schedule the next wake-up. Returns true
    /// when a packet was started.
    pub fn on_interrupt(&mut self) -> bool {
        self.alarm.clear_interrupt();
        let next = critical_section::with(|cs| NEXT.borrow(cs).get());
        let now = now_us();
        let mut wake_us = now + REFRESH_US;
        let mut sent = false;
        if let Some(packet) = next {
            let wait_us = packet.start_us.wrapping_sub(now) as i64;
            let idle = packet.start_us.wrapping_sub(self.idle_us) as i64 >= 0;
            if wait_us > MAX_WAIT_US {
                // Synchronization can move the start until shortly before it.
                // Halving the wait notices that in time.
                wake_us = wake_us.min(now + wait_us as u64 / 2);
            } else if wait_us >= -MAX_LATE_US && idle {
                while (packet.start_us.wrapping_sub(now_us()) as i64) > 0 {
                    core::hint::spin_loop();
                }
                sent = self.send(packet);
            }
        }
        // By the next refresh the device task has replaced a sent packet. If it
        // has not, the old packet is too late and is skipped.
        schedule(&mut self.alarm, wake_us);
        sent
    }

    fn send(&mut self, packet: TimeCode) -> bool {
        let rate = packet.baud_rate;
        let bit_cycles = (self.system_clock_hz + rate / 2) / rate;
        let bits = packet.line_bits();
        critical_section::with(|_| {
            // A higher-priority interrupt may have delayed the start.
            let now = now_us();
            if now.wrapping_sub(packet.start_us) as i64 > MAX_LATE_US {
                return false;
            }
            // The previous packet has ended, so the FIFO is empty.
            self.tx.write(bit_cycles - BIT_OVERHEAD);
            self.tx.write(PACKET_BITS - 1);
            self.tx.write(bits as u32);
            self.tx.write((bits >> 32) as u32);
            self.idle_us = now + u64::from(packet.duration_us());
            true
        })
    }
}

/// Make the next packet available to the interrupt.
pub(crate) fn publish<A: Application, const Q: usize>(device: &Device<A, 64, Q>, now_us: u64) {
    let next = device.next_time_code(now_us);
    critical_section::with(|cs| NEXT.borrow(cs).set(next));
}
