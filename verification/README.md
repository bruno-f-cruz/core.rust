# Bounded codec verification

Run `cd verification` followed by `cargo kani` with Kani installed.
The package is isolated from the main workspace and uses the local protocol crate.

The arbitrary-prefix harness explores all byte contents and lengths up to 16,
checking panic freedom, payload iteration, and exact re-encoding of successful
decodes. The timestamp harness explores every seconds and ticks value, arbitrary
addresses, ports and up to four U8 payload bytes; it checks wire byte order,
roundtrip, encoded size, and that conversion to microseconds fits in `u64`.
Ticks are preserved as the full wire `u16`, without normalization. Kani checks
these properties within the stated bounds and unwind limit, not all frame sizes
or all possible frame constructions.

Run the complementary deterministic host test with
`cargo test --locked --offline -p harp-protocol --test robustness`. Its fixed
seed exercises arbitrary inputs, valid frames of every payload type and varied
length, and single-bit mutations with and without checksum repair. This is
sampling, not exhaustive verification.
