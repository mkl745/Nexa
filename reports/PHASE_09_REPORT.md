# PHASE 09 — Closure Report (Audit & Handoff)

- **Phase:** 09 (UI Language, Layout, Rendering, Text/Graphics/A11y, Navigation/Animation, Mobile)
- **Branch:** `arena/cbd20d8a-nexa` (base `f275d5a` on `main`, HEAD `bd20b64`) — Android verification follow-up delivered on `arena/54a23819-nexa` (see §18)
- **Date:** 2026-12-19 (closure update: status applied 2026-12-19)
- **Primary Status (Contract §15):** **`PASSED_WITH_DOCUMENTED_LIMITATIONS`**

> **Closure Update (2026-12-19):** the former closure basis — the mandatory
> criterion *"A real Nexa UI application builds and runs on a verified Android
> environment"* being unmet — **no longer holds**. That criterion is now met:
> `android-9g.yml` built a debug-signed APK from the 9G generators + Android
> SDK/NDK + Gradle and verified it running on an API 35 x86_64 emulator
> (install → launch → process alive → `NEXA_UI_OK` on-device engine marker;
> CI runs **50591046306**, **50591050127**, **50591996320**), and the project
> owner reports a successful **manual physical-device install** (human
> verification, **not** automated CI). Phase 9 is therefore closed
> **`PASSED_WITH_DOCUMENTED_LIMITATIONS`** (Contract §15), with the
> limitations listed in §11: no on-screen pixel host renderer until Phase 10
> (the app displays the engine's result via a `TextView`), automated CI is
> emulator-only (physical device = manual), no CI-observed arm64 execution
> evidence, no TalkBack sessions, no release signing. Evidence ledger:
> `reports/PHASE_09_9G_VERIFY_REPORT.md` §5; status-application record:
> `reports/PHASE_09_CLOSURE_UPDATE_REPORT.md`.

---

## 1. Executive Summary

Phase 9 delivered the complete pure-Rust headless UI pipeline (9A language/runtime, 9B
reactive state/lifecycle/dispatch/async, 9C fixed-point Layout IR, 9D value-based Scene /
DisplayList / hit-testing / Renderer trait, 9E bundled HarfBuzz/`rustybuzz` text pipeline +
graphics tokens/themes + Semantics IR v1, 9F deterministic `NavStack` & integer-permille
animation timing), plus the SDK-free Android lifecycle/project-generation scaffold and CI
workflow (9G), iOS/desktop/web feasibility plan (9H), headless mobile MVP e2e sample (9I),
and local x86_64 release performance measurements (9J).

Android verification is delivered (2026-12-19): a real Nexa UI app builds and
runs on a verified Android environment — CI-built debug APK, API 35 x86_64
emulator run verified by engine marker + artifacts (runs 50591046306 /
50591050127 / 50591996320), plus owner-reported manual physical-device
install. All pure-Rust headless suites pass on Linux x86_64 (`rustc 1.97.0`,
913 passed / 0 failed / 0 ignored).

## 2. Phase Scope & Objectives

| Workstream | Sub-milestone | Scope |
|---|---|---|
| 1–2 | 9A (`PART1`–`PART6`) | UI language surface, desugaring, C ABI tree, Rust `nexa-ui` host |
| 2 | 9B (`9B0`–`9B6B`) | State, deps, scheduler, erased handlers, hooks, `ui::run`, async spawn |
| 3 | 9C | Pure integer `LU` fixed-point layout engine & Layout IR v1 |
| 4 | 9D | Value-based `Scene`, `DisplayList`, hybrid `Renderer`, hit-testing & dispatch |
| 5 | 9E | `rustybuzz` + bundled Noto fonts, paint tokens/themes, `SemanticsIr` v1 |
| 6 | 9F | `NavStack`, `RouteId` state preservation, deterministic integer animation timing |
| 7 | 9G | Android lifecycle mapping, project generation, CI workflow (`android-9g.yml`) |
| 8 | 9H | iOS, desktop, and web architecture & feasibility (design only) |
| 9 | 9I | Mobile Application MVP sample & headless e2e test |
| 10 | 9J | Headless mobile tests, release perf measurements, device coverage matrix |

## 3. Acceptance Criteria Audit

| Criterion | Result | Evidence | Status |
|---|---|---|---|
| Pure-Rust UI runtime, state, lifecycle, dispatch (9A/9B) | Verified locally | `nexa-ui` unit tests, `reports/PHASE_09_9B4_RERUN_REPORT.md`, `PHASE_09_9B6B_REPORT.md` | **PASS** |
| Deterministic integer `LU` layout engine (9C, `NFR-LAY-01/02`) | Verified on x86_64 | `reports/PHASE_09_9C_IMPL_REPORT.md` | **PASS (host only)** |
| Value-based Scene, DisplayList, hit-testing, dispatch (9D) | Verified locally | `render::tests` (9/9), `reports/PHASE_09_9D_IMPL_REPORT.md` | **PASS** |
| Shared text pipeline, themes/tokens, Semantics IR v1 (9E) | Verified locally | `text::*`, `graphics::*`, `a11y::*`, `reports/PHASE_09_9E_IMPL_REPORT.md` | **PASS** |
| Navigation stack & deterministic integer animation (9F) | Verified locally | `nav::tests` (5/5), `reports/PHASE_09_9F_IMPL_REPORT.md` | **PASS** |
| **A real Nexa UI application builds and runs on a verified Android environment** | **Met (emulator-verified; physical device manual)** | Debug APK (~5.6 MB, artifact `nexa-verify-apk` 5,585,338 B) built from the 9G generators + SDK/NDK + Gradle; API 35 x86_64 emulator: install → launch → process alive → `NEXA_UI_OK` logcat marker + evidence artifact `nexa-verify-evidence` (719,406 B); CI runs 50591046306 / 50591050127 / 50591996320; owner-reported manual physical-device install (not automated CI). `reports/PHASE_09_9G_VERIFY_REPORT.md` §5.4 | **MET (`PASSED_WITH_DOCUMENTED_LIMITATIONS`)** |
| iOS/other platforms feasibility documented (9H) | Verified | `docs/ui/IOS_AND_OTHER_PLATFORMS.md`, `reports/PHASE_09_9H_REPORT.md` | **PASS (design only)** |
| Local performance measurements with methodology (9J) | Verified on x86_64 | `runtime/nexa-ui/tests/mobile_perf_9j.rs`, `reports/PHASE_09_9J_REPORT.md` | **PASS (host only)** |

## 4. Sub-Milestone Matrix (9A–9J)

| ID | Status | Report Path |
|---|---|---|
| 9A | Complete (with documented Core debts) | `reports/PHASE_09_PART1_REPORT.md` – `PHASE_09_PART6_REPORT.md` |
| 9B | Complete (9B.1g blocked; 9B.5b/9B.6b limitations) | `reports/PHASE_09_9B0_REPORT.md` – `PHASE_09_9B6B_REPORT.md` |
| 9C | Complete (design + impl) | `reports/PHASE_09_9C_DESIGN_REPORT.md`, `PHASE_09_9C_IMPL_REPORT.md` |
| 9D | Complete (design + impl) | `reports/PHASE_09_9D_DESIGN_REPORT.md`, `PHASE_09_9D_IMPL_REPORT.md` |
| 9E | Complete (design + followup + impl) | `reports/PHASE_09_9E_DESIGN_REPORT.md`, `PHASE_09_9E_FOLLOWUP_REPORT.md`, `PHASE_09_9E_IMPL_REPORT.md` |
| 9F | Complete (design + impl) | `reports/PHASE_09_9F_DESIGN_REPORT.md`, `PHASE_09_9F_IMPL_REPORT.md` |
| 9G | Complete (CI-verified: APK build + emulator run, 2026-12-19) | `reports/PHASE_09_9G_REPORT.md`, `reports/PHASE_09_9G_VERIFY_REPORT.md` |
| 9H | Complete (design only) | `reports/PHASE_09_9H_REPORT.md` |
| 9I | Complete (headless; Android CI verified 2026-12-19) | `reports/PHASE_09_9I_REPORT.md` |
| 9J | Complete (headless perf; device FPS still unmeasured) | `reports/PHASE_09_9J_REPORT.md` |

## 5. Feature / Claim Audit

- **Implemented & locally verified:** `nexa-ui` state/deps/scheduler/handlers/hooks/`ui::run`,
  integer `LU` layout engine, `build_scene` (with staleness check), `emit_display_list`,
  hybrid `Renderer` trait, exact integer device conversion, clip-aware `hit_test` +
  `dispatch_input`, bundled `rustybuzz` text pipeline + 10 subsetted Noto faces, 4 built-in
  themes, `SemanticsIr` v1 with root-anchor exception, `NavStack` + integer-permille
  `AnimationClock`, Android lifecycle mapping + Gradle/manifest generator, headless MVP e2e,
  and local x86_64 release perf benchmark.
- **Documented limitation (not claimed):** visual/pixel parity, cross-host iOS/Android
  bit-identity, Nexa-source pending futures (every Nexa `await` completes on first poll),
  `Handler::new_async`, node-holding `take` types, real image decoding, emoji/CJK fonts,
  physical device FPS/memory/APK size.
- **Blocked:** iOS Xcode/macOS runner (`OQ-PLAT-01`), 9B.1g Core reassignment.
  (Android verified build/run was blocked on `OQ-3` at the original closure;
  **resolved 2026-12-19** — see §8 and `reports/PHASE_09_9G_VERIFY_REPORT.md`.)

## 6. Architecture & Decision Records

Relevant Phase 9 ADRs in `docs/decisions/`:
- `ADR-0020` (erased escaping closures, Accepted)
- `ADR-0021` (composed props & empty pager, Accepted)
- `ADR-0022` (async fn lowering & `ui::__spawn`, Accepted)
- `ADR-0023` (layout model & cross-host parity, Accepted)
- `ADR-0024` (value-based Scene, DisplayList, hybrid presentation, Proposed)
- `ADR-0025` (shared HarfBuzz text pipeline, Proposed)
- `ADR-0026` (runtime theme tokens, no source style syntax, Proposed)
- `ADR-0027` (Semantics IR beside Layout IR, Proposed)
- `ADR-0028` (vendored pure-Rust `rustybuzz`, Proposed)
- `ADR-0029` (value-based `NavStack` & deterministic integer animation timing, Proposed)

## 7. Verification & Test Results

- **Pre-9D baseline (`f275d5a`):** 891 passed / 0 failed / 0 ignored (73 harnesses).
- **After 9D (`f6a4ebf`):** 900 passed / 0 failed / 0 ignored (73 harnesses).
- **After 9F (`2cd4b6c`):** 905 passed / 0 failed / 0 ignored (73 harnesses).
- **After 9G (`056e342`):** 908 passed / 0 failed / 0 ignored (73 harnesses).
- **After 9I (`443dbb8`):** 909 passed / 0 failed / 0 ignored (74 harnesses).
- **After 9J (`bd20b64`):** 910 passed / 0 failed / 0 ignored (75 harnesses — 909 + `mobile_perf_9j`).
- **After 9G-verify (`b6d0ef8`, closure update `f65ee4a`):** 913 passed / 0 failed /
  0 ignored (78 `test result` targets — +2 `nexa-ui-android` verify tests, +1 android
  generator test).
- **Accepted environment limitation:** rustdoc-limited doctest targets fail to launch
  because `rustdoc` is absent from the provisioned PyPI Rust 1.97.0 wheel
  (**28** at the 9J baseline; **29** since the `nexa-ui-android` crate was added — one
  Doc-test target per documented crate).

## 8. CI / Android Verification Audit

- **Workflow file:** `.github/workflows/android-9g.yml`
- **Status (updated 2026-12-19):** **VERIFIED — observed green** (supersedes the
  original "committed / run unverified"). Observed runs: **50591046306** (push,
  `d448ed5`) and **50591050127** (pull_request, `d448ed5`) — all three jobs green —
  and **50591996320** (pull_request, `f65ee4a`, emulator-verify green). Full ledger
  with failure iterations and root causes: `reports/PHASE_09_9G_VERIFY_REPORT.md` §5.
- **What is now verified (CI, automated):** JDK 17 + Android SDK API 35 + NDK
  `28.0.12433566`; `cargo check` of `nexa-ui` for `aarch64-linux-android` +
  `x86_64-linux-android` + `android::tests`; **debug-signed APK build** (~5.6 MB —
  artifact `nexa-verify-apk` = 5,585,338 bytes) from the 9G generators
  (`runtime/nexa-ui/src/android/project.rs`) + `nexa-ui-android` native library
  (real nexa-ui pipeline in `libnexa_ui_android.so`, JNI glue against the NDK's
  `jni.h`) + Gradle 8.10.2/AGP 8.7.3; **API 35 x86_64 emulator**: `adb install` →
  `am start -W dev.nexa.app/.NexaActivity` → process alive (`pidof`) →
  **`NEXA_UI_OK` logcat marker** emitted by the on-device engine → evidence
  artifacts (`nexa-verify-evidence` = 719,406 bytes: logcat, pid, screencap).
  No signing keys or secrets exist in the repository (debug keystore only).
- **Manual verification (owner-reported, 2026-12-19 — NOT automated CI):** the
  project owner installed and launched the debug APK on a physical Android device.
- **What remains unverified:** automated CI runs **on a physical device** (emulator
  only); CI-observed arm64 execution (the emulator executes the x86_64 library;
  the arm64-v8a library is built from the same source but its only execution
  evidence is the owner's manual install); on-screen pixel rendering of the Nexa
  scene (the app shows the engine's result in a `TextView` — the host renderer is
  Phase 10 scope); TalkBack/accessibility sessions; AAB/release signing.
  Experiment 9A's measurements (JNI bridge overhead, stripped `.so` size +
  16 KB alignment, RTL shaping quality; NDK r30) were not executed.

## 9. Performance & Resource Summary (Host Only)

Measured in `reports/PHASE_09_9J_REPORT.md` (`--release`, x86_64 Linux, `rustc 1.97.0`):
- `TextPipeline::bundled(FontScale::One)` init: **5,331 µs** (5.33 ms)
- Cold first frame (12-child sample): **1,443 µs** (1.44 ms)
- Warm frame average (100 iters, 10 warm-up): **34 µs**
- `libnexa_ui.rlib` (unstripped archive incl. 776 KB bundled fonts): **4.6 MB**
- **Debug APK size (CI artifact, 2026-12-19): 5,585,338 bytes** (~5.6 MB —
  `nexa-verify-apk`, run 50591046306). AAB/release sizes and device FPS:
  **Not measured** (documented limitation, not a Phase 9 gate).

## 10. Security, Safety & Signing Audit

- No private signing keys, keystores, or credentials are stored in the repository;
  `generate_app_build_gradle` references `NEXA_KEYSTORE_*` environment variables only.
- First-party `nexa-ui` crates remain pure safe Rust.

## 11. Known Limitations & Preserved Debts

All prior documented limitations remain preserved and unresolved:
- **Pending-future gap (9B.6b):** every Nexa-source `await` completes on its first poll.
- **`Handler::new_async` gate** and **node-holding `take` types**.
- **9B.1g** (Core reassignment) blocked.
- **Core debts:** enum double-free, partial-move, reassignment, `.clone()` E0801,
  owned-event leak, format diffs.
- **Doctest/rustdoc gap:** rustdoc-limited doctest targets (28 at 9J; 29 since
  `nexa-ui-android` was added).
- **Flaky `nexa-http` tests** (pre-existing): `the_per_connection_request_cap_is_enforced`
  (`tests/reliability.rs`) and `concurrent_clients_are_all_served`
  (`tests/server.rs`) — both flaked on CI and are both **root-caused and
  fixed test-side 2026-12-20** (assertions unchanged; full analysis in
  `reports/PHASE_09_CLOSURE_UPDATE_REPORT.md` §6 and `docs/testing/TESTING.md`).
  The flaked run ids are retained there; any future reappearance is a real
  failure, not a known flake.
- **Android limitations (updated 2026-12-19)** — the basis of
  `PASSED_WITH_DOCUMENTED_LIMITATIONS`:
  - **No on-screen pixel host renderer until Phase 10** — the verify app runs the
    real engine and displays its result via a `TextView`; rasterizing the
    `Scene`/`DisplayList` to a surface is Phase 10 scope.
  - **Automated CI is emulator-only** (API 35 x86_64); the physical-device install
    is **owner-reported manual verification**, not automated CI.
  - **No CI-observed arm64 execution evidence** (emulator runs x86_64; the
    arm64-v8a library is built from the same source).
  - **No TalkBack / on-device accessibility sessions** (semantics IR is computed
    on-device; no screen-reader session).
  - **No release signing / AAB / Play distribution** (debug keystore only).
  - **Experiment 9A measurements unexecuted** (JNI bridge overhead, stripped
    `.so` size + 16 KB alignment, RTL shaping; NDK r30 protocol).

## 12. Open Questions & Blockers

| Group | Open IDs | Blocks Phase 10? |
|---|---|---|
| UI / Runner | `OQ-UI-20`, `OQ-UI-21` | No (for preview consumers) |
| Layout | `OQ-LAY-03/04/06/07/08/10–14` | Partially (scroll/flex defaults) |
| Rendering | `OQ-RND-04/05/07/10` | No (for TUI/SVG structural preview) |
| Text / GFX | `OQ-TXT-03`, `OQ-GFX-02/03/04` | No |
| Nav / Anim | `OQ-NAV-01..06`, `OQ-ANI-01..04` | No |
| Platform | ~~`OQ-3` (Android SDK/NDK)~~ **resolved 2026-12-19**, `OQ-PLAT-01..03` | No for TUI/SVG; ~~Yes for device runs~~ device runs verified (emulator CI + owner-reported manual device install) |

## 13. Deviations from Plan

- 9G, 9I, and 9J could not run Android SDK/NDK locally due to sandbox constraints (`OQ-3`);
  delivered as pure-Rust modules, local headless e2e/perf tests, and CI workflow.
- 9D/9F/9G/9I/9J kept all frozen compiler stages (parser, sema, HIR) untouched.

## 14. Documentation Inventory

- `docs/ui/LAYOUT_ENGINE.md` (9C)
- `docs/ui/RENDERING_ARCHITECTURE.md` (9D)
- `docs/ui/GRAPHICS_TYPOGRAPHY.md`, `docs/ui/ACCESSIBILITY.md` (9E)
- `docs/ui/NAVIGATION_ANIMATION.md` (9F)
- `docs/ui/IOS_AND_OTHER_PLATFORMS.md` (9H)
- `examples/mobile_mvp_9i/README.md` (9I)
- `docs/decisions/ADR-0020`–`ADR-0029`
- `.github/workflows/android-9g.yml`

## 15. Frozen Surfaces Check

Parser, sema, and HIR lowering were **not** modified in 9D–9J. Layout IR v1 schema was
**not** modified.

## 16. Risks & Mitigations

- **Risk:** Android CI workflow has not yet been observed running.
  - **RESOLVED 2026-12-19:** `android-9g.yml` observed green at `d448ed5`/`f65ee4a`
    (runs 50591046306 / 50591050127 / 50591996320) including APK build and emulator
    run; `OQ-3` closed. Residual risks moved to §11's Android limitations.
- **Risk:** `ADR-0024`–`ADR-0029` remain `Proposed`.
  - **Mitigation:** Record formal acceptance before locking Phase 10 preview contracts.

## 17. Reproducibility Instructions

```bash
# Run full workspace tests (expect 913 passed / 0 failed / 0 ignored across
# 78 test targets; 29 rustdoc-limited doctest targets without rustdoc —
# was 910/75/28 at the 9J baseline, +3 tests/+1 crate from 9G-verify)
cargo test --workspace --offline --no-fail-fast

# Run Phase 9 mobile MVP e2e test
cargo test -p nexa-ui --test mobile_mvp_9i --offline

# Run Phase 9J headless performance benchmark
cargo test -p nexa-ui --test mobile_perf_9j --release --offline -- --nocapture
```

## 18. Repository State & Key Commits (`arena/cbd20d8a-nexa`)

- `f275d5a` — Base (`main`, post-9E PR #43 merge)
- `f6a4ebf` — `feat(nexa-ui): implement Phase 09 9D rendering architecture`
- `d235ebe` — `docs(ui): Phase 09 9F-design navigation and animation architecture`
- `2cd4b6c` — `feat(nexa-ui): implement Phase 09 9F navigation and animation`
- `056e342` — `feat(nexa-ui): add Phase 09 9G Android integration scaffold and CI workflow`
- `c016536` — `docs(ui): Phase 09 9H iOS and other platforms architecture and feasibility`
- `443dbb8` — `feat(nexa-ui): add Phase 09 9I mobile app MVP sample and e2e test`
- `bd20b64` — `test(nexa-ui): add Phase 09 9J headless mobile perf measurements and report`

Android verification follow-up on `arena/54a23819-nexa` (Hygiene Fixes 1–2 +
9G-verify, 2026-12-19/20): `efebe40` (audit), `bb1d920`+`a2655f1` (F-01),
`0a3d1a3` (F-02), `bb51eea`+`85849c4` (F-03), `5243fd3`+`135bb7e` (F-04),
`52f8f0b` (F-05), `60dcceb` (F-08 root docs + license decision),
`2735eb9`/`7c66134`/`6a6ebca` (hygiene reports), `4540534`+`b80118c` (frozen
lint exception + fmt policy), `2f16219` (graceful_shutdown flake fix),
`b6d0ef8` (9G-verify step 1: APK build path), `db65188` (MSRV observability),
`bb91de2`+`c8dcb88`+`d448ed5` (emulator run path iterations → verified green),
`f65ee4a` (9G-verify report). Closure Update commits follow in
`reports/PHASE_09_CLOSURE_UPDATE_REPORT.md` §9.

## 19. Artifacts & Logs

- All Phase 09 reports reside in `reports/PHASE_09_*.md`.
- Local test logs from this session were written to `/tmp/s_9d_impl_*.log`,
  `/tmp/s_9f_impl_final.log`, `/tmp/s_9g_final.log` (ephemeral sandbox `/tmp`).

## 20. Phase 10 Handoff

- **Can Phase 10 proceed?** **Yes — fully unblocked (headless) as of 2026-12-19.**
  The headless preview consumers (**TUI preview**, **SVG preview**, **Studio core**)
  can proceed immediately against the verified 9C `LayoutIr`, 9D
  `Scene`/`DisplayList`/`Renderer`, 9E text/theme/a11y, and 9F
  `NavStack`/`AnimationClock` APIs. The former blocker `OQ-3` is resolved, so
  device-side verification tooling is also available (CI emulator + owner device).
- **Phase 10 scope reminder:** on-screen host rendering of `Scene`/`DisplayList`
  (the Android/iOS/desktop surface renderers) is **Phase 10 work** and remains
  unimplemented — the Phase 9 verify app displays the engine's result via a
  `TextView` and is not a pixel renderer.
- **What remains dependent on deferred items?** TalkBack/VoiceOver verification
  (OQ-A11Y-05), device FPS/memory profiling, Exp 9A measurements, and live
  suspending network requests in Nexa source.

## 21. Final Sign-Off & Closure Statement

Phase 09 is closed with primary status **`PASSED_WITH_DOCUMENTED_LIMITATIONS`**
per Contract §15 (status applied 2026-12-19 by the Closure Update task,
`reports/PHASE_09_CLOSURE_UPDATE_REPORT.md`). The mandatory criterion — *a real
Nexa UI application builds and runs on a verified Android environment* — is met:
CI-built debug APK (from the 9G generators + Android SDK/NDK + Gradle) verified
running on an API 35 x86_64 emulator with an on-device engine marker and
artifacts (runs 50591046306 / 50591050127 / 50591996320), plus owner-reported
manual physical-device install. The documented limitations in §11 (no on-screen
pixel host renderer until Phase 10, emulator-only automated CI, no CI-observed
arm64 execution evidence, no TalkBack sessions, no release signing) are exactly
what keeps the status at `PASSED_WITH_DOCUMENTED_LIMITATIONS` rather than
`PASSED`. All pure-Rust headless suites pass (913/0/0). No Phase 10 work was
started by this phase.

**Stop here as instructed.**
