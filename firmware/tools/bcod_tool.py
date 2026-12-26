#!/usr/bin/env python3
"""Clean-room bCoD container tool for KEF LSX firmware images (our own code).

Container layout (as understood from the public KEF images):
  file[0x00:0x20]   header; file[0x10] = u32 LE CRC-32 of file[0x20:]
  file[0x20:0x24]   magic b"bCoD"
  file[0x28:0x38]   ASCII build timestamp
  file[0x48 + 0x20*i]  segment entry i (4 entries, stride 0x20), 8 x u32 LE:
        type, hdr, off, flash_addr, size, crc32, x, z
      payload starts at off + 0x20; whole-file offset; size; crc32 over payload
  a segment is real when off, size and crc32 are all non-zero

Commands:
  info    <fw>                                   parity summary
  verify  <fw>                                   CRC checks, exit 1 on mismatch
  extract <fw> <dir>                             write seg<N>.bin files
  rebuild <fw> <out.fw>                          re-assemble from parsed parts, must be identical
  patch   <in.fw> <out.fw> <seg> <off> <hex>     same-length in-place byte patch
  replace <in.fw> <out.fw> <seg> <new_seg.bin>   replace whole segment (must be same length)

All write commands re-verify the produced image (container CRC + every segment CRC).
"""
import os
import struct
import sys
import zlib

HDR_CRC_OFF = 0x10
MAGIC_OFF = 0x20
BUILD_OFF = 0x28
SEG_TABLE_OFF = 0x48
SEG_STRIDE = 0x20
SEG_COUNT = 4
SUBHDR_LEN = 0x20


class BcodError(Exception):
    pass


def u32(buf, off):
    return struct.unpack_from("<I", buf, off)[0]


def put_u32(buf, off, val):
    struct.pack_into("<I", buf, off, val & 0xFFFFFFFF)


def crc32(data):
    return zlib.crc32(data) & 0xFFFFFFFF


def seg_entries(data):
    """Return list of dicts for the real segments."""
    out = []
    for i in range(SEG_COUNT):
        e = SEG_TABLE_OFF + i * SEG_STRIDE
        if e + SEG_STRIDE > len(data):
            break
        _type, _hdr, off, flash, size, crc, _x, _z = struct.unpack_from("<8I", data, e)
        if off == 0 or size == 0 or crc == 0:
            continue
        payload_off = off + SUBHDR_LEN
        out.append(
            dict(
                index=i,
                entry=e,
                off=off,
                flash=flash,
                size=size,
                crc=crc,
                crc_field=e + 20,
                payload_off=payload_off,
            )
        )
    return out


def segments_ok(data):
    if data[MAGIC_OFF : MAGIC_OFF + 4] != b"bCoD":
        raise BcodError("not a bCoD image")
    stored = u32(data, HDR_CRC_OFF)
    calc = crc32(data[0x20:])
    ok = stored == calc
    segs = []
    for s in seg_entries(data):
        c = crc32(data[s["payload_off"] : s["payload_off"] + s["size"]])
        segs.append((s, c == s["crc"], c))
        ok = ok and c == s["crc"]
    return ok, stored, calc, segs


def cmd_info(path):
    d = open(path, "rb").read()
    if d[MAGIC_OFF : MAGIC_OFF + 4] != b"bCoD":
        print("not a bCoD image")
        return 1
    ok, stored, calc, segs = segments_ok(d)
    build = d[BUILD_OFF : BUILD_OFF + 16].decode("ascii", "replace").strip("\x00 ")
    print(f"file          : {path} ({len(d)} bytes, 0x{len(d):x})")
    print(f"build stamp   : {build}")
    print(f"container CRC : stored=0x{stored:08x} computed=0x{calc:08x} {'OK' if stored == calc else 'MISMATCH'}")
    for s, good, c in segs:
        print(
            f"seg{s['index']}          : payload@0x{s['payload_off']:06x} size={s['size']} "
            f"(0x{s['size']:x}) crc=0x{s['crc']:08x} {'OK' if good else 'MISMATCH'}"
        )
    print(f"overall       : {'OK' if ok else 'FAIL'}")
    return 0 if ok else 1


def cmd_extract(path, outdir):
    d = open(path, "rb").read()
    os.makedirs(outdir, exist_ok=True)
    for s in seg_entries(d):
        fn = os.path.join(outdir, f"seg{s['index']}.bin")
        with open(fn, "wb") as f:
            f.write(d[s["payload_off"] : s["payload_off"] + s["size"]])
        print(f"wrote {fn} ({s['size']} bytes)")
    return 0


HDR_SELFCRC_OFF = 0x4C
HDR_SELFCRC_RANGE = (0x20, 0xD0)


def hdr_selfcrc(data):
    """CRC32 over file[0x20:0xd0] with the 0x4c field zeroed (bCoD header self-CRC)."""
    a, b = HDR_SELFCRC_RANGE
    buf = bytearray(data[a:b])
    buf[HDR_SELFCRC_OFF - a : HDR_SELFCRC_OFF - a + 4] = b"\x00\x00\x00\x00"
    return crc32(bytes(buf))


