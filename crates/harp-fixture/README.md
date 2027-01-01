# harp-fixture

`core.rust.fixture` is a small Harp device for testing the core. It has the common registers, a scratch register at address 32 and the time code baud rate at address 33. It has no `main`. Run it with the [`virtual`](../../examples/virtual/README.md) example on a computer or the [`pico`](../../examples/pico/README.md) and [`atxmega`](../../examples/atxmega/README.md) examples on hardware. Its [source](src/lib.rs) is also a short example of a device definition. Do not use its identity (0) in a real device.

## Try a scheduled write

The virtual and Pico examples reserve two pending controller requests. ATxmega
reserves one to save RAM. Read the U16 scratch register at address 32 to get the device's current Harp time from the reply.
Send a U16 write to 32 with a request timestamp about one second in the future.
An ordinary read before that time returns the old value. The write reply
arrives when the device applies the new value. To cancel a pending write, send
the same request with message type bit `0x20` set.

## Try an extended write and read

Register 34 accepts up to 1,024 copies of a single U8 value per upload. For
example, upload 512 copies of `0x5a`. The fixture stores the value and count,
so the same implementation runs on the smallest ATxmega without allocating a
large payload buffer. A mixed payload returns an error and preserves the
previous value.

Use an untimestamped extended WRITE with message type `0x12`, U32
little-endian length equal to payload size plus 7, address 34, port 255, U8
payload type `0x01`, the bytes, and a little-endian CRC-32/ISO-HDLC of the
preceding frame bytes. Expect an ordinary timestamped U32 write receipt with
that CRC. An ordinary U8 READ request to address 34 returns the stored run in
an extended reply. The [shared fixture code](src/lib.rs) shows how to declare
the register and implement staging, commit, and read callbacks.
