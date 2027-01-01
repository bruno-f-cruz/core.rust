# Verification

This package proves properties of `harp-protocol` and `harp-device` with the [Kani](https://model-checking.github.io/kani/) model checker. The proofs cover decoding, encoding and request dispatch for messages up to a fixed size. [Proofs](../docs/src/verification/proofs.md) lists what each one checks and its limits. With [Kani installed](https://model-checking.github.io/kani/install-guide.html), run them from this folder. CI uses version 0.69.0.

```sh
cargo kani
```

Randomized tests cover larger messages. They run with `cargo test --locked` from the repository root.

## Device verification

`run.py` runs the wire smoke test, the .NET Harp.Toolkit burst client and the
Toolkit conformance report on the virtual fixture. Pass one or both board ports
to run the same burst and Toolkit checks on connected Pico and ATxmega fixtures.
The burst client sends reads and distinct scratch-register writes without waiting
for individual replies. It restores the scratch register afterward.

```sh
python3 verification/run.py
python3 verification/run.py --pico /dev/ttyACM0 --atxmega /dev/ttyUSB0
```

The virtual run needs Linux, a C compiler, Rust and the .NET 8 SDK. Board-only
runs work on other hosts with `--no-virtual`. Devices must already run the
fixture firmware and must be isolated from experiments: Toolkit Verify writes
registers and may reboot a device. Reports and logs are saved in `target/verify/`.
