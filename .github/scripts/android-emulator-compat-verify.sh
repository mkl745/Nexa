#!/usr/bin/env bash
# Verify the explicit API 26-30 shaped-text unsupported path on the Android
# Canvas verify app. Invoked by android-emulator-runner as one script command.
set -euo pipefail
trap 'rc=$?; echo "::error title=API compatibility script::line ${LINENO}: ${BASH_COMMAND} (exit ${rc})"; exit "$rc"' ERR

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

EVID="${GITHUB_WORKSPACE}/verify-compat-evidence"
mkdir -p "$EVID"

printf '%s\n' "== emulator compatibility =="
actual_api="$(adb shell getprop ro.build.version.sdk | tr -d '\r')"
actual_abi="$(adb shell getprop ro.product.cpu.abi | tr -d '\r')"
printf '%s\n' "$actual_api" | tee "$EVID/api-level.txt"
printf '%s\n' "$actual_abi" | tee "$EVID/abi.txt"
if [[ "$actual_api" != "$NEXA_EXPECTED_API_LEVEL" ]]; then
  echo "::error title=API compatibility verify::expected API $NEXA_EXPECTED_API_LEVEL, got API $actual_api"
  exit 1
fi

printf '%s\n' "== install and launch =="
adb install -r "${RUNNER_TEMP}/apk/app-debug.apk"
if ! adb logcat -c > "$EVID/logcat-clear.log" 2>&1; then
  msg="$(tail -n 10 "$EVID/logcat-clear.log" 2>/dev/null || true)"
  echo "::warning title=API compatibility verify::could not clear logcat; continuing with the captured buffer: $msg"
fi
adb shell am start -W -n dev.nexa.app/.NexaActivity
sleep 5

adb shell pidof dev.nexa.app | tr -d '\r' | head -1 > "$EVID/pid.txt" || true
adb logcat -d -v threadtime > "$EVID/logcat.txt"
adb exec-out screencap -p > "$EVID/verify-screenshot.png" || true
adb exec-out run-as dev.nexa.app cat files/nexa-canvas.png > "$EVID/nexa-canvas.png"
adb exec-out run-as dev.nexa.app cat files/nexa-canvas-frame.json > "$EVID/nexa-canvas-frame.json"
adb exec-out run-as dev.nexa.app cat files/nexa-canvas-evidence.json > "$EVID/nexa-canvas-evidence.json"

pid="$(cat "$EVID/pid.txt" 2>/dev/null || true)"
if [[ -z "$pid" ]]; then
  msg="$(nexa_log_context "$EVID/logcat.txt")"
  echo "::error title=API compatibility verify::app process is not alive: $msg"
  exit 1
fi
if ! grep -qF "NEXA_UI_OK" "$EVID/logcat.txt"; then
  msg="$(nexa_log_context "$EVID/logcat.txt")"
  echo "::error title=API compatibility verify::NEXA_UI_OK marker missing: $msg"
  exit 1
fi
if ! grep -qF "NEXA_PIXEL_INCOMPLETE" "$EVID/logcat.txt"; then
  msg="$(nexa_log_context "$EVID/logcat.txt")"
  echo "::error title=API compatibility verify::expected explicit unsupported-text pixel status: $msg"
  exit 1
fi
if grep -qF "NEXA_PIXEL_OK" "$EVID/logcat.txt"; then
  echo "::error title=API compatibility verify::API <31 must not claim full shaped-text pixel verification"
  exit 1
fi

# Surface the Python assertion/traceback instead of a bare tee/pipefail error.
trap - ERR
set +e
python3 "${GITHUB_WORKSPACE}/.github/scripts/android-pixel-evidence.py" \
  compat "$NEXA_EXPECTED_API_LEVEL" \
  "$EVID/nexa-canvas.png" \
  "$EVID/nexa-canvas-frame.json" \
  "$EVID/nexa-canvas-evidence.json" 2>&1 | tee "$EVID/artifact-validation.log"
validation_status=( "${PIPESTATUS[@]}" )
set -e
trap 'rc=$?; echo "::error title=API compatibility script::line ${LINENO}: ${BASH_COMMAND} (exit ${rc})"; exit "$rc"' ERR
python_rc="${validation_status[0]:-1}"
tee_rc="${validation_status[1]:-1}"
if [[ "$python_rc" -ne 0 || "$tee_rc" -ne 0 ]]; then
  msg="$( { tail -n 40 "$EVID/artifact-validation.log" 2>/dev/null || true; } | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=API compatibility evidence validation failed::python_exit=$python_rc tee_exit=$tee_rc%0A$msg"
  validation_rc="$python_rc"
  if [[ "$validation_rc" -eq 0 ]]; then
    validation_rc="$tee_rc"
  fi
  exit "$validation_rc"
fi

printf '%s\n' "== RESULT =="
grep -F "NEXA_UI_OK" "$EVID/logcat.txt" | tail -n 1
grep -F "NEXA_PIXEL_INCOMPLETE" "$EVID/logcat.txt" | tail -n 1
