//! Bounded serial device driver shared by host and firmware transports.
//! Finish each reply and drain dumps before sending application events.

use crate::clock::SYNC_OFFSET_US;
use crate::identity::{HasIdentity, Identity};
use crate::messages::{Messages, SendError};
use crate::session::Session;
use crate::settings::{self, HasSettings, NoStorage, Settings};
use crate::sync::{self, ClockFrame};
use crate::time_code::{self, TimeCode, UnsupportedBaudRate};
use crate::timing::{ClockRegisters, ClockRole, HasClock};
use crate::{Register, Response};
use harp_protocol::{
    Error, Frame, LOCAL_PORT, MAX_FRAME_LEN, MIN_FRAME_LEN, MessageKind, Payload, Timestamp,
    cancellation, decode_prefix, extended,
};

#[path = "extended.rs"]
mod extended_io;
pub use extended_io::ExtendedRegister;

/// Encoding is normally supplied by a generated register binding.
pub trait Message {
    /// Write one complete event frame and return its length.
    /// [`Event::encode`](crate::events::Event::encode) does this for a typed value.
    fn encode(self, timestamp: Timestamp, output: &mut [u8]) -> Result<usize, Error>;
}

impl Message for core::convert::Infallible {
    fn encode(self, _: Timestamp, _: &mut [u8]) -> Result<usize, Error> {
        match self {}
    }
}

struct Queued<M> {
    message: M,
    tag: Option<u32>,
}

/// A timestamped producer scoped to one acquisition. Scheduling delays delivery
/// without changing the acquisition timestamp. Deadlines use monotonic time.
pub struct Events<'a, M, const N: usize = 64> {
    messages: &'a mut Messages<Queued<M>, N>,
    timestamp: Timestamp,
    now_us: u64,
    delay_us: u64,
    tag: Option<u32>,
}

impl<M, const N: usize> Events<'_, M, N> {
    /// The monotonic time of this service call, in microseconds.
    pub fn now_us(&self) -> u64 {
        self.now_us
    }

    /// The Harp timestamp given to events, unless [`Self::at`] replaces it.
    pub fn timestamp(&self) -> Timestamp {
        self.timestamp
    }

    /// Use a timestamp captured earlier, e.g. by a peripheral.
    pub fn at(&mut self, timestamp: Timestamp) -> Events<'_, M, N> {
        Events {
            messages: self.messages,
            timestamp,
            now_us: self.now_us,
            delay_us: self.delay_us,
            tag: self.tag,
        }
    }

    /// Request transmission no earlier than this offset from the current poll.
    pub fn after(&mut self, delay_us: u64) -> Events<'_, M, N> {
        let mut scheduled = self.at(self.timestamp);
        scheduled.delay_us = delay_us;
        scheduled
    }

    /// Attach local metadata for stale-message suppression, never sent on the wire.
    pub fn tagged(&mut self, tag: u32) -> Events<'_, M, N> {
        let mut tagged = self.at(self.timestamp);
        tagged.tag = Some(tag);
        tagged
    }

    /// Queue a message. It fails in Standby or when the queue is full.
    pub fn send(&mut self, message: M) -> Result<(), SendError> {
        let message = Queued {
            message,
            tag: self.tag,
        };
        if self.delay_us == 0 {
            self.messages.send(message, self.timestamp)
        } else {
            self.messages
                .schedule(message, self.timestamp, self.now_us, self.delay_us)
        }
    }

    /// Cancel the queued messages for which `keep` returns false.
    pub fn retain(&mut self, mut keep: impl FnMut(&M) -> bool) {
        self.messages.retain(|entry| keep(&entry.message));
    }
}

