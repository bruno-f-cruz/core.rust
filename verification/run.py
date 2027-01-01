#!/usr/bin/env python3
"""Run wire, burst, and Toolkit checks on the virtual and selected fixture devices."""

import argparse
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
VIRTUAL = ROOT / "examples" / "virtual"
BURST = ROOT / "verification" / "burst" / "burst.csproj"
OUTPUT = ROOT / "target" / "verify"


def request(fd, kind, address, payload=b""):
    packet = bytearray((kind, 4 + len(payload), address, 255, 2)) + payload
    packet.append(sum(packet) & 255)
    os.write(fd, packet)
    deadline = time.monotonic() + 3
    buf = bytearray()
    while time.monotonic() < deadline:
        if not select.select([fd], [], [], max(0, deadline - time.monotonic()))[0]:
            break
        buf.extend(os.read(fd, 512))
        while len(buf) >= 2 and len(buf) >= buf[1] + 2:
            frame = bytes(buf[:buf[1] + 2])
            del buf[:len(frame)]
            if len(frame) < 6 or sum(frame[:-1]) & 255 != frame[-1]:
                raise RuntimeError(f"invalid response: {frame.hex()}")
            if frame[0] & 7 == 3:
                continue
            if frame[0] != kind or frame[2:4] != bytes((address, 255)) or frame[4] != 0x12:
                raise RuntimeError(f"unexpected response: {frame.hex()}")
            return frame[11:-1]
    raise RuntimeError(f"timeout waiting for register {address}")


def smoke_test(port):
    fd = os.open(port, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
    try:
        if request(fd, 1, 0) != b"\x00\x00":
            raise RuntimeError("unexpected WhoAmI")
        value = b"\x34\x12"
        if request(fd, 2, 32, value) != value or request(fd, 1, 32) != value:
            raise RuntimeError("scratch register round trip failed")
        if request(fd, 2, 32, bytes(2)) != bytes(2):
            raise RuntimeError("scratch register restore failed")
    finally:
        os.close(fd)
    print("Virtual wire smoke test passed", flush=True)


def check_device(label, port, rounds, env):
    burst_log = OUTPUT / f"{label}-burst.log"
    with burst_log.open("w") as log:
        try:
            subprocess.run(
                ["dotnet", "run", "--project", str(BURST), "--", str(port),
                 "--rounds", str(rounds)],
                cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT,
                timeout=120, check=True,
            )
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
            raise RuntimeError(f"{label}: burst test failed; see {burst_log}") from error
    print(f"{label}: burst test passed; log: {burst_log}", flush=True)

    report = OUTPUT / f"{label}.html"
    report.unlink(missing_ok=True)
    verify_log = OUTPUT / f"{label}-verify.log"
    with verify_log.open("w") as log:
        result = subprocess.run(
            ["dotnet", "tool", "run", "harp.toolkit", "--", "verify", "--port",
             str(port), "--prerelease", "--report", str(report)],
            cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=300,
        )
    (OUTPUT / f"{label}-verify-exit-code.txt").write_text(f"{result.returncode}\n")
    if result.returncode not in (0, 1):
        raise RuntimeError(f"{label}: unexpected Toolkit exit status; see {verify_log}")
    if not report.is_file() or report.stat().st_size == 0:
        raise RuntimeError(f"{label}: Toolkit did not produce a report; see {verify_log}")
    html = report.read_text(encoding="utf-8")
    if "Verification incomplete." in html or "</html>" not in html:
        raise RuntimeError(f"{label}: Toolkit produced an incomplete report; see {verify_log}")
    print(f"{label}: Toolkit report: {report} (findings are informational)", flush=True)


def check_virtual():
    subprocess.run(
        ["cargo", "build", "--locked", "--manifest-path", str(VIRTUAL / "Cargo.toml")],
        cwd=ROOT, check=True,
    )
    with tempfile.TemporaryDirectory(prefix="harp-pty-") as temp:
        modem = Path(temp) / "pty-modem.so"
        subprocess.run(
            ["cc", "-shared", "-fPIC", "-Wall", "-Werror", "-o", str(modem),
             str(VIRTUAL / "pty-modem.c")], check=True,
        )
        port = Path(temp) / "port"
        with (OUTPUT / "virtual-device.log").open("w") as log:
            device = subprocess.Popen(
                [str(VIRTUAL / "target/debug/harp-virtual"), "--link", str(port)],
                cwd=ROOT, stdout=log, stderr=subprocess.STDOUT,
            )
            try:
                deadline = time.monotonic() + 5
                while not port.exists():
                    if device.poll() is not None or time.monotonic() >= deadline:
                        raise RuntimeError("virtual device failed to start; see virtual-device.log")
                    time.sleep(0.05)
                smoke_test(port)
                # PTYs have no DTR/RTS; the adapter models those lines for Toolkit.
                env = dict(os.environ, LD_PRELOAD=str(modem), HARP_VERIFY_PTY=str(port))
                check_device("virtual", port, 1, env)
                if device.poll() is not None:
                    raise RuntimeError("virtual device exited during verification")
            finally:
                if device.poll() is None:
                    device.terminate()
                    try:
                        device.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        device.kill()
                        device.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pico", help="serial port of a Pico fixture")
    parser.add_argument("--atxmega", help="serial port of an ATxmega fixture")
    parser.add_argument("--no-virtual", action="store_true", help="skip the Linux virtual device")
    args = parser.parse_args()
    if args.no_virtual and not (args.pico or args.atxmega):
        parser.error("--no-virtual requires at least one board port")
    if not args.no_virtual and sys.platform != "linux":
        parser.error("the virtual device needs Linux; use --no-virtual with board ports")

    OUTPUT.mkdir(parents=True, exist_ok=True)
    subprocess.run(["dotnet", "tool", "restore"], cwd=ROOT, check=True)
    if not args.no_virtual:
        check_virtual()
    for label, port in (("pico", args.pico), ("atxmega", args.atxmega)):
        if port:
            check_device(label, port, 10, os.environ.copy())


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
        print(f"verification failed: {error}", file=sys.stderr)
        sys.exit(1)
