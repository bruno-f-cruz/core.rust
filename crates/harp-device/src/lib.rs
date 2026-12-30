//! Synchronous dispatch of decoded Harp requests.
//!
//! Define each register with one scalar type or fixed array shape and bind
//! native Rust functions to it. Dispatch validates the request and reserves
//! room for the encoded reply before running a handler.
//!
//! ```
//! use harp_device::{Applied, Dispatcher, Handlers, Register, Response};
//! use harp_protocol::{Timestamp, decode_prefix};
//!
//! fn write_limit(limit: &mut u16, value: u16) -> Applied<u16> {
//!     *limit = value.min(100);
//!     (*limit).into()
//! }
//!
//! let handlers = Handlers::new(None, Some(write_limit));
//! let registers = [Register::new(32, &handlers)];
//! let dispatcher = Dispatcher::new(&registers).unwrap();
//! let (request, _) = decode_prefix(&[2, 6, 32, 255, 2, 120, 0, 161]).unwrap();
//! let mut limit = 0;
//! let mut output = [0; 14];
//! let now = || Timestamp { seconds: 14, ticks: 1 };
//! let result = dispatcher.dispatch(request, &mut limit, now, false, &mut output);
//! let Response::Reply(bytes) = result.unwrap() else { unreachable!() };
//! let (reply, _) = decode_prefix(bytes).unwrap();
//! assert_eq!(reply.payload.as_bytes(), &[100, 0]);
//! assert_eq!(limit, 100);
//! ```
//!
//! The dispatcher operates on traffic received from a controller link.
//! Events, incoming error frames, and nonlocal ports are ignored. A request
//! timestamp is accepted as metadata; dispatch runs synchronously on receipt.
//! Reads accept an empty typed payload or a register-sized zero placeholder
//! from generated clients. Error replies have an empty payload
//! and retain the request's base payload type when available.
//!
//! The caller supplies the reply mute setting at dispatch entry. Common
//! register behavior, including changes to mute, dump, and reset policy, and
//! asynchronous event delivery are outside this fixed-register dispatcher.

#![no_std]

pub mod identity;
mod value;

use harp_protocol::{
    Error, Frame, LOCAL_PORT, MAX_FRAME_LEN, MIN_FRAME_LEN, MessageKind, Payload, PayloadType,
    Timestamp,
};

pub use value::RegisterValue;

pub mod clock;
pub mod events;
pub mod messages;
pub mod operation;
pub mod runtime;
pub mod session;
pub mod settings;
pub mod sync;
pub mod time_code;
pub mod timing;

const REPLY_HEADER_AND_CHECKSUM: usize = MIN_FRAME_LEN + 6;
const MAX_REPLY_PAYLOAD: usize = MAX_FRAME_LEN - REPLY_HEADER_AND_CHECKSUM;

/// A handler's current or applied register value and its processing time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Applied<T> {
    value: Option<T>,
    timestamp: Option<Timestamp>,
}

impl<T> Applied<T> {
    /// Reject the operation with a timestamped, empty error reply.
    pub const fn error() -> Self {
        Self {
            value: None,
            timestamp: None,
        }
    }

    /// Records a processing instant from inside a handler, such as the start of
    /// a long-running action. The timestamp uses the device's Harp clock.
    pub const fn at(value: T, timestamp: Timestamp) -> Self {
        Self {
            value: Some(value),
            timestamp: Some(timestamp),
        }
    }
}

impl<T> From<T> for Applied<T> {
    /// Uses the dispatch clock immediately after the handler returns.
    fn from(value: T) -> Self {
        Self {
            value: Some(value),
            timestamp: None,
        }
    }
}

type Read<D, T> = fn(&mut D) -> Applied<T>;
type Write<D, T> = fn(&mut D, T) -> Applied<T>;

/// Read and write callbacks for a single fixed register shape.
///
/// A read returns the register's current value. A write returns the applied
/// value, including any transformation, or the current value if the handler
/// declines a change. Each absent callback makes that operation unavailable.
pub struct Handlers<D, T> {
    read: Option<Read<D, T>>,
    write: Option<Write<D, T>>,
}

impl<D, T: RegisterValue> Handlers<D, T> {
    /// Binds the callbacks. Pass `None` for an operation the register rejects.
    pub const fn new(read: Option<Read<D, T>>, write: Option<Write<D, T>>) -> Self {
        Self { read, write }
    }
}

/// A register definition. One definition can be shared by multiple dispatchers.
pub struct Register<'a, D> {
    address: u8,
    element_type: PayloadType,
    count: usize,
    readable: bool,
    writable: bool,
    handlers: &'a dyn Invoke<D>,
}

impl<'a, D> Register<'a, D> {
    /// Binds typed callbacks to an address. Both callbacks may be absent for
    /// an event-only register.
    pub const fn new<T: RegisterValue>(address: u8, handlers: &'a Handlers<D, T>) -> Self {
        Self {
            address,
            element_type: T::TYPE,
            count: T::COUNT,
            readable: handlers.read.is_some(),
            writable: handlers.write.is_some(),
            handlers,
        }
    }

