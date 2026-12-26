#!/usr/bin/env python3
"""Quick structural scan of a firmware segment: entropy map + string-pool stats.

Usage: python3 entropy_scan.py <seg.bin> [window=4096]
Prints an ASCII entropy profile (bit/byte per window) so compressed vs code/text
regions are visible at a glance.
"""
import math
import sys
from collections import Counter


def entropy(b: bytes) -> float:
    if not b:
        return 0.0
    c = Counter(b)
    n = len(b)
    return -sum((v / n) * math.log2(v / n) for v in c.values())


def bar(e: float) -> str:
    # 0..8 bits -> 40 chars
    n = int(round(e / 8.0 * 40))
    if e >= 7.9:
        ch = "#"
    elif e >= 7.2:
        ch = "="
    elif e >= 4.5:
        ch = "~"
    elif e >= 2.5:
        ch = "-"
    else:
        ch = "."
    return ch + " " * 0 + f" {e:4.2f}"


def main():
    path = sys.argv[1]
    win = int(sys.argv[2]) if len(sys.argv) > 2 else 4096
    d = open(path, "rb").read()
    n = len(d)
    print(f"{path}: {n} bytes, window {win}")
    ent = []
    for off in range(0, n, win):
        w = d[off : off + win]
        e = entropy(w)
        ent.append(e)
        if win >= 1024:
            print(f"{off:08x} {bar(e)}")
    if ent:
        print(f"mean entropy: {sum(ent)/len(ent):.3f}  max: {max(ent):.3f}  "
              f"windows>=7.9: {sum(1 for e in ent if e >= 7.9)}/{len(ent)}  "
              f"windows>=7.2: {sum(1 for e in ent if e >= 7.2)}/{len(ent)}")


if __name__ == "__main__":
    main()
