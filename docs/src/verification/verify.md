# Harp.Toolkit Verify

We test the core with the [`verify` command](https://github.com/harp-tech/toolkit/blob/305c345/docs/articles/verify.md) of Harp.Toolkit. It connects to a device like any Harp client and checks its registers and replies. The repository pins version 0.6.2.

**Verify writes registers. Never run it on a device that is in use.**

## On the virtual device

CI runs this for every pull request. To run it yourself you need Linux, the .NET 8 SDK, Python 3.10 or later and a C compiler. From the root of the repository:

```sh
dotnet tool restore
cargo build --locked --manifest-path examples/virtual/Cargo.toml
python3 verification/run.py
```

The runner also performs a wire smoke test and a burst test. The report is
`target/verify/virtual.html`. The script succeeds when Verify produces a report,
even if some checks fail, so read the report.

## On a board

[Flash the board](../getting-started/pico.md#flash), then run this with the port of your board:

```sh
python3 verification/run.py --pico /dev/ttyACM0 --atxmega /dev/ttyUSB0
```

The runner checks the virtual device plus both boards. Pass either board option
alone to check one board, or add `--no-virtual` to skip the Linux virtual device.
It runs ten rounds of back-to-back reads and writes on each board before Toolkit
Verify. `--prerelease` adds the checks for version 2 of the protocol.

For the ATxmega fixture, see the [ATxmega bench procedure and results](../getting-started/atxmega.md#bench-verification).

## Expected result

One check fails: `CheckWhoAmI`, because the test device has no assigned WhoAmI and reports 0. Checks that need extra hardware or metadata are skipped.
