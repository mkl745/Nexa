# Experiment 9A — Android NDK r30 Hybrid Bridge, `.so` Size & RTL Shaping (OQ-3)

> **Status: BLOCKED / NOT EXECUTED in Phase 01–02 Arena sandbox.**  
> No Android SDK, NDK, Java, `/dev/kvm`, emulator, or physical API 35+ device is available in the sandbox, and `dl.google.com` is blocked by the outbound network allowlist. **Zero desktop estimates are substituted.**

## Target Toolchain (Pinned)
- **Android NDK LTS:** `r30` (`android.ndkVersion "30.0.16248370"`, released Sep 2026; Linux zip `738,633,529` B, SHA-1 `5107f898313790e449e87eee2183d9a20602dee9` — verified from `android/ndk` GitHub releases & `developer.android.com/ndk/downloads`).
- **Minimum fallback:** NDK `r28+` (16 KB ELF alignment default).
- **Android target API:** API `35` or `36` (`aarch64-linux-android`, `arm64-v8a`).
- **Device/Emulator:** Physical low-end ARM64 device (`HW-MOB-LOW`) preferred, or API 35+ AVD with KVM acceleration.

## Required Measurements (When Host Is Provisioned)
1. **Hybrid bridge overhead:** Measure 10,000 batched JNI mutation calls + single round-trip latency (median, p95, p99, IQR over ≥30 runs after 5 warm-ups) from Kotlin `ComponentActivity` → `libnexa_exp9a.so`.
2. **`.so` size & 16 KB ELF alignment:** Measure raw and stripped `arm64-v8a` `.so` bytes, compressed AAB entry bytes, and verify `readelf -l` `LOAD` segment alignment is `0x4000` (16,384 bytes) or higher.
3. **RTL text shaping:** Render mixed Arabic/English (`"Nexa تجربة 123"`) + Devanagari/emoji sample via Android native `StaticLayout` vs. HarfBuzz reference metrics; capture PNG screenshot & inspect BiDi run ordering + glyph joining + cursor hit-testing on API 35+.

## Execution

```bash
export ANDROID_HOME=/path/to/android/sdk
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/30.0.16248370"
bash experiments/exp_9a_android/run_exp_9a.sh
```

The script is intentionally **fail-closed**: if any prerequisite is missing, it prints exact diagnostics and exits non-zero (`2`) without emitting fabricated metrics.
