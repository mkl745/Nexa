#!/usr/bin/env bash
# Verify the explicit API 26-30 shaped-text unsupported path on the Android
# Canvas verify app. Invoked by android-emulator-runner as one script command.
set -euo pipefail
trap 'rc=$?; echo "::error title=API compatibility script::line ${LINENO}: ${BASH_COMMAND} (exit ${rc})"; exit "$rc"' ERR

: "${GITHUB_WORKSPACE:?GITHUB_WORKSPACE is required}"
: "${RUNNER_TEMP:?RUNNER_TEMP is required}"
: "${NEXA_EXPECTED_API_LEVEL:?matrix API level is required}"

EVID="${GITHUB_WORKSPACE}/verify-compat-evidence"
mkdir -p "$EVID"

printf '%s\n' "== emulator compatibility =="
actual_api="$(adb shell getprop ro.build.version.sdk | tr -d '\r')"
actual_abi="$(adb shell getprop ro.product.cpu.abi | tr -d '\r')"
printf '%s\n' "$actual_api" | tee "$EVID/api-level.txt"
printf '%s\n' "$actual_abi" | tee "$EVID/abi.txt"
if [[ "$actual_api" != "$NEXA_EXPECTED_API_LEVEL" ]]; then
  echo "expected API $NEXA_EXPECTED_API_LEVEL, got API $actual_api"
  exit 1
fi

printf '%s\n' "== install and launch =="
adb install -r "${RUNNER_TEMP}/apk/app-debug.apk"
adb logcat -c
adb shell am start -W -n dev.nexa.app/.NexaActivity
sleep 5

adb shell pidof dev.nexa.app | tr -d '\r' | head -1 > "$EVID/pid.txt" || true
adb logcat -d > "$EVID/logcat.txt"
adb exec-out screencap -p > "$EVID/verify-screenshot.png" || true
adb exec-out run-as dev.nexa.app cat files/nexa-canvas.png > "$EVID/nexa-canvas.png"
adb exec-out run-as dev.nexa.app cat files/nexa-canvas-frame.json > "$EVID/nexa-canvas-frame.json"
adb exec-out run-as dev.nexa.app cat files/nexa-canvas-evidence.json > "$EVID/nexa-canvas-evidence.json"

pid="$(cat "$EVID/pid.txt" 2>/dev/null || true)"
if [[ -z "$pid" ]]; then
  msg="$(tail -n 50 "$EVID/logcat.txt" | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=API compatibility verify::app process is not alive: $msg"
  exit 1
fi
if ! grep -qF "NEXA_UI_OK" "$EVID/logcat.txt"; then
  msg="$(grep -F "NexaVerify" "$EVID/logcat.txt" | tail -n 10 | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=API compatibility verify::NEXA_UI_OK marker missing: $msg"
  exit 1
fi
if ! grep -qF "NEXA_PIXEL_INCOMPLETE" "$EVID/logcat.txt"; then
  msg="$(grep -F "NexaPixel" "$EVID/logcat.txt" | tail -n 15 | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=API compatibility verify::expected explicit unsupported-text pixel status: $msg"
  exit 1
fi
if grep -qF "NEXA_PIXEL_OK" "$EVID/logcat.txt"; then
  echo "::error title=API compatibility verify::API <31 must not claim full shaped-text pixel verification"
  exit 1
fi

set +e
python3 - "$NEXA_EXPECTED_API_LEVEL" \
  "$EVID/nexa-canvas.png" \
  "$EVID/nexa-canvas-frame.json" \
  "$EVID/nexa-canvas-evidence.json" <<'PY' 2>&1 | tee "$EVID/artifact-validation.log"
import json
import pathlib
import struct
import sys

expected_api = int(sys.argv[1])
png_path, frame_path, evidence_path = map(pathlib.Path, sys.argv[2:])
png = png_path.read_bytes()
assert png[:8] == b"\x89PNG\r\n\x1a\n", "Canvas capture is not a PNG"
assert png[12:16] == b"IHDR", "PNG IHDR missing"
png_width, png_height = struct.unpack(">II", png[16:24])
frame = json.loads(frame_path.read_text(encoding="utf-8"))
evidence = json.loads(evidence_path.read_text(encoding="utf-8"))
assert 26 <= expected_api < 31
assert evidence["api_level"] == expected_api
assert evidence["schema"] == "nexa.android.pixel-evidence/1"
assert evidence["text_supported"] is False
assert evidence["full_pixel_verification"] is False
assert evidence["width_px"] == png_width and evidence["height_px"] == png_height
assert evidence["visible_pixels"] > 0
assert evidence["primary_fill_verified"] is True
assert evidence["glyph_runs"] > 0 and evidence["glyphs"] > 0
assert frame["schema"] == "nexa.android.canvas-frame/1"
assert frame["counts"]["glyph_runs"] > 0 and frame["counts"]["glyphs"] > 0
assert evidence["display_list_hash"] == frame["display_list_hash"]
assert evidence["native_slots_excluded"] == frame["counts"]["native_slots"]
assert any(
    "shaped text unsupported on API 26-30" in diagnostic
    for diagnostic in evidence["diagnostics"]
), "missing explicit API 26-30 shaped-text diagnostic"
assert len(evidence["pixel_sha256"]) == 64
print(
    "NEXA_TEXT_UNSUPPORTED_OK",
    expected_api,
    "visible_pixels",
    evidence["visible_pixels"],
    "glyph_runs_preserved",
    evidence["glyph_runs"],
    "sha256",
    evidence["pixel_sha256"],
)
PY
validation_rc=${PIPESTATUS[0]}
set -e
if [[ "$validation_rc" -ne 0 ]]; then
  msg="$(tail -n 40 "$EVID/artifact-validation.log" | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=API compatibility evidence validation failed::$msg"
  exit "$validation_rc"
fi

printf '%s\n' "== RESULT =="
grep -F "NEXA_UI_OK" "$EVID/logcat.txt" | tail -n 1
grep -F "NEXA_PIXEL_INCOMPLETE" "$EVID/logcat.txt" | tail -n 1
