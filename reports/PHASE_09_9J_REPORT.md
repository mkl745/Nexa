# PHASE 09 — 9J: Mobile Tests and Performance Report

**Phase:** 09 · **Step:** 9J (Mobile Tests and Performance)
**Branch:** `arena/cbd20d8a-nexa` (base `443dbb8` — 9I complete)
**Status:** **COMPLETE (HEADLESS/LOCAL) · DEVICE/EMULATOR BLOCKED (OQ-3)**

---

## 1. Pre-condition gate

- Baseline from `reports/PHASE_09_9I_REPORT.md`: **909 passed / 0 failed / 0 ignored**
  across 74 harnesses (28 rustdoc-limited doctest targets accepted).
- New test added: `runtime/nexa-ui/tests/mobile_perf_9j.rs` (1 test harness → **910 passed**).

## 2. Local performance measurements (Contract §12 methodology)

- **Hardware / OS:** `Linux e2b.local 6.1.158+ x86_64 GNU/Linux` (sandbox container)
- **Toolchain:** `rustc 1.97.0 (2d8144b78 2026-07-07)`, offline
- **Build profile:** `--release` (optimized)
- **Workload:** `build_sample_screen` (10 `Text` list items + 1 `Button` + 1 `TextField`,
  viewport 360×640 dp LTR, bundled `FontScale::One` `TextPipeline`)
- **Warm-up / repetition:** 10 warm-up frames, then 100 measured iterations
  (`layout_committed` + `build_scene` + `emit_display_list` + `build_semantics`)
- **Measurement tool:** `std::time::Instant` inside `mobile_perf_9j`
- **Reproducible command:**
  `cargo test -p nexa-ui --test mobile_perf_9j --release --offline -- --nocapture`

| Metric | Raw result | Notes |
|---|---:|---|
| `TextPipeline::bundled(FontScale::One)` init | **5,331 µs** (5.33 ms) | One-time startup cost |
| Cold first frame (layout + scene + display list + a11y) | **1,443 µs** (1.44 ms) | Includes initial glyph shaping |
| Warm frame average (100 iters) | **34 µs** (total 3,421 µs) | Headless CPU only; excludes rasterization |
| Display list command count | **13** | 12-child sample screen |
| `target/release/libnexa_ui.rlib` size | **4.6 MB** | Unstripped Rust rlib archive (includes 776 KB subsetted Noto fonts); **not** an Android APK size |

**Limitations:** These numbers measure the pure-Rust headless CPU pipeline on x86_64
Linux only. They do **not** include GPU/Canvas rasterization, JNI overhead, ART startup,
or Android APK/AAB compression.

## 3. Device / emulator coverage matrix

| Area | Local sandbox | CI (`.github/workflows/android-9g.yml`) | Physical device / emulator |
|---|---|---|---|
| Layout correctness (9C) | **Covered** | Pending | Not covered (OQ-3) |
| State, lifecycle, hooks, dispatch (9B/9D) | **Covered** | Pending | Not covered |
| Text shaping, themes, a11y IR (9E) | **Covered** | Pending | Not covered (no TalkBack/VoiceOver) |
| Navigation & animation timing (9F) | **Covered** | Pending | Not covered |
| Android lifecycle mapping & project gen (9G) | **Covered** | Pending | Not covered |
| Mobile MVP e2e (9I) | **Covered** (headless) | Pending | Not covered |
| Startup / frame CPU cost (9J) | **Measured** (x86_64) | Not run | **BLOCKED** (no SDK/NDK/emulator) |

## 4. Handoff

All Phase 09 workstreams 9A–9J have reports and committed artifacts on
`arena/cbd20d8a-nexa`. **The Phase 09 closure report (`reports/PHASE_09_REPORT.md`) is
next.** Stop here as instructed — Phase 9 closure and Phase 10 not started.
