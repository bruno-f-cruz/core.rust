# harp-linux

This library runs a `harp-device` application as a virtual device on a computer. On Linux, `Port::create` makes a virtual serial port that Harp clients can open. `Port::open` uses an existing serial port instead, on Windows too. Pass the port to `run` with your application. The [virtual example](../../examples/virtual/src/main.rs) is a complete program. Some clients need an adapter to open a virtual port, as explained in [Running on Linux](../../docs/src/getting-started/linux.md).

```toml
[dependencies]
harp-linux = { git = "https://github.com/bruno-f-cruz/rust-core" }
```
