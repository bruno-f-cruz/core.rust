# Harp protocol implementation handoff

Use the protocol baseline identified in [PHASE-0](../PHASE-0.md). Land the wire codec before integrating it into the device runtime.

## C and D · Portable 8-bit codec

- Use `no_std`, borrowed input, and caller-owned output. A frame occupies `Length + 2` bytes, with a 6-byte minimum and 257-byte maximum. `0xFF` is an ordinary length, and in the port field it identifies the local device. Sum every preceding byte modulo 256. Test short buffers, truncation, concatenation, checksum corruption, reserved bits, and inconsistent payload widths. Keep bus I/O and stream recovery outside the codec. [Harp message format](https://github.com/harp-tech/protocol/blob/deef545/BinaryProtocol-8bit.md#harp-message-format)
- Decode each element little-endian. Keep timestamps as `u32` seconds and `u16` ticks of 32 µs. Cover all integer widths, signed values, `f32`, empty typed reads, and timestamp-only `0x10`. The payload flag prose leaves `0x48` open while the type example and schema enumerate only `f32`. Document the initial `f32` profile. [Payload type](https://github.com/harp-tech/protocol/blob/deef545/BinaryProtocol-8bit.md#payloadtype-1-byte) · [Timestamp](https://github.com/harp-tech/protocol/blob/deef545/BinaryProtocol-8bit.md#timestamp-6-bytes)

## E through I · Device policy

Use [Toolkit Verify](verify.md) for black-box coverage. Use Rust unit tests for state transitions and failure paths. Avoid replicating the C# suite.

- Validate request direction, access, register type, and fixed element count before invoking handlers. Valid requests still run while replies are muted. Timestamp replies at processing time, with action start available for long-running handlers. Return applied state. Forbidden access sets the error bit when replies are enabled. Reserve output capacity before side effects and avoid handler replay on send retry. [Request–reply](https://github.com/harp-tech/protocol/blob/deef545/Device.md#request-reply) · [Error handling](https://github.com/harp-tech/protocol/blob/deef545/Device.md#error-handling)
- Test Standby and disconnect suppressing events, Active heartbeat at 1 Hz with precedence over legacy Alive, and capture timestamps surviving delayed delivery. Test DUMP after the write reply, readable defaults for optional and deprecated registers, unreadable entries excluded, and DUMP cleared on readback. Pin reply behavior for mute transitions, DUMP combined with mute, and reset reply delivery before reboot. [Operation mode](https://github.com/harp-tech/protocol/blob/deef545/Device.md#operation-mode) · [Core registers](https://github.com/harp-tech/protocol/blob/deef545/Device.md#core-registers)

## Golden fixtures

Frame lengths, checksums, and timestamp fields were checked independently of Rust. The signed-array bytes also match `../harp-python/tests/data/device_44.bin`.

| Behavior | Hex frame |
| --- | --- |
| Read WhoAmI, typed U16 and empty | `01 04 00 FF 02 06` |
| Set OperationControl to Active | `02 05 0A FF 01 E5 F6` |
| Applied Active reply at second 14, tick 1 | `02 0B 0A FF 11 0E 00 00 00 01 00 E5 1B` |
| Active and synchronized heartbeat at second 14 | `03 0C 12 FF 12 0E 00 00 00 00 00 03 00 43` |
| Forbidden read of example register 42 at the reply instant | `09 0A 2A FF 11 0E 00 00 00 01 00 5C` |
| Signed array `[1, 0, 2]` at second 10872, tick 23156 | `03 10 2C FF 92 78 2A 00 00 74 5A 01 00 00 00 02 00 43` |
| Maximum U8 frame | `03 FF 20 FF 01` + 251 zero bytes + `22` |

The typed empty error above follows the reply type contract. Also exercise the timestamp-only form `09 0A 2A FF 10 0E 00 00 00 01 00 5B` in codec tests. The neighboring `pyharp` parser rejects size zero, so confirm client expectations before emitting that form. [Message exchange examples](https://github.com/harp-tech/protocol/blob/deef545/Device.md#message-exchange-examples)
