# Build a first device

This article builds a device with one register and runs it on a Linux computer. The same code later runs on a microcontroller.

## Add the crates

Install [stable Rust](https://rustup.rs) and create a program with `cargo new pump`. The crates are not on crates.io, so add them from Git:

```toml
[dependencies]
harp-device = { git = "https://github.com/bruno-f-cruz/core.rust" }
harp-linux = { git = "https://github.com/bruno-f-cruz/core.rust" }
```

`Cargo.lock` records the commit you get. Commit that file, since the API can still change.

## Define the device

Put this in `src/main.rs`:

[!code-rust[](../../snippets/src/bin/first-device.rs#device)]

- `Handlers` binds a read and a write function to a register. The value type sets the wire type. Use `None` for an operation that the register does not support.
- [`device_registers!`](../api/harp_device/macro.device_registers.html) adds the common registers, which use addresses 0 to 19. Yours start at 32.
- The device starts from `Default`, also after a reset request. It has no permanent storage, so it rejects requests to save its settings.

`NAME` can have at most 25 bytes and each address can appear only once. Otherwise the device panics when it starts.

## Run it

Add a `main` function:

[!code-rust[](../../snippets/src/bin/first-device.rs#main)]

`cargo run` now creates a serial port at `/tmp/pump`. Any program that can write to a serial port can test it. This one reads WhoAmI, using Python and [pyserial](https://pypi.org/project/pyserial/):

```python
import serial

with serial.Serial("/tmp/pump", timeout=1) as port:
    port.write(bytes([1, 4, 0, 255, 2, 6]))
    print(port.read(14).hex(" "))
```

The reply starts with `01 0c 00 ff 12`. Press Ctrl+C to stop the device.

## Next steps

- [Add registers and events](registers.md).
- [Learn more about virtual devices](linux.md), including which clients need an adapter.
- [Move to a Pico](pico.md), [build for ATxmega](atxmega.md), or [build for ESP32-C3](esp32.md).
