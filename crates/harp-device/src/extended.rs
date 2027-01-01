//! Streaming register transfers shared by serial transports.

use super::{Application, Device};
use harp_protocol::extended::{self, Crc32, Header};
use harp_protocol::{Frame, LOCAL_PORT, MessageKind, MessageType, Payload, PayloadType, Timestamp};

/// Declares the wire type, byte limit and access for a streaming register.
pub struct ExtendedRegister {
    pub address: u8,
    pub element_type: PayloadType,
    pub max_bytes: u32,
    pub readable: bool,
    pub writable: bool,
}

const CHUNK: usize = 64;
pub(super) const TIMEOUT_US: u64 = 100_000;

pub(super) struct Incoming {
    remaining: u32,
    address: Option<u8>,
    crc: Crc32,
    chunk: [u8; CHUNK],
    used: usize,
    trailer: [u8; 4],
    accepted: bool,
}

pub(super) struct Outgoing {
    header: Header,
    started: bool,
    offset: u32,
    crc: Crc32,
}

impl<A: Application, const N: usize, const Q: usize> Device<A, N, Q> {
    pub(super) fn expire_input(&mut self, now_us: u64) {
        if now_us.wrapping_sub(self.last_byte) >= TIMEOUT_US {
            self.used = 0;
            if let Some(rx) = self.extended_input.take() {
                if rx.accepted {
                    self.state.app.abort_extended_write(rx.address.unwrap());
                }
                self.timed_out_upload = rx.address;
            }
        }
    }

    pub(super) fn abort_extended(&mut self) {
        if let Some(rx) = self.extended_input.take()
            && rx.accepted
        {
            self.state.app.abort_extended_write(rx.address.unwrap());
        }
        if let Some(tx) = self.extended_output.take() {
            self.state.app.end_extended_read(tx.header.address, false);
        }
        self.timed_out_upload = None;
    }

    pub(super) fn extended_byte(&mut self, byte: u8, now_us: u64) -> Option<usize> {
        let Some(rx) = &mut self.extended_input else {
            self.input[self.used] = byte;
            self.used += 1;
            if self.used < 5 {
                return None;
            }
            let length = extended::body_len(self.input.first_chunk().unwrap());
            let header_len = 5 + length.min(3) as usize;
            if self.used < header_len {
                return None;
            }
            self.used = 0;
            if length < 3 {
                return None;
            }

            let bytes = &self.input[..extended::HEADER_LEN];
            let address = (bytes[0] == MessageKind::Write as u8 | extended::FLAG
                && bytes[6] == LOCAL_PORT)
                .then_some(bytes[5]);
            let mut accepted = false;
            let mut crc = Crc32::default();
            if let (Some(address), Ok(header)) = (address, Header::decode(bytes))
                && A::EXTENDED_REGISTERS.iter().any(|reg| {
                    reg.address == address
                        && reg.writable
                        && reg.element_type == header.element_type
                        && header.payload_len <= reg.max_bytes
                })
            {
                accepted = self
                    .state
                    .app
                    .begin_extended_write(address, header.payload_len);
                crc.update(bytes);
            }
            let remaining = length - 3;
            if remaining == 0 {
                return address
                    .and_then(|address| self.write_receipt(address, None, self.capture(now_us)));
            }
            self.extended_input = Some(Incoming {
                remaining,
                address,
                crc,
                chunk: [0; CHUNK],
                used: 0,
                trailer: [0; 4],
                accepted,
            });
            return None;
        };

        if rx.accepted {
            if rx.remaining > extended::CRC_LEN {
                rx.chunk[rx.used] = byte;
                rx.used += 1;
                if rx.used == CHUNK || rx.remaining == extended::CRC_LEN + 1 {
                    let chunk = &rx.chunk[..rx.used];
                    rx.crc.update(chunk);
                    if !self
                        .state
                        .app
                        .write_extended_chunk(rx.address.unwrap(), chunk)
                    {
                        self.state.app.abort_extended_write(rx.address.unwrap());
                        rx.accepted = false;
                    }
                    rx.used = 0;
                }
            } else {
                rx.trailer[(extended::CRC_LEN - rx.remaining) as usize] = byte;
            }
        }
        rx.remaining -= 1;
        if rx.remaining != 0 {
            return None;
        }
        let address = rx.address;
        let crc = rx.crc.value();
        let accepted = rx.accepted;
        let verified = crc == u32::from_le_bytes(rx.trailer);
        self.extended_input = None;
        let address = address?;
        let ok = accepted && verified && self.state.app.commit_extended_write(address);
        if accepted && !ok {
            self.state.app.abort_extended_write(address);
        }
        self.write_receipt(address, ok.then_some(crc), self.capture(now_us))
    }

