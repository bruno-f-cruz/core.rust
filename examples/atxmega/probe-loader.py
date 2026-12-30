#!/usr/bin/env python3
"""Read the resident Harp ATxmega bootloader's flash page size over USB."""

import argparse
import struct
import time

import serial


def page_size(port, stop_at):
    header = bytes((1, 2, 3, 0x66, 0))
    command = header + bytes(8)
    command += struct.pack("<H", sum(command))
    while time.monotonic() < stop_at:
        try:
            with serial.Serial(port, 1_000_000, timeout=0.15, write_timeout=0.15) as link:
                link.reset_input_buffer()
                while time.monotonic() < stop_at:
                    link.write(command)
                    reply = link.read(len(command))
                    if len(reply) != len(command) or not reply.startswith(header):
                        continue
                    size, checksum = struct.unpack_from("<IH", reply, 9)
                    if checksum == sum(reply[:-2]) and size in (256, 512):
                        return size
        except serial.SerialException:
            # A USB-powered board can momentarily lose its port as it resets.
            time.sleep(0.1)
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("port", help="serial device name, such as COM3 or /dev/ttyUSB0")
    args = parser.parse_args()
    print("Waiting up to 15 seconds for a bootloader reply. Reset the test board now.", flush=True)
    size = page_size(args.port, time.monotonic() + 15)
    if size is None:
        parser.exit(1, "No valid bootloader reply. Confirm the port and retry at reset.\n")
    print(f"Harp ATxmega bootloader replied with a {size}-byte flash page size.")


if __name__ == "__main__":
    main()
