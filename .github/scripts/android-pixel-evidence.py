#!/usr/bin/env python3
"""Independently inspect the Android Canvas PNG, DisplayList frame, and report."""

from __future__ import annotations

import hashlib
import json
import pathlib
import re
import struct
import sys
import zlib

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
FRAME_SCHEMA = "nexa.android.canvas-frame/1"
EVIDENCE_SCHEMA = "nexa.android.pixel-evidence/1"


def decode_png(path: pathlib.Path) -> tuple[int, int, int, list[bytes]]:
    """Decode the non-interlaced 8-bit RGB/RGBA PNG emitted by Android Bitmap."""
    data = path.read_bytes()
    assert data.startswith(PNG_SIGNATURE), "Canvas capture is not a PNG"

    width = height = bit_depth = color_type = None
    compressed = bytearray()
    offset = len(PNG_SIGNATURE)
    saw_header = saw_end = False
    while offset < len(data):
        assert offset + 12 <= len(data), "truncated PNG chunk header"
        length = struct.unpack_from(">I", data, offset)[0]
        chunk_type = data[offset + 4 : offset + 8]
        chunk_start = offset + 8
        chunk_end = chunk_start + length
        assert chunk_end + 4 <= len(data), f"truncated PNG {chunk_type!r} chunk"
        chunk = data[chunk_start:chunk_end]
        stored_crc = struct.unpack_from(">I", data, chunk_end)[0]
        actual_crc = zlib.crc32(chunk_type + chunk) & 0xFFFFFFFF
        assert actual_crc == stored_crc, f"PNG {chunk_type.decode('ascii')} CRC mismatch"

        if chunk_type == b"IHDR":
            assert not saw_header and length == 13, "invalid or duplicate PNG IHDR"
            width, height, bit_depth, color_type, compression, filtering, interlace = struct.unpack(
                ">IIBBBBB", chunk
            )
            assert compression == 0 and filtering == 0, "unsupported PNG compression/filter method"
            assert interlace == 0, "interlaced Android Canvas PNG is unsupported"
            saw_header = True
        elif chunk_type == b"IDAT":
            assert saw_header and not saw_end, "PNG IDAT is outside the image data"
            compressed.extend(chunk)
        elif chunk_type == b"IEND":
            assert length == 0, "invalid PNG IEND"
            saw_end = True
            offset = chunk_end + 4
            break
        offset = chunk_end + 4

    assert saw_header and saw_end, "PNG is missing IHDR or IEND"
    assert width is not None and height is not None and width > 0 and height > 0
    assert bit_depth == 8, f"unsupported Canvas PNG bit depth {bit_depth}"
    assert color_type in (2, 6), f"unsupported Canvas PNG color type {color_type}"

    bytes_per_pixel = 3 if color_type == 2 else 4
    stride = width * bytes_per_pixel
    raw = zlib.decompress(compressed)
    assert len(raw) == height * (stride + 1), "PNG decompressed scanline size mismatch"

    rows: list[bytes] = []
    previous = bytearray(stride)
    cursor = 0
    for _y in range(height):
        filter_type = raw[cursor]
        cursor += 1
        encoded = raw[cursor : cursor + stride]
        cursor += stride
        decoded = bytearray(stride)
        for index, value in enumerate(encoded):
            left = decoded[index - bytes_per_pixel] if index >= bytes_per_pixel else 0
            above = previous[index]
            upper_left = (
                previous[index - bytes_per_pixel] if index >= bytes_per_pixel else 0
            )
            if filter_type == 0:
                predictor = 0
            elif filter_type == 1:
                predictor = left
            elif filter_type == 2:
                predictor = above
            elif filter_type == 3:
                predictor = (left + above) // 2
            elif filter_type == 4:
                predictor = _paeth(left, above, upper_left)
            else:
                raise AssertionError(f"unsupported PNG row filter {filter_type}")
            decoded[index] = (value + predictor) & 0xFF
        rows.append(bytes(decoded))
        previous = decoded
    return width, height, color_type, rows


def _paeth(left: int, above: int, upper_left: int) -> int:
    estimate = left + above - upper_left
    left_distance = abs(estimate - left)
    above_distance = abs(estimate - above)
    upper_left_distance = abs(estimate - upper_left)
    if left_distance <= above_distance and left_distance <= upper_left_distance:
        return left
    if above_distance <= upper_left_distance:
        return above
    return upper_left


