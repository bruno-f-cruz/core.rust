# Use a custom transport

A transport moves bytes between a [`Device`](../api/harp_device/runtime/struct.Device.html) and its controller. `harp-rp` provides one for USB, [`harp-atxmega`](atxmega.md) and [`harp-esp32`](esp32.md) use MCU UARTs, and `harp-linux` serves serial ports on a computer. Write your own for another link or another chip. It needs only the `harp-device` crate and a microsecond counter.

## The loop

This example serves a device over TCP:

[!code-rust[](../../snippets/src/bin/tcp.rs#serve)]

Keep these rules in any transport:

1. Send the reply from `receive`, then every frame from `next_dump`, before you pass in another byte or send an event.
2. Execute an action from `take_action` only after its reply has been sent.
3. Send each frame completely. If the link accepts only a part, keep the frame and continue from where it stopped. Do not pass the request to `receive` again, because that would apply a write twice.
4. Take every time from the same free-running microsecond counter.
5. Call `disconnect_at` when the controller goes away, and drop any frame that was not sent.

The caller handles the last one here:

[!code-rust[](../../snippets/src/bin/tcp.rs#main)]

`Scratch` is the test device. Use your own application in its place.

This example has no access control, so it listens only on the local computer. `write_all` blocks while the controller is not reading. Firmware should instead keep the unsent bytes and return to its other work.

On a chip with its own clock hardware, pass received clock messages to [`synchronize`](../api/harp_device/runtime/struct.Device.html#method.synchronize) and send those from [`next_clock_frame`](../api/harp_device/runtime/struct.Device.html#method.next_clock_frame).

## Without `Device`

`Device` cannot store settings and always uses its own event queue. If you need something else, use the parts it is made of:

1. Combine the registers from [`identity`](../api/harp_device/identity/index.html), [`timing`](../api/harp_device/timing/index.html) and [`settings`](../api/harp_device/settings/index.html) with your own in one table. Create a [`Session`](../api/harp_device/session/struct.Session.html) with it. The session adds the operation control and heartbeat registers, at addresses 10 and 18.
2. Decode each request with [`decode_prefix`](../api/harp_protocol/fn.decode_prefix.html) and pass it to `Session::dispatch`. Send the reply, then the frames from `next_dump_reply`.
3. Take timestamps from [`ClockRegisters::capture`](../api/harp_device/timing/struct.ClockRegisters.html#method.capture). Check `operation().allows_events()` before you queue an event and before you send it. Drop waiting events when the session returns `Discard`.
4. At each new Harp second, call [`periodic_event`](../api/harp_device/operation/struct.OperationControl.html#method.periodic_event) once.
5. To store settings, implement [`Storage`](../api/harp_device/settings/trait.Storage.html). Each save must be complete or have no effect, even if power fails. Execute a reset action only after its reply has been sent.
