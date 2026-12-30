# harp-rp

This library runs a `harp-device` application on the RP2040 or RP2350. It provides the USB connection, the Harp clock input, and optional [clock](../../docs/src/getting-started/clock.md) and [time code](../../docs/src/getting-started/time-code.md) outputs. There is no default chip, so select exactly one with the `rp2040` or `rp2350` feature. Your program supplies `main` and chooses the pins. The [Pico example](../../examples/pico/src/main.rs) shows the complete setup.

```toml
[dependencies]
harp-rp = { git = "https://github.com/bruno-f-cruz/rust-core", features = ["rp2040"] }
```

The clock and time code outputs carry 3.3 V logic levels, not RS-232. Add the driver or isolator your connector needs.
