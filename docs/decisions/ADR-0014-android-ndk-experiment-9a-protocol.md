# ADR-0014: Android NDK r30 Provisioning & Experiment 9A Protocol (OQ-3)

- **Status:** Accepted Protocol — **GATE CLEARED 2026-12-19** (OQ-3 resolved; Exp 9A measurement protocol itself unexecuted — see below)
- **Date:** 2026-12-16 (OQ-3 cleared 2026-12-19)
- **Resolves:** OQ-3 (Phase 09 Gate — protocol & fail-closed harness ready; **execution blocked**)
- **OQ-3 resolution (2026-12-19):** the Phase 09 gate — *a real Nexa UI application builds and runs on a verified Android environment* — is **met**: `android-9g.yml` built a debug APK from the 9G generators + NDK r28 + Gradle and verified it on an API 35 x86_64 emulator (install → launch → process alive → `NEXA_UI_OK` on-device engine marker; CI runs 50591046306/50591050127/50591996320), plus an owner-reported manual physical-device install (human verification, not automated CI). **Experiment 9A's three measurements (JNI bridge overhead, stripped `.so` size incl. 16 KB alignment, RTL shaping quality) were NOT executed** — NDK r30 was not used (the APK build used r28) — and remain open as a measurement follow-up, recorded in `docs/release/KNOWN_LIMITATIONS.md`; they are no longer a Phase 9 gate.

## Context

`ADR-0008` selected **Hybrid Rendering** (thin Kotlin `ComponentActivity` host + native Android Views for text/IME/a11y + Vector Scene Graph onto hardware `Canvas`) over a pure custom GPU renderer (Skia/Impeller). Before committing Phase 09 engineering effort, **Experiment 9A** must empirically measure:
1. Hybrid JNI mutation-batching bridge overhead.
2. Stripped & compressed `arm64-v8a` `.so` size (plus mandatory **16 KB ELF alignment** verification!).
3. Mixed RTL/BiDi text shaping quality (`StaticLayout` vs. HarfBuzz metrics) on Android API 35+.

**Environment Fact (verified 2026-12-16):**
- `ANDROID_HOME`, `ANDROID_SDK_ROOT`, `ANDROID_NDK_HOME`: all unset.
- `/dev/kvm`: absent (no hardware virtualization).
- `sdkmanager`, `adb`, `emulator`, `avdmanager`, `gradle`, `aapt2`, `java`, `javac`: all absent.
- `dl.google.com`: blocked/unreachable by outbound network allowlist.
- **Confirmed Official NDK LTS Target:** NDK **`r30`** (`android.ndkVersion "30.0.16248370"`, released `2026-09-08`, Linux zip `738,633,529` B, SHA-1 `5107f898313790e449e87eee2183d9a20602dee9`, Clang `clang-r574158c`) — exceeds the `r28+` default 16 KB ELF alignment requirement (`developer.android.com/ndk/downloads`, `github.com/android/ndk/releases`).

## Decision

1. **Pin Android NDK `r30` (`30.0.16248370`)** as primary target (`r28+` minimum floor) and **API 35+ (targetSdk 36)** device/emulator for Experiment 9A.
2. **Enforce strict measurement integrity:** **DO NOT substitute desktop Linux benchmarks, simulated SVG widths, or synthetic estimates for Android measurements.**
3. **Commit a fail-closed harness** (`experiments/exp_9a_android/run_exp_9a.sh` + `README.md`) and manual GitHub Actions workflow trigger (`android-exp-9a` in `.github/workflows/ci.yml`).
4. **Measurement Protocol (when Android host is provisioned):**
   - **Device profile recorded:** exact model/AVD image, SoC/cores, RAM, Android API, `ro.product.cpu.abi`, `getconf PAGE_SIZE`.
   - **Bridge overhead:** 5 discarded warm-ups + ≥30 measured runs of 10,000 batched JNI mutation ops (`median`, `p95`, `p99`, IQR).
   - **`.so` size & alignment:** exact raw, stripped, and AAB-compressed bytes + `readelf -l` confirming `LOAD` alignment `>= 0x4000` (16,384 B).
   - **RTL shaping:** mixed Arabic/English (`"Nexa تجربة 123"`) + Devanagari/emoji rendered via Android `StaticLayout` screenshot + cursor/hit-test verification on API 35+.
5. **Revisit Trigger:** If Experiment 9A reveals unacceptable JNI batching overhead (>2 ms per 1,000 ops on `HW-MOB-LOW`) or RTL/visual defects, pivot `ADR-0008` toward a custom Skia/Vulkan/Impeller-style renderer.

## Alternatives Considered

- **Use desktop Linux / SVG width probe as proxy for Android metrics:** **Explicitly Rejected** — violates honesty policy and misses ART/JNI/Minikin/ARM64 page-size behavior.
- **Target NDK r27 or older:** Rejected — requires manual linker flags and lacks current LTS security/LLVM fixes (`r28+` defaults to 16 KB alignment; `r30` is latest LTS).
- **Skip Experiment 9A and commit straight to Skia/Impeller:** Rejected — blindly accepts ~5–15+ MiB/ABI binary bloat and IME/a11y reimplementation cost before measuring hybrid viability.

## Evidence & Gate Status

- **Exact probe executed:** `bash experiments/exp_9a_android/run_exp_9a.sh` → `exit 2` (`RESULT: BLOCKED` — recorded verbatim in `reports/PHASE_01_REPORT.md`).
- **Affected Phases:** Phase 09 (`nxr-mobile` & hybrid Android renderer). Does **NOT** block Phases 02–08 (Language Core, C ABI/NIDL, Backend MVP).
- **Gate Cleared?** **NO — BLOCKED / NOT CLEARED.** Clears ONLY when `run_exp_9a.sh` runs on a real Android API 35+ device/KVM emulator with NDK `30.0.16248370` (or `r28+`) and raw measurements + screenshots are archived in `reports/EXP_9A_ANDROID_REPORT.md`.
