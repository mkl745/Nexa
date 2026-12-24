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
  } | sed ':a;N;$!ba;s/%/%25/g;s/\r/%0D/g;s/\n/%0A/g'
}

# Keep each critical ADB failure attributable to one exact command. The old
# aggregate `fail` bit hid whether a post-render error came from input dispatch,
# logcat, or one of the three app-private evidence reads.
adb_failures=()

escape_annotation() {
  sed ':a;N;$!ba;s/%/%25/g;s/\r/%0D/g;s/\n/%0A/g'
}

record_adb_failure() {
  local command_text="$1"
  local rc="$2"
  local attempts="$3"
  local output_file="$4"
  local excerpt
  excerpt="$(tail -n 12 "$output_file" 2>/dev/null || true)"
  adb_failures+=("$command_text (exit=$rc, attempts=$attempts, output=$output_file)")
  printf '::error title=emulator verify ADB subcommand failed::%s; exit=%s; attempts=%s; output=%s; tail=%s\n' \
    "$command_text" "$rc" "$attempts" "$output_file" "$(printf '%s' "$excerpt" | escape_annotation)"
}

# `attempts > 1` is reserved for idempotent reads. Never retry launch or input
# dispatch: replaying Enter could activate a control twice and alter the test.
run_adb_text() {
  local attempts="$1"
  local output_file="$2"
  shift 2
  local -a command=(adb "$@")
  local command_text
  printf -v command_text '%q ' "${command[@]}"
  command_text="${command_text% }"
  local attempt rc=0
  for ((attempt = 1; attempt <= attempts; attempt++)); do
    if adb "$@" >"$output_file" 2>&1; then
      return 0
    else
      rc=$?
    fi
    if ((attempt < attempts)); then
      local excerpt
      excerpt="$(tail -n 8 "$output_file" 2>/dev/null || true)"
      printf '::warning title=emulator verify ADB retry::read-only command %s failed on attempt %s/%s (exit=%s); retrying after 1s; output=%s; tail=%s\n' \
        "$command_text" "$attempt" "$attempts" "$rc" "$output_file" "$(printf '%s' "$excerpt" | escape_annotation)"
      sleep 1
    fi
  done
  record_adb_failure "$command_text" "$rc" "$attempts" "$output_file"
  return "$rc"
}

# Binary/text evidence goes to its own artifact path; stderr is retained next to
# it so a failed `adb exec-out run-as ... cat` names the precise file and output.
run_adb_file() {
  local attempts="$1"
  local output_file="$2"
  local stderr_file="$3"
  shift 3
  local -a command=(adb "$@")
  local command_text
  printf -v command_text '%q ' "${command[@]}"
  command_text="${command_text% }"
  local attempt rc=0
  for ((attempt = 1; attempt <= attempts; attempt++)); do
    if adb "$@" >"$output_file" 2>"$stderr_file"; then
      return 0
    else
      rc=$?
    fi
    if ((attempt < attempts)); then
      local excerpt
      excerpt="$(tail -n 8 "$stderr_file" 2>/dev/null || true)"
      printf '::warning title=emulator verify ADB retry::read-only command %s failed on attempt %s/%s (exit=%s); retrying after 1s; stderr=%s; tail=%s\n' \
        "$command_text" "$attempt" "$attempts" "$rc" "$stderr_file" "$(printf '%s' "$excerpt" | escape_annotation)"
      sleep 1
    fi
  done
  record_adb_failure "$command_text" "$rc" "$attempts" "$stderr_file"
  return "$rc"
}

: "${GITHUB_WORKSPACE:?GITHUB_WORKSPACE is required}"
: "${RUNNER_TEMP:?RUNNER_TEMP is required}"
: "${NEXA_EXPECTED_API_LEVEL:?matrix API level is required}"

EVID="${GITHUB_WORKSPACE}/verify-evidence"
mkdir -p "$EVID"
fail=0

printf '%s\n' "== emulator =="
if ! run_adb_text 3 "$EVID/api-level-probe.log" shell getprop ro.build.version.sdk; then
  exit 1
fi
if ! run_adb_text 3 "$EVID/abi-probe.log" shell getprop ro.product.cpu.abi; then
  exit 1
