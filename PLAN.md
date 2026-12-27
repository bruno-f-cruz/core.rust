# Rust Harp core implementation plan

Implementation handoff. See [the tracker](https://github.com/bruno-f-cruz/rust-core/issues/6) for progress. The coordinator owns dispatch, integration, review assignment, hardware requests and merges. The next hardware milestone is a real RP board running the minimal firmware against Toolkit Verify.

## First release

A developer can implement a typed register operation and report a captured event on either Pico generation without assembling a frame. Run the same handlers on a host. The synchronous device engine owns validation, reply and event policy and timestamp semantics. Embassy is the standard firmware runtime on all supported firmware boards. It handles asynchronous transport, scheduling and backpressure. Hardware adapters own peripherals and interrupt safety. Qualify RP2040 and RP2350 ARM separately.

Read [Phase 0](PHASE-0.md), [wire and policy tasks](docs/protocol-work.md) and [board tasks](docs/platform-work.md). Use harp-tech/protocol deef545ebda9ee9eddcfc15d100a410a2f8a3928 as the candidate baseline. Reconcile against live upstream main and open 2.0.0 PRs before coding. Record the selected SHA, normative clauses, unresolved contradictions and proposals separately. Respect MUST, SHOULD and MAY distinctions. Never silently adopt a proposal or existing firmware quirk. QUAC was design context only. It has no integration or qualification tasks.

## P0 — private setup

1. Verify authenticated access to the user-created bruno-f-cruz/rust-core repository. Verify owner and PRIVATE visibility before uploading anything. Inspect existing history and rules if present. Stop on unexpected ownership, public visibility or ambiguous permissions.
2. Work in a clean clone preserving local files. For a genuinely empty repository, establish main with an empty base commit only if permitted. All content goes through PRs. Respect organization protections. Never force-push main.
3. Submit the planning documents and standalone QUAC experiment as a planning PR. Keep the historical experiment outside Cargo package discovery. Require independent Sol review of the actual PR.
4. Maintain a private tracker with task ID, owner, dependencies, worktree, base and head SHA, PR, checks, reviewer, open risks and merge SHA. Keep credentials out of logs. Publishing remains disabled.

## Rust defaults

Use a virtual Cargo workspace, edition 2024, resolver 3, stable Rust, a committed lockfile and standard rustfmt. Declare a minimum Rust version only when tested. Isolate nightly tools. Start with two portable library crates. Keep both independent of Embassy so host tests and proofs can call them directly. Add packages when a concrete dependency boundary warrants them.

| Path | Responsibility |
|---|---|
| crates/harp-protocol | Pure no_std wire format, checked lengths, explicit endian conversion, borrowed frames, typed errors and timestamp representation. No I/O, allocation, unsafe or native-layout casts. |
| crates/harp-device | Synchronous no_std dispatch, common registers, device hooks, clock state and event policy. Depends on harp-protocol. Keep transport, clock and storage interfaces small. |
| tests/fixtures | Independent raw frames and expected state. Consume via crate integration tests since a virtual root does not run its own tests. |
| crates/harp-fixture | Synchronous verification device shared by Pico firmware and the host simulator. |
| tools/harp-host | Desktop serial adapter for the verification device. |
| crates/harp-embassy | Standard no_std firmware integration. Drive harp-device with asynchronous I/O, bounded channels and timers. Keep board startup and HALs outside this crate. |
| boards/ and crates/harp-rp | Board binaries and shared support as needed. Keep linker flags, HALs and executors local. Use Embassy with embassy-rp on Pico and esp-hal on ESP32-S3. Keep host builds independent of cross toolchains. |
| verification/ | Host fuzzing and Kani harnesses with bounds, assumptions and commands. Keep separate from production builds. |

Prefer explicit structs, enums, slices, Result and ordinary functions. Introduce generics at real substitution points. Prefer readable matches over macro machinery. Document public examples, units, ownership, side effects and failure modes. Forbid unsafe in portable crates. Require a safety rationale and focused review for unavoidable platform unsafe. Avoid panic paths on input, global mutable state, unchecked narrowing and speculative abstractions.

## Implementation queue

Each ID is a PR unless split into smaller independently testable changes. All depend on P0. Only parallelize disjoint paths. The coordinator serializes workspace manifests, lockfile and CI changes. The IDs here govern scheduling across linked notes.

| ID | After | Author | Scope and acceptance |
|---|---|---|---|
| A | P0 | Sol | Bootstrap both packages, CI, contributor commands, ignore rules and PR template. Clean checkout passes host and ARM checks. |
| B | A | Terra | Own tests/fixtures and the [Toolkit Verify coverage ledger](docs/verify.md). Map device clauses to existing suites and flag spec drift before adding tests. Independently derive bytes, preconditions, expected effects and clause references. Label provisional cases. |
| C | A | Sol | Implement ordinary 8-bit framing, checksums, payloads and timestamps with unit tests. Document consumption on incomplete and invalid input. |
| D | B,C | Terra | Run independent fixtures against the codec. Exercise arbitrary splits, concatenation, corruption, capacity and rollover. Resolve discrepancies against the specification. |
| E | D | Sol | Implement typed dispatch and reply policy. Validate before callbacks. Exercise mute, transformed values and transport retry without duplicate actions. |
| F | D | Terra | Add codec fuzzing and bounded proofs. Report seeds, unwind checks, bounds, gaps and counterexamples. Keep this PR codec-only. |
| F2 | E,F | Terra | Fuzz dispatch and bound proofs for access rejection, no unauthorized state change and handler invocation count. Capture solver results and residual assumptions. Required before release candidate. |
| G | E | Sol | Common registers and modes. Split identity/version, dump and reset/persistence into consecutive PRs as needed. Test defaults, ordering and interrupted storage with fakes. |
| H | E | Terra | Clock mapping and bounded captured event delivery in dedicated modules. Test rollover, resynchronization and full queues. Integrate mode filtering after G. |
| I | G,H | Sol | Use a minimal board-independent test device with the common register set and a simple in-memory read/write register. Exercise it on the host and reuse the same handlers on the RP board. |
| V | I,B | Terra | Time-box a host serial bridge experiment with Toolkit Verify. Record coverage and gaps. Optional for board work and release. |
| J | I | Terra | Document generated API and compile a handwritten fixture with masks, arrays, handlers and event methods. Supply wire examples for the C# harness. |
| R | G,H | Terra | Build the [Embassy runtime](docs/platform-work.md#embassy-runtime-r). Test partial transfers, cancellation, saturation, heartbeat and reconnect. Cross-check both ARM targets. |
| K | I,R | Sol | Link the minimal RP2040 USB CDC firmware and record memory use. Request a dedicated test board, flash it, then run [the first Verify pass](docs/verify.md#first-rp-board). Record results before expanding board support. |
| L | K | Terra | Link RP2350 ARM, share RP code and isolate startup. Request second board after cross-build. |
| M | K or L per board | Sol | Separate PRs for sync capture, persistence/reset and board qualification. Use [Toolkit Verify](docs/verify.md) as the primary device harness. Compare measurements under load to declared budgets. |
| N | I,R | Terra | Link ESP32-S3 firmware with the same Embassy runtime and qualify it with Verify and hardware measurements. |

Complete the common registers and Embassy USB path, then prioritize K. J and V do not gate K. Start N after the first RP run and require separate ESP32-S3 evidence before claiming support. Hardware-dependent PRs wait for evidence. Cross-build-only PRs may merge as experimental with limitations documented. Require both Pico acceptance records with each required clause covered by passing Verify tests or independent evidence for a reviewer-approved harness gap, F and F2 results and a clean downstream build of the J handwritten fixture for a release candidate. K uses the I handlers. R can run alongside I with a different author. Real generated output is a later interoperability milestone. Do not publish.

## Generator boundary

Keep YAML normalization and T4 emission in the existing C# harp-tech/generators package as future work. Use a reviewed capability table until then. No Rust YAML parser or .NET requirement during cargo build. The future backend emits checked-in Rust, plus a write-once scaffold. Compile through MSTest and check regeneration drift, independent access flags, legacy diagnostics and unsupported event compile failures. Keep the runtime usable by hand.

## Coordinator runbook

1. Fetch main, reserve a fresh Sol reviewer slot and dispatch up to two ready authors, one Sol and one Terra. Give each a separate worktree and branch at the recorded base. Assign exclusive paths including tests. Reconcile changed prerequisites before continuing.
2. Coordinate shared edits and open a focused PR targeting main. Include relevant clauses, test results, API changes, limitations and rollback notes. Link dependencies.
3. Assign a fresh Sol agent who neither authored nor assisted with the PR. Record verdict and reviewed head SHA on the PR. Agent review does not replace required GitHub approvals. Never approve via the author account.
4. Route findings to the author. Require regression tests for behavioral fixes. Resolve findings or document dispositions agreed by the reviewer. Repeat checks and independent review on any new head including conflict fixes. Verify integration with current main.
5. Once repository rules, required evidence, CI and Sol approval pass, squash-merge against the reviewed SHA if permitted, otherwise use the permitted merge method. Verify main, record the result, refresh dependent branches and dispatch newly ready work. Revert regressions through reviewed PRs. Never bypass protections.

### Author brief

> Implement [ID] from PLAN.md at [base SHA] in [worktree] on [branch]. Own [paths]. Read linked notes and pinned clauses. Use idiomatic readable Rust. Add tests for [cases]. Report changed files, commands, results, skipped checks and risks. Raise conflicts before deciding policy. Do not merge, publish, change sibling repositories or edit another worker's files.

### Independent Sol review brief

> Review PR [number] at [head SHA] against [base SHA] read-only. Verify diff, callers, tests, pinned clauses and acceptance independently. Look for protocol errors, panics, needless complexity, timing and ownership bugs, portability regressions and missing negative tests. Report exact locations, evidence, reproduced commands, gaps and an explicit approve or request-changes verdict. Do not edit or merge.

## Checks after A

Keep default members host-compatible. Install rustfmt, Clippy and both targets in CI. From R onward, explicitly check harp-embassy on both ARM targets and test its scheduling logic with fake I/O. Add linked board jobs when manifests exist, including a separate ESP32-S3 toolchain job. Run short scoped proofs on relevant changes and schedule longer fuzz and proof jobs separately.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo doc --locked --no-deps
cargo check --locked -p harp-protocol -p harp-device --no-default-features --target thumbv6m-none-eabi
cargo check --locked -p harp-protocol -p harp-device --no-default-features --target thumbv8m.main-none-eabihf
```

Test affected feature combinations. Distinguish host checks, linked firmware, bounded proofs and physical evidence. When requesting equipment give the board model, wiring, firmware, expected duration and decision the measurement will unlock.
