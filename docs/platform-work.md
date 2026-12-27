# Platform work plan

The protocol baseline is deef545. Use the same minimal test device on each board. Record toolchains, board revisions and test equipment. Confirm protocol proposal status before release.

## Shared foundations

Build the bounded no_std codec, handwritten register contract from I and synchronous device engine on the host first. Use caller-owned buffers, explicit little-endian encoding and no allocation from peer-supplied lengths. Validate independently authored golden frames, forbidden operations, reply muting, reset and clock behavior. Keep capture time separate from processing time. Fuzz decoding and dispatch and run bounded proofs where practical. Host success does not establish firmware conformance.

## Embassy runtime (R)

Implement one firmware runtime in harp-embassy. Host simulation calls the same synchronous engine directly. Do not build a second polling runtime. Generated handlers stay synchronous, bounded and free of executor types. Long actions acknowledge the applied value at start and signal completion separately.

- Give one task ownership of mutable device state. Use embassy-sync for bounded queues, embassy-time for deadlines and embassy-usb for CDC where supported. Boards supply the executor, hardware clock, critical sections and peripherals. Use the board capture source for Harp timestamps.
- Reserve reply capacity before invoking an action that needs a reply. Keep pending bytes and offsets across partial writes. Never repeat hardware effects on retry. Define disconnect behavior so stale frames cannot leak into a new connection. Check cancellation safety before racing I/O futures.
- Capture timestamp and payload together. Interrupt handlers enqueue without waiting. Account for overflow explicitly. Test stalled output, event bursts, heartbeat under load, mute transitions and reconnection with deterministic fakes. Verify handler invocation counts, queue limits and capture times. Measure actual deadlines on hardware.
- Keep I and R independent. Use a tiny fake handler in R and integrate the I fixture in K. CI checks that neither portable crate pulls in Embassy.

## Platform stages

1. **RP2040.** Cross-build a minimal board application, then add USB CDC transport, identity and synchronized clock providers. Use an in-memory application register and built-in heartbeat events. Flash the test board and run [Toolkit Verify](verify.md#first-rp-board) as soon as the USB path works. Measure memory, stack, throughput, interrupt latency and flash stalls. This is the first hardware integration.
2. **RP2350 ARM.** Cross-build the same core and test device for the selected ARM target and board revision. Implement its transport, clock, interrupt and flash integration. Repeat the hardware measurements and full acceptance suite on that board. Record target-specific limits and check shared core assumptions.
3. **ESP32-S3.** Cross-build for the selected esp-hal toolchain and board with Embassy, then implement transport, clock and critical-section providers. Exercise the shared core under the actual interrupt and task arrangement, including concurrent event capture and delayed transport. Measure memory, stack, latency and throughput with the deployed configuration. Do not infer its behavior from the RP boards.

## RP scheduling qualification

The Pico fixture runs RTIC 2.2 on RP2040 and RP2350 ARM. UART1 receives synchronization at the highest configured priority. The USB IRQ and Embassy timer alarm use the next level. The RTIC software task at the lowest configured level owns the Harp device and USB futures. The portable protocol and device code run unchanged in host tests. Hobgoblin runs its I/O service at priority 2 and USB work at priority 1. The shared device lock covers command handling and event admission. ADC conversions and output writes run outside it. The current port samples GPIO levels and services software pulses on a soft deadline. IRQ entry latency and elapsed sample periods remain hardware measurements.

Begin on a single RP core. Capture UART synchronization, GPIO edges and ADC acquisition timestamps at the peripheral or interrupt. Schedule pulse transitions with timer alarms or PWM. Keep clock mutation and timestamp reads coherent across interrupts and preserve captured timestamps when USB stalls.

- Record the effective NVIC priorities, including interrupts owned by peripheral drivers. Check the RP2040 source masks and RP2350 priority ceilings for every resource shared with timing work.
- Bound interrupt handlers and interrupt-masked sections. Exercise a stalled USB host, simultaneous acquisition and clock sync, and a deliberately busy background task. Record maximum IRQ latency and masked time alongside pulse jitter, queue drops and timestamp error.
- Check ordinary hardware timer rollover, Harp wire rollover, delayed sync and controller clock writes separately. Validate atomic snapshots and characterize time discontinuities as separate properties.
- Compare schedulers with the same interrupt-driven acquisition workload, clock source, and transport load. Run Toolkit Verify for protocol behavior in addition to the timing measurements.

## Hardware handoffs and acceptance

Request each board and its documented revision, flashing and debug access, transport connection, clock source, power and a controllable test fixture when its cross-build and host contract tests pass.

Begin HIL only after flashing, recovery, serial or USB loopback and clock observation work on the actual board. Follow [Toolkit Verify qualification](verify.md) for device conformance and alignment. Supplement with independent physical timing measurements and targeted gaps such as dump coverage at 16–19. Delay transport while capturing events, change clock mapping before draining, and verify payloads and capture instants. Saturate queues and account for returned or explicitly dropped observations. Test timing under representative interrupt and flash load.

A platform passes only when the actual firmware passes its applicable suite and measured resource and timing results meet limits agreed for that board. Record firmware commit, fixture versions, measurements, failures and untested features. Repeat after relevant firmware or hardware changes.

