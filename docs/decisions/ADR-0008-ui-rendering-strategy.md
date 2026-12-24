# ADR-0008: Hybrid UI Rendering Over Canonical Layout IR (Android-First)

- **Status:** Accepted (Conditional — Gate OQ-3: **CLEARED 2026-12-19** — verified CI APK build + API 35 emulator run (runs 50591046306/50591050127/50591996320) and owner-reported manual physical-device install; Exp 9A measurements remain unexecuted — see [ADR-0014](ADR-0014-android-ndk-experiment-9a-protocol.md))
- **Date:** 2026-12-16 (updated for OQ-3 protocol; OQ-3 cleared 2026-12-19)

## Context

Nexa plans declarative UI starting on Android, plus headless previews (TUI, SVG, Web Viewer). We must compare (a) pure custom GPU rendering (Flutter/Impeller-style), (b) pure native OS widgets, and (c) hybrid rendering.

## Decision

1. **Canonical Layout IR + Vector Scene Graph:** One pure-CPU Flexbox/Stack/Logical-RTL layout tree feeds Android, TUI, SVG, and Web Viewer.
2. **Hybrid Rendering on Android (API 29+, targetSdk 36, 16 KB ELF aligned via NDK r28+/r30+):**
   - Thin Kotlin host shell maps interactive controls/text-editing/accessibility/IME/system chrome to **native Android Views** (`EditText`, TalkBack, `StaticLayout` shaping).
   - Custom shapes, badges, charts, and non-widget visuals draw via the **Vector Scene Graph** onto Android hardware-accelerated `Canvas` (swappable for Skia/Vulkan/Impeller-style later if warranted).
3. **Explicit Non-Promise:** Reject universal pixel parity across platforms; promise consistent structure, semantics, accessibility, and design tokens.
4. **Hard Android Mandate:** Pass `-Wl,-z,max-page-size=16384 -Wl,-z,common-page-size=16384` (NDK r28+ default) and verify via `readelf -l` in CI (Google Play enforcement 2027-02-01).

## Alternatives Considered

- **Pure custom GPU renderer (Skia/Impeller) from Day 1:** Rejected for MVP 4 — adds ~5–15+ MiB per ABI (Skia + HarfBuzz + ICU) and forces multi-year reimplementation of IME, autofill, TalkBack, BiDi text selection, and overscroll physics.
- **Pure native OS controls with no Vector Scene Graph:** Rejected — weakens custom drawing, charts, and headless SVG parity.

## Consequences

- **Positive:** Lean native `.so` (target 1–4 MiB core); native accessibility/IME/Arabic shaping free on Android; headless TUI/SVG works with zero SDK/GPU.
- **Negative / Risk (OQ-3 — NOT CLEARED):** JNI mutation-batching overhead, stripped `.so` size, and Arabic/RTL shaping MUST be measured via **Experiment 9A** (`experiments/exp_9a_android/run_exp_9a.sh`) on real/emulated Android API 35+ with **NDK r30 (`30.0.16248370`)** (or r28+ minimum) — see [ADR-0014](ADR-0014-android-ndk-experiment-9a-protocol.md). **No desktop estimates are substituted.** iOS/Desktop/Web remain Tier 3 unverified until runners exist.
