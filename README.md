# Rust Harp core

The two portable libraries use stable Rust 2024, require no allocator and forbid unsafe code. `harp-protocol` owns wire encoding and decoding. `harp-device` dispatches fixed-size reads and writes to [typed register handlers](crates/harp-device/src/lib.rs).

## Repository layout

| Folder | Contents |
|---|---|
| `crates/` | The portable core. It has no chip, board or operating system code. `harp-fixture` is a test device shared by the targets below. |
| `platforms/` | One library per target family, with its drivers. It has no `main` and leaves choices such as pins to its user. `harp-rp` covers the RP2040 and RP2350. `harp-linux` runs a virtual device on a computer. |
| `examples/` | Complete programs that use a platform. Each has a `main`, sets up its hardware and runs a device. Both run the test device and are also used to test the core: `pico` on hardware and `virtual` on a computer. |
| `verification/` | Kani proofs of the core. |

A real device is a program like these examples, in its own repository. It depends on the core and one platform. The core never depends on a platform. Each platform and example is a separate Cargo workspace, since they build for different targets.

`harp-rp` has no default chip. Select one with its `rp2040` or `rp2350` feature.

## Building a device

Implement [Application](crates/harp-device/src/runtime.rs) and define the register table with `device_registers!`. The [RP platform](platforms/harp-rp/src/lib.rs) supplies the USB driver, an optional UART1 clock receiver, an optional clock output and an optional time code output. The [Hobgoblin prototype](https://github.com/bruno-f-cruz/device.hobgoblin/tree/feat/rust-firmware/firmware/rust) demonstrates what generated bindings could look like. Its bindings are hand-written for API evaluation.

```rust
device.service(now_us, |app, events| {
    events.analog_data(app.sample())?;
    events.after(500).digital_input_state(app.inputs())
})?;
```

The example assumes the device-specific publisher trait is in scope. The core captures the service timestamp once. Use `events.at(timestamp)` to attach an earlier capture. The [message queue](crates/harp-device/src/messages.rs) uses 64 slots by default, shared between immediate events and delayed messages. Due messages take precedence in deadline order, with FIFO ties. Other immediate messages remain FIFO. A full queue rejects the new message and increments `dropped_events()`. Standby and disconnect clear queued messages. A transport must retain in-flight bytes until accepted or disconnected.

`after` specifies the earliest transmission time in monotonic microseconds relative to the service call. It preserves the original Harp timestamp across synchronization and controller time changes. Use `Interval` for periodic acquisition, with one sample per poll and missed ticks coalesced. Neither API guarantees delivery latency under backpressure.

The RP UART1 interrupt timestamps each received byte at higher priority than USB. The runtime snapshots the latest complete time code and monotonic counter in one critical section. It applies the mapping before timestamping the next operation. Calls to hardware and USB run outside that critical section. A coherent snapshot prevents torn reads. Corrections and explicit clock writes can still move Harp time backward. Physical alignment and latency require hardware measurements.

### Running a device on Linux

The [Linux platform](platforms/harp-linux/src/lib.rs) runs any `Application` as a virtual device, with the same core as the firmware. It creates a virtual serial port for Harp clients to open.

```rust
fn main() -> std::io::Result<()> {
    let port = harp_linux::Port::create(Some("/tmp/my-device".as_ref()))?;
    let stop = harp_linux::stop_on_signal()?;
    harp_linux::run(port, stop, |app: &mut App, events| app.service(events))
}
```

To try it with the fixture, run `cargo run --manifest-path examples/virtual/Cargo.toml -- --link /tmp/harp` and open `/tmp/harp` in a client. Without `--link` it prints a `/dev/pts` path. Ctrl+C stops it and removes the link.

Closing the client returns the device to Standby. Some clients, including Harp.Toolkit and Bonsai, need [an adapter](docs/verify.md#clients-that-need-dtr) because virtual ports have no DTR line. The device has no pins, so it reports no clock or time code output and never synchronizes.

### Generating or repeating the Harp clock

A device has no clock output unless it constructs [ClockOutput](platforms/harp-rp/src/clock_output.rs). It sends from a PIO state machine, so any of GPIO0 to GPIO31 works. It also needs one timer alarm.

```rust
let (mut pio, sm0, _, _, _) = p.PIO0.split(&mut p.RESETS);
let clock_output = ClockOutput::new(
    &mut device,
    ClockRole::Off, // or Generate or Repeat at power-up
    &sync, // the SyncReceiver, whose pin a repeater copies
    &mut pio,
    sm0,
    pins.gpio8,
    timer.alarm_1().unwrap(),
    clocks.system_clock.freq(),
);
```

Call `clock_output.on_interrupt()` from the alarm's interrupt, at higher priority than the task that owns the device. The [Pico fixture](examples/pico/src/main.rs) shows the complete wiring with its `clock-output` feature, which generates the clock on GP8.

The controller selects the role through `R_CLOCK_CONFIG`. `CLK_GEN` sends the device's own time, ignores the clock input and always reports synchronized. `CLK_REP` copies the clock input to the output within about 1 us, including any noise on it. Writing neither bit turns the output off, including a write that only changes the lock.

The pin carries 3.3 V logic levels. Add the driver or isolator that your clock connector needs. `SyncReceiver` accepts GPIO5, GPIO9, GPIO21 or GPIO25.

### Sending the Harp Time Code

The [Harp Time Code](https://github.com/harp-tech/protocol/blob/main/TimeCode.md) lets non-Harp acquisition systems record the current Harp second. A device has no time code output unless it constructs [TimeCodeOutput](platforms/harp-rp/src/time_code.rs). It needs one PIO state machine, one timer alarm and any of GPIO0 to GPIO31. It can share a PIO block with the clock output.

```rust
let time_code = TimeCodeOutput::new(
    &mut device,
    &mut pio,
    sm1,
    pins.gpio9,
    timer.alarm_2().unwrap(),
    clocks.system_clock.freq(),
);
```

Call `time_code.on_interrupt()` from the alarm's interrupt, at higher priority than the task that owns the device and lower priority than the clock input and output. The [Pico fixture](examples/pico/src/main.rs) shows the complete wiring with its `time-code` feature, which sends on GP9.

Each packet starts at the beginning of the second it encodes. The output follows the device's Harp clock whether or not it is synchronized or generating.

The rate starts at 1000 baud. It can be 100 to 10000 baud, or 0 to turn the output off. The core assigns no register for it. A device can add its own:

```rust
static TIME_CODE_BAUD: Handlers<State<App>, u32> = Handlers::new(
    Some(|state| state.time_code_baud_rate().into()),
    Some(|state, rate| match state.set_time_code_baud_rate(rate) {
        Ok(()) => rate.into(),
        Err(_) => Applied::error(),
    }),
);
```

A new rate applies from the next packet. After 0, a packet being sent finishes and the pin stays high. A later non-zero rate starts at the next second. To start with another setting, call `device.set_time_code_baud_rate` after constructing the output.

The pin carries 3.3 V logic levels, not RS-232. A packet more than 20 us late is skipped, as is one that a clock step makes due while another is being sent.

### Using a custom transport

1. Combine the [identity registers](crates/harp-device/src/identity.rs) and application handlers into one register table. Create a [session](crates/harp-device/src/session.rs) with that table. The session provides operation control and heartbeat at addresses 10 and 18.
2. Decode each controller frame with `decode_prefix` and call `Session::dispatch`. Send the returned reply, then drain `next_dump_reply` before processing another request. Resume partial sends from retained bytes to avoid applying a write twice.
3. Capture events with the [Harp clock](crates/harp-device/src/clock.rs). Check `allows_events()` before enqueueing and before sending. Drop pending events on disconnect or a discard signal. At each Harp second boundary, call `periodic_event` once to select Heartbeat or legacy Alive.

Add [timestamp and configuration handlers](crates/harp-device/src/timing.rs) and [settings handlers](crates/harp-device/src/settings.rs) for the remaining common registers. The clock starts a new second at zero ticks on an accepted seconds write. The application supplies any persistent storage and executes deferred reset actions after reply delivery.

## Host verification

[Run Toolkit Verify on Linux or WSL](docs/verify.md#virtual-device) using a virtual device with the same registers as the Pico. `harp-virtual --port` serves an existing serial port instead, including a Windows COM port.

## RP2040 verification fixture

The [fixture](crates/harp-fixture/src/lib.rs) combines the common registers with a volatile U16 scratch register at address 32 and the time code baud rate at address 33. The [Pico firmware](examples/pico/src/main.rs) runs it over RTIC and USB CDC. This development image uses an unallocated identity (0), provisional core ID RST, a zero interface hash, and development USB IDs C0DE/CAFE. It advertises the candidate 2.0.0 profile for testing. The fixture accepts an external clock on UART1 GP5. It has no nonvolatile storage or physical pulse output. Hardware qualification is pending.

The transport returns to Standby on USB suspend, deconfiguration, or DTR drop. The RP HAL can retain an IN packet or endpoint data toggle across a close or reconfiguration. Reconnect and reset qualification on physical USB remains open.

Download the `harp-pico-rp2040` artifact from the Rust workflow for the selected commit or build from the repository root. On Ubuntu install `libudev-dev` and `pkg-config` for the converter.

```sh
rustup target add thumbv6m-none-eabi
cargo build --manifest-path examples/pico/Cargo.toml --locked --release --target thumbv6m-none-eabi
cargo install elf2uf2-rs --version 2.2.0 --locked
elf2uf2-rs examples/pico/target/thumbv6m-none-eabi/release/harp-pico examples/pico/target/harp-pico.uf2
```

Follow the [Toolkit Verify procedure](docs/verify.md) with a dedicated original Raspberry Pi Pico. Confirm the image digest before flashing. The RP2350 library check does not qualify this image for Pico 2.

See [codec and dispatch verification](verification/README.md) for the deterministic host tests, Kani commands and the limits of each proof.

## Development

Install stable Rust and run these commands from the repository root.

```sh
rustup component add rustfmt clippy
rustup target add thumbv6m-none-eabi thumbv8m.main-none-eabihf
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo doc --locked --no-deps
cargo check --locked --no-default-features --target thumbv6m-none-eabi
cargo check --locked --no-default-features --target thumbv8m.main-none-eabihf
```

CI rejects any formatting difference and any Clippy warning. The root commands above do not cover the platforms and examples, which are separate workspaces. For `harp-linux` and `virtual`, run the same format, Clippy and test commands from their folders. Lint `harp-rp` for both chips from its own folder.

```sh
cd platforms/harp-rp
cargo fmt -- --check
cargo clippy --locked --target thumbv6m-none-eabi --features rp2040 -- -D warnings
cargo clippy --locked --target thumbv8m.main-none-eabihf --features rp2350 -- -D warnings
```

Include tests, applicable protocol clauses and any unverified behavior in each PR.
