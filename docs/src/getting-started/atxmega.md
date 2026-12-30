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
CARGO_TARGET_DIR=target/behavior-hw2 examples/atxmega/build.sh atxmega128a1u --features behavior-hw2
```

The script prints section sizes and places `harp-atxmega-fixture.hex` beside the ELF under `examples/atxmega/target/<mcu>/avr-none/release/`. The explicit `CARGO_TARGET_DIR` in the Behavior build gives that board profile its own output directory under `examples/atxmega/`. The HEX contains application flash sections only. Save the image hash and board profile together.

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

## Behavior HW2.0 USB fixture

Use the `behavior-hw2` build on an isolated Behavior HW2.0 test board. Disconnect experimental equipment, valves, optical loads and digital outputs before a firmware test. The board's FT232 bridge provides the USB serial port and routes it to USARTF0. Connect through its USB port at 1 Mbit/s. Derive identity from the fixture registers and use the OS serial port or the adapter's hardware serial number to identify the connection. The bridge remains enumerated through MCU resets and supplies no DTR indication to the firmware. When the bridge holds CTS inactive for three seconds, the firmware discards the session buffers and returns to Standby.

The Behavior profile drives the four digital outputs, three valve outputs, three poke LEDs and RGB data to their inactive levels. It disables the DAC and holds the two current-output gates inactive. It exposes the shared test registers. The Behavior application's protocol and I/O functions are outside this fixture. Use the generic optional-output builds only with their documented development-board wiring. [Behavior HW2.0 firmware and schematic](https://github.com/harp-tech/device.behavior)

### Verify USB recovery before loading the fixture

1. Confirm the board is HW2.0 and record its assembly number. Save the matching stock application HEX locally. For confirmed assembly 0, use the official Behavior v3.4 image. [Behavior HW2.0 assembly 0 recovery image](https://github.com/harp-tech/device.behavior/releases/download/v3.4.0/Behavior-fw3.4-harp1.15-hw2.0-ass0.hex)
2. With the stock firmware still installed, close other serial clients and start the read-only probe below. Power cycle the test board while the probe is waiting to observe the loader startup window. The stock loader listens for about three seconds before starting the application, on the same FT232 port at 1 Mbit/s. If USB re-enumeration changes the port name, retry with the confirmed name. The desired response on an ATxmega128A1U reports a 512-byte page. The probe queries the page size and exits. It never issues a flash or EEPROM write. [Resident Harp bootloader](https://github.com/harp-tech/atxmega.bootloader)
3. After the loader times out, confirm the stock application answers on the same serial port. Only proceed once the probe succeeds and the original HEX is available. If the installed bootloader is absent, damaged, or unreachable over USB, programming through PDI is a separate recovery path.

```sh
python -m pip install pyserial
python examples/atxmega/probe-loader.py COM3
```

Toolkit derives compatibility metadata from the HEX filename and the running device's registers. An update or Toolkit's reset tests can clear a custom device name. Record the name before updating or running Verify if you need to restore it. Rename a copy of the dedicated Behavior fixture using the documented convention for the confirmed assembly, for example `Behavior-fw0.1-harp2.0-hw2.0-ass0.hex` for assembly 0. The generic MCU images lack the Behavior pin profile.

Toolkit 0.6.2's `update --force` bypasses the compatibility check even when the running application answers. Confirm the exact board, assembly and image before using it. Toolkit can request bootloader entry from a responsive application over USB without a manual reset. When the application is silent, start the recovery during the loader startup window or while the loader is in persistent programming mode. [Harp Toolkit firmware updates](https://harp-tech.org/toolkit/articles/update.html)

Reboot and firmware-update commands wait for the reply to leave the AVR USART. Firmware update writes the resident loader's programming marker to the final EEPROM byte and resets the MCU. Ordinary reboot leaves EEPROM untouched and waits for the stock loader's application timeout. The MCU requires an installed Harp loader and its boot reset fuse.

## Bench verification

After loading the fixture onto a dedicated test board and confirming its serial port, run the pinned Toolkit directly against that port. Substitute the detected serial port for `COM3`.

```sh
dotnet tool restore
dotnet tool run harp.toolkit -- verify --port COM3 --prerelease --report atxmega.html
```

Confirm the identity, scratch register round trip, heartbeat, external clock alignment, and reboot. On a generic build with optional outputs, measure generation lead time, repeat edge delay and Time Code start time with an analyzer. Test firmware-update entry after verifying the recovery image and access to the resident loader. Record MCU and board assembly, firmware hash, toolkit report and analyzer traces. See the [qualification procedure](../verification/verify.md) for interpretation of candidate-profile results.

### Behavior HW2.0 assembly 0 results

- The stock bootloader answered the USB page-size query with 512 bytes. Toolkit 0.6.2 `update --force` installed the fixture over the same USB serial port. Restoring the stock application has yet to be tested.
- The fixture passed 512 scratch register transactions over USB. Hardware timestamps advanced at the correct rate after the AVR calling-convention fix.
- Toolkit 0.6.2 prerelease verification recorded 48 passes, one expected rejection of the fixture's unallocated WhoAmI value (0), and four skips in metadata and clock coverage.

CI builds the generic and output-enabled firmware for all four MCUs and the dedicated Behavior HW2.0 image. External synchronization and optional output timing still require physical measurements.

### USB troubleshooting

To check heartbeat output, write U8 `0x05` to register 10 (`R_OPERATION_CTRL`). This selects Active mode with heartbeat enabled. If the device is muted, write U8 `0x04` to select unmuted Standby with heartbeat enabled. A device that was muted may suppress this write's acknowledgement. Retry a register read to confirm replies are enabled.
