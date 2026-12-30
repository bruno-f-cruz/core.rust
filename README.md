# core.rust

This repository contains Rust libraries for building [Harp](https://harp-tech.org) devices. A device combines the portable core with the platform for its chip or computer. To build one, start with [Building a device](docs/src/getting-started/installation.md) or copy one of the examples.

## Layout

| Folder | Contents |
|---|---|
| `crates/` | The portable core. [`harp-protocol`](crates/harp-protocol/README.md) encodes and decodes messages. [`harp-device`](crates/harp-device/README.md) implements device behavior. [`harp-fixture`](crates/harp-fixture/README.md) is a small test device. |
| `platforms/` | One library per target family. [`harp-rp`](platforms/harp-rp/README.md) covers the RP2040 and RP2350. [`harp-atxmega`](platforms/harp-atxmega/README.md) covers the four Harp ATxmega receiver chips. [`harp-esp32`](platforms/harp-esp32/README.md) covers the ESP32-C3. [`harp-linux`](platforms/harp-linux/README.md) runs a virtual device on a computer. |
| `examples/` | Complete programs that run the test device. [`pico`](examples/pico/README.md), [`atxmega`](examples/atxmega/README.md) and [`esp32`](examples/esp32/README.md) are firmware. [`virtual`](examples/virtual/README.md) runs on a computer. |
| `verification/` | [Kani proofs](verification/README.md) of the core. |
| `docs/` | Guides and test procedures. |

The core never depends on a platform. A real device lives in its own repository.

## Development

Install stable Rust with [rustup](https://rustup.rs), then add the components and targets:

```sh
rustup component add rustfmt clippy
rustup target add thumbv6m-none-eabi thumbv8m.main-none-eabihf riscv32imc-unknown-none-elf
```

Run these commands from the repository root to check the core:

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
cargo check --locked --no-default-features --target thumbv6m-none-eabi
cargo check --locked --no-default-features --target thumbv8m.main-none-eabihf
```

Each platform and example, and `verification`, is a separate Cargo workspace. The root commands do not cover them. Run their commands from their own folders.

In `platforms/harp-linux` and `examples/virtual`:

```sh
cargo fmt -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

In `platforms/harp-rp`, lint once per chip:

```sh
cargo fmt -- --check
cargo clippy --locked --target thumbv6m-none-eabi --features rp2040 -- -D warnings
cargo clippy --locked --target thumbv8m.main-none-eabihf --features rp2350 -- -D warnings
```

In `examples/pico`, build once per chip:

```sh
cargo fmt -- --check
cargo build --locked --release --target thumbv6m-none-eabi
cargo build --locked --release --target thumbv8m.main-none-eabihf --no-default-features --features rp2350
```

See the [ATxmega build matrix](docs/src/getting-started/atxmega.md) for its pinned toolchain, supported chips, and fixture upload procedure.

See the [ESP32-C3 guide](docs/src/getting-started/esp32.md) for its stable RISC-V build, UART wiring, and emulator setup.

In `verification`, run `cargo fmt -- --check` and the [proofs](verification/README.md).

To build the documentation website, install the .NET 8 SDK or later. Run these commands from the repository root, then open http://localhost:8000:

```sh
python3 docs/build.py
python3 -m http.server -d target/site
```

CI runs these checks and rejects formatting differences and Clippy warnings. It also builds the Pico, ATxmega and ESP32-C3 examples with their optional outputs and [tests the virtual device](examples/virtual/README.md) with Harp.Toolkit.
