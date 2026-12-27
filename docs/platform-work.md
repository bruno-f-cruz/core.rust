# Platform work plan

The protocol baseline is deef545 and the QUAC acceptance fixture is 7b0c018. Record toolchains, board revisions and test equipment. Confirm protocol proposal status before release.

## Shared foundations

Build the bounded no_std codec, handwritten register contract from I and synchronous device engine on the host first. Use caller-owned buffers, explicit little-endian encoding and no allocation from peer-supplied lengths. Validate independently authored golden frames, forbidden operations, reply muting, reset and clock behavior. Keep capture time separate from processing time. Fuzz decoding and dispatch and run bounded proofs where practical. Host success does not establish firmware conformance.

## Embassy runtime (R)

Implement one firmware runtime in harp-embassy. Host simulation calls the same synchronous engine directly. Do not build a second polling runtime. Generated handlers stay synchronous, bounded and free of executor types. Long actions acknowledge the applied value at start and signal completion separately.

- Give one task ownership of mutable device state. Use embassy-sync for bounded queues, embassy-time for deadlines and embassy-usb for CDC where supported. Boards supply the executor, hardware clock, critical sections and peripherals. Use the board capture source for Harp timestamps.
- Reserve reply capacity before invoking an action that needs a reply. Keep pending bytes and offsets across partial writes. Never repeat hardware effects on retry. Define disconnect behavior so stale frames cannot leak into a new connection. Check cancellation safety before racing I/O futures.
- Capture timestamp and payload together. Interrupt handlers enqueue without waiting. Account for overflow explicitly. Test stalled output, event bursts, heartbeat under load, mute transitions and reconnection with deterministic fakes. Verify handler invocation counts, queue limits and capture times. Measure actual deadlines on hardware.
- Keep I and R independent. Use a tiny fake handler in R and integrate the I fixture in K. CI checks that neither portable crate pulls in Embassy.

## Platform stages

1. **RP2040.** Cross-build a minimal board application, then add USB CDC transport, identity and synchronized clock providers. Integrate QUAC handlers with atomic readiness and start, all-or-none multi-channel writes and bounded event queues. Measure memory, stack, throughput, interrupt latency and flash stalls. This is the first hardware integration.
2. **RP2350 ARM.** Cross-build the same core and QUAC contract for the selected ARM target and board revision. Implement its transport, clock, interrupt and flash integration. Repeat the hardware measurements and full acceptance suite on that board. Record target-specific limits and check shared core assumptions.
3. **ESP32-S3.** Cross-build for the selected esp-hal toolchain and board with Embassy, then implement transport, clock and critical-section providers. Exercise the shared core under the actual interrupt and task arrangement, including concurrent event capture and delayed transport. Measure memory, stack, latency and throughput with the deployed configuration. Do not infer its behavior from the RP boards.

## Hardware handoffs and acceptance

Request each board and its documented revision, flashing and debug access, transport connection, clock source, power and a controllable test fixture when its cross-build and host contract tests pass.

Begin HIL only after flashing, recovery, serial or USB loopback and clock observation work on the actual board. Follow [Toolkit Verify qualification](verify.md) for device conformance and alignment. Supplement with independent physical timing measurements and targeted gaps such as QUAC readiness and atomic updates on the appropriate fixture. Delay transport while capturing start and completion, change clock mapping before draining, and verify payloads and capture instants. Saturate queues and account for returned or explicitly dropped observations. Test timing under representative interrupt and flash load.

A platform passes only when the actual firmware passes its applicable suite and measured resource and timing results meet limits agreed for that board. Record firmware commit, fixture versions, measurements, failures and untested features. Repeat after relevant firmware or hardware changes. Resolve the proposed QUAC applied-mask policy with existing clients before migration.