def argb_at(row: bytes, x: int, color_type: int) -> int:
    if color_type == 6:
        offset = x * 4
        red, green, blue, alpha = row[offset : offset + 4]
    else:
        offset = x * 3
        red, green, blue = row[offset : offset + 3]
        alpha = 255
    return (alpha << 24) | (red << 16) | (green << 8) | blue


def rgba_bytes_for_argb(argb: int, color_type: int) -> bytes:
    red = (argb >> 16) & 0xFF
    green = (argb >> 8) & 0xFF
    blue = argb & 0xFF
    if color_type == 6:
        return bytes((red, green, blue, (argb >> 24) & 0xFF))
    assert ((argb >> 24) & 0xFF) == 0xFF, "RGB PNG cannot represent a translucent draw color"
    return bytes((red, green, blue))


def count_color_in_rect(
    rows: list[bytes], width: int, height: int, color_type: int, rect: list[int], argb: int
) -> int:
    assert len(rect) == 4, "frame rectangle must have four edges"
    left, top, right, bottom = (int(edge) for edge in rect)
    left, right = max(left, 0), min(right, width)
    top, bottom = max(top, 0), min(bottom, height)
    if right <= left or bottom <= top:
        return 0
    bytes_per_pixel = 3 if color_type == 2 else 4
    target = rgba_bytes_for_argb(argb & 0xFFFFFFFF, color_type)
    count = 0
    for y in range(top, bottom):
        row = rows[y]
        for offset in range(left * bytes_per_pixel, right * bytes_per_pixel, bytes_per_pixel):
            if row[offset : offset + bytes_per_pixel] == target:
                count += 1
    return count


def inspect_pixels(
    rows: list[bytes], width: int, height: int, color_type: int, frame: dict
) -> dict[str, int | str | bool]:
    theme = frame["theme"]
    clear_argb = int(theme["clear_argb"]) & 0xFFFFFFFF
    visible_pixels = 0
    digest = hashlib.sha256()
    canonical_row = bytearray(width * 4)
    for row in rows:
        for x in range(width):
            argb = argb_at(row, x, color_type)
            if argb != clear_argb:
                visible_pixels += 1
            offset = x * 4
            canonical_row[offset] = (argb >> 24) & 0xFF
            canonical_row[offset + 1] = (argb >> 16) & 0xFF
            canonical_row[offset + 2] = (argb >> 8) & 0xFF
            canonical_row[offset + 3] = argb & 0xFF
        digest.update(canonical_row)

    glyph_ink_pixels = 0
    focus_pixels = 0
    primary_fill_verified = False
    saw_primary_fill = False
    ops = frame["ops"]
    for operation in ops:
        op = operation["op"]
        if op == "draw_glyphs":
            glyph_ink_pixels += count_color_in_rect(
                rows, width, height, color_type, operation["frame_px"], int(operation["argb"])
            )
        elif op == "focus_ring":
            focus_pixels += count_color_in_rect(
                rows, width, height, color_type, operation["rect_px"], int(operation["argb"])
            )
        elif op == "fill_rect" and operation["token"] == "primary" and not saw_primary_fill:
            saw_primary_fill = True
            left, top, right, bottom = (int(edge) for edge in operation["rect_px"])
            x, y = left + 2, top + 2
            primary_fill_verified = (
                x < right
                and y < bottom
                and 0 <= x < width
                and 0 <= y < height
                and argb_at(rows[y], x, color_type)
                == (int(operation["argb"]) & 0xFFFFFFFF)
            )

    return {
        "visible_pixels": visible_pixels,
        "glyph_ink_pixels": glyph_ink_pixels,
        "focus_pixels": focus_pixels,
        "primary_fill_verified": primary_fill_verified,
        "pixel_sha256": digest.hexdigest(),
    }


def validate_frame_counts(frame: dict) -> None:
    counts = frame["counts"]
    ops = frame["ops"]
    actual = {
        "fills": sum(op["op"] == "fill_rect" for op in ops),
        "clip_ops": sum(op["op"] in ("push_clip", "pop_clip") for op in ops),
        "glyph_runs": sum(op["op"] == "draw_glyphs" for op in ops),
        "glyphs": sum(len(op["glyph_ids"]) for op in ops if op["op"] == "draw_glyphs"),
        "focus_rings": sum(op["op"] == "focus_ring" for op in ops),
        "native_slots": sum(op["op"] == "native_slot" for op in ops),
    }
    supported = {"fill_rect", "push_clip", "pop_clip", "draw_glyphs", "focus_ring", "native_slot"}
    for operation in ops:
        assert operation["op"] in supported, f"unexpected Android frame operation {operation['op']!r}"
    for key, value in actual.items():
        assert counts[key] == value, f"frame command count mismatch for {key}: {counts[key]} != {value}"


