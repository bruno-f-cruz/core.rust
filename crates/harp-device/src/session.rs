//! Synchronous controller session with operation control and register dumps.
//!
//! The caller owns the device state, transport, event queue, and buffers.
//! Send the dispatch reply first, then drain [`Session::next_dump_reply`]
//! before processing another request or sending an event. Retain each encoded
//! frame and its transport offset until fully sent. On disconnect, discard any
//! remaining frames for that link.

use harp_protocol::{
    Error, Frame, LOCAL_PORT, MessageKind, MessageType, Payload, PayloadType, Timestamp,
};

use crate::operation::{CONTROL_ADDRESS, HEARTBEAT_ADDRESS, OperationControl};
use crate::{DefinitionError, Dispatcher, REPLY_HEADER_AND_CHECKSUM, Register, Response};

const BUILTINS: [(u8, PayloadType); 2] = [
    (CONTROL_ADDRESS, PayloadType::U8),
    (HEARTBEAT_ADDRESS, PayloadType::U16),
];

/// How the caller should handle queued events and pending event transmissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum EventDisposition {
    /// Leave queued events as they are.
    Keep,
    /// Drop queued events and event frames not yet sent.
    Discard,
}

/// The reply and event policy change caused by one request.
#[derive(Debug, PartialEq, Eq)]
pub struct SessionResponse<'a> {
    /// The reply to send, if any.
    pub response: Response<'a>,
    /// What to do with events queued before the request.
    pub events: EventDisposition,
}

/// State and register dispatch for a single controller link.
pub struct Session<'a, D> {
    dispatcher: Dispatcher<'a, D>,
    operation: OperationControl,
    dump_cursor: Option<u8>,
}

