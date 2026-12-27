//! Bounded serial device driver shared by host and firmware transports.
//! Finish each reply and drain dumps before sending application events.

use crate::identity::{HasIdentity, Identity};
use crate::session::Session;
use crate::settings::{self, HasSettings, NoStorage, Settings};
use crate::timing::{ClockRegisters, HasClock};
use crate::{Register, Response};
use harp_protocol::{MAX_FRAME_LEN, MIN_FRAME_LEN, decode_prefix};

/// Device-specific state and callbacks, with no transport dependencies.
pub trait Application: Default + Sized + 'static {
    /// A device name of at most 25 bytes.
    const NAME: &'static str;
    const IDENTITY: Identity;
    const REGISTERS: &'static [Register<'static, State<Self>>];

    /// Drop pending events on Standby. Disconnect also calls this with false.
    fn mode_changed(&mut self, _active: bool, _now: u64) {}

    /// Encode one pending event and return its length.
    fn next_event(&mut self, _output: &mut [u8]) -> Option<usize> {
        None
    }
}

pub struct State<A> {
    pub clock: ClockRegisters,
    pub counter: u64,
    settings: Settings,
    pub app: A,
}

impl<A> HasClock for State<A> {
    fn clock(&mut self) -> &mut ClockRegisters {
        &mut self.clock
    }

    fn counter_us(&self) -> u64 {
        self.counter
    }
}

impl<A> HasSettings for State<A> {
    type Storage = NoStorage;

    fn settings(&mut self) -> &mut Settings {
        &mut self.settings
    }
}

impl<A: Application> HasIdentity for State<A> {
    fn identity(&self) -> &Identity {
        &A::IDENTITY
    }
}

/// Combine the common registers and device-specific handlers at compile time.
#[macro_export]
macro_rules! device_registers {
    ($($register:expr),* $(,)?) => {
        {
            let [
                id,
                hw_major,
                hw_minor,
                assembly,
                proto_major,
                proto_minor,
                fw_major,
                fw_minor,
                uid,
                tag,
                version,
            ] = $crate::identity::registers();
            let [seconds, ticks, config] = $crate::timing::registers();
            let [reset, name, serial] = $crate::settings::registers();
            [
                id,
                hw_major,
                hw_minor,
                assembly,
                proto_major,
                proto_minor,
                fw_major,
                fw_minor,
                seconds,
                ticks,
                reset,
                name,
                serial,
                config,
                uid,
                tag,
                version,
                $($register,)*
            ]
        }
    };
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Reboot,
    Bootloader,
}

pub struct Device<A: Application> {
    state: State<A>,
    session: Session<'static, State<A>>,
    input: [u8; MAX_FRAME_LEN],
    used: usize,
    last_byte: u64,
    last_second: u32,
    last_sync: Option<u64>,
    output: [u8; MAX_FRAME_LEN],
}

impl<A: Application> Device<A> {
    pub fn new(now_us: u64) -> Self {
        let mut name = [0; settings::NAME_LENGTH];
        name[..A::NAME.len()].copy_from_slice(A::NAME.as_bytes());
        Self {
            state: State {
                clock: ClockRegisters::new(now_us),
                counter: now_us,
                settings: Settings::fixed(name, 0),
                app: A::default(),
            },
            session: Session::new(A::REGISTERS).expect("valid device register table"),
            input: [0; MAX_FRAME_LEN],
            used: 0,
            last_byte: now_us,
            last_second: 0,
            last_sync: None,
            output: [0; MAX_FRAME_LEN],
        }
    }

    /// Record the last byte of a valid external time code.
    pub fn synchronize(&mut self, now_us: u64, seconds: u32) {
        self.state.clock.synchronize(now_us, seconds);
        // A late code can briefly move the clock back across a boundary
        // whose heartbeat has already been emitted.
        if self.last_sync.is_none() || self.last_second != seconds.wrapping_add(1) {
            self.last_second = seconds;
        }
        self.last_sync = Some(now_us);
    }

    /// Allow one missing one-second time code before reporting loss of sync.
    fn synchronized(&self, now_us: u64) -> bool {
        self.last_sync
            .is_some_and(|last| now_us.wrapping_sub(last) < 2_000_000)
    }

    /// Service GPIO and sample inputs independently of serial backpressure.
    pub fn state(&mut self) -> &mut State<A> {
        &mut self.state
    }

    pub fn next_event(&mut self) -> Option<&[u8]> {
        if !self.session.operation().allows_events() {
            return None;
        }
        let len = self.state.app.next_event(&mut self.output)?;
        self.output.get(..len)
    }

    /// Discard incomplete frames after 100 ms of silence on the serial link.
    pub fn receive(&mut self, byte: u8, now_us: u64) -> Option<&[u8]> {
        if now_us.saturating_sub(self.last_byte) >= 100_000 {
            self.used = 0;
        }
        self.last_byte = now_us;
        self.input[self.used] = byte;
        self.used += 1;
        if self.used < 2 {
            return None;
        }
        let length = usize::from(self.input[1]) + 2;
        if length < MIN_FRAME_LEN {
            self.used = 0;
            return None;
        }
        if self.used < length {
            return None;
        }
        self.used = 0;
        let (frame, _) = decode_prefix(&self.input[..length]).ok()?;
        let synced = self.synchronized(now_us);
        self.state.counter = now_us;
        let now = self.state.clock.capture(now_us);
        let active = self.session.operation().allows_events();
        let result = self
            .session
            .dispatch(frame, &mut self.state, || now, synced, &mut self.output)
            .ok()?;
        let updated = self.state.clock.capture(now_us);
        if updated != now {
            self.last_sync = None;
        }
        if updated != now || active != self.session.operation().allows_events() {
            self.last_second = updated.seconds;
        }
        if active != self.session.operation().allows_events() {
            self.state.app.mode_changed(!active, now_us);
        }
        match result.response {
            Response::Reply(bytes) => Some(bytes),
            Response::Muted | Response::Ignored => None,
        }
    }

    pub fn next_dump(&mut self, now_us: u64) -> Option<&[u8]> {
        let synced = self.synchronized(now_us);
        self.state.counter = now_us;
        let now = self.state.clock.capture(now_us);
        self.session
            .next_dump_reply(&mut self.state, || now, synced, &mut self.output)
            .ok()?
    }

    /// Emit at most one event for the latest elapsed second.
    pub fn periodic(&mut self, now_us: u64) -> Option<&[u8]> {
        let second = self.state.clock.capture(now_us).seconds;
        if self
            .last_sync
            .is_some_and(|last| now_us.wrapping_sub(last) < 672)
        {
            return None;
        }
        if second == self.last_second {
            return None;
        }
        self.last_second = second;
        let synced = self.synchronized(now_us);
        let event = self.session.operation().periodic_event(second, synced)?;
        let len = event.encode(&mut self.output).ok()?;
        Some(&self.output[..len])
    }

    pub fn disconnect(&mut self) {
        self.disconnect_at(self.last_byte);
    }

    pub fn disconnect_at(&mut self, now_us: u64) {
        self.used = 0;
        let _ = self.session.disconnect();
        self.state.settings.take_action();
        self.state.app.mode_changed(false, now_us);
    }

    /// Execute the returned action only after acknowledgement or a muted reply.
    pub fn take_action(&mut self) -> Option<Action> {
        Some(match self.state.settings.take_action()? {
            settings::Action::Reboot => Action::Reboot,
            settings::Action::FirmwareUpdate => Action::Bootloader,
        })
    }
}