    fn accepts(&self, request: &Frame<'_>) -> bool {
        request.payload.element_type() == Some(self.element_type)
            && match request.message_type.kind {
                MessageKind::Read => {
                    let payload = request.payload;
                    let padded = payload.len() == self.count
                        && payload.as_bytes().iter().all(|&byte| byte == 0);
                    self.readable && (payload.is_empty() || padded)
                }
                MessageKind::Write => self.writable && request.payload.len() == self.count,
                MessageKind::Event => false,
            }
    }
}

trait Invoke<D>: Sync {
    fn invoke(
        &self,
        state: &mut D,
        request: &Frame<'_>,
        reply: Option<(&mut [u8], &mut dyn FnMut() -> Timestamp)>,
    ) -> Option<(Timestamp, bool)>;
}

impl<D, T: RegisterValue> Invoke<D> for Handlers<D, T> {
    fn invoke(
        &self,
        state: &mut D,
        request: &Frame<'_>,
        reply: Option<(&mut [u8], &mut dyn FnMut() -> Timestamp)>,
    ) -> Option<(Timestamp, bool)> {
        // The dispatcher validates the operation, element type and count first.
        let applied = match request.message_type.kind {
            MessageKind::Read => (self.read.expect("validated read"))(state),
            MessageKind::Write => {
                let value = T::decode(request.payload.as_bytes());
                (self.write.expect("validated write"))(state, value)
            }
            MessageKind::Event => unreachable!("events are filtered before dispatch"),
        };
        let (output, now) = reply?;
        let timestamp = applied.timestamp.unwrap_or_else(now);
        if let Some(value) = applied.value {
            value.encode(output);
            Some((timestamp, false))
        } else {
            Some((timestamp, true))
        }
    }
}

/// Invalid fixed-register definitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefinitionError {
    /// Two registers share this address.
    DuplicateAddress(u8),
    /// The register at this address has no elements or does not fit in a frame.
    InvalidCount(u8),
}

/// Outcome of dispatching one frame.
#[derive(Debug, PartialEq, Eq)]
pub enum Response<'a> {
    /// The frame was outside the controller request profile.
    Ignored,
    /// Reply transmission was disabled for this request.
    Muted,
    /// An encoded reply in the caller's output buffer.
    Reply(&'a [u8]),
}

/// A validated table of fixed register definitions.
pub struct Dispatcher<'a, D> {
    registers: &'a [Register<'a, D>],
}

impl<'a, D> Dispatcher<'a, D> {
    /// Checks that addresses are unique and that every register holds at least
    /// one element and fits in a timestamped frame.
    pub fn new(registers: &'a [Register<'a, D>]) -> Result<Self, DefinitionError> {
        for (index, register) in registers.iter().enumerate() {
            if register.count == 0
                || register.count > MAX_REPLY_PAYLOAD / register.element_type.width()
            {
                return Err(DefinitionError::InvalidCount(register.address));
            }
            if registers[..index]
                .iter()
                .any(|previous| previous.address == register.address)
            {
                return Err(DefinitionError::DuplicateAddress(register.address));
            }
        }
        Ok(Self { registers })
    }

    /// Processes one decoded frame.
    ///
    /// If a reply is required, the output slice must have room for the full
    /// timestamped frame. `Error::OutputTooShort` leaves the request unapplied
    /// and the output untouched, so dispatch can be retried with a larger slice.
    /// After a reply is produced, keep its bytes and resume transmission from the
    /// appropriate offset on transport retry.
    pub fn dispatch<'output>(
        &self,
        mut request: Frame<'_>,
        state: &mut D,
        mut now: impl FnMut() -> Timestamp,
        muted: bool,
        output: &'output mut [u8],
    ) -> Result<Response<'output>, Error> {
        if request.port != LOCAL_PORT
            || request.message_type.error
            || request.message_type.kind == MessageKind::Event
        {
            return Ok(Response::Ignored);
        }

        let register = self
            .registers
            .iter()
            .find(|register| register.address == request.address && register.accepts(&request));

        if muted {
            if let Some(register) = register {
                register.handlers.invoke(state, &request, None);
            }
            return Ok(Response::Muted);
        }

        let payload_len =
            register.map_or(0, |register| register.count * register.element_type.width());
        let needed = REPLY_HEADER_AND_CHECKSUM + payload_len;
        if output.len() < needed {
            return Err(Error::OutputTooShort { needed });
        }

        let mut bytes = [0; MAX_REPLY_PAYLOAD];
        let payload = &mut bytes[..payload_len];
        let (timestamp, error) = match register {
            Some(register) => register
                .handlers
                .invoke(state, &request, Some((payload, &mut now)))
                .expect("timestamped reply"),
            None => (now(), true),
        };

        request.message_type.error = error;
        let payload = if error { &payload[..0] } else { payload };
        let reply = Frame {
            message_type: request.message_type,
            address: request.address,
            port: LOCAL_PORT,
            timestamp: Some(timestamp),
            payload: Payload::new(request.payload.element_type(), payload)?,
        };
        let len = reply.encode(output)?;
        Ok(Response::Reply(&output[..len]))
    }
}

#[cfg(test)]
mod tests;
