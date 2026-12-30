# Pico example

This firmware runs the [test device](../../crates/harp-fixture/README.md) on a Raspberry Pi Pico over USB, with a Harp clock input on GP5. The optional `clock-output` feature generates the clock on GP8, and `time-code` sends the time code on GP9. Build it from the repository root and convert it to UF2. On Ubuntu, install `libudev-dev` and `pkg-config` first.

```sh
rustup target add thumbv6m-none-eabi
cargo build --manifest-path examples/pico/Cargo.toml --locked --release --target thumbv6m-none-eabi
cargo install elf2uf2-rs --version 2.2.0 --locked
elf2uf2-rs examples/pico/target/thumbv6m-none-eabi/release/harp-pico examples/pico/target/harp-pico.uf2
```

Hold BOOTSEL while connecting the Pico, then copy the UF2 file to the drive that appears. [Flashing the Pico](../../docs/src/getting-started/pico.md) covers this in more detail.

**Warning:** This is a development image with placeholder device and USB IDs. Use a dedicated test board that is not part of an experiment. GP8 and GP9 carry 3.3 V logic levels. This UF2 file is for the original Pico only, not the Pico 2.