fi
actual_api="$(tr -d '\r' < "$EVID/api-level-probe.log" | head -n 1)"
actual_abi="$(tr -d '\r' < "$EVID/abi-probe.log" | head -n 1)"
printf '%s\n' "$actual_api" | tee "$EVID/api-level.txt"
printf '%s\n' "$actual_abi" | tee "$EVID/abi.txt"
if [[ "$actual_api" != "$NEXA_EXPECTED_API_LEVEL" ]]; then
  echo "::error title=emulator verify::expected API $NEXA_EXPECTED_API_LEVEL, got API $actual_api"
  exit 1
fi

printf '%s\n' "== install =="
if ! run_adb_text 1 "$EVID/adb-install.log" install -r "${RUNNER_TEMP}/apk/app-debug.apk"; then
  echo "INSTALL FAILED"
  fail=1
fi
cat "$EVID/adb-install.log" 2>/dev/null || true

printf '%s\n' "== launch =="
if ! adb logcat -c > "$EVID/logcat-clear.log" 2>&1; then
  msg="$(tail -n 10 "$EVID/logcat-clear.log" 2>/dev/null || true)"
  echo "::warning title=emulator verify::could not clear logcat; continuing with the captured buffer: $msg"
fi
if ! run_adb_text 1 "$EVID/adb-activity-start.log" shell am start -W -n dev.nexa.app/.NexaActivity; then
  echo "LAUNCH FAILED"
  fail=1
fi
cat "$EVID/adb-activity-start.log" 2>/dev/null || true
sleep 5

printf '%s\n' "== keyboard activation =="
if ! run_adb_text 1 "$EVID/adb-enter-keyevent.log" shell input keyevent 66; then
  fail=1
fi
sleep 1
printf '%s\n' "== Tab focus traversal =="
if ! run_adb_text 1 "$EVID/adb-tab-keyevent.log" shell input keyevent 61; then
  fail=1
fi
sleep 2

if ! run_adb_text 2 "$EVID/pid-probe.log" shell pidof dev.nexa.app; then
  fail=1
fi
tr -d '\r' < "$EVID/pid-probe.log" | head -n 1 > "$EVID/pid.txt" || true
echo "app pid: '$(cat "$EVID/pid.txt" 2>/dev/null || true)'"
if ! run_adb_text 3 "$EVID/logcat.txt" logcat -d -v threadtime; then
  fail=1
fi
grep -F "NexaVerify" "$EVID/logcat.txt" | tail -n 5 || echo "(no NexaVerify log lines)"
grep -F "NexaInput" "$EVID/logcat.txt" | tail -n 10 || echo "(no NexaInput log lines)"
adb exec-out screencap -p > "$EVID/verify-screenshot.png" 2> "$EVID/screencap.stderr" || true

# The software Bitmap is rendered by the same Android Canvas dispatcher used
# by NexaCanvasView; it is a distinct pixel-evidence artifact, not the screen grab.
if ! run_adb_file 3 "$EVID/nexa-canvas.png" "$EVID/adb-canvas-png.stderr" \
  exec-out run-as dev.nexa.app cat files/nexa-canvas.png; then
  fail=1
fi
if ! run_adb_file 3 "$EVID/nexa-canvas-frame.json" "$EVID/adb-canvas-frame.stderr" \
  exec-out run-as dev.nexa.app cat files/nexa-canvas-frame.json; then
  fail=1
fi
if ! run_adb_file 3 "$EVID/nexa-canvas-evidence.json" "$EVID/adb-canvas-evidence.stderr" \
  exec-out run-as dev.nexa.app cat files/nexa-canvas-evidence.json; then
  fail=1
fi

printf '%s\n' "== verification =="
pid="$(cat "$EVID/pid.txt" 2>/dev/null || true)"
if [ "$fail" -ne 0 ]; then
  if (( ${#adb_failures[@]} > 0 )); then
    failed_commands="$(printf '%s\n' "${adb_failures[@]}" | escape_annotation)"
  else
    failed_commands="No failed ADB subcommand was recorded"
  fi
  msg="$(nexa_log_context "$EVID/logcat.txt")"
  echo "::error title=emulator verify: install/launch/evidence retrieval failed::failed_commands=${failed_commands}%0A${msg}"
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
