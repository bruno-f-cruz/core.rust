# Send the Harp Time Code

The [Harp Time Code](https://github.com/harp-tech/protocol/blob/main/TimeCode.md) sends the current Harp second as a slow serial signal. Acquisition systems that do not support Harp can record it. It is separate from the [Harp clock](clock.md), which synchronizes devices.

The pin carries 3.3 V logic levels, not RS-232.

For the optional USART output on ATxmega development boards, see the [ATxmega pin assignments](atxmega.md#pin-assignments). The [ESP32-C3 fixture](esp32.md#pin-assignments) uses a GPIO output paced by the device loop.

## Add the output

The output is optional. It needs one PIO state machine, one timer alarm and any of GPIO0 to GPIO31. It can share a PIO block with the clock output.

[!code-rust[](../../snippets/src/rp.rs#time_code)]

This snippet uses the imports of the [clock output](clock.md#generate-or-repeat-a-clock). Keep the returned value. The output stops when it is dropped.

Call `on_interrupt` on it from the interrupt of the alarm. Its priority must be higher than that of the task that owns the device, and lower than that of the clock input and output. Poll `UsbTransport` at least every 10 ms. Every 200 us is better, so that a clock correction applies before the next second.

The [Pico example](https://github.com/bruno-f-cruz/core.rust/blob/main/examples/pico/src/main.rs) shows the complete wiring. Build it with its `time-code` feature to send on GP9.

Each packet starts at the beginning of the second it encodes. The output follows the device's time whether or not the device is synchronized.

## Change the baud rate at runtime

The rate starts at 1000 baud. It can be 100 to 10000 baud, or 0 to turn the output off.

The core has no register for this, so add your own. The test device has this one at address 33:

[!code-rust[](../../../crates/harp-fixture/src/lib.rs#time_code_baud)]

Replace `Scratch` with your application and add the register to your table, as in [Add registers and events](registers.md). The register rejects other rates. It also rejects every write if the device has no time code output.

- A new rate applies from the next packet. A packet that is being sent finishes unchanged.
- After 0, the pin stays high.
- When you set a rate again after 0, sending starts at the next second.

## What to watch out for

A packet is skipped if it would start more than 20 us late. It is also skipped if a change of the device time makes it due while another is being sent. The receiver should accept a missing second.
