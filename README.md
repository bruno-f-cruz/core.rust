# Rust Harp core

The two portable libraries use stable Rust 2024, require no allocator and forbid unsafe code. `harp-protocol` owns wire encoding and decoding. `harp-device` dispatches fixed-size reads and writes to [typed register handlers](crates/harp-device/src/lib.rs).

## Building a device

1. Combine the [identity registers](crates/harp-device/src/identity.rs) and application handlers into one register table. Create a [session](crates/harp-device/src/session.rs) with that table. The session provides operation control and heartbeat at addresses 10 and 18.
2. Decode each controller frame with `decode_prefix` and call `Session::dispatch`. Send the returned reply, then drain `next_dump_reply` before processing another request. Resume partial sends from retained bytes to avoid applying a write twice.
3. Capture events with the [Harp clock](crates/harp-device/src/clock.rs). Check `allows_events()` before enqueueing and before sending. Drop pending events on disconnect or a discard signal. At each Harp second boundary, call `periodic_event` once to select Heartbeat or legacy Alive.

This is a host-tested subset of the device contract. Timestamp registers, clock configuration, reset and persistence, the Embassy runtime and physical board qualification remain open.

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
