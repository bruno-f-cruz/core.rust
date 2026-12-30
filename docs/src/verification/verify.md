# Harp.Toolkit Verify

We test the core with the [`verify` command](https://github.com/harp-tech/toolkit/blob/305c345/docs/articles/verify.md) of Harp.Toolkit. It connects to a device like any Harp client and checks its registers and replies. The repository pins version 0.6.2.

**Verify writes registers. Never run it on a device that is in use.**

## On the virtual device

CI runs this for every pull request. To run it yourself you need Linux, the .NET 8 SDK, Python 3.10 or later and a C compiler. From the root of the repository:

```sh
dotnet tool restore
cargo build --locked --manifest-path examples/virtual/Cargo.toml
python3 examples/virtual/verify.py
```

The report is `target/verify/virtual.html`. The script succeeds when Verify produces a report, even if some checks fail, so read the report.

## On a board

[Flash the board](../getting-started/pico.md#flash), then run this with the port of your board:

```sh
dotnet tool restore
dotnet tool run harp.toolkit -- verify --port /dev/ttyACM0 --prerelease --report report.html
```

`--prerelease` adds the checks for version 2 of the protocol.

For the ATxmega fixture, see the [ATxmega bench procedure and results](../getting-started/atxmega.md#bench-verification). The [ESP32-C3 example](../getting-started/esp32.md#verify-in-qemu) can also run in Espressif QEMU.

## Expected result

One check fails: `CheckWhoAmI`, because the test device has no assigned WhoAmI and reports 0. Checks that need extra hardware or metadata are skipped.
