#![no_std]

//! Shared verification device for the Pico and host serial transports.
//! Finish each transmission and drain any dump before accepting another byte.

use harp_device::identity::{self, HasIdentity, Identity, SemanticVersion, Version};
use harp_device::session::Session;
use harp_device::settings::{self, HasSettings, NoStorage, Settings};
use harp_device::timing::{self, ClockRegisters, HasClock};
use harp_device::{Handlers, Register, Response};
use harp_protocol::{MAX_FRAME_LEN, MIN_FRAME_LEN, decode_prefix};

struct State {
    clock: ClockRegisters,
    counter: u64,
    settings: Settings,
    scratch: u16,
}

impl HasClock for State {
    fn clock(&mut self) -> &mut ClockRegisters {
        &mut self.clock
    }

    fn counter_us(&self) -> u64 {
        self.counter
    }
}

impl HasSettings for State {
    type Storage = NoStorage;

    fn settings(&mut self) -> &mut Settings {
        &mut self.settings
    }
}

impl HasIdentity for State {
    fn identity(&self) -> &Identity {
        const VERSION: Version = Version::new(
            SemanticVersion::new(2, 0, 0),
            SemanticVersion::new(0, 1, 0),
            SemanticVersion::new(1, 0, 0),
            *b"RST",
        );
        const IDENTITY: Identity = Identity::new(0, VERSION);
        &IDENTITY
    }
}

static SCRATCH: Handlers<State, u16> = Handlers::new(
    Some(|state| state.scratch.into()),
    Some(|state, value| {
        state.scratch = value;
        value.into()
    }),
);

static REGISTERS: [Register<'static, State>; 18] = {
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
    ] = identity::registers();
    let [seconds, ticks, config] = timing::registers();
    let [reset, name, serial] = settings::registers();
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
        Register::new(32, &SCRATCH),
    ]
};

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Reboot,
    Bootloader,
}

pub struct Device {
    state: State,
    session: Session<'static, State>,
    input: [u8; MAX_FRAME_LEN],
    used: usize,
    last_byte: u64,
    last_second: u32,
    output: [u8; MAX_FRAME_LEN],
}

impl Device {
    pub fn new(now_us: u64) -> Self {
        let mut name = [0; settings::NAME_LENGTH];
        name[..9].copy_from_slice(b"Harp Pico");
        Self {
            state: State {
                clock: ClockRegisters::new(now_us),
                counter: now_us,
                settings: Settings::fixed(name, 0),
                scratch: 0,
            },
            session: Session::new(&REGISTERS).expect("valid fixture register table"),
            input: [0; MAX_FRAME_LEN],
            used: 0,
            last_byte: now_us,
            last_second: 0,
            output: [0; MAX_FRAME_LEN],
        }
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
        self.state.counter = now_us;
        let now = self.state.clock.capture(now_us);
        let active = self.session.operation().allows_events();
        let result = self
            .session
            .dispatch(frame, &mut self.state, || now, false, &mut self.output)
            .ok()?;
        let updated = self.state.clock.capture(now_us);
        if updated != now || active != self.session.operation().allows_events() {
            self.last_second = updated.seconds;
        }
        match result.response {
            Response::Reply(bytes) => Some(bytes),
            Response::Muted | Response::Ignored => None,
        }
    }

    pub fn next_dump(&mut self, now_us: u64) -> Option<&[u8]> {
        self.state.counter = now_us;
        let now = self.state.clock.capture(now_us);
        self.session
            .next_dump_reply(&mut self.state, || now, false, &mut self.output)
            .ok()?
    }

    /// Emit at most one event for the latest elapsed second.
    pub fn periodic(&mut self, now_us: u64) -> Option<&[u8]> {
        let second = self.state.clock.capture(now_us).seconds;
        if second == self.last_second {
            return None;
        }
        self.last_second = second;
        let event = self.session.operation().periodic_event(second, false)?;
        let len = event.encode(&mut self.output).ok()?;
        Some(&self.output[..len])
    }

    pub fn disconnect(&mut self) {
        self.used = 0;
        let _ = self.session.disconnect();
        self.state.settings.take_action();
    }

    /// Execute the returned action only after acknowledgement or a muted reply.
    pub fn take_action(&mut self) -> Option<Action> {
        Some(match self.state.settings.take_action()? {
            settings::Action::Reboot => Action::Reboot,
            settings::Action::FirmwareUpdate => Action::Bootloader,
        })
    }
}

#[cfg(test)]
mod tests;
