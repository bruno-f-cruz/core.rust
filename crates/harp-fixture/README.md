# harp-fixture

`core.rust.fixture` is a small Harp device for testing the core. It has the common registers, a scratch register at address 32 and the time code baud rate at address 33. It has no `main`. Run it with the [`virtual`](../../examples/virtual/README.md) example on a computer or the [`pico`](../../examples/pico/README.md), [`atxmega`](../../examples/atxmega/README.md) and [`esp32`](../../examples/esp32/README.md) examples on hardware. Its [source](src/lib.rs) is also a short example of a device definition. Do not use its identity (0) in a real device.