/// Device-specific state and callbacks, with no transport dependencies.
pub trait Application: Default + Sized + 'static {
    /// The events this device sends. Use an enum with one variant per register, or
    /// [`Infallible`](core::convert::Infallible) for a device without events.
    type Message: Message;

    /// A device name of at most 25 bytes.
    const NAME: &'static str;
    /// The device identity and its versions.
    const IDENTITY: Identity;
    /// The complete register table, built with
    /// [`device_registers!`](crate::device_registers).
    const REGISTERS: &'static [Register<'static, State<Self>>];

    /// Streaming registers, which are omitted from ordinary register dumps.
    const EXTENDED_REGISTERS: &'static [ExtendedRegister] = &[];

    /// Open a staging destination for an extended write. False rejects the
    /// request without opening a destination.
    fn begin_extended_write(&mut self, _address: u8, _length: u32) -> bool {
        false
    }
    /// Consume a piece of the payload. False aborts the write.
    fn write_extended_chunk(&mut self, _address: u8, _bytes: &[u8]) -> bool {
        false
    }
    /// Publish a complete write after CRC validation. False invokes abort.
    fn commit_extended_write(&mut self, _address: u8) -> bool {
        false
    }
    /// Release the staging destination after an error, timeout or disconnect.
    fn abort_extended_write(&mut self, _address: u8) {}

    /// Open a stable source and return its length, or refuse the read.
    fn begin_extended_read(&mut self, _address: u8) -> Option<u32> {
        None
    }
    /// Fill the entire slice from the source. Once the header is sent there
    /// is no way to signal a source failure inside the frame.
    fn read_extended_chunk(&mut self, _address: u8, _offset: u32, output: &mut [u8]) {
        output.fill(0);
    }
    /// Release the source. True means the core generated the whole frame.
    fn end_extended_read(&mut self, _address: u8, _complete: bool) {}

    /// The core clears messages on Standby and disconnect before this callback.
    fn mode_changed(&mut self, _active: bool, _now: u64) {}

    /// Suppress events superseded by a later command.
    fn is_current(&self, _message: &Self::Message, _tag: u32) -> bool {
        true
    }
}

/// The state passed to register handlers: the application and the common
/// registers.
pub struct State<A> {
    clock: ClockRegisters,
    counter: u64,
    settings: Settings,
    time_code_baud: Option<u32>,
    /// The device-specific state.
    pub app: A,
}

impl<A> State<A> {
    /// The Harp Time Code baud rate, or zero while the output is off or absent.
    pub fn time_code_baud_rate(&self) -> u32 {
        self.time_code_baud.unwrap_or(0)
    }

    /// Change the Harp Time Code baud rate from the next packet, or turn the
    /// output off with zero. A packet already being sent finishes unchanged.
    ///
    /// Call this from a device-specific register handler. An error leaves the
    /// rate as it was. See [`time_code`] for an example.
    pub fn set_time_code_baud_rate(&mut self, rate: u32) -> Result<(), UnsupportedBaudRate> {
        match &mut self.time_code_baud {
            Some(active) if rate == 0 || time_code::BAUD_RATES.contains(&rate) => {
                *active = rate;
                Ok(())
            }
            _ => Err(UnsupportedBaudRate),
        }
    }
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
                reserved,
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
                reserved,
                uid,
                tag,
                version,
                $($register,)*
            ]
        }
    };
}

/// An action the controller requested through the reset register.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Restart the device.
    Reboot,
    /// Enter the bootloader to update the firmware.
    Bootloader,
}

struct Scheduled {
    address: u8,
    kind: MessageKind,
    target: Timestamp,
    length: usize,
    bytes: [u8; MAX_FRAME_LEN],
}

fn time_delta(target: Timestamp, now: Timestamp) -> i64 {
    let seconds = target.seconds.wrapping_sub(now.seconds) as i32;
    i64::from(seconds) * 31_250 + i64::from(target.ticks) - i64::from(now.ticks)
}

/// A complete Harp device without its transport.
///
/// A platform library normally drives it. A custom transport passes received
/// bytes to [`Self::receive`] and sends the frames that it, [`Self::next_dump`],
/// [`Self::periodic`] and [`Self::next_event`] return. `N` is the number of
/// events that can wait to be sent. `Q` is the number of future controller
/// requests that can wait to execute. Zero rejects future requests.
///
/// Every method takes readings of the same free-running microsecond counter.
pub struct Device<A: Application, const N: usize = 64, const Q: usize = 0> {
    messages: Messages<Queued<A::Message>, N>,
    state: State<A>,
    session: Session<'static, State<A>>,
    input: [u8; MAX_FRAME_LEN],
    used: usize,
    last_byte: u64,
    last_second: u32,
    last_sync: Option<u64>,
    output: [u8; MAX_FRAME_LEN],
    scheduled: [Option<Scheduled>; Q],
    extended_input: Option<extended_io::Incoming>,
    extended_output: Option<extended_io::Outgoing>,
    timed_out_upload: Option<u8>,
}

