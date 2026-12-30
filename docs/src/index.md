# core.rust

This repository contains Rust libraries for building [Harp](https://harp-tech.org) devices. You describe the registers of your device and write its behavior. The libraries handle the Harp protocol: the common registers, replies, events, heartbeats and timestamps.

The core needs no operating system and no memory allocator, and contains no unsafe code. The same device code runs on RP2040, RP2350, supported ATxmega chips and ESP32-C3, and on a computer as a virtual device.

| Folder | Contents |
| --- | --- |
| `crates/` | The portable core. |
| `platforms/` | One library per kind of target, with its drivers. `harp-rp` covers the RP2040 and RP2350. `harp-atxmega` covers the four Harp ATxmega receiver chips. `harp-esp32` covers the ESP32-C3. `harp-linux` runs a device on a computer. |
| `examples/` | Complete programs that use a platform. `pico`, `atxmega` and `esp32` run on hardware and `virtual` on a computer. |
| `verification/` | Proofs of the core. |

A real device is a program in its own repository. It depends on the core and on one platform.

- New here? [Build a first device](getting-started/installation.md). You need only a Linux computer.
- Looking for a type or function? See the [API reference](api-reference.md).
- Testing a device? See [Harp.Toolkit Verify](verification/verify.md).

The project is in development. The crates are not on crates.io and the API can change. Tests on physical hardware are not complete.
