# Run a device on ESP32-C3

The ESP32-C3 example runs `core.rust.fixture` with the shared Harp registers, a volatile U16 scratch register at address 32, and a U32 Time Code baud rate at address 33. It uses stable Rust and ESP HAL with no operating system. For a custom device, construct it using [`now_us`](../api/harp_esp32/fn.now_us.html) and pass it to [`run`](../api/harp_esp32/fn.run.html) with a short application service callback.

## Build

From the repository root, install the RISC-V target. Build inside the example so Cargo picks up its linker configuration.

```sh
rustup target add riscv32imc-unknown-none-elf --toolchain stable
cd examples/esp32
cargo +stable build --locked --release --target riscv32imc-unknown-none-elf
```

The ELF is at `examples/esp32/target/riscv32imc-unknown-none-elf/release/harp-esp32-fixture` relative to the repository root. To enable optional outputs, add `--features clock-output,time-code`. Pass `--target-dir target/outputs` to keep those outputs in a separate build directory.

## Pin assignments

Use a development board whose wiring matches the example. The pins use 3.3 V logic. Connect a common ground and use a Harp-compatible interface for the clock bus.

| Signal | GPIO | Details |
| --- | --- | --- |
| Harp controller TX / RX | 21 / 20 | UART0, 1 Mbit/s, 8N1, MCU pin directions |
| Synchronization input | 4 | UART1 RX, 100 kbit/s, 8N1 |
| Optional synchronization output | 5 | UART1 TX when generating, GPIO when repeating |
| Optional Time Code output | 6 | Foreground-paced GPIO, 100–10,000 baud |

Select the port connected to UART0, through the development board's USB-to-UART bridge or an external 3.3 V adapter. The application's Harp stream uses UART0 rather than the native USB Serial/JTAG peripheral. Native USB uses separate pins and must not be substituted as the Harp port. The example uses no UART flow-control pins. Send each request after reading the previous reply, and allow for periodic and dump frames.

The foreground loop polls the synchronization FIFO and timestamps the received code using the system timer. Keep application callbacks brief to limit capture delay. When enabled, the clock output starts Off and uses register 14 to select generation or repetition. The loop starts the UART frame in Generate mode, and a GPIO interrupt mirrors the clock input in Repeat mode. Time Code starts at 1 kbaud and can be changed through register 33. Write zero to disable it. Physical capture accuracy, output timing and repeater jitter still require measurement.

## Flash over serial

From the repository root, use the exact UART0 serial port for your isolated bench board. Flashing can overwrite its current firmware. The commands use espflash 4.7.0. Match its flash settings to your board. This example assumes `COM3`. [ESP32-C3 download mode](https://docs.espressif.com/projects/esptool/en/latest/esp32c3/advanced-topics/boot-mode-selection.html)

```sh
cargo install espflash --version 4.7.0 --locked
espflash flash --chip esp32c3 --port COM3 examples/esp32/target/riscv32imc-unknown-none-elf/release/harp-esp32-fixture
```

If automatic download entry is unavailable, hold BOOT and briefly press EN on a board with those controls. A Harp firmware update request drains its UART acknowledgement before setting the ROM download request and resetting the MCU. Use espflash to transfer the new firmware. ROM download entry from Harp has not been verified on hardware. The normal Harp reboot also drains its reply before resetting.

## Verify in QEMU

Install Espressif's QEMU build with the `esp32c3` machine and espflash. From the repository root, the following commands use a 4 MiB emulated flash image on Linux. Substitute the reported PTY path when running the client.

```sh
espflash save-image --chip esp32c3 --merge --flash-size 4mb examples/esp32/target/riscv32imc-unknown-none-elf/release/harp-esp32-fixture esp32c3-fixture.bin
qemu-system-riscv32 -machine esp32c3 -nographic -monitor none -serial pty -drive file=esp32c3-fixture.bin,if=mtd,format=raw
```

Linux PTYs lack modem controls. Use the documented [PTY adapter](linux.md#clients-that-need-an-adapter) when testing the emulated port with Harp Toolkit. Use the actual serial port directly for physical testing.

In Espressif QEMU, the default image passed 512 scratch register transactions, produced one-second heartbeats, accepted contiguous and spaced clock frames, and acknowledged a Harp reboot before restarting. Toolkit 0.6.2 recorded 48 passes, one expected rejection of unallocated WhoAmI 0 and four skips. The output-enabled build remained responsive and generated clock frames on UART1. GPIO Time Code and repetition timing still require physical validation. QEMU does not model the RTC force-download control used by the firmware update request.
