#!/usr/bin/env python3
"""Patch MHGU `table\\kireajiData` inside a partial `resident.arc` (ARC v17).

Usage example:
    python patch_kireaji.py \
        --base-arc "D:\\MHGU\\data\\romfs\\nativeNX\\loc\\arc\\resident.arc" \
        --out-arc  "out\\romfs\\nativeNX\\loc\\arc\\resident.arc" \
        --row 147=60,80,110,240,260,310,400

Notes:
- Each row has 7 cumulative u16 endpoints: (red, orange, yellow, green, blue, white, purple_plus_cyan).
- MHGU's native table has 7 tiers, so the 7th value stores `cyan_end` (the total sharpness including
  both Purple and Cyan). `cyan_sharpness.nro` splits `purple_end..cyan_end` at runtime according to
  `CYAN_CURVES` in `src/lib.rs`.
- Outputs a lightweight 1-entry partial `resident.arc` (ARC v17) that overrides ONLY
  `table\\kireajiData`, leaving all other vanilla resident files untouched.
"""
import argparse
import os
import struct
import zlib

KIREAJI_NAME = b"table\\kireajiData"


def extract_kireaji(arc_path: str):
    data = open(arc_path, "rb").read()
    magic, version, count = struct.unpack_from("<4sHH", data, 0)
    if magic != b"ARC\x00" or version != 17:
        raise RuntimeError(f"Unsupported ARC header: magic={magic!r} version={version}")
    for i in range(count):
        off = 8 + i * 80
        name_raw, type_hash, comp_sz, flags_raw, data_off = struct.unpack_from("<64sIIII", data, off)
        name = name_raw.split(b"\x00", 1)[0]
        if name == KIREAJI_NAME:
            raw_sz = flags_raw & 0x1FFF_FFFF
            comp = data[data_off : data_off + comp_sz]
            raw = zlib.decompress(comp)
            if len(raw) != raw_sz:
                raise RuntimeError(f"Decompressed size mismatch: {len(raw)} != {raw_sz}")
            return raw, type_hash, (flags_raw >> 29)
    raise RuntimeError("table\\kireajiData not found in base resident.arc")


def build_partial_arc(raw_kireaji: bytes, type_hash: int, flags_top3: int) -> bytes:
    comp = zlib.compress(raw_kireaji, 9)
    data_off = 8 + 80
    name_padded = KIREAJI_NAME.ljust(64, b"\x00")
    flags_raw = (flags_top3 << 29) | len(raw_kireaji)
    hdr = struct.pack("<4sHH", b"ARC\x00", 17, 1)
    entry = struct.pack("<64sIIII", name_padded, type_hash, len(comp), flags_raw, data_off)
    return hdr + entry + comp


def parse_row_spec(spec: str):
    idx_s, vals_s = spec.split("=", 1)
    idx = int(idx_s.strip())
    vals = [int(x.strip()) for x in vals_s.split(",")]
    if len(vals) != 7:
        raise ValueError(f"Row {idx} must have exactly 7 cumulative values, got {len(vals)}")
    if any(v < 0 or v > 450 for v in vals) or vals != sorted(vals):
        raise ValueError(f"Row {idx} values must be non-decreasing in [0..450]: {vals}")
    return idx, vals


def main():
    ap = argparse.ArgumentParser(description="Generate partial resident.arc with patched kireajiData rows")
    ap.add_argument("--base-arc", required=True, help="Path to vanilla MHGU loc/arc/resident.arc")
    ap.add_argument("--out-arc", required=True, help="Output path for partial resident.arc")
    ap.add_argument(
        "--row",
        action="append",
        required=True,
        help="Patch spec: ROW=r,o,y,g,b,w,max (cumulative, e.g. 147=60,80,110,240,260,310,400)",
    )
    args = ap.parse_args()

    raw, type_hash, flags_top3 = extract_kireaji(args.base_arc)
    buf = bytearray(raw)
    # rKireajiData header: magic(4), version(4), row_count(4); each row is 7 * u16 (14 bytes)
    magic, ver, row_count = struct.unpack_from("<4sII", buf, 0)
    print(f"Loaded kireajiData: magic={magic!r} ver={ver} rows={row_count} size={len(buf)}")

    for spec in args.row:
        row_idx, vals = parse_row_spec(spec)
        if not (0 <= row_idx < row_count):
            raise ValueError(f"Row {row_idx} out of range 0..{row_count - 1}")
        row_off = 12 + row_idx * 14
        old = struct.unpack_from("<7H", buf, row_off)
        struct.pack_into("<7H", buf, row_off, *vals)
        print(f"  Row {row_idx}: {old} -> {tuple(vals)}")

    out_bytes = build_partial_arc(bytes(buf), type_hash, flags_top3)
    os.makedirs(os.path.dirname(os.path.abspath(args.out_arc)), exist_ok=True)
    with open(args.out_arc, "wb") as f:
        f.write(out_bytes)
    print(f"Wrote partial resident.arc: {args.out_arc} ({len(out_bytes)} bytes)")


if __name__ == "__main__":
    main()
