#!/usr/bin/env python3
"""Run an independent wire smoke test and Toolkit Verify against the host fixture (Linux)."""

import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time
import tty

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "target" / "verify"
REPORT = OUTPUT / "host.html"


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
    for name in ("host.html", "host.log", "host-verify.log", "host-verify-exit-code.txt"):
        (OUTPUT / name).unlink(missing_ok=True)
    bridge = host = None
    fd = None
    with tempfile.TemporaryDirectory(prefix="harp-pty-") as temp:
        modem = Path(temp) / "pty-modem.so"
        subprocess.run(
            ["cc", "-shared", "-fPIC", "-Wall", "-Werror", "-o", str(modem),
             str(ROOT / "scripts/pty-modem.c")],
            check=True,
        )
        device = Path(temp) / "device"
        client = Path(temp) / "client"
        try:
            bridge = subprocess.Popen(
                ["socat", f"pty,raw,echo=0,link={device}", f"pty,raw,echo=0,link={client}"],
                stdout=subprocess.DEVNULL,
            )
            deadline = time.monotonic() + 5
            while not (device.exists() and client.exists()):
                if bridge.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("socat did not create the PTY pair")
                time.sleep(0.05)
            with (OUTPUT / "host.log").open("w") as host_log:
                host = subprocess.Popen(
                    [str(ROOT / "tools/harp-host/target/debug/harp-host"), "--port", str(device)],
                    cwd=ROOT, stdout=host_log, stderr=subprocess.STDOUT,
                )
                fd = os.open(client, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
                # Keep a slave descriptor open across Verify's probe and reconnect.
                tty.setraw(fd)
                deadline = time.monotonic() + 5
                while "fixture listening" not in (OUTPUT / "host.log").read_text():
                    if host.poll() is not None or time.monotonic() >= deadline:
                        raise RuntimeError("host failed to start; see host.log")
                    time.sleep(0.05)
                if request(fd, 1, 0) != b"\x00\x00":
                    raise RuntimeError("unexpected WhoAmI")
                value = b"\x34\x12"
                if request(fd, 2, 32, value) != value or request(fd, 1, 32) != value:
                    raise RuntimeError("scratch register round trip failed")
                if request(fd, 2, 32, bytes(2)) != bytes(2):
                    raise RuntimeError("scratch register restore failed")
                print("Identity and scratch round trip passed", flush=True)
                command = [
                    "dotnet", "tool", "run", "harp.toolkit", "--", "verify",
                    "--port", str(client), "--prerelease", "--report", str(REPORT),
                ]
                with (OUTPUT / "host-verify.log").open("w") as log:
                    try:
                        # Only the test controller needs emulated DTR/RTS.
                        env = dict(os.environ, LD_PRELOAD=str(modem), HARP_VERIFY_PTY=str(client))
                        result = subprocess.run(
                            command, cwd=ROOT, env=env, stdout=log,
                            stderr=subprocess.STDOUT, timeout=300,
                        )
                    except subprocess.TimeoutExpired as exc:
                        raise RuntimeError("Toolkit Verify timed out; see host-verify.log") from exc
                (OUTPUT / "host-verify-exit-code.txt").write_text(f"{result.returncode}\n")
                print(f"Toolkit Verify exit code: {result.returncode}; log: {OUTPUT / 'host-verify.log'}")
                if host.poll() is not None:
                    raise RuntimeError(f"host exited during Verify ({host.returncode}); see host.log")
                if result.returncode not in (0, 1):
                    raise RuntimeError("unexpected Verify exit status")
                if not REPORT.is_file() or REPORT.stat().st_size == 0:
                    raise RuntimeError("Toolkit Verify did not produce a report; see host-verify.log")
                html = REPORT.read_text(encoding="utf-8")
                if "Verification incomplete." in html or "</html>" not in html:
                    raise RuntimeError("Toolkit Verify aborted or produced an incomplete report")
                print(f"Report: {REPORT} (Verify findings are informational)")
        finally:
            if fd is not None:
                os.close(fd)
            stop(host)
            stop(bridge)


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"verification failed: {error}", file=sys.stderr)
        sys.exit(1)
