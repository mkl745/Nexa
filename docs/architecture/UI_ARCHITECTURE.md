# UI & Mobile Architecture

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Covers:** Workstream 10 (Declarative UI, Rendering Comparison, Android, iOS/Web/Desktop Feasibility). Preview engine details live in [PREVIEW_ARCHITECTURE.md](PREVIEW_ARCHITECTURE.md).  
> **Related ADR:** [ADR-0008](../decisions/ADR-0008-ui-rendering-strategy.md).

---

## 1. Honest Framing: No Universal Pixel Parity Promise

Cross-platform UI toolkits routinely overpromise identical pixels across every OS and pay the price in uncanny scrolling, broken IME/accessibility, giant bundled font/rasterizer binaries, and janky platform integration.

**Nexa's stance ([ADR-0008](../decisions/ADR-0008-ui-rendering-strategy.md)):**
- Guarantee **consistent layout structure, state semantics, accessibility roles, and theme tokens** from one declarative source.
- Prefer **native platform ergonomics** (system IME, screen readers, text selection, haptic/overscroll feel) over bit-identical pixels.
- Explicitly validate **Android first**; keep iOS, desktop, and web as **Tier 3 experimental plans** until real SDKs and CI hardware exist.

---

## 2. Rendering Approach Comparison

| Dimension | Pure Custom GPU Renderer (Flutter/Impeller-style) [1](https://docs.flutter.dev/perf/impeller) | Pure Native Controls (React Native-style bridge) | **Hybrid Rendering (CHOSEN)** |
|---|---|---|---|
| **Binary / `.so` size** | Heavy: Skia/Impeller + HarfBuzz + ICU adds ~5–15+ MiB per ABI | Smallest (uses OS widgets) | **Lean MVP:** 1–4 MiB core `.so` + OS widgets for text/a11y/IME |
| **Accessibility / IME / BiDi / autofill** | Must reimplement from scratch (large multi-year effort!) | **Native out of the box** (TalkBack, VoiceOver, Gboard, Arabic shaping) | **Native out of the box** for controls/text inputs/scrolling Chrome |
| **Custom vector charts / diagrams / badges** | Excellent | Weak / requires ad-hoc native views | **Excellent:** shared Vector Scene Graph rendered to `Canvas`/Skia/SVG |
| **Headless preview (TUI / SVG)** | Needs software rasterizer | Hard to mock OS controls accurately | **Excellent:** Layout IR + Scene Graph drives TUI/SVG directly! |
| **Cross-platform visual parity** | Highest | Lowest (diverges per OS) | **Structured layout parity** (honest, intentional platform chrome) |
| **Bridge overhead / frame jank risk** | Lowest (single engine owns frame) | High *if* chatty JS bridge; low w/ batched native diff! | **Low:** layout & diff run in native Nexa; send compact batched mutation list per VSync |

**Decision:** **Hybrid Rendering** backed by one **platform-independent Layout IR + Vector Scene Graph**. (If Phase 09 Exp 9A shows unacceptable Android JNI diffing overhead or a customer app demands custom GPU scenes, the Vector Scene Graph backend remains cleanly swappable for Skia/Vello/Impeller-style Vulkan later!)

---

## 3. Declarative UI Pipeline

```text
  Declarative Nexa UI Code (Compact or Pro)
        │  (signals / explicit state store)
        ▼
  Component Tree (virtual/retained typed node graph w/ stable keys)
        │  (minimal structural diff on state change)
        ▼
  Layout IR  (Flex/Stack/Grid, logical start/end, RTL dir, min/max, a11y roles)
        │
        ├─> [Layout Engine]  (Taffy-style Flexbox/Grid constraints solver, pure CPU!)
        │
        ▼
  Positioned Scene Tree + Display List (rects, paths, text runs, clips, transforms, host widgets)
        │
        ├───────────────┬───────────────────┬─────────────────────┐
        ▼               ▼                   ▼                     ▼
  Android Host     TUI Renderer       SVG Renderer          Web Viewer
  (Kotlin/JNI      (ANSI box/text,    (deterministic XML,   (SVG + DOM a11y
   Views+Canvas)    headless Ph 10)    golden tests Ph 10)   + inspector)
```

### Example Declarative UI Sketch (Compact Surface — illustrative, finalized in Phase 02/09)

```nexa
mod app.counter

pub fn counter_view(state: mut State<i64>) -> Node {
    column(pad = 16, gap = 12, align = .start) {
        text("Count: ${state.get()}", role = .heading)
        row(gap = 8) {
            button("+", on_click = || state.update(|n| n + 1), a11y = "Increment counter")
            button("-", on_click = || state.update(|n| n - 1), a11y = "Decrement counter")
        }
    }
}
```
*(No special compiler magic required beyond trailing closure / builder syntax — keeps UI cleanly outside Language Core!)*

---

## 4. Core UI Subsystems

| Subsystem | Architecture Choice |
|---|---|
| **Component Model & Keys** | Pure functions returning typed `Node` trees (or stateful components with explicit `Key` for list reconciliation). Zero reflection! |
| **Reactive State** | Fine-grained **Signals / `State<T>` + `Derived<T>`** with explicit mutation closures; updates batch to the next frame tick (coalescing multiple writes into one diff pass). No hidden dirty-checking zone hacks. |
| **Layout** | **Flexbox + Stack + Padding/Gap + Logical Constraints** (modeled on Taffy's well-studied layout algorithm). Pure deterministic CPU computation — **identical geometry inputs for Android, TUI, SVG, and Web**. |
| **Typography & Shaping** | **Never write a custom text shaper!** Android MVP delegates shaping/BiDi/emoji to Android's native `StaticLayout`/`Paint` (backed by HarfBuzz/Minikin internally). For standalone desktop/SVG precision shaping later, embed **HarfBuzz 15.x** [2](https://harfbuzz.github.io/). Headless preview measures approximate monospace/font-metric widths clearly marked as *simulated*. |
| **Accessibility** | Mandatory `role`, `label` (`a11y`), `hint`, `disabled`, `checked`, `live_region`, and focus order fields on Layout IR nodes → mapped to Android `AccessibilityNodeInfo` / TalkBack, iOS VoiceOver later, ARIA in Web Viewer. Minimum touch target lint: **48×48 dp**. |
| **Localization & RTL** | Logical layout coordinates (`start`/`end`, never hardcoded `left`/`right` for flow layout). Automatic mirroring when `LocaleDir == Rtl`. Externalized keyed string catalogs (pluralization hooks planned Phase 9+/10+). |
| **Navigation** | Typed route enum + explicit **navigation stack** owned by app state (predictable Android predictive-back integration, deep-link URI parsing with validation, zero stringly-typed reflection routers). |
| **Animation** | **Deferred to post-MVP 4** (MVP 4: simple property transitions via platform animator / `Choreographer` ticks driven by monotonic clock). Offline shader precompilation lesson borrowed from Impeller [1](https://docs.flutter.dev/perf/impeller) if custom GPU backend added later. |
| **Lifecycle** | Explicit platform events (`Created`, `Resumed`, `Paused`, `Stopped`, `LowMemory`, `Destroyed`, `ConfigChanged`) dispatched into `nxr-mobile` state hook; persist transient UI state across Android process death via typed serialization bundle. |
| **Native Platform APIs** | Accessed strictly through **NIDL-generated Kotlin/JNI contracts** (camera, notifications, biometrics, storage pickers) with explicit permission checks. Never scatter raw `JNIEnv*` calls in app code. |
| **Graphics** | Display list primitives: rounded rect, path, linear/radial gradient, bitmap handle, clip rect/path, opacity, 2D affine transform. Rendered via Android `Canvas` (`HardwareRenderer` accelerated) in MVP 4; optional Vulkan/Skia/Vello backend later. |

---

## 5. Android Integration Specification (Phase 09 — Tier 2 Target)

- **Minimum / Target SDK:** Support **Android API 29+** (minSdk baseline aligned with modern Vulkan/Impeller era; API 26 possible if tested), **targetSdk = 36 (Android 16)** per Google Play mandate [3](https://onextdigital.com/insights/hire-android-ndk-developers-in-2024-what-you-need-to-know-about-the-latest-trends-and-technologies).
- **Mandatory 16 KB Page-Size Alignment:** Compile native `.so` libraries with **NDK r28+ / r30 LTS** (or `-Wl,-z,max-page-size=16384 -Wl,-z,common-page-size=16384`), package uncompressed in AAB with **AGP ≥ 8.5.1**, and verify `readelf -l` segment alignment (`0x4000`) in CI (hard Google Play requirement for updates starting **2027-02-01** [4](https://developer.android.com/guide/practices/page-sizes)).
- **Kotlin Host Shell (~500–1,000 LOC thin adapter):** Hosts `ComponentActivity`, owns `Choreographer` frame loop, loads `libnexa_app.so`, applies batched mutation ops to hybrid Android `View`s + custom `Canvas` surface, forwards touch/IME/back/a11y events via JNI.
- **Startup Optimization:** Ship an **ART Baseline Profile** (`assets/dexopt/baseline.prof`) for the Kotlin shell (~30% faster first-launch execution per Android docs [5](https://developer.android.com/topic/performance/baselineprofiles/overview)).
- **Threading Rule:** Never execute blocking DB/network/file I/O or heavy JNI calls on Android's main UI thread; push to `nxr-async` background pool and post state diffs back to UI looper.

---

## 6. iOS, Desktop & Web Feasibility (Tier 3 — Explicitly Unverified)

| Platform | Feasibility | Blocking Constraints | Recommendation |
|---|---|---|---|
| **iOS** | **Feasible long-term** (SwiftUI/UIKit thin host + static `.a` XCFramework) | Requires macOS/Xcode build host, Apple Developer signing, UIKit/CoreText/Metal validation; **unavailable in Linux sandbox** | Defer until Android MVP 4 verified & macOS CI runner provisioned |
| **Desktop (Linux / macOS / Windows)** | **Feasible** (native Wayland/X11/Cocoa/Win32 host or WGPU/Skia surface) | Windowing/IME/accessibility matrix triples maintenance cost | Prototype Linux Wayland/GTK or web-viewer first; no promise pre-v1.0 |
| **Web (Browser)** | **Feasible** (Wasm32 + DOM hybrid for a11y/forms + Canvas/SVG for vectors) | Wasm binary size, JS DOM bridge, SEO/hydration differ from native apps | Reuse Preview Web Viewer stack for read-only demos first; full interactive Web app target post-Phase 12 |

---

## 7. Sources

1. Flutter Impeller Rendering Engine — <https://docs.flutter.dev/perf/impeller>
2. HarfBuzz 15.2.0 Manual — <https://harfbuzz.github.io/>
3. Android NDK r30 LTS & API 36 Mandate — <https://onextdigital.com/insights/hire-android-ndk-developers-in-2024-what-you-need-to-know-about-the-latest-trends-and-technologies>
4. Android 16 KB Page Sizes — <https://developer.android.com/guide/practices/page-sizes>
5. Android Baseline Profiles — <https://developer.android.com/topic/performance/baselineprofiles/overview>
