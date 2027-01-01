# harp-device

This crate implements the behavior of a Harp device: registers, events, operation modes and the Harp clock. It is `no_std` and has no hardware code. Implement `Application` for your device and list its registers with `device_registers!`. Then run it with a platform such as [`harp-rp`](../../platforms/harp-rp/README.md) or [`harp-linux`](../../platforms/harp-linux/README.md). See [Building a device](../../docs/src/getting-started/installation.md), or [Custom transport](../../docs/src/getting-started/custom-transport.md) to use it without a platform.

```toml
[dependencies]
harp-device = { git = "https://github.com/bruno-f-cruz/core.rust" }
```

## Scheduled and extended requests

Set the third const argument on `runtime::Device<App, N, Q>` to reserve
space for `Q` scheduled controller requests. `N` still controls outbound
application events. `Device::SCHEDULED_CAPACITY` reports the configured
limit in firmware. Each slot reserves one ordinary frame plus its scheduling
metadata. The default is zero. The protocol proposals currently
provide no wire query for this limit.

An ordinary read or write with a future Harp timestamp waits for execution.
Past or current timestamps execute immediately. The core orders due requests
by target time, then arrival order, and captures the execution timestamp for
the reply. It interprets seconds modulo the 32-bit clock using a signed
half-range comparison. Clock corrections affect pending targets. Execution latency depends on how
often the transport polls for responses, including time spent draining
earlier replies. Queue
overflow or a duplicate address and target produces an ordinary error reply
and leaves the existing entry in place. Disconnect discards pending requests.

The experimental cancellation flag is `0x20`. Send a request with this flag
and the pending request's address, operation, and target timestamp. The
timestamp in the cancellation acknowledgement echoes the target. A miss sets
the error bit. MUTE suppresses these replies.

Declare streaming registers in `Application::EXTENDED_REGISTERS` with a
wire type, byte limit, and access. Extended writes use `0x10` in the message
type, a little-endian U32 length and a little-endian CRC-32/ISO-HDLC trailer.
The application stages chunks via the write callbacks. The core calls commit
after CRC validation and aborts on error, idle timeout, or disconnect.
Untimestamped extended writes are supported. Reads use an ordinary request
and stream the reply from a stable application source. Extended registers
are omitted from DUMP.

For a custom transport, finish the current output, drain `next_dump`, then
poll `next_response` before consuming input or sending ordinary events. Call
`take_action` after a request executes even when replies are muted. Keep each
returned chunk until sent. The Linux, Pico and ATxmega transports do this
through their normal polling loops. On Linux, use
`harp_linux::run_with_schedule::<App, Q>` to select a capacity with the
provided polling loop.