def fix_container(data):
    """Recompute each real segment's CRC field, the header self-CRC and the container CRC."""
    for s in seg_entries(data):
        c = crc32(data[s["payload_off"] : s["payload_off"] + s["size"]])
        put_u32(data, s["crc_field"], c)
    put_u32(data, HDR_SELFCRC_OFF, hdr_selfcrc(data))
    put_u32(data, HDR_CRC_OFF, crc32(data[0x20:]))
    return data


def cmd_rebuild(path, outpath):
    """Re-assemble a fresh image from the parsed header + segments and compare to source.

    Note: segment regions are written at their table offsets (a segment's 0x20-byte
    sub-header region can overlap the previous segment's payload tail - place by
    absolute offset, not sequentially)."""
    d = open(path, "rb").read()
    segs = seg_entries(d)
    if not segs:
        raise BcodError("no segments")
    first = min(s["off"] for s in segs)
    out = bytearray(len(d))
    out[:first] = d[:first]  # container header + table region (as-is)
    for s in sorted(segs, key=lambda x: x["off"]):
        out[s["off"] : s["off"] + SUBHDR_LEN] = d[s["off"] : s["off"] + SUBHDR_LEN]
        out[s["payload_off"] : s["payload_off"] + s["size"]] = d[
            s["payload_off"] : s["payload_off"] + s["size"]
        ]
    last_end = max(s["payload_off"] + s["size"] for s in segs)
    out[last_end:] = d[last_end:]  # tail after the last segment
    same_bytes = bytes(out) == d
    fix_container(out)  # recompute segment + container CRCs (should equal source values)
    same_after_fix = bytes(out) == d
    with open(outpath, "wb") as f:
        f.write(out)
    ok, _s, _c, _sgs = segments_ok(out)
    print(f"rebuild: identical-before-fix={same_bytes} identical-after-fix={same_after_fix} crcs_ok={ok}")
    print(f"wrote {outpath} ({len(out)} bytes)")
    if not same_bytes:
        a, b = d, bytes(out)
        n = min(len(a), len(b))
        first_diff = next((i for i in range(n) if a[i] != b[i]), None)
        print(f"first difference at offset {first_diff} (len src={len(a)} rebuilt={len(b)})")
    return 0 if (same_after_fix and ok) else 1


def _load_and_check(path, seg):
    d = open(path, "rb").read()
    ok, _s, _c, _sg = segments_ok(d)
    if not ok:
        raise BcodError("input image fails CRC verification - refusing to edit")
    segs = {s["index"]: s for s in seg_entries(d)}
    if seg not in segs:
        raise BcodError(f"no segment {seg} in image")
    return d, segs[seg]


def cmd_replace(inp, outp, seg, newfile):
    seg = int(seg)
    d, s = _load_and_check(inp, seg)
    new = open(newfile, "rb").read()
    if len(new) != s["size"]:
        raise BcodError(f"length mismatch: segment {seg} is {s['size']} bytes, replacement {len(new)}")
    out = bytearray(d)
    out[s["payload_off"] : s["payload_off"] + s["size"]] = new
    fix_container(out)
    _write_verified(out, outp)
    return 0


def cmd_patch(inp, outp, seg, off_hex, hexbytes):
    seg = int(seg)
    off = int(off_hex, 0)
    patch = bytes.fromhex(hexbytes.replace(" ", ""))
    d, s = _load_and_check(inp, seg)
    if off < 0 or off + len(patch) > s["size"]:
        raise BcodError("patch out of range")
    out = bytearray(d)
    p = s["payload_off"] + off
    old = bytes(out[p : p + len(patch)])
    out[p : p + len(patch)] = patch
    print(f"patched seg{seg} @0x{off:x}: {old.hex()} -> {patch.hex()}")
    fix_container(out)
    _write_verified(out, outp)
    return 0


def _write_verified(out, outp):
    ok, stored, calc, segs = segments_ok(out)
    with open(outp, "wb") as f:
        f.write(out)
    print(f"wrote {outp} ({len(out)} bytes); container crc 0x{stored:08x} {'OK' if stored == calc else 'MISMATCH'}")
    for s, good, c in segs:
        print(f"  seg{s['index']}: size={s['size']} crc=0x{s['crc']:08x} {'OK' if good else 'MISMATCH'}")
    if not ok:
        raise BcodError("output verification failed - do not flash")
    print("output verified")


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        return 1
    cmd = sys.argv[1]
    try:
        if cmd == "info":
            return cmd_info(sys.argv[2])
        if cmd == "verify":
            return cmd_info(sys.argv[2])
        if cmd == "extract":
            return cmd_extract(sys.argv[2], sys.argv[3])
        if cmd == "rebuild":
            return cmd_rebuild(sys.argv[2], sys.argv[3])
        if cmd == "patch":
            return cmd_patch(sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5], sys.argv[6])
        if cmd == "replace":
            return cmd_replace(sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5])
        print(__doc__)
        return 1
    except BcodError as e:
        print(f"ERROR: {e}")
        return 1


if __name__ == "__main__":
    sys.exit(main())
