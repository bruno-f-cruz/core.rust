//! TCC1 monotonic clock and compare scheduling.

#[cfg(any(doc, target_arch = "avr"))]
unsafe extern "C" {
    fn harp_avr_now(result: *mut u64);
}

#[cfg(any(doc, target_arch = "avr"))]
pub(crate) fn now_us() -> u64 {
    let mut result = 0;
    // SAFETY: The out pointer is writable for one u64. Both toolchains
    // exchange the counter through memory.
    unsafe { harp_avr_now(&mut result) };
    result
}

// TCC1 wraps every 16,384 us. Stay within half a cycle and leave
// enough time for the peripheral to recheck the deadline atomically.
#[cfg(any(test, feature = "clock-output", feature = "time-code"))]
pub(crate) fn can_arm(start_us: u64, now: u64) -> bool {
    (25..8_000).contains(&start_us.wrapping_sub(now))
}

#[cfg(test)]
mod tests {
    use super::can_arm;

    #[test]
    fn compare_window_excludes_late_and_distant_deadlines_even_at_wrap() {
        for now in [100_u64, u64::MAX - 10] {
            assert!(!can_arm(now.wrapping_sub(1), now));
            assert!(!can_arm(now.wrapping_add(24), now));
            assert!(can_arm(now.wrapping_add(25), now));
            assert!(can_arm(now.wrapping_add(7_999), now));
            assert!(!can_arm(now.wrapping_add(8_000), now));
        }
    }
}