impl<A: Application, const N: usize, const Q: usize> Device<A, N, Q> {
    /// Create a device in Standby, with Harp time starting at zero.
    ///
    /// # Panics
    ///
    /// Panics if [`Application::NAME`] is longer than 25 bytes or the register
    /// table is invalid, for example with a duplicate address.
    pub fn new(now_us: u64) -> Self {
        for (index, register) in A::EXTENDED_REGISTERS.iter().enumerate() {
            assert!(
                !matches!(register.address, 10 | 18)
                    && !A::REGISTERS
                        .iter()
                        .any(|ordinary| ordinary.address == register.address)
                    && !A::EXTENDED_REGISTERS[..index]
                        .iter()
                        .any(|other| other.address == register.address),
                "duplicate extended register address"
            );
        }
        let mut name = [0; settings::NAME_LENGTH];
        name[..A::NAME.len()].copy_from_slice(A::NAME.as_bytes());
        Self {
            messages: Messages::new(),
            state: State {
                clock: ClockRegisters::new(now_us),
                counter: now_us,
                settings: Settings::fixed(name, 0),
                time_code_baud: None,
                app: A::default(),
            },
            session: Session::new(A::REGISTERS).expect("valid device register table"),
            input: [0; MAX_FRAME_LEN],
            used: 0,
            last_byte: now_us,
            last_second: 0,
            last_sync: None,
            output: [0; MAX_FRAME_LEN],
            scheduled: [const { None }; Q],
            extended_input: None,
            extended_output: None,
            timed_out_upload: None,
        }
    }

    /// Declare a clock output and its starting role. Call this only when the
    /// platform sends the frames returned by [`Self::next_clock_frame`] and
    /// copies the clock input while the role is [`ClockRole::Repeat`].
    pub fn enable_clock_output(&mut self, role: ClockRole) {
        self.state.clock.enable_output(role);
    }

    /// The clock output role, or `None` for a device without a clock output.
    pub fn clock_role(&self) -> Option<ClockRole> {
        self.state.clock.role()
    }

    /// Return the next frame a clock generator sends, starting after `now_us`.
    ///
    /// Returns `None` in any other role. Timestamp writes and role changes can
    /// replace the frame, so query it again after each of them.
    pub fn next_clock_frame(&self, now_us: u64) -> Option<ClockFrame> {
        if self.clock_role() != Some(ClockRole::Generate) {
            return None;
        }
        // Skip the next boundary when its frame should already have started.
        let from_us = now_us.wrapping_add(sync::FRAME_LEAD_US);
        let (second, deadline_us) = self.next_second(from_us);
        Some(ClockFrame {
            start_us: deadline_us.wrapping_sub(sync::FRAME_LEAD_US),
            bytes: sync::encode(second.wrapping_sub(1)),
        })
    }

    /// Declare a Harp Time Code output at the default baud rate. Call this only
    /// when the platform sends the packets returned by [`Self::next_time_code`].
    pub fn enable_time_code(&mut self) {
        self.state.time_code_baud = Some(time_code::DEFAULT_BAUD_RATE);
    }

    /// Set the starting rate of a declared Harp Time Code output, or zero to
    /// start with it off. See [`State::set_time_code_baud_rate`].
    pub fn set_time_code_baud_rate(&mut self, rate: u32) -> Result<(), UnsupportedBaudRate> {
        self.state.set_time_code_baud_rate(rate)
    }

    /// Return the Harp Time Code packet for the first second after `now_us`,
    /// or `None` while the output is off or absent.
    ///
    /// Synchronization, timestamp writes and rate changes can replace the
    /// packet, so query it again after each of them.
    pub fn next_time_code(&self, now_us: u64) -> Option<TimeCode> {
        let baud_rate = self.state.time_code_baud.filter(|&rate| rate != 0)?;
        let (second, start_us) = self.next_second(now_us);
        Some(TimeCode {
            start_us,
            second,
            baud_rate,
        })
    }

    /// Record the last byte of a valid external time code. A clock generator
    /// ignores it.
    pub fn synchronize(&mut self, now_us: u64, seconds: u32) {
        if self.clock_role() == Some(ClockRole::Generate) {
            return;
        }
        self.state.clock.synchronize(now_us, seconds);
        // A late code can briefly move the clock back across a boundary
        // whose heartbeat has already been emitted.
        if self.last_sync.is_none() || self.last_second != seconds.wrapping_add(1) {
            self.last_second = seconds;
        }
        self.last_sync = Some(now_us);
    }

    /// Allow one missing one-second time code before reporting loss of sync.
    /// The protocol defines a clock generator as always synchronized.
    fn synchronized(&self, now_us: u64) -> bool {
        self.clock_role() == Some(ClockRole::Generate)
            || self
                .last_sync
                .is_some_and(|last| now_us.wrapping_sub(last) < 2_000_000)
    }

    /// The device-specific state.
    pub fn app(&self) -> &A {
        &self.state.app
    }

    /// Capture once under the same exclusive borrow used for synchronization.
    pub fn capture(&self, now_us: u64) -> Timestamp {
        self.state.clock.capture(now_us)
    }

