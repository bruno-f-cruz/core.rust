# Virtual example

This program runs the [test device](../../crates/harp-fixture/README.md) on a computer, so you can try a Harp client without hardware. On Linux, run this command from the repository root and open `/tmp/harp` in the client. Press Ctrl+C to stop. Use `--port` to serve an existing serial port instead, on Windows too.

```sh
cargo run --locked --manifest-path examples/virtual/Cargo.toml -- --link /tmp/harp
```

Virtual ports have no DTR line, so Harp.Toolkit cannot open one without the adapter in `pty-modem.c`. See [Running on Linux](../../docs/src/getting-started/linux.md) to use it. Never use the adapter with a physical device.

The [verification runner](../../verification/README.md#device-verification) tests
the virtual device and can also check connected Pico and ATxmega fixtures. It
builds the adapter itself. It needs Linux, Python 3.10 or later, the .NET 8 SDK
and a C compiler. Reports go to `target/verify/`.

```sh
dotnet tool restore
cargo build --locked --manifest-path examples/virtual/Cargo.toml
python3 verification/run.py
```

**Warning:** Verify writes device registers. Never run it on a device in use.
