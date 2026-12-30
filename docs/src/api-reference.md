# API reference

These pages are generated from the source code. They follow the layout of the repository. The search box on them covers every crate.

## crates/

| Crate | Contents |
| --- | --- |
| [harp-device](api/harp_device/index.html) | The device: registers, events, clock and settings. Start with [`runtime`](api/harp_device/runtime/index.html) and [`device_registers!`](api/harp_device/macro.device_registers.html). |
| [harp-protocol](api/harp_protocol/index.html) | Encoding and decoding of Harp frames. |
| [harp-fixture](api/harp_fixture/index.html) | The test device that both examples run. |

## platforms/

| Crate | Contents |
| --- | --- |
| [harp-rp](api/harp_rp/index.html) | RP2040 and RP2350: USB, clock input, clock output and time code output. |
| [harp-linux](api/harp_linux/index.html) | Virtual and existing serial ports on a computer. |

The `harp-rp` pages are built with the `rp2040` feature. The `rp2350` feature provides the same items. Only [`hal`](api/harp_rp/index.html#reexports) differs: it is `rp235x_hal` instead of `rp2040_hal`.

## examples/

The examples are programs, so they have no API pages.

| Program | Article |
| --- | --- |
| [pico](https://github.com/bruno-f-cruz/core.rust/blob/main/examples/pico/src/main.rs) | [Run a device on a Pico](getting-started/pico.md) |
| [virtual](https://github.com/bruno-f-cruz/core.rust/blob/main/examples/virtual/src/main.rs) | [Run a device on Linux](getting-started/linux.md) |
