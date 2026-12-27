# Harp firmware design review

Reviewed December 27, 2026. Scope covers the protocol, device generation, QUAC and ATxmega. This is a design review and a host experiment. It does not establish firmware conformance.

## Evidence and scope

Use [protocol deef545](https://github.com/harp-tech/protocol/tree/deef545ebda9ee9eddcfc15d100a410a2f8a3928) from November 20 as the reproducible baseline and [QUAC 7b0c018](https://github.com/AllenNeuralDynamics/harp.device.quac/tree/7b0c0186a47d28616013b2374c9907f3e5fe6f09) as a migration fixture. The [2.0.0 milestone](https://github.com/harp-tech/protocol/milestone/1) available to this review is an August 25 snapshot. GitHub's live API and PR list were inaccessible. The two PRs below were linked there. Recheck current status, head commits and any additional PRs before freezing a release. Local proposal branches provide design evidence only.

| Source | Consequence for the implementation |
|---|---|
| [PR 178](https://github.com/harp-tech/protocol/pull/178), local feat-add-v2-registers-to-schema | The baseline already has UID, Tag, Heartbeat and Version at 16–19 in schema/core.yml. Generate them once in the common core. Check widths of 16, 8, 2 and 32 bytes respectively. Supply board identity and build metadata through a provider. Do not copy older branch layouts over main. |
| [PR 174](https://github.com/harp-tech/protocol/pull/174), local issue-172 | Accept one quoted hardware version or a unique nonempty list in the proposed schema profile. Select the actual board version at build time and reject an unsupported combination. Hardware revision and MCU target are independent. |
| [Issue 124](https://github.com/harp-tech/protocol/issues/124), [DeviceInterface draft](https://github.com/harp-tech/protocol/blob/fa94459/DeviceInterface.md) | Use its naming, descriptions, masks and semantic constraints for diagnostics. Its access syntax predates the baseline. Keep style diagnostics separate from wire errors. |
| [Issue 118](https://github.com/harp-tech/protocol/issues/118), [issue 230](https://github.com/harp-tech/protocol/issues/230) | Preserve interfaceType as metadata. Only map known types after verifying their wire layout. Handle any device/name rename through explicit schema versions. |
| [Issue 218](https://github.com/harp-tech/protocol/issues/218), [220](https://github.com/harp-tech/protocol/issues/220), [221](https://github.com/harp-tech/protocol/issues/221) | Extended framing, variable-length schema and operation rules are separate proposals. Main removed ExtendedLength in #209. Keep the ordinary codec strict. Reserve a future streaming path with explicit byte limits, chunked processing, cancellation and a commit step after checksum validation. Never allocate from a peer-supplied length. |
| [Issue 219](https://github.com/harp-tech/protocol/issues/219), [226](https://github.com/harp-tech/protocol/issues/226) | Keep read request conventions and reset capabilities in core policy with dedicated fixtures. Avoid embedding assumptions in generated device handlers. |
| [Issue 15](https://github.com/harp-tech/protocol/issues/15), [11](https://github.com/harp-tech/protocol/issues/11), [21](https://github.com/harp-tech/protocol/issues/21), [128](https://github.com/harp-tech/protocol/issues/128) | Separate capture time, request processing time and any future scheduled time. Test clock discontinuities and offset handling against SynchronizationClock.md. Treat #241 Time Code separately as optional recording alignment. Do not promise controller-scheduled actions in the first release. |

## Generating new devices

Use C# Harp.Generators to validate and normalize YAML and emit checked-in no_std Rust for downstream devices. Ordinary Cargo builds require no .NET installation. See [the implementation plan](PLAN.md). A separate one-time scaffold writes editable handler implementations. Regeneration must never overwrite user logic. Adding a required handler produces a compiler error pointing to the missing method. Keep a machine-readable manifest of schema revision, input hashes and resolved capabilities for review.

1. Resolve YAML 1.1 anchors and merges with bounded expansion, preserve quoted versions, reject duplicate keys and record source locations. QUAC uses merged channel definitions.
2. Select the input dialect explicitly. Validate against vendored schema references. Reject mixed dialects. In [registers.json](https://github.com/harp-tech/protocol/blob/deef545/schema/registers.json), defaults are read=true, write=false, event=false. Emit all three flags explicitly when migrating. Legacy access does not uniquely describe readability.
3. Check address collisions including core reservations, mask and member references, representable values, payload offsets and lengths, units, defaults, identifier collisions after Rust normalization and maximum encoded reply size including timestamp. Preserve payload member offsets in elements. Distinguish group choices from combinable bit flags.
4. Generate typed request decoding, a handler trait, an event enum containing only supported events, bounded codecs and register descriptors. Offer stored values with default readback for ordinary settings. Generate explicit callbacks for commands and live hardware. Opt into channel grouping only when signatures match and the author declares the group.
5. Generate a test case per supported and forbidden operation, plus boundary inputs. Independently hand-author golden frames and expected state transitions. A generator that produces both sides of a test can reproduce the same mistake twice.

## QUAC as the acceptance device

Compare [device.yml](https://github.com/AllenNeuralDynamics/harp.device.quac/blob/7b0c018/device.yml) with [quac_app.cpp](https://github.com/AllenNeuralDynamics/harp.device.quac/blob/7b0c018/firmware/src/quac_app.cpp). The following is a proposed migration for device 1411.

| Address | Register | Read / write / event | Rust representation |
|---|---|---|---|
| 32 | DOPortState | yes / yes / no | DigitalOutputs |
| 33–34 | DOPortSet, DOPortClear | no / yes / no | DigitalOutputs command |
| 36 | AOPortState | yes / yes / no | [f32, 4] with named members |
| 37–40 | AOChannel0–3 | yes / yes / no | channel index and voltage |
| 41 | DacReady | yes / no / no | AnalogOutputs |
| 42 | DacStart | no / yes / yes | AnalogOutputs |
| 45 | DacFinished | no / no / yes | AnalogOutputs |

Both DOPortState and DOPortSet say access: Write. Only the first has readback. Ask the device maintainer to review a migration manifest for ambiguous legacy entries. For DacStart, write read: false, write: true and event: true. For DacFinished, explicitly set read: false. Omitting it would silently enable reads.

### Handler contract

See [the compilable sketch](examples/quac_api.rs). A read returns the current value. A write returns the value actually applied. Neither receives a frame or transport. The synchronous engine validates requests, applies reply mute policy and timestamps operations. The Embassy adapter reserves required reply capacity before irreversible actions and tracks write progress. It must not replay an action on transport retry. A fast handler can return a value directly. Also offer an explicit timed result for a long action whose start precedes the handler's return.

The [device contract](https://github.com/harp-tech/protocol/blob/deef545/Device.md) distinguishes forbidden access from application conditions. QUAC's write_dac_start sends WRITE_ERROR for unready channels. The specification discourages this for configuration-dependent failures. The example proposes all-or-none start with a zero applied mask if nothing starts. Confirm that choice with existing clients before migration. Do not silently generalize it to other registers. Hardware must implement the atomic readiness check and start.

An external trigger reports DacStart at capture time. A controller start gets its write reply without a synthetic trigger event. Completion reports DacFinished independently. Capture the mask by value and preserve the clock mapping from capture, even across resynchronization. The example uses an opaque test tick. Production capture needs a synchronized instant or a retained mapping epoch. Keep operation-mode event filtering separate from reply muting. On queue overflow return the unsent observation to the caller and count losses if explicitly dropped.

### Independent acceptance tests

- Read 42, read 45 and write 45 must generate access errors unless replies are muted. No player callback runs. A dump excludes unreadable commands and events.
- Write 42 with AO0 ready and AO1 unavailable. Assert no partial start. Test both the proposed applied-mask policy and an explicit legacy comparison fixture.
- Write 36 with an active player or an invalid element. Verify no partial four-channel update. Test per-channel ownership separately. YAML alone cannot express runtime player state.
- Delay USB while capturing start and completion. Change the clock mapping before draining. Compare event payloads and instants against external measurements. Test queue saturation and independent mute settings.
- Run generated negative tests, host fuzzing and bounded proofs for decoding and dispatch. Test the actual firmware separately for interrupt latency, flash stalls and timing.

## ATxmega scope decision

Keep ATxmega on the [existing C core](https://github.com/harp-tech/core.atxmega) and shared C# generators. Native AVR work is outside this Rust plan. The [Embassy runtime](docs/platform-work.md#embassy-runtime-r) serves RP2040, RP2350 ARM and ESP32-S3. The synchronous engine remains independently testable on the host.

## Reproduce the host experiment

Run from the workspace in PowerShell with a Rust compiler and linker.

```powershell
rustc --crate-type lib examples/quac_api.rs
rustc --test examples/quac_api.rs -o quac-tests.exe
.\quac-tests.exe
```

The two tests cover the fake player's all-or-none behavior and preservation of delayed observations on queue saturation. They do not test binary framing, generated code, real clock conversion or a physical board.
