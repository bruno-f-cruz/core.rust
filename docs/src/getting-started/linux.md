# Run a device on Linux

The [harp-linux](../api/harp_linux/index.html) crate runs any device on a computer, with the same core as the firmware. Use it to develop registers and events, or to test a client without hardware.

## Try the test device

From the root of this repository:

```sh
cargo run --manifest-path examples/virtual/Cargo.toml -- --link /tmp/harp
```

Open `/tmp/harp` in a Harp client. Ctrl+C stops the device and removes the link. The device has the common registers, a U16 scratch register at address 32 and the time code baud rate at address 33.

Without `--link`, the program prints a path under `/dev/pts`. Prefer `--link`: a client that is killed can leave the port locked. The device then creates a new port and updates the link.

## Clients that need an adapter

A Linux virtual port has no DTR line. .NET clients that enable DTR fail to open it, with "Inappropriate ioctl for device". Harp.Toolkit is one of them. Other .NET clients may be affected too. Clients that ignore the error, such as pyserial, work as they are.

The repository has a small adapter, [pty-modem.c](https://github.com/bruno-f-cruz/rust-core/blob/main/examples/virtual/pty-modem.c), that answers the DTR requests for one port. It does not change the data and installs nothing. Build it, then start the client with it. This runs Harp.Toolkit Verify against `/tmp/harp`:

```sh
dotnet tool restore
cc -shared -fPIC -o /tmp/pty-modem.so examples/virtual/pty-modem.c
HARP_VERIFY_PTY=/tmp/harp LD_PRELOAD=/tmp/pty-modem.so dotnet tool run harp.toolkit -- verify --port /tmp/harp --prerelease
```

Verify reports a failure for the WhoAmI of the test device, because it is 0. For another client, replace the part from `dotnet` on. `HARP_VERIFY_PTY` must name the port that the client opens.

**Use the adapter only with virtual ports. Never use it with a physical device**, which has a real DTR line.

## Run your own device

```rust
{{#include ../../snippets/src/bin/first-device.rs:main}}
```

The last argument is called about once per millisecond. Read inputs and send events there, as shown in [Add registers and events](registers.md). To control the loop yourself, call [`Port::poll`](../api/harp_linux/struct.Port.html#method.poll) instead of `run`.

## Differences from hardware

- The device has no pins. It has no clock input or output and no time code output, and it never reports that it is synchronized.
- Closing the port returns the device to Standby. A client that reopens it within about 1 ms can go unnoticed.
- A reset restarts the device but keeps the port open. A real device disappears from USB.
- A request for the bootloader ends the program.
- Timing depends on the computer. Do not use a virtual device to measure latency.

## Use an existing serial port

[`Port::open`](../api/harp_linux/struct.Port.html#method.open) serves the device on a serial port that already exists, also on Windows. The test device does this with `--port`. It cannot tell when the client closes the other end, so the device keeps its mode until the client changes it.
