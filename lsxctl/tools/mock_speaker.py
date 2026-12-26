#!/usr/bin/env python3
"""Mock KEF LSX speaker on TCP 50001 for UI development."""
import socket
import struct
import sys
import threading

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 50001

REGS = {
    0x25: bytes([37]),                    # volume 37, not muted
    0x30: bytes([0x1B]),                  # standby 60, optical, powered on
    0x28: bytes([128 + 6]),               # desk -3.0 dB
    0x29: bytes([128 + 9]),               # wall -1.5 dB
    0x31: bytes([0x01]),                  # transport state
    0x17: b"<?xml version='1.0'?><Model>SP3994</Model>\x00",
    0x10: b"<?xml version='1.0'?><system>p5.2.0</system>\x00",
    0x20: b"Living room\x00",
}
lock = threading.Lock()


def crc8(data: bytes) -> int:
    crc = 0
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = ((crc << 1) ^ 0x07) & 0xFF if crc & 0x80 else (crc << 1) & 0xFF
    return crc


def handle(conn):
    buf = b""
    while True:
        try:
            chunk = conn.recv(1024)
        except OSError:
            break
        if not chunk:
            break
        buf += chunk
        while len(buf) >= 3:
            op = buf[0]
            if op == 0x47:  # G
                reg = buf[1]
                buf = buf[3:]
                with lock:
                    payload = REGS.get(reg)
                if payload is None:
                    conn.sendall(bytes([0x52, 0x12, 0xFF]))
                else:
                    out = bytes([0x52, reg, 0x80 + len(payload)]) + payload + bytes([crc8(payload)])
                    conn.sendall(out)
            elif op == 0x53:  # S
                reg = buf[1]
                ln = buf[2]
                if ln < 0x80:
                    buf = buf[1:]
                    continue
                plen = ln - 0x80
                if len(buf) < 3 + plen:
                    break
                payload = buf[3:3 + plen]
                buf = buf[3 + plen:]
                with lock:
                    REGS[reg] = payload
                conn.sendall(bytes([0x52, 0x11, 0xFF]))
            else:
                buf = buf[1:]
    conn.close()


def main():
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", PORT))
    srv.listen(4)
    print(f"mock speaker on 127.0.0.1:{PORT}", flush=True)
    while True:
        conn, _ = srv.accept()
        threading.Thread(target=handle, args=(conn,), daemon=True).start()


if __name__ == "__main__":
    main()
