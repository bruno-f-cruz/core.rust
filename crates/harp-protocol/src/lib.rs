//! Codecs for ordinary Harp frames and streaming extended headers.
//!
//! The floating-point profile supports IEEE 754 single precision (wire type
//! `0x44`), matching the protocol's type table and register schema.

#![no_std]
pub mod cancellation;
pub mod extended;

/// The shortest frame: a header and a checksum around an empty payload.
pub const MIN_FRAME_LEN: usize = 6;
/// The longest ordinary frame, including its header and checksum.
pub const MAX_FRAME_LEN: usize = 257;
/// The port of the device itself, used by all replies and events.
pub const LOCAL_PORT: u8 = 0xff;

const HEADER_LEN: usize = MIN_FRAME_LEN - 1;
const TIMESTAMP_LEN: usize = 6;
const TIMESTAMP_FLAG: u8 = 0x10;
const ERROR_FLAG: u8 = 0x08;

/// The operation carried by a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MessageKind {
    Read = 1,
    Write = 2,
    Event = 3,
}

/// The first byte of a frame: the operation and the error flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageType {
    pub kind: MessageKind,
    /// Set in a reply to a request that the device rejected.
    pub error: bool,
}

impl MessageType {
    fn from_byte(byte: u8) -> Result<Self, Error> {
        let kind = match byte & !ERROR_FLAG {
            1 => MessageKind::Read,
            2 => MessageKind::Write,
            3 => MessageKind::Event,
            _ => return Err(Error::InvalidMessageType(byte)),
        };
        Ok(Self {
            kind,
            error: byte & ERROR_FLAG != 0,
        })
    }

    fn to_byte(self) -> u8 {
        self.kind as u8 | if self.error { ERROR_FLAG } else { 0 }
    }
}

/// The type of each payload element, with its wire value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PayloadType {
    U8 = 0x01,
    U16 = 0x02,
    U32 = 0x04,
    U64 = 0x08,
    S8 = 0x81,
    S16 = 0x82,
    S32 = 0x84,
    S64 = 0x88,
    F32 = 0x44,
}

impl PayloadType {
    /// The size of one element in bytes.
    pub const fn width(self) -> usize {
        (self as u8 & 0x0f) as usize
    }

    fn from_byte(byte: u8) -> Result<Option<Self>, Error> {
        let element_type = match byte & !TIMESTAMP_FLAG {
            0 if byte == TIMESTAMP_FLAG => return Ok(None),
            0x01 => Self::U8,
            0x02 => Self::U16,
            0x04 => Self::U32,
            0x08 => Self::U64,
            0x81 => Self::S8,
            0x82 => Self::S16,
            0x84 => Self::S32,
            0x88 => Self::S64,
            0x44 => Self::F32,
            _ => return Err(Error::InvalidPayloadType(byte)),
        };
        Ok(Some(element_type))
    }

    fn read(self, bytes: &[u8]) -> Value {
        // Payload::values supplies a chunk of exactly this type's width.
        match self {
            Self::U8 => Value::U8(bytes[0]),
            Self::U16 => Value::U16(u16::from_le_bytes(bytes.try_into().unwrap())),
            Self::U32 => Value::U32(u32::from_le_bytes(bytes.try_into().unwrap())),
            Self::U64 => Value::U64(u64::from_le_bytes(bytes.try_into().unwrap())),
            Self::S8 => Value::S8(i8::from_le_bytes([bytes[0]])),
            Self::S16 => Value::S16(i16::from_le_bytes(bytes.try_into().unwrap())),
            Self::S32 => Value::S32(i32::from_le_bytes(bytes.try_into().unwrap())),
            Self::S64 => Value::S64(i64::from_le_bytes(bytes.try_into().unwrap())),
            Self::F32 => Value::F32(f32::from_le_bytes(bytes.try_into().unwrap())),
        }
    }
}

/// One decoded payload element.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    S8(i8),
    S16(i16),
    S32(i32),
    S64(i64),
    F32(f32),
}

/// Borrowed payload bytes with their element type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Payload<'a> {
    element_type: Option<PayloadType>,
    bytes: &'a [u8],
}

impl<'a> Payload<'a> {
    /// Borrows little-endian elements. An empty slice can retain its type.
    /// Use `None` with an empty slice for a timestamp-only frame.
    pub fn new(element_type: Option<PayloadType>, bytes: &'a [u8]) -> Result<Self, Error> {
        let valid = match element_type {
            Some(element_type) => bytes.len().is_multiple_of(element_type.width()),
            None => bytes.is_empty(),
        };
        if !valid {
            return Err(Error::InvalidPayloadLength);
        }
        Ok(Self {
            element_type,
            bytes,
        })
    }

    /// The element type, or `None` for a timestamp-only frame.
    pub const fn element_type(self) -> Option<PayloadType> {
        self.element_type
    }

    /// The payload as little-endian wire bytes.
    pub const fn as_bytes(self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the number of elements.
    pub fn len(self) -> usize {
        self.values().len()
    }

    /// Whether the payload has no elements.
    pub const fn is_empty(self) -> bool {
        self.bytes.is_empty()
    }

    /// Decodes each element in wire order.
    pub fn values(self) -> impl ExactSizeIterator<Item = Value> + 'a {
        let element_type = self.element_type.unwrap_or(PayloadType::U8);
        self.bytes
            .chunks_exact(element_type.width())
            .map(move |bytes| element_type.read(bytes))
    }
}

