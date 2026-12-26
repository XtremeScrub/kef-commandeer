#!/usr/bin/env python3
"""Find code that references a string in seg0 (address = 0x40000000 + file offset).

1. Collect literal-pool entries: 4-byte aligned LE values == target address.
2. Scan Thumb/ARM instruction offsets near each literal for PC-relative loads that
   resolve to that literal address (LDR Rt,[PC,#imm]).
3. Print candidates (file offset = run address - 0x40000000), plus a short disassembly.

Usage: seg0_xref.py <string-offset-hex> [scan-radius-hex]
"""
import struct
import sys

from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB, CS_MODE_ARM

SEG = "/opt/data/kef-lsx/firmware-stock/seg/seg0.bin"
BASE = 0x40000000


def main():
    off = int(sys.argv[1], 16)
    radius = int(sys.argv[2], 16) if len(sys.argv) > 2 else 0x800
    seg = open(SEG, "rb").read()
    target = BASE + off
    print(f"string file offset 0x{off:x} -> addr 0x{target:x}")

    # 1. literal pool entries
    ptrs = []
    pat = struct.pack("<I", target)
    i = seg.find(pat)
    while i != -1:
        ptrs.append(i)
        i = seg.find(pat, i + 1)
    print("literal hits:", [hex(p) for p in ptrs])

    md_t = Cs(CS_ARCH_ARM, CS_MODE_THUMB)
    md_t.detail = True
    md_a = Cs(CS_ARCH_ARM, CS_MODE_ARM)
    md_a.detail = True

    for p in ptrs:
        ldr_addr = BASE + p
        print(f"\n-- literal at file 0x{p:x} (addr 0x{ldr_addr:x})")
        # scan code before the literal (pools usually follow the code that uses them)
        start = max(0, p - radius)
        cands = []
        for o in range(start & ~1, p, 2):
            for md, mode in ((md_t, "T"), (md_a, "A")):
                for ins in md.disasm(seg[o : o + 4], o, count=1):
                    if ins.mnemonic.startswith("ldr") and "[pc" in ins.op_str.replace(" ", ""):
                        # resolve target address
                        try:
                            disp = ins.operands[1].mem.disp
                        except Exception:
                            disp = 0
                        base_pc = (ins.address + 4) & ~3
                        tgt = (BASE + base_pc) + disp if mode == "T" else (BASE + ins.address + 8) + disp
                        if tgt == ldr_addr:
                            cands.append((o, mode, ins.mnemonic + " " + ins.op_str))
                            break
        for o, mode, s in cands:
            print(f"   ref @ 0x{o:x} ({mode}): {s}")
        # disassemble around the first candidate
        for o, mode, _ in cands[:2]:
            md = md_t if mode == "T" else md_a
            print(f"   --- Thumb around 0x{max(0,o-0x60):x} (from candidate):")
            for ins in md.disasm(seg[max(0, o - 0x60) : o + 0x40], max(0, o - 0x60)):
                print(f"   0x{ins.address:x}: {ins.mnemonic} {ins.op_str}")


if __name__ == "__main__":
    main()
