# API reference

These pages are generated from the source code. They follow the layout of the repository. The search box on them covers every crate.

## crates/

| Crate | Contents |
| --- | --- |
| [harp-device](api/harp_device/index.html) | The device: registers, events, clock and settings. Start with [`runtime`](api/harp_device/runtime/index.html) and [`device_registers!`](api/harp_device/macro.device_registers.html). |
| [harp-protocol](api/harp_protocol/index.html) | Encoding and decoding of Harp frames. |
| [harp-fixture](api/harp_fixture/index.html) | The shared test device that the examples run. |

## platforms/

| Crate | Contents |
| --- | --- |
| [harp-rp](api/harp_rp/index.html) | RP2040 and RP2350: USB, clock input, clock output and time code output. |
| [harp-atxmega](api/harp_atxmega/index.html) | ATxmega: Harp UART, clock input, and optional clock and Time Code output. |
| [harp-esp32](api/harp_esp32/index.html) | ESP32-C3: Harp UART, clock input, and optional clock and Time Code output. |
| [harp-linux](api/harp_linux/index.html) | Virtual and existing serial ports on a computer. |

See the [ATxmega platform guide](getting-started/atxmega.md) for the AVR runtime, UART and clock pin assignments.

The `harp-rp` pages are built with the `rp2040` feature. The `rp2350` feature provides the same items. Only [`hal`](api/harp_rp/index.html#reexports) differs: it is `rp235x_hal` instead of `rp2040_hal`.

## examples/

The examples are programs, so they have no API pages.

| Program | Article |
| --- | --- |
| [pico](https://github.com/bruno-f-cruz/core.rust/blob/main/examples/pico/src/main.rs) | [Run a device on a Pico](getting-started/pico.md) |
| [atxmega](https://github.com/bruno-f-cruz/core.rust/blob/main/examples/atxmega/src/main.rs) | [Run a device on ATxmega](getting-started/atxmega.md) |
| [esp32](https://github.com/bruno-f-cruz/core.rust/blob/main/examples/esp32/src/main.rs) | [Run a device on ESP32-C3](getting-started/esp32.md) |
| [virtual](https://github.com/bruno-f-cruz/core.rust/blob/main/examples/virtual/src/main.rs) | [Run a device on Linux](getting-started/linux.md) |
