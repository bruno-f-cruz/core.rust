//! Mapping from a monotonic microsecond counter to Harp time.
//!
//! Supply counter readings from the same free-running source. Readings may wrap
//! at `u64::MAX`; captures must occur less than one full counter cycle after
//! the reference. Synchronization replaces the mapping, not captured values.

use harp_protocol::Timestamp;

const SECOND_US: u64 = 1_000_000;
/// The final synchronization byte starts 672 us before the next Harp second.
/// At 100 kbaud its reception is reported about 90 us later, in the stop bit.
/// This matches the offset of the C++ Pico core.
pub(crate) const SYNC_OFFSET_US: u64 = 672 - 90;

/// A reference instant and its exact Harp time, before 32 us quantization.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    reference_us: u64,
    harp_us: u64,
}

impl Clock {
    /// Creates a mapping at a reference counter reading. Returns `None` if the
    /// fractional microseconds are outside the current second.
    pub const fn new(reference_us: u64, seconds: u32, micros: u32) -> Option<Self> {
        if micros >= 1_000_000 {
            return None;
        }
        Some(Self {
            reference_us,
            harp_us: seconds as u64 * SECOND_US + micros as u64,
        })
    }

    /// Aligns the mapping to reception of the final synchronization byte. The
    /// encoded second is the preceding second; the next starts 582 us later.
    pub fn synchronize(&mut self, reference_us: u64, encoded_second: u32) {
        self.reference_us = reference_us;
        self.harp_us = (u64::from(encoded_second) + 1) * SECOND_US - SYNC_OFFSET_US;
    }

    /// Quantizes only at capture, wrapping the wire seconds at `u32::MAX`.
    pub fn capture(&self, reference_us: u64) -> Timestamp {
        let (seconds, micros) = self.exact_time(reference_us);
        Timestamp {
            seconds,
            ticks: (micros / 32) as u16,
        }
    }

    pub(crate) fn next_second(&self, now_us: u64) -> (u32, u64) {
        let (seconds, micros) = self.exact_time(now_us);
        (
            seconds.wrapping_add(1),
            now_us.wrapping_add(SECOND_US - micros),
        )
    }

    fn exact_time(&self, reference_us: u64) -> (u32, u64) {
        let elapsed = reference_us.wrapping_sub(self.reference_us);
        // Split before adding so even a full-width counter cannot overflow.
        let micros = self.harp_us + elapsed % SECOND_US;
        let seconds = elapsed / SECOND_US + micros / SECOND_US;
        (seconds as u32, micros % SECOND_US)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(time: Timestamp) -> (u32, u16) {
        (time.seconds, time.ticks)
    }

    #[test]
    fn preserves_phase_and_wraps_both_counters() {
        let clock = Clock::new(u64::MAX - 3, u32::MAX, 999_999).unwrap();
        assert_eq!(parts(clock.capture(u64::MAX - 3)), (u32::MAX, 31_249));
        assert_eq!(parts(clock.capture(0)), (0, 0));
        let clock = Clock::new(10, 5, 31).unwrap();
        assert_eq!(parts(clock.capture(11)), (5, 1));
        assert_eq!(parts(clock.capture(3_000_011)), (8, 1));
        assert!(Clock::new(0, 0, 1_000_000).is_none());
    }

    #[test]
    fn sync_aligns_the_next_second_after_582_microseconds() {
        let mut clock = Clock::new(0, 0, 0).unwrap();
        clock.synchronize(100, 9);
        assert_eq!(parts(clock.capture(100)), (9, 31_231));
        assert_eq!(parts(clock.capture(681)), (9, 31_249));
        assert_eq!(parts(clock.capture(682)), (10, 0));
        clock.synchronize(800, u32::MAX);
        assert_eq!(parts(clock.capture(1382)), (0, 0));
    }

    #[test]
    fn next_second_uses_unquantized_phase() {
        let clock = Clock::new(10, 5, 31).unwrap();
        assert_eq!(clock.next_second(10), (6, 999_979));
        assert_eq!(clock.next_second(999_978), (6, 999_979));
        assert_eq!(clock.next_second(999_979), (7, 1_999_979));
    }

    #[test]
    fn next_second_wraps_harp_seconds_and_counter_deadline() {
        let clock = Clock::new(u64::MAX - 3, u32::MAX, 999_995).unwrap();
        assert_eq!(clock.next_second(u64::MAX), (0, 1));
        assert_eq!(clock.next_second(0), (0, 1));
        assert_eq!(clock.next_second(1), (1, 1_000_001));
    }

    #[test]
    fn late_sync_can_move_next_boundary_back_one_harp_second() {
        let mut clock = Clock::new(0, 9, 0).unwrap();
        assert_eq!(clock.next_second(1_000_001), (11, 2_000_000));
        clock.synchronize(1_000_001, 9);
        assert_eq!(clock.next_second(1_000_001), (10, 1_000_583));
        assert_eq!(clock.next_second(1_000_582), (10, 1_000_583));
        assert_eq!(clock.next_second(1_000_583), (11, 2_000_583));
    }
}