def validate(mode: str, expected_api: int, png_path: pathlib.Path, frame_path: pathlib.Path, evidence_path: pathlib.Path) -> str:
    assert mode in ("full", "compat"), f"unknown validation mode {mode!r}"
    width, height, color_type, rows = decode_png(png_path)
    frame = json.loads(frame_path.read_text(encoding="utf-8"))
    evidence = json.loads(evidence_path.read_text(encoding="utf-8"))
    assert frame["schema"] == FRAME_SCHEMA
    assert evidence["schema"] == EVIDENCE_SCHEMA
    assert frame["viewport"]["width_px"] == width and frame["viewport"]["height_px"] == height
    assert evidence["width_px"] == width and evidence["height_px"] == height
    assert evidence["api_level"] == expected_api, (
        f"evidence API {evidence['api_level']} does not match emulator API {expected_api}"
    )
    assert evidence["theme_id"] == frame["theme"]["id"]
    assert evidence["palette_hash"] == frame["theme"]["palette_hash"]
    assert evidence["display_list_hash"] == frame["display_list_hash"]
    assert re.fullmatch(r"fnv1a64:[0-9a-f]{16}", frame["display_list_hash"])
    assert evidence["native_slots_excluded"] == frame["counts"]["native_slots"]
    assert evidence["glyph_runs"] == frame["counts"]["glyph_runs"] > 0
    assert evidence["glyphs"] == frame["counts"]["glyphs"] > 0
    assert re.fullmatch(r"[0-9a-f]{64}", evidence["pixel_sha256"])
    validate_frame_counts(frame)
    clear_argb = int(frame["theme"]["clear_argb"]) & 0xFFFFFFFF
    assert argb_at(rows[0], 0, color_type) == clear_argb, "PNG pixel (0,0) differs from Theme surface"

    observed = inspect_pixels(rows, width, height, color_type, frame)
    for key in ("visible_pixels", "glyph_ink_pixels", "focus_pixels", "primary_fill_verified", "pixel_sha256"):
        assert evidence[key] == observed[key], (
            f"PNG/evidence mismatch for {key}: {observed[key]!r} != {evidence[key]!r}"
        )
    assert evidence["visible_pixels"] > 0

    if mode == "full":
        assert expected_api >= 31, "full shaped-text verification requires API 31+"
        assert evidence["text_supported"] is True
        assert evidence["full_pixel_verification"] is True
        assert evidence["glyph_ink_pixels"] > 0
        assert evidence["focus_pixels"] > 0
        assert evidence["primary_fill_verified"] is True
        status = "NEXA_PIXEL_ARTIFACT_OK"
    else:
        assert 26 <= expected_api < 31
        assert evidence["text_supported"] is False
        assert evidence["full_pixel_verification"] is False
        assert evidence["primary_fill_verified"] is True
        assert any(
            "shaped text unsupported on API 26-30" in diagnostic
            for diagnostic in evidence["diagnostics"]
        ), "missing explicit API 26-30 shaped-text diagnostic"
        status = "NEXA_TEXT_UNSUPPORTED_OK"

    return (
        f"{status} api={expected_api} size={width}x{height} color_type={color_type} "
        f"visible_pixels={observed['visible_pixels']} "
        f"glyph_ink_pixels={observed['glyph_ink_pixels']} "
        f"focus_pixels={observed['focus_pixels']} glyph_runs={evidence['glyph_runs']} "
        f"glyphs={evidence['glyphs']} theme={evidence['theme_id']} "
        f"display_list_hash={evidence['display_list_hash']} "
        f"pixel_sha256={observed['pixel_sha256']}"
    )


def main() -> int:
    if len(sys.argv) != 6:
        raise SystemExit(
            "usage: android-pixel-evidence.py <full|compat> <expected-api> "
            "<canvas.png> <frame.json> <evidence.json>"
        )
    mode, api_text = sys.argv[1:3]
    summary = validate(
        mode,
        int(api_text),
        pathlib.Path(sys.argv[3]),
        pathlib.Path(sys.argv[4]),
        pathlib.Path(sys.argv[5]),
    )
    print(summary)
    print(f"::notice title=Android Canvas artifacts inspected::{summary}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
