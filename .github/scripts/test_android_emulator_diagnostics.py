#!/usr/bin/env python3
"""Offline synthetic PNG and fake-ADB checks for Android evidence scripts."""

from __future__ import annotations

import importlib.util
import json
import os
import pathlib
import shutil
import struct
import subprocess
import tempfile
import zlib

SCRIPT_DIR = pathlib.Path(__file__).resolve().parent
VALIDATOR_PATH = SCRIPT_DIR / "android-pixel-evidence.py"
_spec = importlib.util.spec_from_file_location("android_pixel_evidence", VALIDATOR_PATH)
assert _spec is not None and _spec.loader is not None
validator = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(validator)

WHITE = 0xFFFFFFFF
BLUE = 0xFF0000FF
BLACK = 0xFF000000
RED = 0xFFFF0000


def png_chunk(kind: bytes, payload: bytes) -> bytes:
    crc = zlib.crc32(kind + payload) & 0xFFFFFFFF
    return struct.pack(">I", len(payload)) + kind + payload + struct.pack(">I", crc)


def encode_png(rows: list[bytes], color_type: int, filters: list[int]) -> bytes:
    bytes_per_pixel = 3 if color_type == 2 else 4
    width = len(rows[0]) // bytes_per_pixel
    raw = bytearray()
    previous = bytes(len(rows[0]))
    for y, row in enumerate(rows):
        filter_type = filters[y % len(filters)]
        filtered = bytearray(len(row))
        for index, value in enumerate(row):
            left = row[index - bytes_per_pixel] if index >= bytes_per_pixel else 0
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
                predictor = validator._paeth(left, above, upper_left)
            else:
                raise AssertionError(f"invalid test PNG filter {filter_type}")
            filtered[index] = (value - predictor) & 0xFF
        raw.append(filter_type)
        raw.extend(filtered)
        previous = row

    height = len(rows)
    ihdr = struct.pack(">IIBBBBB", width, height, 8, color_type, 0, 0, 0)
    return (
        validator.PNG_SIGNATURE
        + png_chunk(b"IHDR", ihdr)
        + png_chunk(b"IDAT", zlib.compress(raw))
        + png_chunk(b"IEND", b"")
    )


def synthetic_frame() -> dict:
    return {
        "schema": validator.FRAME_SCHEMA,
        "viewport": {"width_px": 5, "height_px": 5},
        "density": {"num": 160, "den": 160},
        "theme": {
            "id": "synthetic-theme",
            "palette_hash": "synthetic-palette",
            "clear_argb": WHITE,
        },
        "metrics_id": "synthetic-metrics",
        "display_list_hash": "fnv1a64:0123456789abcdef",
        "counts": {
            "commands": 4,
            "fills": 1,
            "clip_ops": 0,
            "glyph_runs": 1,
            "glyphs": 1,
            "focus_rings": 1,
            "native_slots": 1,
        },
        "ops": [
            {"op": "fill_rect", "rect_px": [0, 1, 5, 5], "argb": BLUE, "token": "primary"},
            {
                "op": "draw_glyphs",
                "frame_px": [1, 1, 4, 4],
                "argb": BLACK,
                "glyph_ids": [7],
                "positions_lu": [128, 192],
                "font_asset": "fonts/synthetic.ttf",
                "font_sha256": "0" * 64,
                "face": 0,
                "font_size_lu": 1024,
                "token": "on_surface",
            },
            {"op": "focus_ring", "rect_px": [0, 0, 5, 5], "argb": RED},
            {"op": "native_slot", "rect_px": [0, 0, 1, 1], "kind": "text_field"},
        ],
    }


def synthetic_rows(text_supported: bool) -> list[bytes]:
    rows = [bytearray(bytes((255, 255, 255, 255)) * 5) for _ in range(5)]
    for y in range(1, 5):
        for x in range(5):
            rows[y][x * 4 : x * 4 + 4] = bytes((0, 0, 255, 255))
    if text_supported:
        rows[2][4:8] = bytes((0, 0, 0, 255))
    rows[4][16:20] = bytes((255, 0, 0, 255))
    return [bytes(row) for row in rows]


