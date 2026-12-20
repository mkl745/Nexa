# Headless Preview Architecture (TUI, SVG & Web Viewer)

> **Document Status:** Phase 01 Baseline (2026-12-16) — **superseded-in-part by
> [`docs/tooling/PREVIEW_ARCHITECTURE.md`](../tooling/PREVIEW_ARCHITECTURE.md)
> (Phase 10 W1, 2026-12-20)**, which is the normative preview architecture.
> This baseline remains background: its §3 JSON preview shape stays the
> referenced 9D-consumer adapter example (LAYOUT_ENGINE §4.3), and its §4–§7
> rules are carried forward. Conflicts resolve in favor of the Phase 10
> document (notably §6's TOML fixture example → STATE_MODEL §16 JSON
> `nexa.ui.state-fixture/v1`; ADR-0031/0032/0033).  
> **Covers:** Workstream 11 (Preview Architecture).  
> **Goal:** Give developers, CI pipelines, and AI agents instant visual & structural UI feedback **without requiring an Android SDK, emulator, GPU, or native mobile compilation**.

---

## 1. Architecture Overview

```text
  Nexa UI Source (.nx)  +  Fixture Data (.toml/.json)  +  Mocked I/O (nxr-dev)
        │
        ▼  (In-process / preview-eval mode — NO Android NDK, NO GPU!)
  Component Evaluator  (supports partial AST Error nodes -> graceful fallback box!)
        │
        ▼
  Canonical Layout IR  (same schema consumed by Android MVP 4!)
        │
        ▼
  Vector Scene Graph   (primitives: box, rounded_rect, text_run, icon, clip, focus_ring)
        │
        ├──────────────────┬────────────────────┬──────────────────────┐
        ▼                  ▼                    ▼                      ▼
  [TUI Renderer]     [SVG Renderer]      [Web Viewer]          [JSON Snapshot]
  ANSI box chars     Deterministic XML   127.0.0.1 + token     For AI agents &
  Terminal keys      Golden CI diff      Live WS + Inspector   a11y assertions
```

---

## 2. TUI Evaluation Without Native Code Generation

- **Evaluation Engine:** Bounded **MIR interpreter** (Phase 10a; deterministic step/memory limits!) executing pure UI view functions and event handlers using `nxr-dev` mocked providers (`Clock`, `Random`, `Http`, `Fs`). Zero GCC/NDK link wait — sub-second refresh on edits!
- **Character Grid Quantization:** Converts dp/px Layout IR boxes into terminal `(col, row)` cells using configurable virtual viewport ratios (e.g., `80×24`, `120×36`, narrow mobile-aspect `42×30`).
- **Rendering:** Unicode box-drawing borders (`┌─┐│└┘`), ANSI colors (automatically degraded to ASCII + labels when `NO_COLOR` or dumb terminal detected), visible focus indicator (`▶ [ + ]`), truncated overflow markers (`…`).
- **Interactive Loop:** Keyboard navigation (`Tab`/`Shift+Tab`, `Enter`/`Space`, `r` reload, `q` quit, `t` toggle theme/RTL mock) fires `on_click`/`on_input` handlers in the preview VM and re-renders!

---

## 3. Layout IR & Vector Scene Graph

Both SVG and Android inspect the same versioned IR (`layout_ir_version: 1`):

```json
{
  "viewport": { "width": 360, "height": 640, "density": 2.0, "dir": "ltr" },
  "nodes": [
    {
      "id": "n1",
      "kind": "column",
      "frame": { "x": 16, "y": 16, "w": 328, "h": 120 },
      "a11y": { "role": "region", "label": "Counter" },
      "style": { "bg": "#FFFFFF", "radius": 8, "pad": [16, 16, 16, 16] },
      "children": [
        { "id": "n2", "kind": "text", "frame": { "x": 32, "y": 32, "w": 180, "h": 28 }, "text": "Count: 3", "font_size": 20 }
      ]
    }
  ],
  "warnings": [
    { "code": "P0101", "node": "n3", "msg": "Touch target 32x32dp < 48dp minimum" }
  ]
}
```

