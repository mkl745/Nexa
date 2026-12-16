#!/usr/bin/env bash
# Fail-closed prerequisite & measurement harness for OQ-3 / Experiment 9A.
# Never emits desktop proxy numbers or fake Android measurements.
set -euo pipefail

echo "=== Nexa Experiment 9A (OQ-3): Android Prerequisite Probe ==="
echo "Date (UTC): $(date -u +%Y-%m-%dT%H:%M:%SZ)"
echo "Host: $(uname -srm)"

MISSING=0

check_env_dir() {
  local name="$1"
  local val="${!name:-}"
  if [ -z "$val" ] || [ ! -d "$val" ]; then
    echo "MISSING: $name is unset or not a directory (${val:-<unset>})"
    MISSING=1
  else
    echo "OK: $name=$val"
  fi
}

check_cmd() {
  local cmd="$1"
  if command -v "$cmd" >/dev/null 2>&1; then
    echo "OK: $cmd -> $(command -v "$cmd")"
  else
    echo "MISSING: $cmd not found on PATH"
    MISSING=1
  fi
}

SDK_ROOT="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [ -z "$SDK_ROOT" ] || [ ! -d "$SDK_ROOT" ]; then
  echo "MISSING: ANDROID_HOME / ANDROID_SDK_ROOT unset or missing"
  MISSING=1
else
  echo "OK: SDK_ROOT=$SDK_ROOT"
fi

check_env_dir "ANDROID_NDK_HOME"
check_cmd "adb"
check_cmd "java"
check_cmd "readelf"

# Check NDK version >= r28 (prefer r30 = 30.0.16248370)
if [ -n "${ANDROID_NDK_HOME:-}" ] && [ -f "$ANDROID_NDK_HOME/source.properties" ]; then
  REV=$(grep -E '^Pkg\.Revision\s*=' "$ANDROID_NDK_HOME/source.properties" | cut -d= -f2 | tr -d '[:space:]')
  echo "NDK Pkg.Revision: $REV"
  MAJOR="${REV%%.*}"
  if [ "$MAJOR" -lt 28 ]; then
    echo "FAIL: NDK major version $MAJOR < 28 (16 KB ELF alignment default requires r28+, prefer r30+)"
    MISSING=1
  fi
else
  echo "MISSING: NDK source.properties not found"
  MISSING=1
fi

# Check connected API 35+ device or emulator
DEVICE_COUNT=0
if command -v adb >/dev/null 2>&1; then
  DEVICE_COUNT=$(adb devices | awk 'NR>1 && $2=="device" {c++} END {print c+0}')
  echo "Connected adb devices (state=device): $DEVICE_COUNT"
  if [ "$DEVICE_COUNT" -eq 0 ]; then
    echo "MISSING: No API 35+ Android device or running emulator attached"
    MISSING=1
  else
    API=$(adb shell getprop ro.build.version.sdk | tr -d '\r')
    ABI=$(adb shell getprop ro.product.cpu.abi | tr -d '\r')
    PAGE=$(adb shell getconf PAGE_SIZE | tr -d '\r' || echo "unknown")
    echo "Device: API=$API ABI=$ABI PAGE_SIZE=$PAGE"
    if [ "${API:-0}" -lt 35 ]; then
      echo "FAIL: Device API $API < 35"
      MISSING=1
    fi
  fi
fi

if [ "$MISSING" -ne 0 ]; then
  echo ""
  echo "RESULT: BLOCKED (exit 2) — OQ-3 CANNOT be cleared in this environment."
  echo "Do NOT substitute desktop benchmarks for Android measurements."
  exit 2
fi

echo ""
echo "Prerequisites satisfied. Checking for built Experiment 9A artifacts..."
SO_PATH="${1:-target/exp_9a/libnexa_exp9a.so}"
if [ ! -f "$SO_PATH" ]; then
  echo "INFO: Prerequisites ready, but $SO_PATH has not been built yet (Phase 09 native shell pending)."
  echo "Build the Phase 09 Android JNI probe .so with NDK clang targeting aarch64-linux-android35, then re-run:"
  echo "  bash experiments/exp_9a_android/run_exp_9a.sh path/to/libnexa_exp9a.so"
  exit 3
fi

echo "=== .so Size ==="
stat -c '%n: %s bytes' "$SO_PATH"
echo "=== ELF 16 KB LOAD Alignment Check ==="
readelf -l "$SO_PATH" | awk '/LOAD/{getline; print}'
exit 0
