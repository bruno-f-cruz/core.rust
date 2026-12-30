# Verification

This package proves properties of `harp-protocol` and `harp-device` with the [Kani](https://model-checking.github.io/kani/) model checker. The proofs cover decoding, encoding and request dispatch for messages up to a fixed size. [Proofs](../docs/src/verification/proofs.md) lists what each one checks and its limits. With [Kani installed](https://model-checking.github.io/kani/install-guide.html), run them from this folder. CI uses version 0.69.0.

```sh
cargo kani
```

Randomized tests cover larger messages. They run with `cargo test --locked` from the repository root.