impl<'a, D> Session<'a, D> {
    /// Creates a session in Standby. Addresses 10 and 18 are supplied by the
    /// session and cannot appear in the caller's register definitions.
    pub fn new(registers: &'a [Register<'a, D>]) -> Result<Self, DefinitionError> {
        for register in registers {
            if matches!(register.address, CONTROL_ADDRESS | HEARTBEAT_ADDRESS) {
                return Err(DefinitionError::DuplicateAddress(register.address));
            }
        }
        Ok(Self {
            dispatcher: Dispatcher::new(registers)?,
            operation: OperationControl::new(),
            dump_cursor: None,
        })
    }

    /// Returns the current settings for gating events and capturing periodic
    /// heartbeat or legacy Alive events.
    pub const fn operation(&self) -> &OperationControl {
        &self.operation
    }

    /// Enters Standby, abandons any remaining dump, and signals the caller to
    /// discard queued events and pending event transmissions.
    pub fn disconnect(&mut self) -> EventDisposition {
        self.operation.disconnect();
        self.dump_cursor = None;
        EventDisposition::Discard
    }

    pub(crate) fn has_dump(&self) -> bool {
        self.dump_cursor.is_some()
    }

    pub(crate) fn accepts(&self, request: &Frame<'_>) -> bool {
        let payload = request.payload;
        match (
            request.address,
            request.message_type.kind,
            payload.element_type(),
            payload.as_bytes(),
        ) {
            (CONTROL_ADDRESS, MessageKind::Read, Some(PayloadType::U8), [] | [0])
            | (CONTROL_ADDRESS, MessageKind::Write, Some(PayloadType::U8), [_])
            | (HEARTBEAT_ADDRESS, MessageKind::Read, Some(PayloadType::U16), [] | [0, 0]) => true,
            (CONTROL_ADDRESS | HEARTBEAT_ADDRESS, ..) => false,
            _ => self
                .dispatcher
                .registers
                .iter()
                .any(|reg| reg.address == request.address && reg.accepts(request)),
        }
    }

    /// Processes one decoded controller frame. The synchronization flag
    /// includes devices that generate the Harp clock.
    ///
    /// The protocol leaves mute transitions ambiguous. This session uses the
    /// mute bit at request entry for the entire response, including DUMP.
    /// Setting mute can therefore receive a reply and a requested dump.
    /// Clearing mute takes effect for the following request.
    ///
    /// On `OutputTooShort`, no state changes or callbacks have run. After a
    /// successful dispatch, reuse the encoded bytes for transport retries.
    pub fn dispatch<'output>(
        &mut self,
        request: Frame<'_>,
        state: &mut D,
        now: impl FnMut() -> Timestamp,
        synchronized: bool,
        output: &'output mut [u8],
    ) -> Result<SessionResponse<'output>, Error> {
        let muted = self.operation.replies_muted();
        if request.port == LOCAL_PORT
            && !request.message_type.error
            && request.message_type.kind != MessageKind::Event
            && matches!(request.address, CONTROL_ADDRESS | HEARTBEAT_ADDRESS)
        {
            return self.dispatch_builtin(request, now, synchronized, muted, output);
        }

        let response = self
            .dispatcher
            .dispatch(request, state, now, muted, output)?;
        Ok(SessionResponse {
            response,
            events: EventDisposition::Keep,
        })
    }

    /// Encodes one ordinary read reply in ascending address order after a DUMP
    /// write. Each value and timestamp is captured when its reply is produced.
    /// `None` means the dump has finished or no dump was requested.
    ///
    /// On `OutputTooShort`, the cursor and output remain unchanged and the
    /// register has not been read. After success, keep the bytes for transport
    /// retries and call again only after sending them.
    pub fn next_dump_reply<'output>(
        &mut self,
        state: &mut D,
        now: impl FnMut() -> Timestamp,
        synchronized: bool,
        output: &'output mut [u8],
    ) -> Result<Option<&'output [u8]>, Error> {
        let Some(cursor) = self.dump_cursor else {
            return Ok(None);
        };
        let registers = self
            .dispatcher
            .registers
            .iter()
            .filter(|register| register.readable)
            .map(|register| (register.address, register.element_type));
        let next = BUILTINS
            .into_iter()
            .chain(registers)
            .filter(|(address, _)| *address >= cursor)
            .min_by_key(|(address, _)| *address);
        let Some((address, element_type)) = next else {
            self.dump_cursor = None;
            return Ok(None);
        };

        let request = Frame {
            message_type: MessageType {
                kind: MessageKind::Read,
                error: false,
            },
            address,
            port: LOCAL_PORT,
            timestamp: None,
            payload: Payload::new(Some(element_type), &[])?,
        };
        let response = if matches!(address, CONTROL_ADDRESS | HEARTBEAT_ADDRESS) {
            self.dispatch_builtin(request, now, synchronized, false, output)?
                .response
        } else {
            self.dispatcher
                .dispatch(request, state, now, false, output)?
        };
        let Response::Reply(bytes) = response else {
            unreachable!("validated dump read produces a reply");
        };
        self.dump_cursor = address.checked_add(1);
        Ok(Some(bytes))
    }

    fn dispatch_builtin<'output>(
        &mut self,
        mut request: Frame<'_>,
        mut now: impl FnMut() -> Timestamp,
        synchronized: bool,
        muted: bool,
        output: &'output mut [u8],
    ) -> Result<SessionResponse<'output>, Error> {
        let mut operation = self.operation;
        let mut applied = None;
        let mut value = [0; 2];
        let payload = match (
            request.address,
            request.message_type.kind,
            request.payload.element_type(),
            request.payload.as_bytes(),
        ) {
            (CONTROL_ADDRESS, MessageKind::Read, Some(PayloadType::U8), [] | [0]) => {
                value[0] = operation.read();
                &value[..1]
            }
            (CONTROL_ADDRESS, MessageKind::Write, Some(PayloadType::U8), [requested]) => {
                if let Ok(write) = operation.write(*requested) {
                    value[0] = write.value;
                    applied = Some(write);
                    &value[..1]
                } else {
                    &[]
                }
            }
            (HEARTBEAT_ADDRESS, MessageKind::Read, Some(PayloadType::U16), [] | [0, 0]) => {
                value = operation.heartbeat(synchronized).to_le_bytes();
                &value[..]
            }
            _ => &[],
        };

        let response = if muted {
            Response::Muted
        } else {
            let needed = REPLY_HEADER_AND_CHECKSUM + payload.len();
            if output.len() < needed {
                return Err(Error::OutputTooShort { needed });
            }
            request.message_type.error = payload.is_empty();
            let reply = Frame {
                message_type: request.message_type,
                address: request.address,
                port: LOCAL_PORT,
                timestamp: Some(now()),
                payload: Payload::new(request.payload.element_type(), payload)?,
            };
            let len = reply.encode(output)?;
            Response::Reply(&output[..len])
        };

        let mut events = EventDisposition::Keep;
        if let Some(write) = applied {
            self.operation = operation;
            if write.dump_requested && !muted {
                self.dump_cursor = Some(0);
            }
            if write.discard_events {
                events = EventDisposition::Discard;
            }
        }
        Ok(SessionResponse { response, events })
    }
}

#[cfg(test)]
mod tests;
