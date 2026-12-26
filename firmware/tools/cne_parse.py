#!/usr/bin/env python3
"""Parse the KEF LSX CNE config segment (seg1) into sections/key-value pairs.

Format observed in the stock image (v5.2.0): a flat stream of NUL-terminated tokens.
A section starts with a token beginning '[' (e.g. b'[PSM'), followed by alternating
key, value tokens, and ends with a b']' token. Sections carry no length prefix.

Usage:
  python3 cne_parse.py <seg1.bin>            # summary: sections, key counts, notable keys
  python3 cne_parse.py <seg1.bin> --json out.json
  python3 cne_parse.py <seg1.bin> --dump     # print every section as INI-like text
"""
import json
import sys

NOTABLE = (
    "airplay", "spotify", "tidal", "qplay", "qqmusic", "tencent", "upnp", "dlna",
    "web", "goahead", "telnet", "uart", "shell", "debug", "standby", "auto",
    "wake", "psm", "name", "eq", "dsp", "firmware", "update", "ota", "ntp",
    "snmp", "ssh", "mdns", "bonjour", "ssdp", "dac", "gain", "led", "ir",
)


def tokenize(data: bytes):
    # NUL-terminated tokens; tolerate a trailing partial token
    return [t for t in data.split(b"\x00") if t != b""]


def parse(tokens, encoding="utf-8"):
    """Sections may nest: '[' opens a child group, ']' closes the current one."""
    root = {"name": "", "kv": [], "children": []}
    stack = [root]
    pending_key = None
    junk = 0
    for raw in tokens:
        s = raw.decode(encoding, errors="replace")
        if s.startswith("[") and s not in ("]",):
            cur = {"name": s[1:], "kv": [], "children": []}
            stack[-1]["children"].append(cur)
            stack.append(cur)
            pending_key = None
            continue
        if s == "]":
            if len(stack) > 1:
                stack.pop()
            pending_key = None
            continue
        cur = stack[-1]
        if pending_key is None:
            pending_key = s
        else:
            cur["kv"].append([pending_key, s])
            pending_key = None
    if pending_key is not None:
        stack[-1]["kv"].append([pending_key, None])
    return root


def walk(node, depth=0, out=None):
    if out is None:
        out = []
    out.append((depth, node))
    for c in node["children"]:
        walk(c, depth + 1, out)
    return out


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 1
    path = sys.argv[1]
    data = open(path, "rb").read()
    tokens = tokenize(data)
    root = parse(tokens)
    nodes = walk(root, 0, [])

    if "--dump" in sys.argv:
        for depth, node in nodes[1:]:
            print(f"{'  ' * depth}[{node['name']}]")
            for k, v in node["kv"]:
                print(f"{'  ' * depth}{k}={v}")
        return 0

    if "--json" in sys.argv:
        out = sys.argv[sys.argv.index("--json") + 1]

        def to_dict(n):
            return {
                "name": n["name"],
                "kv": n["kv"],
                "children": [to_dict(c) for c in n["children"]],
            }

        with open(out, "w") as f:
            json.dump([to_dict(c) for c in root["children"]], f, indent=1)

    print(f"file: {path}  bytes: {len(data)}  tokens: {len(tokens)}")
    print(f"sections total (all depths): {len(nodes) - 1}")
    maxd = max(d for d, _ in nodes)
    print(f"max nesting depth: {maxd}")
    print()
    print("== top-level sections ==")
    for c in root["children"]:
        print(f"  [{c['name']}]  kv={len(c['kv'])} children={len(c['children'])}")
    print()
    print("== keys matching notable terms ==")
    seen = 0
    for depth, node in nodes[1:]:
        for k, v in node["kv"]:
            kl = (k or "").lower()
            if any(t in kl or t in node["name"].lower() for t in NOTABLE):
                vv = v if v is not None else ""
                if len(vv) > 100:
                    vv = vv[:100] + "…"
                print(f"  [{'/'.join([]) or node['name']}] {k} = {vv}")
                seen += 1
    print(f"({seen} matches)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
