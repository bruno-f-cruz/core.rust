# Run a device on a Pico

The `examples/pico` program runs the test device on a Raspberry Pi Pico, over USB. Use it to try the core on hardware, and as a starting point for your own firmware.

It is a development image. Its WhoAmI is 0 and its USB IDs are C0DE:CAFE, which are for development only. Tests on physical boards are not complete.

## Build

From the root of this repository:

```sh
rustup target add thumbv6m-none-eabi
cargo build --manifest-path examples/pico/Cargo.toml --locked --release --target thumbv6m-none-eabi
```

Convert the result to a UF2 file. On Ubuntu, first install `libudev-dev` and `pkg-config`.

```sh
cargo install elf2uf2-rs --version 2.2.0 --locked
elf2uf2-rs examples/pico/target/thumbv6m-none-eabi/release/harp-pico examples/pico/target/harp-pico.uf2
```

You can also download `harp-pico-rp2040` from a run of the Rust workflow. It contains the UF2 file and its digest in `SHA256SUMS`.

The clock input is on GP5. Two optional features add outputs. To use them, add `--features clock-output,time-code` to the build command. The downloaded image has neither.

| Feature | Output |
| --- | --- |
| `clock-output` | [Harp clock](clock.md) on GP8, generated from power-up |
| `time-code` | [Harp Time Code](time-code.md) on GP9 |

These pins use 3.3 V logic levels.

## Flash

Use a dedicated original Raspberry Pi Pico with nothing connected to its pins. Flashing overwrites the program on the board.

1. Confirm the digest of the image. For a download, run `sha256sum -c SHA256SUMS` in its folder. For your own build, record the output of `sha256sum`.
2. Hold the BOOTSEL button while you connect the board to USB. It appears as a drive.
3. Copy the UF2 file to that drive. The board restarts as a serial port.
4. Open the port in a Harp client. The client must assert DTR, as Harp.Toolkit does. This is a real port, so do not use the adapter for virtual ports.

To test the board, follow [First RP board](../verification/verify.md#first-rp-board). Verify writes device state, so run it only on an isolated test board.

## Write your own firmware

Copy the example and replace the test device with your own. Add `harp-rp` with exactly one chip feature:

```toml
[dependencies]
harp-device = { git = "https://github.com/bruno-f-cruz/rust-core" }
harp-rp = { git = "https://github.com/bruno-f-cruz/rust-core", features = ["rp2040"] }
```

[main.rs](https://github.com/bruno-f-cruz/rust-core/blob/main/examples/pico/src/main.rs) shows the complete setup. It does the following:

1. Call [`init_runtime`](../api/harp_rp/fn.init_runtime.html) before anything else.
2. Set up the chip clocks and a timer at 1 MHz: `TIMER` on the RP2040 or `TIMER0` on the RP2350.
3. Create the `Device` and a [`UsbTransport`](../api/harp_rp/struct.UsbTransport.html).
4. Poll the transport from one task. The example does this every 200 us. Do it at least every 10 ms.
5. When `poll` returns an action, pass it to [`reset`](../api/harp_rp/fn.reset.html).

The project also needs the example's `build.rs` and memory layout file. `UsbTransport` always uses the development USB IDs, so it is not ready for devices that you distribute.

## RP2350

The example also builds for the RP2350:

```sh
rustup target add thumbv8m.main-none-eabihf
cargo build --manifest-path examples/pico/Cargo.toml --locked --release --target thumbv8m.main-none-eabihf --no-default-features --features rp2350
```

`elf2uf2-rs` 2.2.0 writes RP2040 files only, so this image needs another tool to flash it. The repository does not package one, and it has not been qualified on a Pico 2. Never flash the RP2040 image to a Pico 2.

## Known limits

- The device returns to Standby on USB suspend, when the USB configuration is lost and when DTR drops.
- Settings are not stored. A restart restores the defaults.
- A packet that is already in the USB hardware can survive a close and reach the next client. Reconnection and reset still need tests on hardware.