def synthetic_evidence(frame: dict, api_level: int, rows: list[bytes]) -> dict:
    observed = validator.inspect_pixels(rows, 5, 5, 6, frame)
    text_supported = api_level >= 31
    diagnostics = [] if text_supported else [
        "shaped text unsupported on API 26-30; supplied glyph runs were not drawn"
    ]
    return {
        "schema": validator.EVIDENCE_SCHEMA,
        "api_level": api_level,
        "width_px": 5,
        "height_px": 5,
        **observed,
        "glyph_runs": 1,
        "glyphs": 1,
        "native_slots_excluded": 1,
        "theme_id": frame["theme"]["id"],
        "palette_hash": frame["theme"]["palette_hash"],
        "display_list_hash": frame["display_list_hash"],
        "text_supported": text_supported,
        "full_pixel_verification": text_supported,
        "diagnostics": diagnostics,
    }


def make_fixture(directory: pathlib.Path, api_level: int) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    frame = synthetic_frame()
    rows = synthetic_rows(text_supported=api_level >= 31)
    (directory / "nexa-canvas.png").write_bytes(encode_png(rows, 6, [0, 1, 2, 3, 4]))
    (directory / "nexa-canvas-frame.json").write_text(json.dumps(frame), encoding="utf-8")
    (directory / "nexa-canvas-evidence.json").write_text(
        json.dumps(synthetic_evidence(frame, api_level, rows)), encoding="utf-8"
    )


def check_png_filters_and_color_types() -> None:
    rgba_rows = synthetic_rows(text_supported=True)
    with tempfile.TemporaryDirectory(prefix="nexa-png-decode-") as temp:
        rgba_path = pathlib.Path(temp) / "rgba.png"
        rgba_path.write_bytes(encode_png(rgba_rows, 6, [0, 1, 2, 3, 4]))
        width, height, color_type, decoded = validator.decode_png(rgba_path)
        assert (width, height, color_type, decoded) == (5, 5, 6, rgba_rows)

        rgb_rows = [
            bytes(row[index] for index in range(len(row)) if index % 4 != 3)
            for row in rgba_rows
        ]
        rgb_path = pathlib.Path(temp) / "rgb.png"
        rgb_path.write_bytes(encode_png(rgb_rows, 2, [4, 3, 2, 1, 0]))
        width, height, color_type, decoded = validator.decode_png(rgb_path)
        assert (width, height, color_type, decoded) == (5, 5, 2, rgb_rows)
        assert validator.argb_at(decoded[0], 0, color_type) == WHITE
    print("PASS: PNG filters 0–4, RGB/RGBA decoding, CRCs, and dimensions")


def check_api31_font_builder_uses_direct_buffer() -> None:
    template = (
        SCRIPT_DIR.parents[1]
        / "runtime/nexa-ui/src/android/templates/Api31GlyphRenderer.java.template"
    ).read_text(encoding="utf-8")
    assert "ByteBuffer.allocateDirect(bytes.length)" in template
    assert "new Font.Builder(fontData)" in template
    assert "ByteBuffer.wrap(bytes)" not in template
    print("PASS: API 31 Font.Builder receives a direct buffer")


def check_runtime_pixel_assertion_reports_counts() -> None:
    template = (
        SCRIPT_DIR.parents[1]
        / "runtime/nexa-ui/src/android/templates/NexaCanvasRenderer.java.template"
    ).read_text(encoding="utf-8")
    for metric in (
        "glyph_runs=",
        "glyph_ink_pixels=",
        "focus_pixels=",
        "primary_fill_verified=",
    ):
        assert metric in template
    assert (
        'Paint paint = makePaint((int) operation.getLong("argb"), false);\n'
        "                    paint.setStyle(Paint.Style.STROKE);"
    ) in template
    print("PASS: runtime pixel diagnostics report counts and preserve exact focus pixels")


def check_primary_fill_uses_visible_pixels_not_fixed_probe() -> None:
    frame = synthetic_frame()
    rows = synthetic_rows(text_supported=False)
    # Model an ancestor clip covering the old fixed (left+2, top+2) probe while
    # leaving part of the themed fill visible inside the operation rectangle.
    rows[2] = rows[2][: 2 * 4] + bytes((255, 255, 255, 255)) + rows[2][3 * 4 :]
    observed = validator.inspect_pixels(rows, 5, 5, 6, frame)
    assert observed["primary_fill_verified"] is True

    no_fill_rows = [bytes((255, 255, 255, 255) * 5) for _ in range(5)]
    no_fill = validator.inspect_pixels(no_fill_rows, 5, 5, 6, frame)
    assert no_fill["primary_fill_verified"] is False
    print("PASS: primary fill validation accepts visible clipped pixels and rejects no fill")


