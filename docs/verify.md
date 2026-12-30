# Device qualification with Harp.Toolkit Verify

Use the existing [Verify command](https://github.com/harp-tech/toolkit/blob/305c345/docs/articles/verify.md) as the primary black-box harness. Keep the Rust codec fixtures, state tests, fuzzing and scoped Kani proofs. Add device-level tests only for documented gaps. Propose generally useful conformance checks upstream in Toolkit.

## Coverage

Record one row per requirement with protocol SHA and section, normative strength, applicable board or fixture, Verify suite and test, required options, expected result, gaps and evidence. Start with core registers, round trips, device interface and clock tests. Review against the actual pinned tool build.

Toolkit 305c345 references protocol 11b584b in ProtocolReference.cs. The candidate firmware baseline deef545 includes later access changes. Registers are readable by default. In a `draft-02` device.yml, `access: Write` or `access: Event` does not forbid reads, so a rejected read in DeviceInterfaceSuite is a firmware defect. Only a register that declares `read: false` in the later schema rejects reads. Verify also attempts to read those registers and reports the expected error reply as a test error. Address 15 is reserved in deef545, which permits omission. The core implements it as zero because Toolkit's prerelease tests and older controllers read it as TimestampOffset. Classify mismatches against the pinned specification. Track harness gaps with independent evidence and reviewer sign-off before claiming coverage. Never change compliant firmware to silence an outdated test.

## Virtual device

Use Linux or run everything inside one WSL distribution. Install stable Rust, the .NET 8 SDK, Python 3.10+, and a C compiler (`cc`). From the repository root run

```sh
dotnet tool restore
cargo build --locked --manifest-path examples/virtual/Cargo.toml
python3 examples/virtual/verify.py
```

The script starts the virtual device on a temporary virtual port, checks identity and a scratch register round trip, restores the scratch value, and runs the pinned Verify prerelease suite. It stops the device on exit. Inspect `virtual.html`, `verify.log`, `verify-exit-code.txt` and `device.log` under `target/verify/`. CI publishes these as `toolkit-verify-virtual`. A successful job means the smoke test passed and Verify produced a report. Review failures and skips separately.

The device shares the Pico registers and uses monotonic elapsed time. Reset recreates device state but keeps the port open, where a real device disappears from USB. A bootloader command exits after acknowledgement. Closing the port returns the device to Standby and discards unread data. A client that closes and reopens it within about 1 ms can go unnoticed. A virtual port does not model baud rate, hardware timing, external synchronization or boot ROM behavior. Restart the process between independent runs.

A client that is killed can leave the port locked. The device then creates a new port and updates the link, so prefer `--link` over the `/dev/pts` path.

### Clients that need DTR

Linux virtual ports (PTYs) have no modem lines, and the kernel rejects a request to set DTR with `ENOTTY`. Clients that ignore this error, such as pyserial, work as they are. The .NET `SerialPort` class fails to open the port when DTR is enabled, as Toolkit does, with "Inappropriate ioctl for device". Only the client can avoid this without root access or a kernel driver.

The verification script therefore compiles a [small adapter](../examples/virtual/pty-modem.c) and sets `LD_PRELOAD` for the Verify process tree only. The adapter models modem bits only on the given port when Linux returns `ENOTTY`. It does not change serial bytes or install a system driver. Never use this adapter for physical testing. To run another .NET client against `/tmp/harp`:

```sh
cc -shared -fPIC -o /tmp/pty-modem.so examples/virtual/pty-modem.c
HARP_VERIFY_PTY=/tmp/harp LD_PRELOAD=/tmp/pty-modem.so dotnet tool run harp.toolkit -- verify --port /tmp/harp --prerelease
```

### Native Windows

With a signed virtual null-modem driver providing a dedicated pair such as COM10 and COM11, run these commands in separate terminals after restoring the .NET tool. Replace both names with the paired ports. Never point Verify at an active device.

```powershell
cargo run --locked --manifest-path examples/virtual/Cargo.toml -- --port COM10
dotnet tool run harp.toolkit -- verify --port COM11 --prerelease --report virtual.html
```

Stop the device with Ctrl+C. The Linux workflow needs no Windows virtual ports.

## First RP board

Start with a dedicated Pico RP2040 and a USB data cable. The first run needs no reference clock, custom hardware or generated device interface. Use a minimal USB CDC firmware with the common register set, an in-memory application register and periodic heartbeat. Keep external outputs disconnected. Record the build commit, image digest, board model, USB identity and recovery method. Confirm that the selected board can be overwritten. Flash its matching UF2 through BOOTSEL, then identify the newly enumerated serial port. A library cross-check alone does not produce a flashable image.

The fixture uses an unallocated WhoAmI of zero. Toolkit's `R_WHO_AM_I.CheckWhoAmI` expects a value between 1 and 9998. Record any resulting failure. Keep the identity unallocated until one is assigned.

Use a host that asserts DTR. Test closing the port during a dump and reopening it after a delay. Repeat with a rapid reopen and check for stale replies and writes. The firmware discards partial frames and drains OUT packets while it observes DTR low. A brief DTR transition may go unobserved and an IN packet already queued in hardware may survive a serial close. Power cycle before the qualification run.

From the repository root, restore the pinned local tool and confirm version 0.6.2. Substitute the confirmed port for COM3. Run the last command only on the isolated test board. Verify writes device state.

```powershell
dotnet tool restore
dotnet tool run harp.toolkit -- --version
dotnet tool run harp.toolkit -- verify --help
New-Item -ItemType Directory -Force -Path target/verify
dotnet tool run harp.toolkit -- verify --port COM3 --prerelease --report target/verify/rp-first.html
```

Record the exit code immediately and preserve the console log and report before cleaning build outputs. Check reported identity, version scope, and failed and skipped cases. Triage results before moving on to the second board. This pass leaves metadata parsing, reference alignment and physical pulse tests open.

## Qualify each board

Use a freshly powered, isolated test device with safe loads. Verify writes registers and may alter clock and operating state. Power cycle after interruptions and between independent runs. Never target an active experiment.

Pin Toolkit v0.6.2 (305c345) and record firmware SHA, board revision, metadata hash and exact arguments. Use metadata matching the flashed example. Replace example port names before running. This build requires explicit `--prerelease` for v2 tests even when firmware declares v2. Include it on every run intended to cover v2.

```powershell
dotnet tool run harp.toolkit -- verify --port COM3 --metadata device.yml --report declared.html
dotnet tool run harp.toolkit -- verify --port COM3 --metadata device.yml --prerelease --report prerelease.html
dotnet tool run harp.toolkit -- verify --port COM3 --clock-port COM4 --prerelease --report clock.html
```

For alignment, connect a reference device to the same synchronization bus. For pulse testing also wire its physical pulse output to the tested device and supply `--pps-event` with the actual event register. Use only a register wired and configured to report the pulse. The reference must emit legacy TimestampSeconds events at address 8 under OperationControl 0x81. Confirm this before testing.

Before testing, record calibrated offset and jitter limits and the minimum valid pair count in the ledger. Set `--clock-samples` accordingly. Evaluate measurements against these limits independently. Verify can report a pass regardless of offset or with fewer pulse pairs than requested. Collect additional external measurements if the report lacks sufficient data.

Archive HTML, console logs and exit codes privately. Require complete runs and passing applicable tests. Verify the reported protocol scope against the intended profile, including fallback to v1 when version discovery fails. Check every required case against the ledger. Exit zero permits skips and out-of-scope exclusions. Neither counts as coverage. Investigate failures, errors and timeouts. Keep prerelease-only findings separate from declared-version defects and require the selected target clauses to pass before qualification. Document genuinely inapplicable cases and block release on unexplained gaps.