/// A Harp time as sent on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp {
    /// Whole seconds of Harp time.
    pub seconds: u32,
    /// Fractional units of 32 microseconds.
    pub ticks: u16,
}

/// A decoded frame, or one to encode. The payload borrows its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    pub message_type: MessageType,
    /// The register that the frame reads, writes or reports.
    pub address: u8,
    /// The port the frame is for. A device answers only [`LOCAL_PORT`].
    pub port: u8,
    /// The Harp time. Device replies and events always have one.
    pub timestamp: Option<Timestamp>,
    pub payload: Payload<'a>,
}

/// The reason a frame could not be decoded or encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The input ends before the frame does. `needed` counts from its start.
    Incomplete {
        needed: usize,
    },
    /// The length field is too small for the frame's fixed fields.
    InvalidLength(u8),
    InvalidMessageType(u8),
    InvalidPayloadType(u8),
    /// A frame to encode has neither a payload type nor a timestamp.
    MissingTimestamp,
    /// The payload is not a whole number of elements.
    InvalidPayloadLength,
    /// The checksum in the frame does not match its bytes.
    Checksum {
        expected: u8,
        actual: u8,
    },
    /// The payload does not fit in [`MAX_FRAME_LEN`].
    FrameTooLong,
    /// The output buffer is shorter than the encoded frame.
    OutputTooShort {
        needed: usize,
    },
}

impl Frame<'_> {
    /// Returns the required output size, including the checksum.
    pub fn encoded_len(&self) -> Result<usize, Error> {
        if self.timestamp.is_none() && self.payload.element_type.is_none() {
            return Err(Error::MissingTimestamp);
        }
        let overhead = MIN_FRAME_LEN + self.timestamp.map_or(0, |_| TIMESTAMP_LEN);
        if self.payload.bytes.len() > MAX_FRAME_LEN - overhead {
            return Err(Error::FrameTooLong);
        }
        Ok(overhead + self.payload.bytes.len())
    }

    /// Encodes into the output prefix, returning the byte count written.
    /// Output remains unchanged on error.
    pub fn encode(&self, output: &mut [u8]) -> Result<usize, Error> {
        let len = self.encoded_len()?;
        let output = output
            .get_mut(..len)
            .ok_or(Error::OutputTooShort { needed: len })?;
        let type_byte = self
            .payload
            .element_type
            .map_or(0, |element_type| element_type as u8);
        let timestamp_flag = self.timestamp.map_or(0, |_| TIMESTAMP_FLAG);
        output[..HEADER_LEN].copy_from_slice(&[
            self.message_type.to_byte(),
            (len - 2) as u8,
            self.address,
            self.port,
            type_byte | timestamp_flag,
        ]);

        let mut payload_start = HEADER_LEN;
        if let Some(timestamp) = self.timestamp {
            output[HEADER_LEN..HEADER_LEN + 4].copy_from_slice(&timestamp.seconds.to_le_bytes());
            output[HEADER_LEN + 4..HEADER_LEN + TIMESTAMP_LEN]
                .copy_from_slice(&timestamp.ticks.to_le_bytes());
            payload_start += TIMESTAMP_LEN;
        }
        output[payload_start..len - 1].copy_from_slice(self.payload.bytes);
        output[len - 1] = checksum(&output[..len - 1]);
        Ok(len)
    }
}

/// Decodes one frame from the input prefix and returns its byte count.
///
/// On any error no bytes are consumed. `Incomplete { needed }` reports the
/// total input needed to read the length field or the full frame. Byte
/// discarding and resynchronization are the caller's responsibility.
pub fn decode_prefix(input: &[u8]) -> Result<(Frame<'_>, usize), Error> {
    let length = *input.get(1).ok_or(Error::Incomplete { needed: 2 })?;
    let len = usize::from(length) + 2;
    if len < MIN_FRAME_LEN {
        return Err(Error::InvalidLength(length));
    }
    let frame = input.get(..len).ok_or(Error::Incomplete { needed: len })?;
    let actual = frame[len - 1];
    let expected = checksum(&frame[..len - 1]);
    if actual != expected {
        return Err(Error::Checksum { expected, actual });
    }

    let message_type = MessageType::from_byte(frame[0])?;
    let payload_type = frame[4];
    let element_type = PayloadType::from_byte(payload_type)?;
    let body = &frame[HEADER_LEN..len - 1];
    let (timestamp, payload) = if payload_type & TIMESTAMP_FLAG != 0 {
        let (timestamp, payload) = body
            .split_at_checked(TIMESTAMP_LEN)
            .ok_or(Error::InvalidLength(length))?;
        let seconds = u32::from_le_bytes(timestamp[..4].try_into().unwrap());
        let ticks = u16::from_le_bytes(timestamp[4..].try_into().unwrap());
        (Some(Timestamp { seconds, ticks }), payload)
    } else {
        (None, body)
    };

    Ok((
        Frame {
            message_type,
            address: frame[2],
            port: frame[3],
            timestamp,
            payload: Payload::new(element_type, payload)?,
        },
        len,
    ))
}

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().copied().fold(0, u8::wrapping_add)
}

#[cfg(test)]
mod tests;
