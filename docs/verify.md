# Device qualification with Harp.Toolkit Verify

Use the existing [Verify command](https://github.com/harp-tech/toolkit/blob/305c345/docs/articles/verify.md) as the primary black-box harness. Keep the Rust codec fixtures, state tests, fuzzing and scoped Kani proofs. Add device-level tests only for documented gaps. Propose generally useful conformance checks upstream in Toolkit.

## B — map coverage before implementing

Record one row per requirement with protocol SHA and section, normative strength, applicable board or fixture, Verify suite and test, required options, expected result, gaps and evidence. Start with core registers, round trips, device interface and clock tests. Review against the actual pinned tool build.

Toolkit 305c345 references protocol 11b584b in ProtocolReference.cs. The candidate firmware baseline deef545 includes later access changes. Check DeviceInterfaceSuite and its generated register map against write-only and event-only registers. For QUAC, reads of 42 and 45 should fail. Inspect the generated public map. If either appears with GetPayload, Verify attempts a read and treats the expected error reply as a test error. Also check address 15. Toolkit expects a successful zero TimestampOffset read in prerelease tests while deef545 reserves the address and permits omission. Classify mismatches against the pinned specification. Track harness gaps with independent evidence and reviewer sign-off before claiming coverage. Never change compliant firmware to silence an outdated test.

## V — optional host experiment

After I, spend at most one engineering day connecting the Rust simulator to Verify through a paired virtual serial connection on a supported runner. Start with identity and round trips. Record setup, reproducible commands, supported tests and teardown. If serial control signals, permissions or timing prevent this, keep hardware runs authoritative and record the blocker. Simulated time cannot establish physical alignment.

## M — qualify each board

Use a freshly powered, isolated test device with safe loads. Verify writes registers and may alter clock and operating state. Power cycle after interruptions and between independent runs. Never target an active experiment.

Pin Toolkit v0.6.2 (305c345) and record firmware SHA, board revision, metadata hash and exact arguments. Use metadata matching the flashed example. Replace example port names before running. This build requires explicit `--prerelease` for v2 tests even when firmware declares v2. Include it on every run intended to cover v2.

```powershell
dotnet harp.toolkit verify --port COM3 --metadata device.yml --report declared.html
dotnet harp.toolkit verify --port COM3 --metadata device.yml --prerelease --report prerelease.html
dotnet harp.toolkit verify --port COM3 --clock-port COM4 --prerelease --report clock.html
```

For alignment, connect a reference device to the same synchronization bus. For pulse testing also wire its physical pulse output to the tested device and supply `--pps-event` with the actual event register. QUAC address 32 is a digital output register. Never assume it reports pulses. The reference must emit legacy TimestampSeconds events at address 8 under OperationControl 0x81. Confirm this before testing.

Before testing, record calibrated offset and jitter limits and the minimum valid pair count in the ledger. Set `--clock-samples` accordingly. Evaluate measurements against these limits independently. Verify can report a pass regardless of offset or with fewer pulse pairs than requested. Collect additional external measurements if the report lacks sufficient data.

Archive HTML, console logs and exit codes privately. Require complete runs and passing applicable tests. Verify the reported protocol scope against the intended profile, including fallback to v1 when version discovery fails. Check every required case against the ledger. Exit zero permits skips and out-of-scope exclusions. Neither counts as coverage. Investigate failures, errors and timeouts. Keep prerelease-only findings separate from declared-version defects and require the selected target clauses to pass before qualification. Document genuinely inapplicable cases and block release on unexplained gaps.
