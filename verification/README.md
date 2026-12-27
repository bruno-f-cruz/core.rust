# Bounded codec verification

Run `cd verification` followed by `cargo kani` with Kani installed.
The package is isolated from the main workspace and uses the local protocol crate.

The arbitrary-prefix harness explores all byte contents and lengths up to 16,
checking panic freedom, payload iteration, and exact re-encoding of successful
decodes. The timestamp harness explores every seconds and ticks value, arbitrary
addresses, ports and up to four U8 payload bytes. It checks wire byte order,
roundtrip and encoded size. A separate arithmetic assertion checks that the
reference conversion to microseconds fits in `u64`.
Ticks are preserved as the full wire `u16`, without normalization. Kani checks
these properties within the stated bounds and an unwind limit of 18. Larger frames
and other frame constructions remain outside this proof.

Run the complementary deterministic host test with
`cargo test --locked --offline -p harp-protocol --test robustness`. Its fixed
seed `0x8f3451a2b607c9d3` drives 10,000 iterations covering arbitrary inputs, valid frames of every payload type and varied
length, and single-bit mutations with and without checksum repair. This is
sampling, not exhaustive verification.

The `dispatch_rejects_invalid_requests_and_invokes_once` harness models one
write-only U8 register at address 42, arbitrary address, port, operation, error
flag, mute state and output capacity (0 through 13), plus empty, timestamp-only
or one-byte U8 payloads. It checks the exact handler call count and state, and
that errors leave the output untouched. It does not model other register shapes,
multiple registers, callback behavior, or arbitrary payload lengths. The host
test `cargo test --locked --offline -p harp-device --test dispatch_properties`
exhausts a representative cross-product including wrong types and lengths,
checking ignored, muted, short-buffer and decoded error/success replies.
