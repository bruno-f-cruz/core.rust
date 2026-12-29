# Verify coverage ledger (planning; no qualification claimed)

Baseline: protocol `deef545ebda9ee9eddcfc15d100a410a2f8a3928`; Toolkit `305c34523d588ac24da34204f1be4e9acd41780e`, whose `ProtocolReference.cs` identifies protocol `11b584b`. These are local checkout revisions, not evidence of a built binary or hardware run. Clauses below refer to that protocol baseline. All rows require a fresh, isolated board and applicable metadata; record board revision, firmware SHA, metadata hash, Toolkit binary and arguments, report, console output, exit code and reviewer sign-off. A skip, exclusion, or zero exit code alone is not coverage. See [verify.md](verify.md) for setup and acceptance.

| Requirement (protocol section; strength) | Fixture / Verify test and options | Expected and remaining evidence |
| --- | --- | --- |
| Identity and read-only access (Device.md, Core registers; required) | Any board; `R_WHO_AM_I.CheckWhoAmI`, `IsNotWritable`; `DeviceInterfaceSuite.DeviceIdentity`, `--metadata` | Identity matches metadata; forbidden write errors. Archive actual result. |
| Register map parsing and access (Device.md, Request-reply; required) | Board metadata; `DeviceInterfaceSuite.GenerateAndCompileInterface` and dynamic register tests, `--metadata` | Readable public registers parse. Registers are readable unless the schema declares `read: false`; `access: Write` or `access: Event` in `draft-02` does not forbid reads. The suite reads every public type with `GetPayload` and treats a rejected read as an error, including for `read: false`. Record generated map and add independent forbidden-read evidence. Event-only registers need the same review. |
| Operation mode (Device.md, Operation mode; required) | Any board; `R_OPERATION_CTRL.OpModeRoundTrip` | Standby/Active round-trip. Separately verify Standby and disconnect event suppression. |
| Heartbeat and legacy Alive (Device.md, Operation mode; heartbeat required for v2; Alive deprecated) | Any v2 board; `R_OPERATION_CTRL.HeartbeatEnEmitsEvents`, `HeartbeatEnPrecedenceOverAliveEn`, `AliveEnEmitsTimestampEvents`; `--prerelease` for first two | Check cadence and precedence independently; actual captures needed. |
| DUMP and reply ordering (Device.md, Core registers; required) | Any board; `R_OPERATION_CTRL.RegisterDump` | Verify checks for the write reply and embedded core address/type coverage. Harp.Generators 0.9.3 embeds addresses 0–14. Verify dump coverage of UID, Tag, Heartbeat and Version at 16–19 independently. Address 15 is absent from this embedded set. Independently test write-before-dump order, current and default values, application register inclusion, unreadable exclusion, DUMP cleared on readback and mute interactions. |
| Version and optional/deprecated defaults (Device.md, Core registers; profile dependent) | Any v2 board; `R_VERSION` readability/length/write rejection and version matching suites; `--prerelease` | Verify each applicable default independently. `R_TIMESTAMP_OFFSET.AssertReturnsZero` expects a successful zero read at address 15; baseline reserves it and permits omission. The core returns zero, so a failure is a firmware defect. |
| Request/reply and latency (Device.md, Request-reply; required) | Any board; `RoundTripTestSuite.BenchmarkRoundTrip` | WhoAmI replies received; benchmark is not exhaustive conformance. Independently test validation, error bits, applied state, mute, reset reply and retry side effects. |
| Clock controls and timestamps (Device.md, Core registers and Synchronization; required where applicable) | Clock-capable board; `R_CLOCK_CONFIG` lock/unlock tests and `R_TIMESTAMP_SECOND`/`R_TIMESTAMP_MICRO` tests | Read/write and bounds match capabilities; independently test capture timestamps and delayed delivery. |
| Clock alignment (Device.md, Synchronization; capability dependent) | Reference board on same bus; `ClockTestSuite.SimultaneousWhoAmI`, `--clock-port`; `PpsEventAlignment` additionally requires wired pulse and actual `--pps-event`, and `--clock-samples` | Define calibrated offset/jitter limits and minimum valid pairs before test; evaluate recorded measurements independently. Verify pass alone does not establish these limits or enough pairs. |
| Wire format and payloads (BinaryProtocol-8bit.md, Harp message format / PayloadType; required) | Rust codec fixtures, state tests, fuzzing and proofs; no Verify test establishes full wire coverage | Check lengths, checksum, timestamp, typed reads, malformed input and all supported widths independently. Payload flag prose leaves `0x48` ambiguous while examples/schema enumerate `f32`; initial profile supports `f32`, pending specification clarification. |

`--prerelease` is required for this Toolkit build's v2 tests even when v2 is declared. Version discovery can fall back to v1; inspect report scope. These rows map potential coverage only; gaps require independent evidence and reviewer sign-off before qualification.

## Wire cases

[frames.tsv](../tests/fixtures/frames.tsv) stores one case name and one contiguous hexadecimal frame per tab-separated row. All cases use BinaryProtocol-8bit.md sections Length, Port, PayloadType and Checksum. Replies and events also exercise Timestamp. Device.md sections below describe intended semantics. Codec tests alone establish no device behavior.

| Case | Preconditions and clause | Expected effect |
| --- | --- | --- |
| read_whoami | Local controller requests R_WHO_AM_I with replies enabled | Read U16 with empty request payload. Return identity without mutation. |
| write_active | Device supports Active and accepts R_OPERATION_CTRL writes | Apply 0xe5 and reply with applied flags. |
| active_reply | Previous write applied unchanged at second 14, tick 1 under Request-reply | Decode timestamped U8 reply carrying 0xe5. |
| heartbeat | Active synchronized device with HEARTBEAT_EN and ALIVE_EN under R_OPERATION_CTRL | R_HEARTBEAT event at second 14 with status 3 takes precedence over legacy Alive. |
| forbidden_read_typed | Example register 42 disallows read, replies enabled under Error handling | Report read error at second 14, tick 1 with empty U8 payload. No action. |
| forbidden_read_timestamp_only | Same rejection, provisional compatibility input | Decode timestamp-only error for inspection. Do not infer permission to emit it. |
| signed_array | Event source 44, S16 array under Payload | Decode 1, 0, 2 at second 10872, tick 23156. |
| max_u8 | Synthetic U8 event with Length 255 | Consume exactly 257 bytes and expose 251 zeros. |

## Generated client read requests

Toolkit 0.6.2 uses Bonsai.Harp 3.6.1 `FromPayload(MessageType.Read, default)` in the timestamp write check and the WhoAmI benchmark. These reads carry a zero placeholder matching the register width. The ordinary read helpers send an empty typed payload. The candidate [request and error rules](https://github.com/harp-tech/protocol/blob/deef545/Device.md#error-handling) describe length errors for writes and do not specify empty-only reads. We accept both observed encodings for readable registers with matching types. Rejecting nonzero or incorrectly sized padding is a local interoperability policy. Neither read encoding invokes a write handler.