**Built-in Static Layout Lints (free in CI!):** Overflow/clip detection, touch targets `< 48×48 dp`, missing `a11y` labels on interactive controls, low text/background contrast ratio (WCAG AA heuristic), hardcoded non-logical LTR assumptions when previewing `dir = rtl`.

---

## 4. SVG-Based UI Preview

- **Zero GPU / Zero Headless Chrome:** Pure string-serialized **SVG 1.1/2.0** directly from the Vector Scene Graph.
- **Deterministic Golden Tests:** Fixed font-metric table (`DejaVu`/`Noto` fallback tables shipped as JSON metrics), sorted attributes, fixed float precision (`.2f`), zero timestamps → byte-for-byte reproducible SVG diffs in Git/CI!
- **XML Safety:** ALL user/fixture text strictly XML-escaped (`&`, `<`, `>`, `"`, `'`) — zero SVG `<script>` or XSS injection possible!
- **Partial-Build Error Rendering:** When a single component fails to parse/typecheck (AST `Error` node), sibling components render normally and the broken slot renders a dashed red placeholder box labeled with its error code (`E0204`) — never crashing the entire screen preview!

---

## 5. Local Web Viewer

- **Stack:** Lightweight embedded HTTP + WebSocket server inside `nexa preview --mode web` serving a tiny static HTML/JS/CSS bundle (zero Node.js build required for users!).
- **Security Controls ([SECURITY_MODEL.md](../specification/SECURITY_MODEL.md) T8):**
  - Binds **strictly to `127.0.0.1`** (ephemeral/configured port) — never `0.0.0.0` by default.
  - Requires a **CSPRNG per-session bearer/query token** printed in CLI output to block local CSRF / cross-origin browser reads.
  - Strict **Content-Security-Policy** (`default-src 'self'; script-src 'self'; object-src 'none'`).
- **Features:** Live-reloading SVG canvas, viewport preset switcher (low-end Android `360×640`, tablet, RTL mirror, dark/light theme, font scale `1.0x/1.5x/2.0x`), clickable **component tree inspector**, live state store viewer & edit triggers, diagnostic overlay showing `warnings[]` & layout bounds.

---

## 6. Preview Fixtures & Mocked I/O

```toml
# fixtures/counter_empty.toml
[viewport]
width = 360
height = 640
locale = "ar-SA"
dir = "rtl"

[state]
count = 0

[mocks.http]
"GET /v1/tasks" = { status = 200, body = "[]" }
```

- **Hard Isolation:** Preview evaluation runs with **NO live network, NO real filesystem writes, NO real env/secrets** (unknown HTTP/FS calls return explicit `MockNotConfigured` error rendered cleanly!). Guarantees safe execution on untrusted samples and deterministic screenshots.

---

## 7. Simulated Preview vs. Real Runtime Behavior (Explicit Disclaimer)

Previews MUST display a persistent badge: **`SIMULATED PREVIEW`**. Developers must NEVER confuse a passing SVG/TUI preview with device verification:

| Aspect | Simulated Preview (TUI / SVG / Web) | Real Android Runtime (`nxr-mobile`) |
|---|---|---|
| **Text shaping & font metrics** | Approximate JSON metric tables (or HarfBuzz optional later); TUI monospace | OS Minikin/HarfBuzz shaping, system user fonts, CJK/Arabic kerning, dynamic font scaling |
| **Input / IME / Virtual Keyboard** | Instant synthetic text injection | Soft-keyboard insets, autocorrect, RTL cursor movement, clipboard |
| **Performance / Jank / Memory** | Bounded CPU interpreter (ignores GPU fill-rate & GC/ART pauses) | Real Cortex-A55/A78 timing, 60/90/120 Hz VSync, 16 KB ELF, ART memory pressure |
| **Platform APIs & Permissions** | Deterministic TOML mocks | Real runtime permission denials, camera/biometrics, process death/restore |
| **Accessibility** | Structural IR check (roles/labels/48dp lint) | Actual TalkBack focus traversal & announcement verification |
