// The C3 SYSTIMER is 52 bits at 16 MHz. HAL Instant reports whole microseconds.
const MASK: u64 = (1 << 48) - 1;

#[derive(Clone, Copy)]
pub(crate) struct Counter {
    last: u64,
    elapsed: u64,
}

impl Counter {
    pub(crate) const fn new() -> Self {
        Self {
            last: 0,
            elapsed: 0,
        }
    }

    pub(crate) fn sample(&mut self, raw: u64) -> u64 {
        self.elapsed = self
            .elapsed
            .wrapping_add(raw.wrapping_sub(self.last) & MASK);
        self.last = raw;
        self.elapsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extends_the_microsecond_counter_over_hardware_wrap() {
        let mut clock = Counter::new();
        assert_eq!(clock.sample(MASK - 8), MASK - 8);
        assert_eq!(clock.sample(MASK), MASK);
        assert_eq!(clock.sample(0), MASK + 1);
        assert_eq!(clock.sample(10), MASK + 11);
    }
}