    /// Return the upcoming Harp second and its exact monotonic deadline in
    /// microseconds. The deadline is strictly after `now_us` and can wrap at
    /// `u64::MAX`. Synchronization and timestamp writes can change the deadline.
    pub fn next_second(&self, now_us: u64) -> (u32, u64) {
        self.state.clock.next_second(now_us)
    }

    /// Run application code that can read inputs and send events.
    ///
    /// Events get the Harp timestamp of `now_us` unless they carry their own.
    pub fn service<R>(
        &mut self,
        now_us: u64,
        run: impl FnOnce(&mut A, &mut Events<'_, A::Message, N>) -> R,
    ) -> R {
        let timestamp = self.capture(now_us);
        let mut events = Events {
            messages: &mut self.messages,
            timestamp,
            now_us,
            delay_us: 0,
            tag: None,
        };
        run(&mut self.state.app, &mut events)
    }

    /// The number of messages rejected because the queue was full.
    pub fn dropped_events(&self) -> u32 {
        self.messages.dropped()
    }

    /// The next due event, or `None`.
    ///
    /// The transport owns the returned frame until delivery or disconnect.
    pub fn next_event(&mut self, now_us: u64) -> Option<&[u8]> {
        while let Some((entry, timestamp)) = self.messages.pop_due(now_us) {
            if let Some(tag) = entry.tag
                && !self.state.app.is_current(&entry.message, tag)
            {
                continue;
            }
            let len = entry.message.encode(timestamp, &mut self.output).ok()?;
            return self.output.get(..len);
        }
        None
    }

    /// Capacity for queued controller requests. This is a device configuration,
    /// independent of the application event queue.
    pub const SCHEDULED_CAPACITY: usize = Q;

    /// Supply one received byte. Send the returned bytes and drain the reply
    /// pump before continuing input. Partial frames expire after 100 ms idle.
    pub fn receive(&mut self, byte: u8, now_us: u64) -> Option<&[u8]> {
        self.expire_input(now_us);
        self.last_byte = now_us;
        if self.extended_input.is_some()
            || (self.used == 0 && byte & extended::FLAG != 0)
            || (self.used != 0 && self.input[0] & extended::FLAG != 0)
        {
            let len = self.extended_byte(byte, now_us)?;
            return Some(&self.output[..len]);
        }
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
        let cancelled = self.input[0] & cancellation::FLAG != 0;
        // Own the bytes while dispatch mutates device state and output.
        let mut bytes = [0; MAX_FRAME_LEN];
        if cancelled {
            cancellation::decode(&self.input[..length], &mut bytes).ok()?;
        } else {
            bytes[..length].copy_from_slice(&self.input[..length]);
        }
        let (frame, _) = decode_prefix(&bytes[..length]).ok()?;
        if frame.port != LOCAL_PORT
            || frame.message_type.error
            || frame.message_type.kind == MessageKind::Event
        {
            return None;
        }
        let now = self.capture(now_us);
        let len = if cancelled {
            let key = frame.timestamp.and_then(|target| {
                self.scheduled.iter().position(|slot| {
                    slot.as_ref().is_some_and(|entry| {
                        entry.address == frame.address
                            && entry.target == target
                            && entry.kind == frame.message_type.kind
                    })
                })
            });
            if let Some(index) = key {
                self.remove_scheduled(index);
            }
            self.request_status(frame, frame.timestamp.unwrap_or(now), true, key.is_none())
        } else if let Some(target) = frame.timestamp
            && (target.ticks >= 31_250 || time_delta(target, now) > 0)
        {
            let duplicate = self
                .scheduled
                .iter()
                .flatten()
                .any(|entry| entry.address == frame.address && entry.target == target);
            if target.ticks >= 31_250 || duplicate || !self.accepts_scheduled(&frame) {
                self.rejection(frame, now, false)
            } else if let Some(slot) = self.scheduled.iter_mut().find(|slot| slot.is_none()) {
                *slot = Some(Scheduled {
                    address: frame.address,
                    kind: frame.message_type.kind,
                    target,
                    length,
                    bytes,
                });
                None
            } else {
                self.rejection(frame, now, false)
            }
        } else {
            self.execute(frame, now_us)
        }?;
        Some(&self.output[..len])
    }

    fn accepts_scheduled(&self, frame: &Frame<'_>) -> bool {
        self.session.accepts(frame)
            || (frame.message_type.kind == MessageKind::Read
                && frame.payload.is_empty()
                && A::EXTENDED_REGISTERS.iter().any(|reg| {
                    reg.readable
                        && reg.address == frame.address
                        && Some(reg.element_type) == frame.payload.element_type()
                }))
    }

    fn remove_scheduled(&mut self, index: usize) -> Scheduled {
        let entry = self.scheduled[index].take().unwrap();
        self.scheduled[index..].rotate_left(1);
        entry
    }

    fn execute(&mut self, frame: Frame<'_>, now_us: u64) -> Option<usize> {
        let synced = self.synchronized(now_us);
        self.state.counter = now_us;
        let now = self.capture(now_us);
        if frame.message_type.kind == MessageKind::Read
            && A::EXTENDED_REGISTERS
                .iter()
                .any(|reg| reg.address == frame.address)
        {
            return self.extended_read(frame, now);
        }
        let active = self.session.operation().allows_events();
        let result = self
            .session
            .dispatch(frame, &mut self.state, || now, synced, &mut self.output)
            .ok()?;
        let updated = self.state.clock.capture(now_us);
        if updated != now {
            self.last_sync = None;
        }
        let new_active = self.session.operation().allows_events();
        if updated != now || active != new_active {
            self.last_second = updated.seconds;
        }
        if active != new_active {
            self.messages.set_active(new_active);
            self.state.app.mode_changed(new_active, now_us);
        }
        match result.response {
            Response::Reply(bytes) => Some(bytes.len()),
            Response::Muted | Response::Ignored => None,
        }
    }

    fn rejection(&mut self, frame: Frame<'_>, stamp: Timestamp, cancelled: bool) -> Option<usize> {
        self.request_status(frame, stamp, cancelled, true)
    }

    fn request_status(
        &mut self,
        mut frame: Frame<'_>,
        stamp: Timestamp,
        cancelled: bool,
        error: bool,
    ) -> Option<usize> {
        if self.session.operation().replies_muted() {
            return None;
        }
        frame.message_type.error = error;
        frame.timestamp = Some(stamp);
        frame.payload = Payload::new(frame.payload.element_type(), &[]).ok()?;
        if cancelled {
            cancellation::encode(&frame, &mut self.output).ok()
        } else {
            frame.encode(&mut self.output).ok()
        }
    }

    /// Continue a streaming response or run one due scheduled request.
    /// Call after draining the previous response and before reading more
    /// input or sending events. Check `take_action` even if there is no reply.
    pub fn next_response(&mut self, now_us: u64) -> Option<&[u8]> {
        self.expire_input(now_us);
        if let Some(len) = self.next_extended_chunk() {
            return Some(&self.output[..len]);
        }
        if let Some(address) = self.timed_out_upload.take()
            && let Some(len) = self.write_receipt(address, None, self.capture(now_us))
        {
            return Some(&self.output[..len]);
        }
        self.scheduled.first()?.as_ref()?;
        let now = self.capture(now_us);
        let index = self
            .scheduled
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                let delta = time_delta(slot.as_ref()?.target, now);
                (delta <= 0).then_some((delta, index))
            })
            .min()?
            .1;
        let entry = self.remove_scheduled(index);
        let (request, _) = decode_prefix(&entry.bytes[..entry.length]).expect("validated request");
        let len = self.execute(request, now_us)?;
        Some(&self.output[..len])
    }

    /// The next reply of a register dump, or `None` when there is no more.
    ///
    /// After each reply from [`Self::receive`], call this and send the results
    /// until it returns `None`, before supplying another byte.
    pub fn next_dump(&mut self, now_us: u64) -> Option<&[u8]> {
        if !self.session.has_dump() {
            return None;
        }
        let synced = self.synchronized(now_us);
        self.state.counter = now_us;
        let now = self.state.clock.capture(now_us);
        self.session
            .next_dump_reply(&mut self.state, || now, synced, &mut self.output)
            .ok()?
    }

    /// The Heartbeat or legacy Alive event of a new second, or `None`.
    ///
    /// Emit at most one event for the latest elapsed second.
    pub fn periodic(&mut self, now_us: u64) -> Option<&[u8]> {
        let second = self.state.clock.capture(now_us).seconds;
        if self
            .last_sync
            .is_some_and(|last| now_us.wrapping_sub(last) < SYNC_OFFSET_US)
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

    /// As [`Self::disconnect_at`], at the time of the last received byte.
    pub fn disconnect(&mut self) {
        self.disconnect_at(self.last_byte);
    }

    /// Return to Standby and discard everything pending. Call this when the
    /// controller closes the link.
    pub fn disconnect_at(&mut self, now_us: u64) {
        self.used = 0;
        self.scheduled = [const { None }; Q];
        self.abort_extended();
        let _ = self.session.disconnect();
        self.state.settings.take_action();
        self.messages.set_active(false);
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