def check_validator_modes_and_mismatch_diagnostic() -> None:
    frame = synthetic_frame()
    with tempfile.TemporaryDirectory(prefix="nexa-evidence-validator-") as temp:
        root = pathlib.Path(temp)
        for api_level, mode in ((31, "full"), (26, "compat"), (30, "compat")):
            app_files = root / f"api-{api_level}"
            make_fixture(app_files, api_level)
            summary = validator.validate(
                mode,
                api_level,
                app_files / "nexa-canvas.png",
                app_files / "nexa-canvas-frame.json",
                app_files / "nexa-canvas-evidence.json",
            )
            assert summary.startswith(
                "NEXA_PIXEL_ARTIFACT_OK" if mode == "full" else "NEXA_TEXT_UNSUPPORTED_OK"
            )

        bad_evidence_path = root / "api-31" / "nexa-canvas-evidence.json"
        evidence = json.loads(bad_evidence_path.read_text(encoding="utf-8"))
        evidence["pixel_sha256"] = "0" * 64
        bad_evidence_path.write_text(json.dumps(evidence), encoding="utf-8")
        try:
            validator.validate(
                "full",
                31,
                root / "api-31" / "nexa-canvas.png",
                root / "api-31" / "nexa-canvas-frame.json",
                bad_evidence_path,
            )
        except AssertionError as error:
            assert "PNG/evidence mismatch for pixel_sha256" in str(error)
        else:
            raise AssertionError("mismatched pixel digest was accepted")
    print("PASS: API 31 full / API 26+30 unsupported modes and mismatch diagnostics")


FAKE_ADB = r'''#!/usr/bin/env bash
set -euo pipefail
case "$1" in
  shell)
    case "$2" in
      getprop)
        case "$3" in
          ro.build.version.sdk) printf '%s\n' "$FAKE_ANDROID_API" ;;
          ro.product.cpu.abi) printf '%s\n' x86_64 ;;
          *) exit 2 ;;
        esac
        ;;
      am) printf 'Status: ok\n' ;;
      input)
        if [[ "$3" == "keyevent" && "${FAKE_FAIL_KEYEVENT:-}" == "${4:-}" ]]; then
          echo 'synthetic keyevent transport failure' >&2
          exit 23
        fi
        ;;
      pidof) printf '1234\n' ;;
      *) exit 2 ;;
    esac
    ;;
  install) printf 'Success\n' ;;
  logcat)
    if [[ "$2" == "-c" ]]; then
      echo 'synthetic logcat-clear failure' >&2
      exit 1
    fi
    if [[ "${FAKE_MISSING_MARKER:-0}" == "1" ]]; then
      printf '%s\n' 'E/AndroidRuntime: FATAL EXCEPTION: synthetic failure'
      printf '%s\n' 'E/NexaPixel: NEXA_PIXEL_FAIL synthetic renderer exception'
      exit 0
    fi
    printf '%s\n' 'I/NexaVerify: NEXA_UI_OK nodes=6 dl_cmds=8'
    if [[ "$FAKE_ANDROID_API" -ge 31 ]]; then
      printf '%s\n' 'I/NexaPixel: NEXA_PIXEL_OK api=31'
      if [[ "${FAKE_FAIL_KEYEVENT:-}" != "66" ]]; then
        printf '%s\n' 'I/NexaInput: NEXA_INPUT_OK action=keyboard_activate outcome=dispatched'
      fi
      if [[ "${FAKE_FAIL_KEYEVENT:-}" != "61" ]]; then
        printf '%s\n' 'I/NexaInput: NEXA_INPUT_OK action=focus_next focus=button-2'
      fi
    else
      printf 'I/NexaPixel: NEXA_PIXEL_INCOMPLETE api=%s\n' "$FAKE_ANDROID_API"
    fi
    ;;
  exec-out)
    if [[ "$2" == "screencap" ]]; then
      cat "$FAKE_APP_FILES/nexa-canvas.png"
    elif [[ "$2" == "run-as" && "$3" == "dev.nexa.app" && "$4" == "cat" ]]; then
      name="${5#files/}"
      if [[ "${FAKE_FAIL_RUN_AS_FILE:-}" == "$name" ]]; then
        if [[ "${FAKE_FAIL_RUN_AS_ONCE:-0}" != "1" ]]; then
          echo 'synthetic run-as transport failure' >&2
          exit 23
        fi
        state_dir="${FAKE_ADB_STATE_DIR:?FAKE_ADB_STATE_DIR is required for failure injection}"
        mkdir -p "$state_dir"
        if [[ ! -f "$state_dir/$name.failed-once" ]]; then
          : > "$state_dir/$name.failed-once"
          echo 'synthetic one-shot run-as transport failure' >&2
          exit 23
        fi
      fi
      cat "$FAKE_APP_FILES/$name"
    else
      exit 2
    fi
    ;;
  *) echo "unexpected fake adb call: $*" >&2; exit 2 ;;
esac
'''


