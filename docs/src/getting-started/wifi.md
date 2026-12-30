# Connect a device over Wi-Fi

The Pico 2 W and ESP32-C3 Wi-Fi examples run the shared `core.rust.fixture` over TCP. They join a 2.4 GHz WPA2-Personal access point, get an IPv4 address through DHCP, and listen on TCP port 4000. The firmware accepts one controller at a time and sends ordinary Harp frames, including replies, register dumps and events.

These examples use Embassy for networking and radio scheduling. The portable Harp core has no Embassy dependency. The examples use free-running device time. Wired synchronization and clock outputs are available through their respective wired platform implementations.

## Build

Flashing replaces the application currently on the board. Reflash its original image to restore it.

From the repository root, install both Rust targets and fetch the pinned CYW43 assets for Pico 2 W.

```sh
rustup target add thumbv8m.main-none-eabihf riscv32imc-unknown-none-elf
examples/pico2w-wifi/fetch-firmware.sh
```

The SSID and password are compiled into the image. The default test network is named `harp-fixture` with the password `harp-test-only`. For another network, set `HARP_WIFI_SSID` and `HARP_WIFI_PASSWORD` in your local build environment. The image contains those credentials, so build credentials-bearing images locally and keep them private.

### Pico 2 W

```sh
cd examples/pico2w-wifi
cargo build --release --locked --target thumbv8m.main-none-eabihf
```

To flash over USB, hold BOOTSEL while connecting the Pico. Run the command below from the example directory.

```sh
picotool load -x -t elf target/thumbv8m.main-none-eabihf/release/harp-pico2w-wifi
```

### ESP32-C3

From the repository root, build the ESP32-C3 example and flash it through its serial download port. Substitute the serial port of your board for `COM3`.

```sh
cd examples/esp32c3-wifi
cargo build --release --locked --target riscv32imc-unknown-none-elf
espflash flash --chip esp32c3 --port COM3 target/riscv32imc-unknown-none-elf/release/harp-esp32c3-wifi
```

## Connect and test

Find the device address in your DHCP lease table. Use an isolated test network. The connection carries plaintext Harp messages and any client that reaches port 4000 can send register writes.

Read WhoAmI and write and read back the U16 scratch register at address 32. To receive heartbeat, write U8 `0x05` to operation control at address 10. The device starts in Standby and returns to Standby on disconnect. If replies were muted, write `0x04` and retry a register read.

For a raw identity check with a TCP client, replace the sample address below with the DHCP address of your device.

```sh
python3 - 192.0.2.10 <<'PY'
import socket
import sys

with socket.create_connection((sys.argv[1], 4000), timeout=3) as link:
    link.sendall(bytes.fromhex("01 04 00 ff 02 06"))
    reply = link.makefile("rb")
    header = reply.read(2)
    assert len(header) == 2, "incomplete Harp header"
    frame = header + reply.read(header[1])
    assert len(frame) == 14 and frame[:5] == bytes.fromhex("01 0c 00 ff 12")
    assert sum(frame[:-1]) % 256 == frame[-1]
    print("WhoAmI", int.from_bytes(frame[11:13], "little"))
PY
```

Both examples cross-compile. Association, reconnect, and Harp traffic over physical Wi-Fi still need testing on each board.
