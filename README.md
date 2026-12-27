# Rust Harp core

This workspace is under development. The two portable libraries use stable Rust 2024, require no allocator and forbid unsafe code. `harp-protocol` owns wire encoding and decoding. `harp-device` dispatches fixed-size reads and writes to [typed register handlers](crates/harp-device/src/lib.rs). Common registers, Embassy integration and board qualification are planned separately.

See [codec and dispatch verification](verification/README.md) for the deterministic host tests, Kani commands and the limits of each proof.

## Development

Install stable Rust and run these commands from the repository root.

```sh
rustup component add rustfmt clippy
rustup target add thumbv6m-none-eabi thumbv8m.main-none-eabihf
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo doc --locked --no-deps
cargo check --locked --no-default-features --target thumbv6m-none-eabi
cargo check --locked --no-default-features --target thumbv8m.main-none-eabihf
```

Use the [implementation plan](PLAN.md) for task dependencies and review requirements. Include tests, applicable protocol clauses and any unverified behavior in each PR. The [QUAC sketch](examples/quac_api.rs) is a standalone design experiment. See [Phase 0](PHASE-0.md) for its separate test command.