def run_script_smoke_tests() -> None:
    with tempfile.TemporaryDirectory(prefix="nexa-fake-adb-") as temp:
        root = pathlib.Path(temp)
        workspace = root / "repo"
        script_dir = workspace / ".github" / "scripts"
        runner_temp = root / "runner"
        fake_bin = root / "bin"
        script_dir.mkdir(parents=True)
        (runner_temp / "apk").mkdir(parents=True)
        fake_bin.mkdir()
        (runner_temp / "apk" / "app-debug.apk").write_bytes(b"synthetic APK placeholder")
        for name in (
            "android-emulator-verify.sh",
            "android-emulator-compat-verify.sh",
            "android-pixel-evidence.py",
        ):
            shutil.copy2(SCRIPT_DIR / name, script_dir / name)
        adb_path = fake_bin / "adb"
        adb_path.write_text(FAKE_ADB, encoding="utf-8")
        adb_path.chmod(0o755)
        sleep_path = fake_bin / "sleep"
        sleep_path.write_text("#!/usr/bin/env bash\nexit 0\n", encoding="utf-8")
        sleep_path.chmod(0o755)

        scenarios = (
            (31, "android-emulator-verify.sh", "NEXA_PIXEL_ARTIFACT_OK api=31"),
            (26, "android-emulator-compat-verify.sh", "NEXA_TEXT_UNSUPPORTED_OK api=26"),
            (30, "android-emulator-compat-verify.sh", "NEXA_TEXT_UNSUPPORTED_OK api=30"),
        )
        for api_level, script_name, expected_notice in scenarios:
            app_files = root / f"app-files-api-{api_level}"
            make_fixture(app_files, api_level)
            env = os.environ.copy()
            env.update(
                {
                    "GITHUB_WORKSPACE": str(workspace),
                    "RUNNER_TEMP": str(runner_temp),
                    "NEXA_EXPECTED_API_LEVEL": str(api_level),
                    "FAKE_ANDROID_API": str(api_level),
                    "FAKE_APP_FILES": str(app_files),
                    "FAKE_MISSING_MARKER": "0",
                    "FAKE_FAIL_KEYEVENT": "",
                    "FAKE_FAIL_RUN_AS_FILE": "",
                    "FAKE_FAIL_RUN_AS_ONCE": "0",
                    "FAKE_ADB_STATE_DIR": str(root / f"adb-state-api-{api_level}"),
                    "PATH": f"{fake_bin}:{env.get('PATH', '')}",
                }
            )
            result = subprocess.run(
                ["bash", str(script_dir / script_name)],
                env=env,
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                check=False,
                timeout=30,
            )
            assert result.returncode == 0, result.stdout
            assert expected_notice in result.stdout, result.stdout
            assert "could not clear logcat; continuing" in result.stdout, result.stdout
            assert "NEXA_UI_OK" in result.stdout, result.stdout
            evidence_dir = workspace / (
                "verify-evidence" if api_level >= 31 else "verify-compat-evidence"
            )
            validation_log = (evidence_dir / "artifact-validation.log").read_text(
                encoding="utf-8"
            )
            assert expected_notice in validation_log, validation_log

        app_files = root / "app-files-api-31"
        env = os.environ.copy()
        env.update(
            {
                "GITHUB_WORKSPACE": str(workspace),
                "RUNNER_TEMP": str(runner_temp),
                "NEXA_EXPECTED_API_LEVEL": "31",
                "FAKE_ANDROID_API": "31",
                "FAKE_APP_FILES": str(app_files),
                "FAKE_MISSING_MARKER": "1",
                "PATH": f"{fake_bin}:{env.get('PATH', '')}",
            }
        )
        missing_marker = subprocess.run(
            ["bash", str(script_dir / "android-emulator-verify.sh")],
            env=env,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            check=False,
            timeout=30,
        )
        assert missing_marker.returncode != 0
        assert "NEXA_UI_OK marker missing" in missing_marker.stdout
        assert "FATAL EXCEPTION: synthetic failure" in missing_marker.stdout
        assert "NEXA_PIXEL_FAIL synthetic renderer exception" in missing_marker.stdout
        assert "::error title=emulator verify script::" not in missing_marker.stdout

        transient_env = env.copy()
        transient_env.update(
            {
                "FAKE_MISSING_MARKER": "0",
                "FAKE_FAIL_RUN_AS_FILE": "nexa-canvas-frame.json",
                "FAKE_FAIL_RUN_AS_ONCE": "1",
                "FAKE_ADB_STATE_DIR": str(root / "adb-state-transient"),
            }
        )
        transient_retry = subprocess.run(
            ["bash", str(script_dir / "android-emulator-verify.sh")],
            env=transient_env,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            check=False,
            timeout=30,
        )
        assert transient_retry.returncode == 0, transient_retry.stdout
        assert "read-only command adb exec-out run-as dev.nexa.app cat files/nexa-canvas-frame.json failed on attempt 1/3" in transient_retry.stdout
        assert "NEXA_PIXEL_ARTIFACT_OK api=31" in transient_retry.stdout

        persistent_env = env.copy()
        persistent_env.update(
            {
                "FAKE_MISSING_MARKER": "0",
                "FAKE_FAIL_RUN_AS_FILE": "nexa-canvas-frame.json",
                "FAKE_FAIL_RUN_AS_ONCE": "0",
            }
        )
        persistent_failure = subprocess.run(
            ["bash", str(script_dir / "android-emulator-verify.sh")],
            env=persistent_env,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            check=False,
            timeout=30,
        )
        assert persistent_failure.returncode != 0
        assert "adb exec-out run-as dev.nexa.app cat files/nexa-canvas-frame.json" in persistent_failure.stdout
        assert "exit=23, attempts=3" in persistent_failure.stdout
        assert "synthetic run-as transport failure" in persistent_failure.stdout
        assert "NEXA_UI_OK" in persistent_failure.stdout
        assert "NEXA_PIXEL_OK api=31" in persistent_failure.stdout

        input_failure_env = env.copy()
        input_failure_env.update(
            {
                "FAKE_MISSING_MARKER": "0",
                "FAKE_FAIL_KEYEVENT": "66",
            }
        )
        input_failure = subprocess.run(
            ["bash", str(script_dir / "android-emulator-verify.sh")],
            env=input_failure_env,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            check=False,
            timeout=30,
        )
        assert input_failure.returncode != 0
        assert "adb shell input keyevent 66" in input_failure.stdout
        assert "exit=23, attempts=1" in input_failure.stdout
        assert "synthetic keyevent transport failure" in input_failure.stdout
        assert "NEXA_UI_OK" in input_failure.stdout
        assert "NEXA_PIXEL_OK api=31" in input_failure.stdout
        assert "NexaInput: NEXA_INPUT_OK action=keyboard_activate" not in input_failure.stdout
    print("PASS: fake-ADB API 31/26/30 scripts, bounded read retries, exact failure attribution, and missing-marker context")


def main() -> None:
    check_png_filters_and_color_types()
    check_api31_font_builder_uses_direct_buffer()
    check_runtime_pixel_assertion_reports_counts()
    check_primary_fill_uses_visible_pixels_not_fixed_probe()
    check_validator_modes_and_mismatch_diagnostic()
    run_script_smoke_tests()
    print("Android emulator diagnostics synthetic checks passed")


if __name__ == "__main__":
    main()
