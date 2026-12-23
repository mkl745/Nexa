#!/usr/bin/env bash
# Emulator verification for the renderer-backed Nexa UI Android app.
#
# Invoked through reactivecircus/android-emulator-runner as one `script:` line;
# the action may split multiline commands into separate shells, so the complete
# workflow is kept in this file.
#
# Checks the 9G pipeline marker, the Phase 10.5i software Canvas pixel evidence,
# and real Android key dispatch (Enter activation + Tab focus) through the
# existing 9D input contract. The app-private PNG/frame/evidence JSON and
# emulator screenshot/logcat are uploaded by android-9g.yml.
set -euo pipefail
trap 'rc=$?; echo "::error title=emulator verify script::line ${LINENO}: ${BASH_COMMAND} (exit ${rc})"; exit "$rc"' ERR

EVID="${GITHUB_WORKSPACE}/verify-evidence"
mkdir -p "$EVID"
fail=0

printf '%s\n' "== emulator =="
adb shell getprop ro.build.version.sdk | tr -d '\r' | tee "$EVID/api-level.txt" || fail=1
adb shell getprop ro.product.cpu.abi | tr -d '\r' | tee "$EVID/abi.txt" || fail=1

printf '%s\n' "== install =="
if ! adb install -r "${RUNNER_TEMP}/apk/app-debug.apk"; then
  echo "INSTALL FAILED"
  fail=1
fi

printf '%s\n' "== launch =="
adb logcat -c
if ! adb shell am start -W -n dev.nexa.app/.NexaActivity; then
  echo "LAUNCH FAILED"
  fail=1
fi
sleep 5

printf '%s\n' "== keyboard activation =="
adb shell input keyevent 66 || fail=1
sleep 1
printf '%s\n' "== Tab focus traversal =="
adb shell input keyevent 61 || fail=1
sleep 2

adb shell pidof dev.nexa.app | tr -d '\r' | head -1 > "$EVID/pid.txt" || true
echo "app pid: '$(cat "$EVID/pid.txt" 2>/dev/null || true)'"
adb logcat -d > "$EVID/logcat.txt" || fail=1
grep -F "NexaVerify" "$EVID/logcat.txt" | tail -n 5 || echo "(no NexaVerify log lines)"
grep -F "NexaInput" "$EVID/logcat.txt" | tail -n 10 || echo "(no NexaInput log lines)"
adb exec-out screencap -p > "$EVID/verify-screenshot.png" || true

# The software Bitmap is rendered by the same Java Canvas dispatcher used by
# NexaCanvasView; it is a distinct pixel-evidence artifact, not the screen grab.
adb exec-out run-as dev.nexa.app cat files/nexa-canvas.png > "$EVID/nexa-canvas.png" || fail=1
adb exec-out run-as dev.nexa.app cat files/nexa-canvas-frame.json > "$EVID/nexa-canvas-frame.json" || fail=1
adb exec-out run-as dev.nexa.app cat files/nexa-canvas-evidence.json > "$EVID/nexa-canvas-evidence.json" || fail=1

printf '%s\n' "== verification =="
pid="$(cat "$EVID/pid.txt" 2>/dev/null || true)"
if [ "$fail" -ne 0 ]; then
  msg="$(tail -n 60 "$EVID/logcat.txt" 2>/dev/null | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=emulator verify: install/launch/evidence retrieval failed::$msg"
  exit 1
fi
if [ -z "$pid" ]; then
  msg="$(tail -n 50 "$EVID/logcat.txt" 2>/dev/null | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=emulator verify::app process dev.nexa.app is not alive after launch. logcat tail: $msg"
  exit 1
fi
if ! grep -qF "NEXA_UI_OK" "$EVID/logcat.txt"; then
  msg="$(grep -F "NexaVerify" "$EVID/logcat.txt" | tail -n 10 | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=emulator verify::NEXA_UI_OK marker missing from logcat: $msg"
  exit 1
fi
if ! grep -qF "NEXA_PIXEL_OK" "$EVID/logcat.txt"; then
  msg="$(grep -F "NexaPixel" "$EVID/logcat.txt" | tail -n 15 | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=emulator verify::API 31+ software Bitmap pixel assertions did not pass: $msg"
  exit 1
fi
if ! grep -qF "NEXA_INPUT_OK action=keyboard_activate outcome=dispatched" "$EVID/logcat.txt"; then
  msg="$(grep -F "NexaInput" "$EVID/logcat.txt" | tail -n 10 | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=emulator verify::Enter did not dispatch a focused 9D on_click: $msg"
  exit 1
fi
if ! grep -qF "NEXA_INPUT_OK action=focus_next" "$EVID/logcat.txt"; then
  msg="$(grep -F "NexaInput" "$EVID/logcat.txt" | tail -n 10 | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=emulator verify::Tab did not traverse 9E/9D focus: $msg"
  exit 1
fi

set +e
python3 - "$EVID/nexa-canvas.png" "$EVID/nexa-canvas-frame.json" "$EVID/nexa-canvas-evidence.json" <<'PY' 2>&1 | tee "$EVID/artifact-validation.log"
import json
import pathlib
import struct
import sys

png_path, frame_path, evidence_path = map(pathlib.Path, sys.argv[1:])
png = png_path.read_bytes()
assert png[:8] == b"\x89PNG\r\n\x1a\n", "Canvas evidence is not a PNG"
assert png[12:16] == b"IHDR", "PNG IHDR missing"
png_width, png_height = struct.unpack(">II", png[16:24])
frame = json.loads(frame_path.read_text(encoding="utf-8"))
evidence = json.loads(evidence_path.read_text(encoding="utf-8"))
assert frame["schema"] == "nexa.android.canvas-frame/1"
assert evidence["schema"] == "nexa.android.pixel-evidence/1"
assert evidence["full_pixel_verification"] is True
assert evidence["api_level"] >= 31, "shaped-text verification requires API 31+"
assert evidence["text_supported"] is True
assert evidence["width_px"] == png_width and evidence["height_px"] == png_height
assert evidence["visible_pixels"] > 0
assert evidence["glyph_ink_pixels"] > 0
assert evidence["focus_pixels"] > 0
assert evidence["primary_fill_verified"] is True
assert len(evidence["pixel_sha256"]) == 64
assert evidence["display_list_hash"] == frame["display_list_hash"]
assert evidence["theme_id"] == frame["theme"]["id"]
assert evidence["native_slots_excluded"] == frame["counts"]["native_slots"]
print("NEXA_PIXEL_ARTIFACT_OK", png_width, png_height,
      "visible", evidence["visible_pixels"],
      "glyph", evidence["glyph_ink_pixels"],
      "focus", evidence["focus_pixels"],
      "sha256", evidence["pixel_sha256"])
PY
validation_rc=${PIPESTATUS[0]}
set -e
if [ "$validation_rc" -ne 0 ]; then
  msg=$(tail -n 40 "$EVID/artifact-validation.log" | sed ':a;N;$!ba;s/\n/%0A/g')
  echo "::error title=emulator evidence validation failed::$msg"
  exit "$validation_rc"
fi

printf '%s\n' "== RESULT =="
grep -F "NEXA_UI_OK" "$EVID/logcat.txt" | tail -n 1
grep -F "NEXA_PIXEL_OK" "$EVID/logcat.txt" | tail -n 1
grep -F "NEXA_INPUT_OK action=keyboard_activate" "$EVID/logcat.txt" | tail -n 1
grep -F "NEXA_INPUT_OK action=focus_next" "$EVID/logcat.txt" | tail -n 1
