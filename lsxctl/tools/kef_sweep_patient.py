#!/usr/bin/env python3
"""Patient one-shot register sweeper for KEF LSX TCP 50001.

Loops trying to connect (no data-less probing beyond the connect itself); the moment a
connection is accepted it runs the full GET sweep on that single socket and saves the
result to JSON. Run it BEFORE power-cycling the speaker so it catches the first open
window during boot.

Usage: python3 kef_sweep_patient.py <host> <out.json> [minutes]
"""
import json
import socket
import sys
import time

REGS = [
    0x10, 0x17, 0x20, 0x25, 0x28, 0x29, 0x30, 0x31,
    0x21, 0x22, 0x23, 0x24, 0x26, 0x27,
    0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x32, 0x33,
]


def crc8(data: bytes) -> int:
    crc = 0
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = ((crc << 1) ^ 0x07) & 0xFF if crc & 0x80 else (crc << 1) & 0xFF
    return crc


def recv_frame(sock, timeout=2.0):
    sock.settimeout(timeout)
    buf = b""
    while True:
        try:
            chunk = sock.recv(256)
        except socket.timeout:
            return None
        if not chunk:
            return None
        buf += chunk
        i = 0
        while i < len(buf):
            if buf[i] != 0x52:
                i += 1
                continue
            if i + 3 > len(buf):
                break
            reg, ln = buf[i + 1], buf[i + 2]
            if ln == 0xFF:
                return reg, b""
            if ln < 0x80:
                i += 1
                continue
            plen = ln - 0x80
            if len(buf) < i + 3 + plen + 1:
                break
            return reg, buf[i + 3 : i + 3 + plen]
        buf = buf[i:]


def main():
    host = sys.argv[1] if len(sys.argv) > 1 else "192.168.1.101"
    out = sys.argv[2] if len(sys.argv) > 2 else "/opt/data/kef-lsx/firmware/analysis/register_sweep.json"
    minutes = float(sys.argv[3]) if len(sys.argv) > 3 else 20.0

    deadline = time.time() + minutes * 60
    sock = None
    tries = 0
    while time.time() < deadline:
        tries += 1
        try:
            sock = socket.create_connection((host, 50001), timeout=1.0)
            break
        except OSError:
            time.sleep(0.6)
    if sock is None:
        print(f"FAILED: no accepted connection in {minutes} min ({tries} tries)")
        return 1

    print(f"connected after {tries} tries at {time.strftime('%H:%M:%S')}", flush=True)
    sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    result = {"at": time.strftime("%Y-%m-%d %H:%M:%S"), "host": host, "regs": {}}
    for reg in REGS:
        try:
            sock.sendall(bytes([0x47, reg, 0x80]))
        except OSError as e:
            result["regs"][f"0x{reg:02x}"] = {"error": f"send: {e}"}
            break
        fr = recv_frame(sock, 2.0)
        if fr is None:
            result["regs"][f"0x{reg:02x}"] = {"error": "no reply"}
            continue
        r, payload = fr
        if r == 0x12:
            result["regs"][f"0x{reg:02x}"] = {"status": "unsupported"}
        elif r == 0x11:
            result["regs"][f"0x{reg:02x}"] = {"status": "ack-no-data"}
        elif r == reg:
            result["regs"][f"0x{reg:02x}"] = {
                "hex": payload.hex(),
                "ascii": payload.decode("latin-1"),
            }
        else:
            result["regs"][f"0x{reg:02x}"] = {"reply_reg": f"0x{r:02x}", "hex": payload.hex()}
    try:
        sock.close()
    except OSError:
        pass
    with open(out, "w") as f:
        json.dump(result, f, indent=1)
    print("SWEEP_DONE", out, flush=True)
    for k, v in result["regs"].items():
        print(f"  {k}: {v}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
