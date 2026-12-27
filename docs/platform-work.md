# Platform work plan

The protocol baseline is deef545. Use the same minimal test device on each board. Record toolchains, board revisions and test equipment. Confirm protocol proposal status before release.

## Shared foundations

Build the bounded no_std codec, handwritten register contract from I and synchronous device engine on the host first. Use caller-owned buffers, explicit little-endian encoding and no allocation from peer-supplied lengths. Validate independently authored golden frames, forbidden operations, reply muting, reset and clock behavior. Keep capture time separate from processing time. Fuzz decoding and dispatch and run bounded proofs where practical. Host success does not establish firmware conformance.

## RP runtime (R)

Use RTIC for scheduling and interrupt ownership, the RP HAL for peripherals, and usb-device with CDC ACM for transport. The portable engine also runs in the host simulator. Generated register handlers stay synchronous and independent of the scheduler.

- Keep interrupt work bounded. Snapshot the clock and payload at acquisition. The transport preserves timestamps and retains bytes across short writes. Clear software queues on disconnect and account for overflow.
- Preserve command replies before dumps and events. Reset only after reply acknowledgement or deliberate muting. HAL watchdog reset restarts the peripheral state as well as the CPU.
- Check locked dependency graphs for both RP architectures. SPI, DMA, and GPIO resources belong to the board, so the application can choose suitable priorities and capture methods.

## Platform stages

1. **RP2040.** Cross-build a minimal board application, then add USB CDC transport, identity and synchronized clock providers. Use an in-memory application register and built-in heartbeat events. Flash the test board and run [Toolkit Verify](verify.md#first-rp-board) as soon as the USB path works. Measure memory, stack, throughput, interrupt latency and flash stalls. This is the first hardware integration.
2. **RP2350 ARM.** Cross-build the same core and test device for the selected ARM target and board revision. Implement its transport, clock, interrupt and flash integration. Repeat the hardware measurements and full acceptance suite on that board. Record target-specific limits and check shared core assumptions.
3. **ESP32-S3.** Cross-build for the selected esp-hal toolchain and board with Embassy, then implement transport, clock and critical-section providers. Exercise the shared core under the actual interrupt and task arrangement, including concurrent event capture and delayed transport. Measure memory, stack, latency and throughput with the deployed configuration. Do not infer its behavior from the RP boards.

## RP scheduling qualification

The Pico fixture runs RTIC on RP2040 and RP2350 ARM. UART1 captures sync in its IRQ and a low-priority timer interrupt services USB. Periodic USB polling limits work even if the host leaves a packet unread. Hobgoblin binds GPIO Bank 0 for both-edge input capture and runs an independent alarm for output service and ADC acquisition. ADC conversions are sequential and the software pulse scheduler still runs from a periodic alarm. GPIO edges can coalesce under interrupt load. The active timing measurements below are required before using the port in an experiment.

Begin on a single RP core. Capture UART synchronization, GPIO edges and ADC acquisition timestamps at the peripheral or interrupt. Schedule pulse transitions with timer alarms or PWM. Keep clock mutation and timestamp reads coherent across interrupts and preserve captured timestamps when USB stalls.

- Record the effective NVIC priorities, including interrupts owned by peripheral drivers. Check the RP2040 source masks and RP2350 priority ceilings for every resource shared with timing work.
- Bound interrupt handlers and interrupt-masked sections. Exercise a stalled USB host, simultaneous acquisition and clock sync, and a deliberately busy background task. Record maximum IRQ latency and masked time alongside pulse jitter, queue drops and timestamp error.
- Check ordinary hardware timer rollover, Harp wire rollover, delayed sync and controller clock writes separately. Validate atomic snapshots and characterize time discontinuities as separate properties.
- Compare schedulers with the same interrupt-driven acquisition workload, clock source, and transport load. Run Toolkit Verify for protocol behavior in addition to the timing measurements.

## Hardware handoffs and acceptance

Request each board and its documented revision, flashing and debug access, transport connection, clock source, power and a controllable test fixture when its cross-build and host contract tests pass.

Begin HIL only after flashing, recovery, serial or USB loopback and clock observation work on the actual board. Follow [Toolkit Verify qualification](verify.md) for device conformance and alignment. Supplement with independent physical timing measurements and targeted gaps such as dump coverage at 16–19. Delay transport while capturing events, change clock mapping before draining, and verify payloads and capture instants. Saturate queues and account for returned or explicitly dropped observations. Test timing under representative interrupt and flash load.

A platform passes only when the actual firmware passes its applicable suite and measured resource and timing results meet limits agreed for that board. Record firmware commit, fixture versions, measurements, failures and untested features. Repeat after relevant firmware or hardware changes.

