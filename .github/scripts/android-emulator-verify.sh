#!/usr/bin/env bash
# Emulator verification for the renderer-backed Nexa UI Android app.
#
# Invoked through reactivecircus/android-emulator-runner as one `script:` line;
# the action may split multiline commands into separate shells, so the complete
# workflow is kept in this file.
#
# Checks the 9G pipeline marker, independently decodes and validates the Phase
# 10.5i software Canvas pixel evidence, and exercises Enter/Tab through the
# existing 9D input contract. The app-private PNG/frame/evidence JSON and
# emulator screenshot/logcat are uploaded by android-9g.yml.
set -euo pipefail
trap 'rc=$?; echo "::error title=emulator verify script::line ${LINENO}: ${BASH_COMMAND} (exit ${rc})"; exit "$rc"' ERR

nexa_log_context() {
  local log_file="$1"
  {
    echo "--- first renderer failure ---"
    grep -A 4 -m 1 'NEXA_PIXEL_FAIL' "$log_file" || true
    grep -A 4 -m 1 'FATAL EXCEPTION' "$log_file" || true
    echo "--- recent Nexa and Android runtime entries ---"
    grep -E 'NexaVerify|NexaPixel|NexaInput|AndroidRuntime|FATAL EXCEPTION|Fatal signal|linker' "$log_file" \
      | tail -n 8 || true
    echo "--- logcat tail ---"
    tail -n 8 "$log_file" || true
  } | sed ':a;N;$!ba;s/\n/%0A/g'
}

: "${GITHUB_WORKSPACE:?GITHUB_WORKSPACE is required}"
: "${RUNNER_TEMP:?RUNNER_TEMP is required}"
: "${NEXA_EXPECTED_API_LEVEL:?matrix API level is required}"

EVID="${GITHUB_WORKSPACE}/verify-evidence"
mkdir -p "$EVID"
fail=0

printf '%s\n' "== emulator =="
actual_api="$(adb shell getprop ro.build.version.sdk | tr -d '\r')"
actual_abi="$(adb shell getprop ro.product.cpu.abi | tr -d '\r')"
printf '%s\n' "$actual_api" | tee "$EVID/api-level.txt"
printf '%s\n' "$actual_abi" | tee "$EVID/abi.txt"
if [[ "$actual_api" != "$NEXA_EXPECTED_API_LEVEL" ]]; then
  echo "::error title=emulator verify::expected API $NEXA_EXPECTED_API_LEVEL, got API $actual_api"
  exit 1
fi

printf '%s\n' "== install =="
if ! adb install -r "${RUNNER_TEMP}/apk/app-debug.apk"; then
  echo "INSTALL FAILED"
  fail=1
fi

printf '%s\n' "== launch =="
if ! adb logcat -c > "$EVID/logcat-clear.log" 2>&1; then
  msg="$(tail -n 10 "$EVID/logcat-clear.log" 2>/dev/null || true)"
  echo "::warning title=emulator verify::could not clear logcat; continuing with the captured buffer: $msg"
fi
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
adb logcat -d -v threadtime > "$EVID/logcat.txt" || fail=1
grep -F "NexaVerify" "$EVID/logcat.txt" | tail -n 5 || echo "(no NexaVerify log lines)"
grep -F "NexaInput" "$EVID/logcat.txt" | tail -n 10 || echo "(no NexaInput log lines)"
adb exec-out screencap -p > "$EVID/verify-screenshot.png" || true

# The software Bitmap is rendered by the same Android Canvas dispatcher used
# by NexaCanvasView; it is a distinct pixel-evidence artifact, not the screen grab.
adb exec-out run-as dev.nexa.app cat files/nexa-canvas.png > "$EVID/nexa-canvas.png" || fail=1
adb exec-out run-as dev.nexa.app cat files/nexa-canvas-frame.json > "$EVID/nexa-canvas-frame.json" || fail=1
adb exec-out run-as dev.nexa.app cat files/nexa-canvas-evidence.json > "$EVID/nexa-canvas-evidence.json" || fail=1

printf '%s\n' "== verification =="
pid="$(cat "$EVID/pid.txt" 2>/dev/null || true)"
if [ "$fail" -ne 0 ]; then
  msg="$(nexa_log_context "$EVID/logcat.txt")"
  echo "::error title=emulator verify: install/launch/evidence retrieval failed::$msg"
  exit 1
fi
if [ -z "$pid" ]; then
  msg="$(nexa_log_context "$EVID/logcat.txt")"
  echo "::error title=emulator verify::app process dev.nexa.app is not alive after launch: $msg"
  exit 1
fi
if ! grep -qF "NEXA_UI_OK" "$EVID/logcat.txt"; then
  msg="$(nexa_log_context "$EVID/logcat.txt")"
  echo "::error title=emulator verify::NEXA_UI_OK marker missing from logcat: $msg"
  exit 1
fi
if ! grep -qF "NEXA_PIXEL_OK" "$EVID/logcat.txt"; then
  msg="$(nexa_log_context "$EVID/logcat.txt")"
  echo "::error title=emulator verify::API 31+ software Bitmap pixel assertions did not pass: $msg"
  exit 1
fi
if ! grep -qF "NEXA_INPUT_OK action=keyboard_activate outcome=dispatched" "$EVID/logcat.txt"; then
  msg="$(nexa_log_context "$EVID/logcat.txt")"
  echo "::error title=emulator verify::Enter did not dispatch a focused 9D on_click: $msg"
  exit 1
fi
if ! grep -qF "NEXA_INPUT_OK action=focus_next" "$EVID/logcat.txt"; then
  msg="$(nexa_log_context "$EVID/logcat.txt")"
  echo "::error title=emulator verify::Tab did not traverse 9E/9D focus: $msg"
  exit 1
fi

# Keep Python assertion/traceback output in the evidence artifact and error
# annotation rather than letting pipefail reduce the failure to a tee status.
trap - ERR
set +e
python3 "${GITHUB_WORKSPACE}/.github/scripts/android-pixel-evidence.py" \
  full "$NEXA_EXPECTED_API_LEVEL" \
  "$EVID/nexa-canvas.png" \
  "$EVID/nexa-canvas-frame.json" \
  "$EVID/nexa-canvas-evidence.json" 2>&1 | tee "$EVID/artifact-validation.log"
validation_status=( "${PIPESTATUS[@]}" )
set -e
trap 'rc=$?; echo "::error title=emulator verify script::line ${LINENO}: ${BASH_COMMAND} (exit ${rc})"; exit "$rc"' ERR
python_rc="${validation_status[0]:-1}"
tee_rc="${validation_status[1]:-1}"
if [[ "$python_rc" -ne 0 || "$tee_rc" -ne 0 ]]; then
  msg="$( { tail -n 40 "$EVID/artifact-validation.log" 2>/dev/null || true; } | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=emulator evidence validation failed::python_exit=$python_rc tee_exit=$tee_rc%0A$msg"
  validation_rc="$python_rc"
  if [[ "$validation_rc" -eq 0 ]]; then
    validation_rc="$tee_rc"
  fi
  exit "$validation_rc"
fi

printf '%s\n' "== RESULT =="
grep -F "NEXA_UI_OK" "$EVID/logcat.txt" | tail -n 1
grep -F "NEXA_PIXEL_OK" "$EVID/logcat.txt" | tail -n 1
grep -F "NEXA_INPUT_OK action=keyboard_activate" "$EVID/logcat.txt" | tail -n 1
grep -F "NEXA_INPUT_OK action=focus_next" "$EVID/logcat.txt" | tail -n 1
