//! Extended frame headers and incremental CRC-32/ISO-HDLC.

use crate::{Error, MessageType, PayloadType, TIMESTAMP_FLAG, Timestamp};

pub const FLAG: u8 = 0x10;
pub const HEADER_LEN: usize = 8;
pub const CRC_LEN: u32 = 4;

/// Number of bytes following the four-byte length field.
pub fn body_len(prefix: &[u8; 5]) -> u32 {
    u32::from_le_bytes([prefix[1], prefix[2], prefix[3], prefix[4]])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub message_type: MessageType,
    pub address: u8,
    pub port: u8,
    pub element_type: PayloadType,
    pub timestamp: Option<Timestamp>,
    pub payload_len: u32,
}

impl Header {
    /// Decode the header alone. A timestamp, if present, is part of the header.
    pub fn decode(input: &[u8]) -> Result<Self, Error> {
        let head = input
            .first_chunk::<HEADER_LEN>()
            .ok_or(Error::Incomplete { needed: HEADER_LEN })?;
        if head[0] & FLAG == 0 {
            return Err(Error::InvalidMessageType(head[0]));
        }
        let message_type = MessageType::from_byte(head[0] & !FLAG)?;
        let tagged = head[7] & TIMESTAMP_FLAG != 0;
        let payload_len = body_len(head.first_chunk().unwrap())
            .checked_sub(3 + CRC_LEN + if tagged { 6 } else { 0 })
            .ok_or(Error::InvalidPayloadLength)?;
        let element_type =
            PayloadType::from_byte(head[7])?.ok_or(Error::InvalidPayloadType(head[7]))?;
        if !payload_len.is_multiple_of(element_type.width() as u32) {
            return Err(Error::InvalidPayloadLength);
        }
        let timestamp = if tagged {
            let bytes = input.get(8..14).ok_or(Error::Incomplete { needed: 14 })?;
            Some(Timestamp {
                seconds: u32::from_le_bytes(bytes[..4].try_into().unwrap()),
                ticks: u16::from_le_bytes(bytes[4..].try_into().unwrap()),
            })
        } else {
            None
        };
        Ok(Self {
            message_type,
            address: head[5],
            port: head[6],
            element_type,
            timestamp,
            payload_len,
        })
    }

    pub fn encode(self, output: &mut [u8]) -> Result<usize, Error> {
        let size = if self.timestamp.is_some() { 14 } else { 8 };
        let length = self
            .payload_len
            .checked_add(3 + CRC_LEN + (size - 8) as u32)
            .ok_or(Error::FrameTooLong)?;
        if !self
            .payload_len
            .is_multiple_of(self.element_type.width() as u32)
        {
            return Err(Error::InvalidPayloadLength);
        }
        let output = output
            .get_mut(..size)
            .ok_or(Error::OutputTooShort { needed: size })?;
        output[0] = self.message_type.to_byte() | FLAG;
        output[1..5].copy_from_slice(&length.to_le_bytes());
        output[5] = self.address;
        output[6] = self.port;
        output[7] = self.element_type as u8;
        if let Some(timestamp) = self.timestamp {
            output[7] |= TIMESTAMP_FLAG;
            output[8..12].copy_from_slice(&timestamp.seconds.to_le_bytes());
            output[12..14].copy_from_slice(&timestamp.ticks.to_le_bytes());
        }
        Ok(size)
    }
}

pub struct Crc32(u32);

impl Default for Crc32 {
    fn default() -> Self {
        Self(u32::MAX)
    }
}

impl Crc32 {
    pub fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u32::from(byte);
            for _ in 0..8 {
                self.0 = (self.0 >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(self.0 & 1));
            }
        }
    }

    pub fn value(&self) -> u32 {
        !self.0
    }
}
