# harp-device

This crate implements the behavior of a Harp device: registers, events, operation modes and the Harp clock. It is `no_std` and has no hardware code. Implement `Application` for your device and list its registers with `device_registers!`. Then run it with a platform such as [`harp-rp`](../../platforms/harp-rp/README.md) or [`harp-linux`](../../platforms/harp-linux/README.md). See [Building a device](../../docs/src/getting-started/installation.md), or [Custom transport](../../docs/src/getting-started/custom-transport.md) to use it without a platform.

```toml
[dependencies]
harp-device = { git = "https://github.com/bruno-f-cruz/rust-core" }
```
