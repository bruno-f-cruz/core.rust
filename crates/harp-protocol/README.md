# harp-protocol

This crate encodes and decodes Harp messages. It is `no_std`, needs no allocator and works on any target. Use `decode_prefix` to read a message from received bytes and `Frame::encode` to write one. To build a complete device, use [`harp-device`](../harp-device/README.md), which already depends on this crate.

```toml
[dependencies]
harp-protocol = { git = "https://github.com/bruno-f-cruz/rust-core" }
```
