# iOS and Other Platforms — Architecture & Feasibility (Phase 09 9H)

- **Status:** Architecture & feasibility plan complete (**design only; no implementation**).
- **Date:** 2026-12-19
- **Owner:** Phase 09 9H (Workstream 8).
- **Contracts consumed:** 9C `LayoutIr` (`docs/ui/LAYOUT_ENGINE.md`), 9D `Scene`/`DisplayList`/`Renderer`
  (`docs/ui/RENDERING_ARCHITECTURE.md`, `ADR-0024`), 9E text/graphics/a11y
  (`docs/ui/GRAPHICS_TYPOGRAPHY.md`, `docs/ui/ACCESSIBILITY.md`), 9F `NavStack`/`AnimationClock`
  (`docs/ui/NAVIGATION_ANIMATION.md`, `ADR-0029`), `NFR-LAY-01/02`.

## 1. Platform Support Status Table

No untested renderer or platform is claimed as supported.

| Target | Tier | Status | Verification surface | Blocker |
|---|---|---|---|---|
| **Headless Linux (x86_64)** | Tier 1 | **Supported (core)** | Local sandbox & CI (`908/0/0`) | None for core runtime/layout/scene/text/nav |
| **Android (arm64-v8a / x86_64)** | Tier 2 | **Planned (CI-driven)** | GitHub Actions `.github/workflows/android-9g.yml` (pending) | No local SDK/NDK; JNI `cdylib` + Canvas renderer not yet built |
| **iOS (arm64 / simulator)** | Tier 3 | **Blocked (design only)** | None yet (requires macOS runner) | Apple Xcode, iOS SDK, clang, code signing, macOS CI runner |
| **Desktop — Linux** | Tier 3 | **Planned** | None yet | Needs display backend (wgpu/Skia/Cairo) over 9D `DisplayList` |
| **Desktop — macOS** | Tier 3 | **Planned** | None yet | Same as Linux + macOS runner |
| **Desktop — Windows** | Tier 3 | **Planned** | None yet | Same as Linux + Windows runner |
| **Web (WASM + Canvas/WebGL)** | Tier 3 | **Planned** | None yet | Needs `wasm32-unknown-unknown` build + DOM/Canvas renderer + IME bridge |
| **Headless preview (TUI / SVG)** | Phase 10 | **Planned** | None yet | Out of scope for Phase 09; consumes 9D `DisplayList` |

## 2. iOS Integration Requirements

To move iOS from **Blocked** to **Planned / Verified**:
1. **Toolchain:** macOS host with Xcode 16+, iOS SDK 18+, Apple `clang`, Rust targets
   `aarch64-apple-ios` and `aarch64-apple-ios-sim`.
2. **Bridge:** C-ABI / static library (`staticlib`) linked into a thin Swift/Objective-C
   host shell (no GC/VM overhead, per `ADR-0006` / `ADR-0007`).
3. **Lifecycle mapping:** `UIApplicationDelegate` / `UISceneDelegate` events map to the
   same Nexa lifecycle model as Android 9G (`MountRoot`, `ResumeFrames` via
   `CADisplayLink`, `PauseFrames`, `SuspendPresentation`, `ShutdownTree`, `NavigateBack`).
4. **Native leaf hosting:** `UITextField` / `UITextView` for IME/selection/autofill placed
   strictly at engine-computed frames (`RND-R-11`); UIKit never determines layout geometry.
5. **Accessibility:** Map 9E `SemanticsIr` to `UIAccessibility` elements (VoiceOver).
6. **Packaging & signing:** `.ipa` packaging and Apple code signing via CI secrets
   (provisioning profiles/certificates never stored in the repo).

## 3. Cross-Host Parity Preservation (`NFR-LAY-01 / NFR-LAY-02`)

A future iOS (or desktop/web) target preserves parity **by construction**:
- **Layout:** Runs the identical pure-Rust 9C `layout_committed` in integer `LU`.
- **Text:** Uses the identical vendored `rustybuzz` + bundled Noto font subset (9E);
  platform text stacks are **not** used for measurement.
- **Scene & DisplayList:** Consumes the identical 9D `Scene` / `DisplayList` and exact
  integer `frame_to_px` conversion.
- **Navigation & animation:** Runs the identical 9F `NavStack` and integer-permille
  `AnimationClock` driven by `CADisplayLink` / `requestAnimationFrame` timestamps; no
  `UIView.animate`, `UINavigationController`, or CSS transitions may drive geometry/timing.
  DisplayList v2 transform/opacity tracks the same rule (ADR-0052): rotation, scale,
  and platform animation delegates remain out of contract; translation scopes only.

## 4. Desktop & Web Renderer Feasibility

| Surface | Fits existing 9C–9F contracts? | Key requirement |
|---|---|---|
| Desktop (Linux/macOS/Windows) | **Yes** — consumes `DisplayList` directly | Thin windowing + 2D vector backend (e.g. `wgpu`/Vello or Cairo/Skia) + keyboard/pointer → `NormalizedInput` |
| Web (WASM) | **Yes** — `nexa-ui` is pure Rust with no OS calls | `wasm32-unknown-unknown` target, Canvas2D/WebGL `Renderer`, `requestAnimationFrame` → `AnimationClock`, DOM `<input>` native slot |

## 5. Verification Matrix (Sandbox vs CI vs Nowhere Yet)

| Check | Local Arena Sandbox | GitHub Actions CI | Nowhere Yet |
|---|---|---|---|
| Pure-Rust core (9A–9F, `nexa-ui` tests) | **Yes** (`908/0/0`) | **Yes** | — |
| Android `cargo check` / SDK / NDK | No (no JDK/SDK/NDK) | **Yes** (`android-9g.yml`, pending) | Device/emulator visual tests |
| iOS build / simulator | No (Linux, no Xcode) | Requires `macos-latest` runner | Physical iOS device signing/testing |
| Desktop GPU/windowing renderer | No display server | Headless software renderers only | Interactive HiDPI/IME testing |
| Web WASM build | Not provisioned | Feasible on `ubuntu-latest` | Cross-browser IME/a11y testing |

## 6. Revisit Criteria

Revisit each blocked target when:
- **iOS:** a macOS runner with Xcode 16+ is enabled in CI and `OQ-3` (Android) closes cleanly (`OQ-3` closed 2026-12-19 — the macOS/Xcode runner remains the open half).
- **Desktop / Web:** Phase 10 preview renderers (TUI/SVG/Web) begin consuming `DisplayList`.

## 7. Open Questions

| ID | Exact question | Owner |
|---|---|---|
| **OQ-PLAT-01** | Is a `macos-latest` GitHub Actions runner approved for iOS CI builds and simulator tests? | Infra / user |
| **OQ-PLAT-02** | Which desktop 2D backend (Skia, Vello/wgpu, Cairo, platform-native) is preferred after MVP 4? | Phase 10 |
| **OQ-PLAT-03** | Should Web (WASM) ship as a Phase 10 preview consumer before any production web app target? | Phase 10 |
