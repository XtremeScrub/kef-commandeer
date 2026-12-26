#!/usr/bin/env python3
"""Locate a CNE key's value token (with byte offset) in the stock seg1 config.

Usage: python3 cne_find.py <seg1.bin> <section> <key> [<section> <key> ...]
Prints: offset  length  section/key = value
Useful for planning byte-local edits (same-length replacement keeps file size).
"""
import sys

sys.path.insert(0, __file__.rsplit("/", 1)[0])
from cne_parse import tokenize  # noqa: E402


def main():
    if len(sys.argv) < 4 or (len(sys.argv) - 2) % 2:
        print(__doc__)
        return 1
    path = sys.argv[1]
    data = open(path, "rb").read()

    # tokens with offsets
    toks = []
    off = 0
    for t in tokenize(data):
        idx = data.find(t, off)
        toks.append((t.decode("latin-1"), idx, len(t)))
        off = idx + len(t) + 1

    pairs = [(sys.argv[2 + i], sys.argv[3 + i]) for i in range(0, len(sys.argv) - 2, 2)]
    for section, key in pairs:
        stack = []
        found = 0
        i = 0
        while i < len(toks):
            s, o, l = toks[i]
            if s.startswith("["):
                stack.append(s[1:])
                i += 1
                continue
            if s == "]":
                if stack:
                    stack.pop()
                i += 1
                continue
            if stack and stack[-1] == section and s == key and i + 1 < len(toks):
                vs, vo, vl = toks[i + 1]
                print(f"0x{vo:05x}  len={vl:<3}  [{section}] {key} = {vs!r}")
                found += 1
                i += 2
                continue
            i += 2 if i + 1 < len(toks) and not toks[i + 1][0].startswith("[") else 1
        if not found:
            print(f"NOT FOUND: [{section}] {key}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
