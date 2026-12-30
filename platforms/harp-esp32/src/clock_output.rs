use core::cell::RefCell;

use critical_section::Mutex;
use esp_hal::{
    gpio::{Event, Io, Level, Output, OutputConfig, OutputPin, OutputSignal},
    peripherals::UART1,
};
use harp_device::{sync::ClockFrame, timing::ClockRole};

use crate::sync::RECEIVER;

const FRAME_WIRE_US: u64 = 600;
const MAX_START_DELAY_US: i64 = 20;

static STATE: Mutex<RefCell<Option<State>>> = Mutex::new(RefCell::new(None));

struct State {
    pin: Output<'static>,
    role: ClockRole,
    scheduled: Option<ClockFrame>,
    last_start: Option<u64>,
}

/// Optional Harp synchronization generator and repeater.
pub struct ClockOutput {
    _io: Io<'static>,
}

impl ClockOutput {
    /// Start with the clock output idle. Owns the GPIO interrupt handler.
    pub fn new(mut io: Io<'static>, pin: impl OutputPin + 'static) -> Self {
        io.set_interrupt_handler(on_edge);
        critical_section::with(|cs| {
            assert!(STATE.borrow_ref(cs).is_none());
            STATE.borrow_ref_mut(cs).replace(State {
                pin: Output::new(pin, Level::High, OutputConfig::default()),
                role: ClockRole::Off,
                scheduled: None,
                last_start: None,
            });
        });
        Self { _io: io }
    }

    pub(crate) fn publish(&mut self, role: Option<ClockRole>, frame: Option<ClockFrame>, now: u64) {
        let role = role.unwrap_or(ClockRole::Off);
        critical_section::with(|cs| {
            let mut slot = STATE.borrow_ref_mut(cs);
            let output = slot.as_mut().unwrap();
            if role != output.role {
                output.scheduled = None;
                if output.role == ClockRole::Generate && !output.tx_idle(now) {
                    return;
                }
                let mut receiver = RECEIVER.borrow_ref_mut(cs);
                let receiver = receiver.as_mut().unwrap();
                receiver.input.unlisten();
                receiver.input.clear_interrupt();
                output.pin.set_high();
                OutputSignal::U1TXD.disconnect_from(&output.pin);
                match role {
                    ClockRole::Off => {}
                    ClockRole::Generate => OutputSignal::U1TXD.connect_to(&output.pin),
                    ClockRole::Repeat => {
                        receiver.input.listen(Event::AnyEdge);
                        output.pin.set_level(receiver.input.level());
                    }
                }
                output.role = role;
            }
            output.scheduled = frame;
        });
    }

    pub(crate) fn poll(&mut self, now: u64) {
        critical_section::with(|cs| {
            let mut slot = STATE.borrow_ref_mut(cs);
            let output = slot.as_mut().unwrap();
            let Some(frame) = output.scheduled else {
                return;
            };
            let delay = now.wrapping_sub(frame.start_us) as i64;
            if delay < 0 {
                return;
            }
            output.scheduled = None;
            if delay <= MAX_START_DELAY_US
                && output.tx_idle(now)
                && let Some(receiver) = RECEIVER.borrow_ref_mut(cs).as_mut()
            {
                // UART1 is otherwise used only for receiving the clock.
                let _ = receiver.uart.write(&frame.bytes);
                output.last_start = Some(now);
            }
        });
    }
}

impl Drop for ClockOutput {
    fn drop(&mut self) {
        critical_section::with(|cs| {
            if let Some(mut output) = STATE.borrow_ref_mut(cs).take() {
                if let Some(receiver) = RECEIVER.borrow_ref_mut(cs).as_mut() {
                    receiver.input.unlisten();
                    receiver.input.clear_interrupt();
                }
                output.pin.set_high();
                OutputSignal::U1TXD.disconnect_from(&output.pin);
            }
        });
    }
}

#[esp_hal::handler(priority = esp_hal::interrupt::Priority::max())]
fn on_edge() {
    critical_section::with(|cs| {
        let mut slot = STATE.borrow_ref_mut(cs);
        let mut receiver = RECEIVER.borrow_ref_mut(cs);
        if let (Some(output), Some(receiver)) = (slot.as_mut(), receiver.as_mut())
            && receiver.input.is_interrupt_set()
        {
            receiver.input.clear_interrupt();
            if output.role == ClockRole::Repeat {
                output.pin.set_level(receiver.input.level());
            }
        }
    });
}

impl State {
    fn tx_idle(&self, now: u64) -> bool {
        // The TX state machine can report idle just before it starts a byte.
        self.last_start
            .is_none_or(|start| now.wrapping_sub(start) >= FRAME_WIRE_US + 10)
            && UART1::regs().status().read().txfifo_cnt().bits() == 0
            && UART1::regs().fsm_status().read().st_utx_out().bits() == 0
    }
}
