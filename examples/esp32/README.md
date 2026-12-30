# ESP32-C3 example

This firmware runs the [shared test device](../../crates/harp-fixture/README.md) on UART0. Build with stable Rust from the repository root:

```sh
rustup target add riscv32imc-unknown-none-elf --toolchain stable
cd examples/esp32
cargo +stable build --locked --release --target riscv32imc-unknown-none-elf
```

The [ESP32-C3 guide](../../docs/src/getting-started/esp32.md) covers the hardware wiring, optional outputs, espflash and QEMU.
