# harp-esp32

The ESP32-C3 platform runs the shared Harp device on UART0 at 1 Mbit/s. It polls the 100 kbit/s clock input on UART1, extends the system timer across hardware wrap and can drive optional clock and Time Code outputs.

See the [ESP32-C3 guide](../../docs/src/getting-started/esp32.md) for wiring, flashing and emulation. The [fixture firmware](../../examples/esp32/README.md) is a complete example.
