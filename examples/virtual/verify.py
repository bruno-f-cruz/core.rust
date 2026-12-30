#!/usr/bin/env python3
"""Run an independent wire smoke test and Toolkit Verify against the virtual device (Linux)."""

import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
OUTPUT = ROOT / "target" / "verify"
REPORT = OUTPUT / "virtual.html"


def stop(process):
    if process and process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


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


def main():
    OUTPUT.mkdir(parents=True, exist_ok=True)
    for name in ("virtual.html", "device.log", "verify.log", "verify-exit-code.txt"):
        (OUTPUT / name).unlink(missing_ok=True)
    device = None
    fd = None
    with tempfile.TemporaryDirectory(prefix="harp-pty-") as temp:
        modem = Path(temp) / "pty-modem.so"
        subprocess.run(
            ["cc", "-shared", "-fPIC", "-Wall", "-Werror", "-o", str(modem),
             str(HERE / "pty-modem.c")],
            check=True,
        )
        port = Path(temp) / "port"
        try:
            with (OUTPUT / "device.log").open("w") as device_log:
                device = subprocess.Popen(
                    [str(HERE / "target/debug/harp-virtual"), "--link", str(port)],
                    cwd=ROOT, stdout=device_log, stderr=subprocess.STDOUT,
                )
                deadline = time.monotonic() + 5
                while not port.exists():
                    if device.poll() is not None or time.monotonic() >= deadline:
                        raise RuntimeError("device failed to start; see device.log")
                    time.sleep(0.05)
                fd = os.open(port, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
                if request(fd, 1, 0) != b"\x00\x00":
                    raise RuntimeError("unexpected WhoAmI")
                value = b"\x34\x12"
                if request(fd, 2, 32, value) != value or request(fd, 1, 32) != value:
                    raise RuntimeError("scratch register round trip failed")
                if request(fd, 2, 32, bytes(2)) != bytes(2):
                    raise RuntimeError("scratch register restore failed")
                os.close(fd)
                fd = None
                print("Identity and scratch round trip passed", flush=True)
                command = [
                    "dotnet", "tool", "run", "harp.toolkit", "--", "verify",
                    "--port", str(port), "--prerelease", "--report", str(REPORT),
                ]
                with (OUTPUT / "verify.log").open("w") as log:
                    try:
                        # The Toolkit requires DTR/RTS, which PTYs lack.
                        env = dict(os.environ, LD_PRELOAD=str(modem), HARP_VERIFY_PTY=str(port))
                        result = subprocess.run(
                            command, cwd=ROOT, env=env, stdout=log,
                            stderr=subprocess.STDOUT, timeout=300,
                        )
                    except subprocess.TimeoutExpired as exc:
                        raise RuntimeError("Toolkit Verify timed out; see verify.log") from exc
                (OUTPUT / "verify-exit-code.txt").write_text(f"{result.returncode}\n")
                print(f"Toolkit Verify exit code: {result.returncode}; log: {OUTPUT / 'verify.log'}")
                if device.poll() is not None:
                    raise RuntimeError(f"device exited during Verify ({device.returncode}); see device.log")
                if result.returncode not in (0, 1):
                    raise RuntimeError("unexpected Verify exit status")
                if not REPORT.is_file() or REPORT.stat().st_size == 0:
                    raise RuntimeError("Toolkit Verify did not produce a report; see verify.log")
                html = REPORT.read_text(encoding="utf-8")
                if "Verification incomplete." in html or "</html>" not in html:
                    raise RuntimeError("Toolkit Verify aborted or produced an incomplete report")
                print(f"Report: {REPORT} (Verify findings are informational)")
        finally:
            if fd is not None:
                os.close(fd)
            stop(device)


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"verification failed: {error}", file=sys.stderr)
        sys.exit(1)
