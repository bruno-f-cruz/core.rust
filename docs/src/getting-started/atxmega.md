# Harp ATxmega platform

`harp-atxmega` runs an `Application` using the shared Rust device runtime. The fixture has the same unallocated identity (0), volatile U16 scratch register at address 32 and U32 Time Code baud register at address 33 as the Pico fixture. Its shared test name is `core.rust.fixture`.

The platform starts on a 32 MHz external oscillator connected to XTAL1. It uses the upstream Harp serial and clock-input pin assignments. The AVR startup files and a small peripheral shim use AVR GCC and AVR libc. The protocol, application, timestamp alignment, clock frame format and settings are shared Rust code. [Upstream ATxmega core](https://github.com/harp-tech/core.atxmega)

## Build

Install AVR GCC, AVR libc and AVR binutils (Debian/Ubuntu packages `gcc-avr`, `avr-libc` and `binutils-avr`). Rust uses the pinned `nightly-2026-12-30` toolchain with the `avr-none` target and builds `core` for the selected CPU. Builds for the 128 KiB variants also require Python 3.8 or later for the compiler check.

```sh
rustup toolchain install nightly-2026-12-30 --profile minimal --component rust-src
examples/atxmega/build.sh atxmega32a4u
examples/atxmega/build.sh atxmega64a4u
examples/atxmega/build.sh atxmega128a4u
examples/atxmega/build.sh atxmega128a1u
```

The script prints section sizes and places `harp-atxmega-fixture.hex` beside the ELF under `examples/atxmega/target/<mcu>/avr-none/release/`. The HEX contains application flash sections only. Save the image hash and board profile together.

On ATxmega128A4U and ATxmega128A1U, the CPU pushes a three-byte return address. LLVM 23 misreads incoming stack arguments on those devices. The fixture uses ThinLTO to avoid the full-LTO argument promotion that exposed the bug, and the build checks optimized Rust function signatures against AVR's 18-byte argument register budget. Keep this check when changing the fixture or toolchain. Applications using the platform crate directly need a compiler with the upstream fix or an equivalent check of their complete application. [LLVM AVR stack argument defect](https://github.com/llvm/llvm-project/issues/240184)

## Pin assignments

The host port uses 1 Mbit/s, 8N1, and active-low RTS/CTS. TX and RX are the MCU's directions. A direct adapter must be compatible with the MCU logic levels and share ground. For three-wire bench wiring without RTS/CTS, leave the MCU CTS input open so the internal pulldown asserts it, and pace requests.

| MCU | Host UART TX / RX | RTS / CTS | Sync input | Optional synchronization output | Optional Time Code |
| --- | --- | --- | --- | --- | --- |
| ATxmega32A4U | USARTE0 PE3 / PE2 | PE1 / PE0 | USARTC0 PC2 | USARTD0 PD3 | USARTC1 PC7 |
| ATxmega64A4U | USARTE0 PE3 / PE2 | PE1 / PE0 | USARTD1 PD6 | USARTD0 PD3 | USARTC1 PC7 |
| ATxmega128A4U | USARTE0 PE3 / PE2 | PE1 / PE0 | USARTC0 PC2 | USARTD0 PD3 | USARTC1 PC7 |
| ATxmega128A1U | USARTF0 PF3 / PF2 | PK0 / PJ6 | USARTC1 PC6 | USARTD0 PD3 | USARTD1 PD7 |

The sync input consumes 100 kbaud 8N1 frames, including the upstream clock's spaced-byte format. TCC1 supplies a monotonic microsecond counter for interrupt-time captures and optional output deadlines.

On a development board with the listed output pins free, pass `--features clock-output,time-code` to enable both outputs. Use a separate `CARGO_TARGET_DIR` to keep the default image. With `clock-output`, register 14 selects synchronization generation or repetition and the output starts in Off. Generation starts a six-byte UART frame from a timer compare. Repetition mirrors the input edges through a port interrupt. `time-code` starts at 1 kbaud and uses register 33 to accept 100–10,000 baud or zero to disable it. It sends the little-endian whole second as four 8N1 bytes. Configuration changes replace pending output. A UART frame already on the wire completes at its original baud. Output timing and repeat jitter require bench measurement.

## Upload with Harp Toolkit

Harp Toolkit uploads application firmware over the serial port using the existing [Harp ATxmega bootloader](https://github.com/harp-tech/atxmega.bootloader). A responsive device needs no manual reset.

**Uploading the fixture overwrites the current application firmware. Reflash the original application HEX to restore it.**

Use an image for your board and pinout. This example uses an ATxmega128A1U, hardware 1.0, assembly 0 and port `COM3`. Substitute your port and hardware details.

```sh
dotnet tool restore
dotnet tool run harp.toolkit -- list
cp examples/atxmega/target/atxmega128a1u/avr-none/release/harp-atxmega-fixture.hex Fixture-fw0.1-harp2.0-hw1.0-ass0.hex
dotnet tool run harp.toolkit -- update --port COM3 --force Fixture-fw0.1-harp2.0-hw1.0-ass0.hex
```

`--force` bypasses the compatibility check even when the device responds. Toolkit requires a name such as `Fixture-fw0.1-harp2.0-hw1.0-ass0.hex`, with letters, digits or underscores in the device prefix. [Harp Toolkit firmware updates](https://harp-tech.org/toolkit/articles/update.html)

## Bench verification

After loading the fixture onto a dedicated test board and confirming its serial port, run the pinned Toolkit directly against that port. Substitute the detected serial port for `COM3`.

```sh
dotnet tool restore
dotnet tool run harp.toolkit -- verify --port COM3 --prerelease --report atxmega.html
```

Confirm the identity, scratch register round trip, heartbeat, external clock alignment, and reboot. On a generic build with optional outputs, measure generation lead time, repeat edge delay and Time Code start time with an analyzer. Record MCU and board assembly, firmware hash, toolkit report and analyzer traces. See the [qualification procedure](../verification/verify.md) for interpretation of candidate-profile results.

### ATxmega128A1U bench results

- Toolkit 0.6.2 `update --force` installed the fixture through the resident bootloader over USB serial.
- The fixture passed 512 scratch register transactions over USB. Hardware timestamps advanced at the correct rate after the AVR calling-convention fix.
- Toolkit 0.6.2 prerelease verification recorded 48 passes, one expected rejection of the fixture's unallocated WhoAmI value (0), and four skips in metadata and clock coverage.

CI builds the base and output-enabled fixtures for all four supported MCUs. External synchronization and optional output timing still require physical measurements.

### USB troubleshooting

To check heartbeat output, write U8 `0x05` to register 10 (`R_OPERATION_CTRL`). This selects Active mode with heartbeat enabled. If the device is muted, write U8 `0x04` to select unmuted Standby with heartbeat enabled. A device that was muted may suppress this write's acknowledgement. Retry a register read to confirm replies are enabled.
