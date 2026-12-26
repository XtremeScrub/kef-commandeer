#!/usr/bin/env python3
"""Read-only GET sweep of KEF LSX TCP 50001 registers (never sends 'S').

One connection, one GET per register, respects the speaker's single-session server.
Usage: python3 kef_probe_regs.py <host> [reg_hex ...]
"""
import socket
import sys
import time

DEFAULT_REGS = [0x21, 0x22, 0x23, 0x24, 0x26, 0x27, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x32, 0x33]


def crc8(data: bytes) -> int:
    crc = 0
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = ((crc << 1) ^ 0x07) & 0xFF if crc & 0x80 else (crc << 1) & 0xFF
    return crc


def recv_frame(sock, timeout=2.0):
    """Return (reg, payload) or None on timeout/close."""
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
        # parse one frame 'R' reg len ...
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
    regs = [int(x, 16) for x in sys.argv[2:]] or DEFAULT_REGS
    # The speaker's control server listens intermittently (it drops the listener for a
    # while after every client disconnect) -> keep retrying the connect for up to ~90 s.
    s = None
    for attempt in range(90):
        try:
            s = socket.create_connection((host, 50001), timeout=3)
            print(f"connected {host}:50001 (attempt {attempt + 1})")
            break
        except OSError as e:
            if attempt == 0:
                print(f"connect failed: {e} — retrying up to 90 s (server cycles its listener)")
            time.sleep(3)
    if s is None:
        print("gave up: 50001 never accepted a connection")
        return 1
    s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    pass
    for reg in regs:
        s.sendall(bytes([0x47, reg, 0x80]))
        fr = recv_frame(s, 1.5)
        if fr is None:
            print(f"reg 0x{reg:02x}: no reply")
            continue
        r, payload = fr
        if r == 0x12:
            print(f"reg 0x{reg:02x}: unsupported")
        elif r == 0x11:
            print(f"reg 0x{reg:02x}: ack(no data)")
        elif r == reg:
            print(f"reg 0x{reg:02x}: len={len(payload):<3} hex={payload.hex()}  ascii={payload!r}")
        else:
            print(f"reg 0x{reg:02x}: reply reg=0x{r:02x} payload={payload.hex()}")
        time.sleep(0.15)
    s.close()
    print("closed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
