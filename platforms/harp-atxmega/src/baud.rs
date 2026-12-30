// At BSCALE = -4, the USART's normal 16x oversampling cancels out the scale
// factor. The divisor is BSEL + 16. Lower rates require positive BSCALE.
pub(crate) fn divisor(baud: u32) -> u16 {
    let negative = (32_000_000 + baud / 2) / baud - 16;
    if negative <= 4095 {
        (12 << 12) | negative as u16
    } else if baud >= 245 {
        (1 << 12) | (((1_000_000 + baud / 2) / baud - 1) as u16)
    } else {
        (3 << 12) | (((250_000 + baud / 2) / baud - 1) as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_time_code_rates_fit_and_are_within_half_a_percent() {
        for baud in harp_device::time_code::BAUD_RATES {
            let register = divisor(baud);
            let bsel = u32::from(register & 0xfff);
            let (clock, divisor): (u32, u32) = match register >> 12 {
                12 => (32_000_000, bsel + 16),
                1 => (1_000_000, bsel + 1),
                3 => (250_000, bsel + 1),
                _ => unreachable!(),
            };
            let target = baud * divisor;
            assert!(clock.abs_diff(target) * 200 <= target, "{baud}");
        }
    }
}
