# ATxmega example

This firmware runs the [test device](../../crates/harp-fixture/README.md) on the four supported ATxmega chips. The Behavior HW2.0 profile uses the board's built-in FT232 USB serial bridge.

Build from the repository root with AVR GCC, AVR libc, AVR binutils, Python 3.8 or later, and the pinned Rust toolchain:

```sh
rustup toolchain install nightly-2026-12-30 --profile minimal --component rust-src
examples/atxmega/build.sh atxmega128a1u --features behavior-hw2
```

Use a dedicated bench board with experimental loads disconnected. The [ATxmega guide](../../docs/src/getting-started/atxmega.md) lists all build targets, the output options and the USB recovery preflight.
