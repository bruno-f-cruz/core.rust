# harp-atxmega

The ATxmega platform runs a Harp device over the upstream 1 Mbit/s UART on ATxmega32A4U, ATxmega64A4U, ATxmega128A4U and ATxmega128A1U. It supports Harp synchronization input and optional clock and Time Code outputs on development boards.

The [ATxmega guide](../../docs/src/getting-started/atxmega.md) covers the toolchain, pin assignments and upload through the resident Harp bootloader. See the [fixture firmware](../../examples/atxmega/README.md) for a complete example.

## Source layout

The example calls [`run`](src/runtime.rs), which owns the peripherals and services the device in one foreground loop. [`uart.rs`](src/uart.rs) handles the host link and reply ordering. [`sync.rs`](src/sync.rs) applies timestamped clock input before the loop reads the [monotonic timer](src/timer.rs).

The optional [clock output](src/clock_output.rs) and [Time Code output](src/time_code.rs) each track their pending transmission and arm a timer compare channel. [`io.c`](src/io.c) handles the AVR registers, interrupt handlers and reset sequence.
