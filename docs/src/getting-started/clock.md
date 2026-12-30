# Follow, generate or repeat the Harp clock

Harp devices share a clock signal so that their timestamps agree. With `harp-rp`, a device can follow that signal, generate it, or copy it to other devices. A [virtual device](linux.md) has no clock pins.

The pins carry 3.3 V logic levels. Add the driver or isolator that your clock connector needs.

For ATxmega clock input and optional output wiring, see the [ATxmega guide](atxmega.md). For ESP32-C3, see the [clock pins and output options](esp32.md#pin-assignments).

## Generate or repeat a clock

The output is optional. A device has one only if you create a `ClockOutput`. It needs one state machine of a PIO block, one timer alarm and any of GPIO0 to GPIO31. This function puts it on GPIO8 of an RP2040:

[!code-rust[](../../snippets/src/rp.rs#clock)]

Keep the returned value. The output stops when it is dropped. The `sync` argument is the [clock input](#follow-a-clock).

Call `on_interrupt` on the output from the interrupt of the alarm, at higher priority than the task that owns the device:

| Alarm | RP2040 interrupt | RP2350 interrupt |
| --- | --- | --- |
| 0 | `TIMER_IRQ_0` | `TIMER0_IRQ_0` |
| 1 | `TIMER_IRQ_1` | `TIMER0_IRQ_1` |
| 2 | `TIMER_IRQ_2` | `TIMER0_IRQ_2` |

Also poll `UsbTransport` at least every 10 ms, since that supplies the next message to send. The [Pico example](https://github.com/bruno-f-cruz/core.rust/blob/main/examples/pico/src/main.rs) shows the complete wiring. Build it with its `clock-output` feature to generate the clock on GP8.

- **Generate** sends the device's own time. The device ignores the clock input and always reports that it is synchronized.
- **Repeat** copies the clock input to the output within about 1 us, including any noise on it.
- **Off** sends nothing. The pin stays high.

## Change the role at runtime

The controller selects the role by writing `R_CLOCK_CONFIG` (address 14, U8). You do not need to add code for this.

| Write | Result |
| --- | --- |
| `0x00` | Output off |
| `0x01` | Repeat. Also allows writes to the device time. |
| `0x02` | Generate |

Bits 6 and 7 unlock and lock writes to the device time. Always send the role with them. For example, `0x80` locks the time and **turns the output off**. `0x82` locks it and generates the clock.

The role returns to the one in your code after a restart. A device without a clock output ignores the role and reports that it has no such capability.

## Follow a clock

`SyncReceiver` uses UART1 and accepts GPIO5, GPIO9, GPIO21 or GPIO25.

[!code-rust[](../../snippets/src/rp.rs#sync)]

Call `on_interrupt` on it from `UART1_IRQ`, at high priority. `UsbTransport` applies the received time to the device. The heartbeat reports the device as synchronized until 2 s pass without a valid message.
