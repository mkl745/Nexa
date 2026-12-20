#!/usr/bin/env bash
# Emulator verification for the Nexa UI Android verify app (Phase 09 9G-verify).
#
# Invoked from .github/workflows/android-9g.yml via the reactivecircus
# android-emulator-runner `script:` input as a SINGLE line
# (`bash .github/scripts/android-emulator-verify.sh`) — that action splits its
# script input per newline and runs each line in its own `sh -c`, so the whole
# verification must live in this file (observed failure at bb91de2/c8dcb88:
# multi-line scripts get their variables and if-blocks split across shells).
#
# Verifies the app actually runs on the emulator:
#   1. adb install -r app-debug.apk (debug-signed, from the apk-build artifact)
#   2. adb shell am start -W -n dev.nexa.app/.NexaActivity
#   3. process alive: pidof dev.nexa.app non-empty
#   4. NEXA_UI_OK logcat marker from the on-device nexa-ui pipeline
#   5. evidence (logcat.txt, pid.txt, screencap) in verify-evidence/
set -euo pipefail

EVID="${GITHUB_WORKSPACE}/verify-evidence"
mkdir -p "$EVID"
fail=0

echo "== emulator =="
adb shell getprop ro.build.version.sdk || fail=1
adb shell getprop ro.product.cpu.abi || fail=1

echo "== install =="
if ! adb install -r "${RUNNER_TEMP}/apk/app-debug.apk"; then
  echo "INSTALL FAILED"
  fail=1
fi

echo "== launch =="
if ! adb shell am start -W -n dev.nexa.app/.NexaActivity; then
  echo "LAUNCH FAILED"
  fail=1
fi
sleep 8

adb shell pidof dev.nexa.app | tr -d '\r' | head -1 > "$EVID/pid.txt" || true
echo "app pid: '$(cat "$EVID/pid.txt" 2>/dev/null || true)'"

adb logcat -d > "$EVID/logcat.txt" || fail=1
grep -F "NexaVerify" "$EVID/logcat.txt" | tail -n 5 || echo "(no NexaVerify log lines)"
adb exec-out screencap -p > "$EVID/verify-screenshot.png" || true

echo "== verification =="
pid="$(cat "$EVID/pid.txt" 2>/dev/null || true)"
if [ "$fail" -ne 0 ]; then
  msg="$(tail -n 40 "$EVID/logcat.txt" 2>/dev/null | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=emulator verify: install/launch failed::$msg"
  exit 1
fi
if [ -z "$pid" ]; then
  msg="$(tail -n 40 "$EVID/logcat.txt" 2>/dev/null | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=emulator verify::app process dev.nexa.app is not alive after launch (crash on startup?). logcat tail: $msg"
  exit 1
fi
if ! grep -qF "NEXA_UI_OK" "$EVID/logcat.txt"; then
  msg="$(grep -F "NexaVerify" "$EVID/logcat.txt" | tail -n 5 | sed ':a;N;$!ba;s/\n/%0A/g')"
  echo "::error title=emulator verify::NEXA_UI_OK marker missing from logcat; app log lines: $msg"
  exit 1
fi
echo "== RESULT =="
grep -F "NEXA_UI_OK" "$EVID/logcat.txt" | tail -n 1
