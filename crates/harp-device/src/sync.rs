//! Harp Synchronization Clock time codes: input decoder and output frames.

/// Baud rate for the Harp Synchronization Clock UART (8N1).
pub const BAUD_RATE: u32 = 100_000;

// The standard sender may leave almost a second between the final two bytes.
const MAX_BYTE_GAP_US: u64 = 1_100_000;

/// The number of bytes in a time code.
pub const FRAME_LEN: usize = 6;

/// How long before the encoded second ends a contiguous frame starts. Five
/// 100 us characters precede the final byte, which starts 672 us before it.
pub const FRAME_LEAD_US: u64 = 5 * 100 + 672;

/// A frame to send contiguously, starting at a monotonic time in microseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockFrame {
    /// When the first start bit begins.
    pub start_us: u64,
    /// The frame, in transmission order.
    pub bytes: [u8; FRAME_LEN],
}

/// Encodes the second that is elapsing while the frame is sent.
pub const fn encode(second: u32) -> [u8; FRAME_LEN] {
    let [a, b, c, d] = second.to_le_bytes();
    [0xAA, 0xAF, a, b, c, d]
}

/// Decodes the two-byte header and little-endian second from the clock input.
pub struct Decoder {
    received: usize,
    payload: [u8; 4],
    last_byte_us: u64,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// Creates a decoder that waits for a header.
    pub const fn new() -> Self {
        Self {
            received: 0,
            payload: [0; 4],
            last_byte_us: 0,
        }
    }

    /// Discards any partial packet after a UART receive error.
    pub fn reset(&mut self) {
        self.received = 0;
    }

    /// Supplies one byte and its monotonic reception time in microseconds.
    /// Returns the encoded second when the final byte arrives.
    pub fn push(&mut self, byte: u8, received_us: u64) -> Option<u32> {
        if received_us.wrapping_sub(self.last_byte_us) > MAX_BYTE_GAP_US {
            self.reset();
        }
        self.last_byte_us = received_us;

        match (self.received, byte) {
            (0 | 1, 0xAA) => self.received = 1,
            (1, 0xAF) => self.received = 2,
            (0 | 1, _) => self.reset(),
            (received, _) => {
                self.payload[received - 2] = byte;
                self.received += 1;
                if self.received == 2 + self.payload.len() {
                    self.reset();
                    return Some(u32::from_le_bytes(self.payload));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_little_endian_second_only_after_the_final_byte() {
        let mut decoder = Decoder::new();
        for (index, byte) in [0xAA, 0xAF, 0x78, 0x56, 0x34].into_iter().enumerate() {
            assert_eq!(decoder.push(byte, 200 * index as u64), None);
        }
        assert_eq!(decoder.push(0x12, 999_418), Some(0x1234_5678));
    }

    #[test]
    fn decodes_encoded_seconds() {
        for second in [0, 1, 0x1234_5678, 0xAFAA_AFAA, u32::MAX] {
            let mut decoder = Decoder::new();
            let mut decoded = encode(second)
                .into_iter()
                .filter_map(|byte| decoder.push(byte, 0));
            assert_eq!(decoded.next(), Some(second));
            assert_eq!(decoded.next(), None);
        }
    }

    #[test]
    fn finds_header_after_noise_and_accepts_header_bytes_in_payload() {
        let mut decoder = Decoder::new();
        let bytes = [0xAF, 0xAA, 0, 0xAA, 0xAA, 0xAF, 0xAA, 0xAF, 0xBB, 0xCC];
        let mut messages = bytes.into_iter().filter_map(|byte| decoder.push(byte, 0));
        assert_eq!(messages.next(), Some(0xCCBB_AFAA));
        assert_eq!(messages.next(), None);
    }

    #[test]
    fn discards_a_partial_packet_after_a_long_gap() {
        let mut decoder = Decoder::new();
        for byte in [0xAA, 0xAF, 0x11] {
            assert_eq!(decoder.push(byte, 500), None);
        }

        let after_gap = 500 + MAX_BYTE_GAP_US + 1;
        for byte in [0xAA, 0xAF, 1, 2, 3] {
            assert_eq!(decoder.push(byte, after_gap), None);
        }
        assert_eq!(decoder.push(4, after_gap), Some(0x0403_0201));
    }

    #[test]
    fn resets_framing_after_a_receive_error() {
        let mut decoder = Decoder::new();
        assert_eq!(decoder.push(0xAA, 0), None);
        assert_eq!(decoder.push(0xAF, 100), None);
        decoder.reset();
        for byte in [0xAA, 0xAF, 0xFF, 0xFF, 0xFF] {
            assert_eq!(decoder.push(byte, 400), None);
        }
        assert_eq!(decoder.push(0xFF, 500), Some(u32::MAX));
    }
}
