#!/usr/bin/env python3
"""Framebuffer golden check for the 13F desktop renderer (PD-47; F10).

Recompute FNV-1a (64-bit) and SHA-256 of a raw RGBA8 dump produced by
`cargo run --locked -p nexa-desktop --bin nexa-desktop-verify -- --dump-framebuffer <path>`,
then compare against the committed golden at
`runtime/nexa-desktop/tests/framebuffer_golden.v1.json` (path resolution:
`--golden` | `NEXA_FB_GOLDEN` | <repo-root>/runtime/nexa-desktop/tests/framebuffer_golden.v1.json).

Python stdlib only (hashlib/json/sys/argparse). Exit codes: 0 = match;
1 = mismatch (with `::error` annotations for CI); 2 = usage/IO error.
"""

import argparse
import hashlib
import json
import pathlib
import sys

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x00000100000001B3
MASK = 0xFFFFFFFFFFFFFFFF


def fnv1a64(data: bytes) -> int:
    h = FNV_OFFSET
    for byte in data:
        h ^= byte
        h = (h * FNV_PRIME) & MASK
    return h


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("dump", help="raw RGBA8 dump path, or '-' for stdin")
    parser.add_argument("--golden", default=None, help="golden JSON path (overrides default)")
    args = parser.parse_args()

    repo_root = pathlib.Path(__file__).resolve().parent.parent.parent
    golden_path = pathlib.Path(args.golden) if args.golden else repo_root / "runtime" / "nexa-desktop" / "tests" / "framebuffer_golden.v1.json"

    try:
        golden = json.loads(golden_path.read_text(encoding="utf-8"))
    except OSError as error:
        print(f"::error::framebuffer_check: cannot read golden {golden_path}: {error}")
        return 2
    except json.JSONDecodeError as error:
        print(f"::error::framebuffer_check: golden {golden_path} is not valid JSON: {error}")
        return 2

    try:
        if args.dump == "-":
            data = sys.stdin.buffer.read()
        else:
            data = pathlib.Path(args.dump).read_bytes()
    except OSError as error:
        print(f"::error::framebuffer_check: cannot read dump {args.dump}: {error}")
        return 2

    expected_len = int(golden.get("bytes", 0))
    expected_w, expected_h = golden.get("size_px", [0, 0])
    expected_fnv = str(golden.get("fnv1a64", "")).lower().removeprefix("0x")
    expected_sha = str(golden.get("sha256", "")).lower()

    actual_fnv = f"{fnv1a64(data):016x}"
    actual_sha = hashlib.sha256(data).hexdigest()
    ok = True

    if len(data) != expected_len:
        print(f"::error::framebuffer_check: dump size {len(data)} != golden bytes {expected_len}")
        ok = False
    if expected_w * expected_h * 4 != len(data):
        print(f"::error::framebuffer_check: golden size_px {expected_w}x{expected_h} implies {expected_w * expected_h * 4} bytes, dump has {len(data)}")
        ok = False
    if actual_fnv != expected_fnv:
        print(f"::error::framebuffer_check: fnv1a64 {actual_fnv} != golden {expected_fnv}")
        ok = False
    else:
        print(f"fnv1a64={actual_fnv} OK")
    if actual_sha != expected_sha:
        print(f"::error::framebuffer_check: sha256 {actual_sha} != golden {expected_sha}")
        ok = False
    else:
        print(f"sha256={actual_sha} OK")

    if not ok:
        return 1
    print("framebuffer_check: golden match")
    return 0


if __name__ == "__main__":
    sys.exit(main())