    pub(super) fn write_receipt(
        &mut self,
        address: u8,
        crc: Option<u32>,
        now: Timestamp,
    ) -> Option<usize> {
        if self.session.operation().replies_muted() {
            return None;
        }
        Frame {
            message_type: MessageType {
                kind: MessageKind::Write,
                error: crc.is_none(),
            },
            address,
            port: LOCAL_PORT,
            timestamp: Some(now),
            payload: Payload::new(Some(PayloadType::U32), &crc.unwrap_or(0).to_le_bytes()).ok()?,
        }
        .encode(&mut self.output)
        .ok()
    }

    pub(super) fn extended_read(&mut self, request: Frame<'_>, now: Timestamp) -> Option<usize> {
        let register = A::EXTENDED_REGISTERS
            .iter()
            .find(|reg| reg.address == request.address)?;
        if self.session.operation().replies_muted() {
            return None;
        }
        let header = Header {
            message_type: request.message_type,
            address: request.address,
            port: LOCAL_PORT,
            element_type: register.element_type,
            timestamp: Some(now),
            payload_len: 0,
        };
        if register.readable
            && request.payload.as_bytes().is_empty()
            && request.payload.element_type() == Some(register.element_type)
            && self.start_extended_output(header, register.max_bytes)
        {
            return self.next_extended_chunk();
        }
        self.rejection(request, now, false)
    }

    /// Start an extended event using the application's streaming read source.
    /// Returns false if events are disabled, a stream is pending, or the
    /// source cannot provide a value. Continuation uses the normal reply pump.
    pub fn send_extended_event(&mut self, address: u8, now_us: u64) -> bool {
        if !self.session.operation().allows_events() || self.extended_output.is_some() {
            return false;
        }
        let Some(register) = A::EXTENDED_REGISTERS
            .iter()
            .find(|reg| reg.address == address)
        else {
            return false;
        };
        self.start_extended_output(
            Header {
                message_type: MessageType {
                    kind: MessageKind::Event,
                    error: false,
                },
                address,
                port: LOCAL_PORT,
                element_type: register.element_type,
                timestamp: Some(self.capture(now_us)),
                payload_len: 0,
            },
            register.max_bytes,
        )
    }

    fn start_extended_output(&mut self, mut header: Header, max_bytes: u32) -> bool {
        let Some(length) = self.state.app.begin_extended_read(header.address) else {
            return false;
        };
        if length > max_bytes
            || length > u32::MAX - 13
            || !length.is_multiple_of(header.element_type.width() as u32)
        {
            self.state.app.end_extended_read(header.address, false);
            return false;
        }
        header.payload_len = length;
        self.extended_output = Some(Outgoing {
            header,
            started: false,
            offset: 0,
            crc: Crc32::default(),
        });
        true
    }

    pub(super) fn next_extended_chunk(&mut self) -> Option<usize> {
        let mut tx = self.extended_output.take()?;
        if !tx.started {
            let size = tx
                .header
                .encode(&mut self.output)
                .expect("validated extended header");
            tx.crc.update(&self.output[..size]);
            tx.started = true;
            self.extended_output = Some(tx);
            return Some(size);
        }

        let remaining = tx.header.payload_len - tx.offset;
        if remaining == 0 {
            self.output[..4].copy_from_slice(&tx.crc.value().to_le_bytes());
            self.state.app.end_extended_read(tx.header.address, true);
            return Some(4);
        }
        let size = remaining.min(self.output.len() as u32) as usize;
        let chunk = &mut self.output[..size];
        self.state
            .app
            .read_extended_chunk(tx.header.address, tx.offset, chunk);
        tx.offset += size as u32;
        tx.crc.update(chunk);
        self.extended_output = Some(tx);
        Some(size)
    }
}
