# Codec and dispatch proofs

The `verification/` folder proves properties of the frame codec and of register dispatch with [Kani](https://model-checking.github.io/kani/). Kani checks every input within the stated bounds. Two tests with generated input complement the proofs.

[Install Kani](https://model-checking.github.io/kani/install-guide.html), then run:

```sh
cd verification
cargo kani
```

CI uses Kani 0.69.0.

## Proofs

Every loop is limited to an unwind bound of 18.

| Proof | Inputs | What it checks |
| --- | --- | --- |
| `arbitrary_prefix_is_safe_and_canonical` | All bytes, at every length up to 16 | Decoding does not panic. A decoded frame encodes to the same bytes, and all its values can be read. |
| `timestamp_and_small_payload_roundtrip` | Event frames with every timestamp, address and port, and up to four U8 values | The byte order and length are correct. Decoding returns the same frame. The time in microseconds fits in `u64`. |
| `dispatch_rejects_invalid_requests_and_invokes_once` | One U8 register at address 42 with any access rights. Any address, port, operation, error flag and mute state, an output of 0 to 13 bytes, and an empty, timestamp-only or one-byte payload. | The handler runs once for a valid request and never otherwise. The state, reply length and error flag are correct. The output is unchanged if there is no reply. |

The codec keeps the full `u16` tick value. It does not normalize it.

The proofs do not cover larger frames, other register types, several registers, or what a handler does.

## Tests with generated input

Run these from the root of the repository:

```sh
cargo test --locked -p harp-protocol --test robustness
cargo test --locked -p harp-device --test dispatch_properties
```

- `robustness` runs 10,000 iterations from the fixed seed `0x8f3451a2b607c9d3`. It uses arbitrary bytes, valid frames of every payload type, and valid frames with one bit changed, with and without a repaired checksum.
- `dispatch_properties` checks 3,840 combinations of request, mute state and output size, including wrong types and lengths. It also changes 4,096 valid writes, from the seed `0xa4e12345`, and dispatches those that still decode.

These tests sample the inputs. They are not exhaustive.
