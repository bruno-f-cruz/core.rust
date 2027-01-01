# Add registers and events

This article extends the [first device](installation.md) with a register that rejects bad values and with events that are sent every 10 ms. It also needs the `harp-protocol` crate:

```toml
harp-protocol = { git = "https://github.com/bruno-f-cruz/core.rust" }
```

## Registers

[!code-rust[](../../snippets/src/bin/events.rs#imports)]

[!code-rust[](../../snippets/src/bin/events.rs#registers)]

- A register holds one integer or `f32`, or a fixed-size array of them.
- A write returns the value that was applied. Return `Applied::error()` to reject it.
- Keep registers readable, even those that mainly send events. Harp registers are readable by default.
- Handlers run between messages. Do not wait inside one. Start long work there and finish it in the service function below.

## Events

List the events of the device in an enum. `encode` chooses the register address for each one.

[!code-rust[](../../snippets/src/bin/events.rs#message)]

Then name that enum in the application and add the registers:

[!code-rust[](../../snippets/src/bin/events.rs#application)]

The controller chooses the mode. A device starts in Standby, where it sends no events. It returns to Standby when the controller disconnects.

## Send events

[!code-rust[](../../snippets/src/bin/events.rs#service)]

`read_level` and `read_axes` stand for your own code. Call `service` from the service function of the platform:

[!code-rust[](../../snippets/src/bin/events.rs#main)]

In firmware, call [`Device::service`](../api/harp_device/runtime/struct.Device.html#method.service) from the task that owns the device:

[!code-rust[](../../snippets/src/rp.rs#service)]

## What to watch out for

- Events get the time of the service call. If a peripheral captured the value earlier, use `events.at(timestamp).send(..)`.
- `after` sets the earliest time to send. The event can leave later if the link is busy.
- The queue holds 64 messages by default, shared by immediate and delayed ones. When it is full, `send` returns an error and [`dropped_events`](../api/harp_device/runtime/struct.Device.html#method.dropped_events) increases.
- Leaving Active mode clears the queue.
- [`Interval`](../api/harp_device/messages/struct.Interval.html) reports one tick after a delay, even if several were missed.
- Harp time can move backward when the device synchronizes or the controller sets the clock. Measure durations with `now_us`.

The [Hobgoblin prototype](https://github.com/bruno-f-cruz/device.hobgoblin/tree/feat/rust-firmware/firmware/rust) is a larger device. It shows what code generated from a `device.yml` could look like, but its bindings are written by hand.

To run a controller request at a future Harp timestamp or stream a payload that exceeds ordinary frame capacity, see [Add scheduled and extended messages](messages.md).
