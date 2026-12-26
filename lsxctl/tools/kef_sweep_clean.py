#!/usr/bin/env python3
"""Clean sequential register sweep with reply matching (tolerates slow/lagged replies).

Sends one GET at a time; waits for a frame whose register equals the requested one
(other frames are recorded as stray and skipped). Single connection, patient connect.

Usage: python3 kef_sweep_clean.py <host> <out.json> [seconds_to_keep_trying]
"""
import json
import socket
import sys
import time

REGS = [
    0x10, 0x17, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29,
    0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32,
]


def read_frames(sock, timeout):
    """Read what arrives within `timeout`; return list of (reg, payload)."""
    sock.settimeout(timeout)
    buf = b""
    frames = []
    while True:
        try:
            chunk = sock.recv(512)
        except socket.timeout:
            break
        if not chunk:
            break
        buf += chunk
        i = 0
        while i + 3 <= len(buf):
            if buf[i] != 0x52:
                i += 1
                continue
            reg, ln = buf[i + 1], buf[i + 2]
            if ln == 0xFF:
                frames.append((reg, b""))
                i += 3
                continue
            if ln < 0x80:
                i += 1
                continue
            plen = ln - 0x80
            if len(buf) < i + 3 + plen + 1:
                break
            frames.append((reg, buf[i + 3 : i + 3 + plen]))
            i += 3 + plen + 1
        buf = buf[i:]
        if frames:
            break  # got something; caller decides whether it's the wanted one
    return frames


def main():
    host = sys.argv[1] if len(sys.argv) > 1 else "192.168.1.101"
    out = sys.argv[2] if len(sys.argv) > 2 else "/opt/data/kef-lsx/firmware/analysis/register_sweep_clean.json"
    keep = float(sys.argv[3]) if len(sys.argv) > 3 else 120.0

    deadline = time.time() + keep
    sock = None
    tries = 0
    while time.time() < deadline:
        tries += 1
        try:
            sock = socket.create_connection((host, 50001), timeout=1.0)
            break
        except OSError:
            time.sleep(0.5)
    if sock is None:
        print(f"FAILED: no connection accepted in {keep:.0f}s ({tries} tries)")
        return 1
    print(f"connected after {tries} tries at {time.strftime('%H:%M:%S')}", flush=True)
    sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)

    res = {"at": time.strftime("%Y-%m-%d %H:%M:%S"), "host": host, "regs": {}, "stray": []}
    for reg in REGS:
        # drain anything pending (replies to earlier requests / boot chatter)
        for fr_reg, fr_payload in read_frames(sock, 0.2):
            res["stray"].append([f"0x{fr_reg:02x}", fr_payload.hex()])
        t0 = time.time()
        sock.sendall(bytes([0x47, reg, 0x80]))
        got = None
        unsupported = False
        while time.time() - t0 < 12.0:
            frames = read_frames(sock, 2.0)
            if not frames:
                continue
            for r, p in frames:
                if r == reg:
                    got = p
                    break
                if r in (0x11,):
                    continue  # ack to an earlier SET, ignore
                if r == 0x12:
                    unsupported = True
                    continue
                res["stray"].append([f"0x{r:02x}", p.hex()])
            if got is not None or unsupported:
                break
        dt = time.time() - t0
        if unsupported:
            res["regs"][f"0x{reg:02x}"] = {"status": "unsupported", "t": round(dt, 2)}
        elif got is None:
            res["regs"][f"0x{reg:02x}"] = {"status": "no-reply", "t": round(dt, 2)}
        else:
            res["regs"][f"0x{reg:02x}"] = {
                "hex": got.hex(),
                "ascii": got.decode("latin-1"),
                "t": round(dt, 2),
            }
        print(f"0x{reg:02x}: {res['regs'][f'0x{reg:02x}']}", flush=True)
    try:
        sock.close()
    except OSError:
        pass
    with open(out, "w") as f:
        json.dump(res, f, indent=1)
    print("CLEAN_SWEEP_DONE", out)
    return 0


if __name__ == "__main__":
    sys.exit(main())
