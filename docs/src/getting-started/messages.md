# Add scheduled and extended messages

Start with [a first device](installation.md) that has a writable register. This guide uses the shared fixture's U16 scratch register at address 32 for scheduled writes and adds a streaming U8 register at address 34. The [same application](https://github.com/bruno-f-cruz/core.rust/blob/main/crates/harp-fixture/src/lib.rs) runs on Linux, Pico, and ATxmega.

## Schedule a register write

Choose how many future controller requests the device can keep in RAM. The third const argument of [`Device<App, N, Q>`](../api/harp_device/runtime/struct.Device.html) sets this capacity. Each slot reserves space for an ordinary frame plus metadata. The default is zero. The second argument, `N`, sets the number of outbound application events.

The Pico fixture uses this alias, with `SCHEDULED_CAPACITY` set to two.

[!code-rust[](../../../crates/harp-fixture/src/lib.rs#scheduled_device)]

- On [Linux](linux.md), pass the capacity to [`run_with_schedule::<App, Q>`](../api/harp_linux/fn.run_with_schedule.html).
- On [Pico](pico.md), use the device type with your chosen capacity in the task that polls USB.
- On [ATxmega](atxmega.md), construct the device with your chosen capacity in the initializer passed to `harp_atxmega::run`. The fixture uses one slot to save RAM.

Use your existing register handlers. A controller schedules a normal read or write by adding a future Harp timestamp. The core calls the handler when the request is due and timestamps the reply at execution. It uses the current Harp clock mapping, including synchronization updates. If the queue is full, a new request gets an error reply and the queued requests stay in place.

To try it, read register 32 and take the current Harp time from the reply. Send a write with a target about one second later, then immediately read the register again. The read should return the old value. When the write is due, its reply should show the new value. To cancel a pending write, resend it with the proposed cancellation bit `0x20` set in the message type. The address, operation, and target timestamp must match.

## Add a streaming register

Declare an extended register in [`Application::EXTENDED_REGISTERS`](../api/harp_device/runtime/trait.Application.html#associatedconstant.EXTENDED_REGISTERS). Give it its own address, payload type, maximum size in bytes, and access permissions. It stays out of the ordinary register table and register dumps.

In this example, the upload represents a run of identical bytes. The fixture only needs to store the byte and count, so it can exercise long transfers on the smallest supported AVR.

[!code-rust[](../../../crates/harp-fixture/src/lib.rs#extended_state)]

Add the declaration and callbacks inside your `impl Application`. This example uses `ExtendedRegister` from `harp_device::runtime` and `PayloadType` from `harp_protocol`. Its `EXTENDED_CAPACITY` is 1,024 bytes.

[!code-rust[](../../../crates/harp-fixture/src/lib.rs#extended_register)]

In your own application, `write_extended_chunk` can stage bytes in RAM or write to a temporary file. The core calls `commit_extended_write` after it validates the frame CRC. Implement `abort_extended_write` if the staging destination needs cleanup after a failed write or a disconnect. Keep the read source stable until `end_extended_read`; the core asks for each portion by byte offset.

To try the example, send an untimestamped extended WRITE with 512 copies of `0x5a` to address 34. Use port 255 and payload type U8. The device replies with an ordinary timestamped U32 containing the frame CRC. Then send an ordinary READ request to address 34 with an empty payload. The device streams the 512 bytes back in an extended reply. The [extended header codec](../api/harp_protocol/extended/struct.Header.html) and [CRC implementation](../api/harp_protocol/extended/struct.Crc32.html) describe the framing used by the core. Use a client that supports that format. The controller can schedule the ordinary read that starts this reply. Extended writes currently require untimestamped requests.

## Poll a custom transport

The standard transports already poll for due requests and stream outgoing data. In a custom transport, finish sending the current reply and drain any register dump before polling [`next_response`](../api/harp_device/runtime/struct.Device.html#method.next_response). Send each returned chunk completely before accepting more input or sending events. Poll even when input is idle so scheduled requests can run. [Custom transport](custom-transport.md) covers the rest of the device loop.
