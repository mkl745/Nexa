# ADR-0062: Linux desktop rendering backend — software (CPU) rasterization into an integer-LU framebuffer; no GPU claim (Phase 13F)

- **Status:** **Accepted — 13F-impl-1 scope only** (2026-12-31, owner; PD-45). Scope: the impl-1 software painter (integer `RGBA8`, hand-written rect/clip/v2-translate/permille-opacity, balanced scopes, fail-visible) and the no-GPU posture. Text rasterization is explicitly NOT in impl-1 (PD-46: swash 0.2.11 unfetchable; `TextPlaceholder`-substitute at paint time); the swash/coverage decision remains binding design intent for impl-2, gated on the PD-46 owner decision (pin v0.2.6 / wait / zero-dep placeholder option).
- **Date:** 2026-12-31 (UTC)
- **Related:** `docs/architecture/PHASE_13_13F_DESKTOP_RENDERER_DESIGN.md` (§3, §6); ADR-0061 (display); ADR-0063 (text); ADR-0024/ADR-0052 (DisplayList v1+v2); ADR-0058/0060 (web analogues); PD-7/PD-38; plan §5.13F non-goals (no GPU claim; software framebuffer only)
- **Resolves (proposed):** how DisplayList commands become pixels on Linux desktop (backend), and which — if any — crates are added
- **Does not resolve:** the window/display protocol (ADR-0061); text rasterization (ADR-0063); anti-aliasing quality bar; subpixel rendering; animation performance targets (13H); any pixel-parity question

## Context

- The plan (§5.13F) fixes the backend constraint: *software-drawn framebuffer to a window; no GPU claim*.
- DisplayList v2 scopes are **axis-aligned translation + permille opacity only** (ADR-0052). Commands in play: `FillRect`, `PushClip`/`PopClip`, `PushTransform`/`PopTransform` (translate only), `PushOpacity`/`PopOpacity`, `DrawText`, `DrawImagePlaceholder`, `TextPlaceholder`, `PresentNativeLeaf`, focus-indicator stroke (impl detail: painted as rect strokes).
- Web shipped a recording-shim painter (Leg A) + CI pixel smoke (PD-38) without any rasterizer at all; Android shipped `Canvas` dispatch. Desktop needs actual pixels in a buffer but **not** a general path engine for v1's command set.
- The only genuinely hard primitive is **glyph coverage** — ADR-0063 owns that decision; this ADR owns everything else.
- Local toolchain absent (no cargo) ⇒ all build/CI conclusions are CI-observed at the impl heads, per the accepted pattern; local evidence is limited to the deterministic-buffer scratch check (report §4) and source inspection.

## Decision (Proposed)

1. **Backend = CPU rasterization into a `Vec<u8>` RGBA framebuffer** (tight integer buffer, stride = width×4). No GPU, no GL/EGL/Vulkan, no SIMD requirement, no unsafe. Clipping = integer rect intersection with the scope stack; opacity = permille multiply, saturating, floor — identical rules to the web painter and to the Android canvas counts, so both dispatchers stay behavior-matched on the shared command set (ADR-0058 parity-of-interpretation goal; **not** a pixel-parity claim).
2. **Rect/scope painter is hand-written in-tree** (~150–300 lines including clip translation and opacity stack) — **zero new dependencies for everything except glyph rasterization**. `PushTransform` applies the accumulated integer translation; scopes are validated (matched push/pop, v2 rules) exactly as in the web/Android dispatchers; imbalance ⇒ frame fails visibly, never silently.
3. **Glyph rasterization is delegated to ADR-0063** (swash proposal there). This ADR does not add a rasterizer for text.
4. **Image placeholder** paints a deterministic pattern + label via the same paths (no image decoding v0.1); **native leaves** render a labelled placeholder — Linux v0.1 has no OS-native widget embedding (a documented non-claim; `PresentNativeLeaf` v0.1 = `TextField` is an in-app text edit, see ADR below — **native slots are engine-owned on desktop v0.1, `native_slots: true` is NOT proposed**; the host may show an overlay only as a debugging affordance, never as the rendered surface).
5. **Proposed crates (PD-7, owner sign-off):** `swash 0.2.11` (2026-12-14, dfrg/swash, MIT/Apache-2.0) for outline→coverage rasterization — see ADR-0063; `x11rb 0.14.0` (ADR-0061). **No others.** `tiny-skia` is explicitly **not** proposed for v0.1: v1 commands are axis-aligned rects and (via swash) glyph bitmaps; no path/arc/curve engine exists to justify it; adding it would widen PD-7 surface for zero v0.1 gate. Revisit in a later slice if a commission needs paths/strokes/AA shapes.
6. **Golden-frame verification (CI, PD-38-style).** The impl smoke renders N deterministic scenarios to the framebuffer, copies it out, and compares a committed SHA-256 (and a byte-count sanity range) against committed golden metadata; evidence (PNG dump + hash + log) is uploaded as a CI artifact. **This is a build-pinned golden — it proves the host+build+rustybuzz/face-bytes are stable, not that pixels are "correct" in any cross-host sense.** No local pixel claims; no text-rasterization parity; no cross-distro font claims.
7. **Frozen allowlist: NONE.** New crate + CI YAML only (impl time). **Unsafe: Δ0.**
8. **Non-goals (restated):** GPU; Wayland presentation; packaging; HiDPI auto-scaling beyond explicit density input; animations beyond what 9F already provides; any release/perf/comparison claim.

## Alternatives considered

(A) **tiny-skia (0.12.0, Feb 2026, BSD-3) as the rasterizer incl. text paths** — rejected for v0.1: pulls `tiny-skia-path`, `arrayref`, `arrayvec`, `bytemuck`, `png`(optional) … ~6–8 new locked crates vs 1; no curve/path command exists in the v1 DisplayList; no text support in tiny-skia itself (it is not a text rasterizer) so it would not even close ADR-0063.
(B) **GPU via wgpu** — rejected: violates plan non-goals; far larger FFI/dep surface; no gate needs it; Parity/PD-7 indefensible.
(C) **Skia (skia-safe)** — rejected: C++ build toolchain in CI; MiB-scale; un-auditable dependency; zero v0.1 benefit.
(D) **Fully hand-written rasterizer incl. quadratic outlines + coverage** — rejected: re-implementing coverage/rasterization correctness is the highest-risk possible place to write new code, for functionality (glyphs) already available in swash with a pinned sha256 face corpus.
(E) **Reuse OS text stack (fontconfig/freetype FFI) for everything including measurement** — rejected: NFR-LAY-02 (layout purity) and TXT-R-03 (no re-shaping) — OS stacks must never produce measurements; rasterizing via system freetype would also make output host-dependent (fontconfig substitutes fonts) — a silent-substitution defect the bundled-faces rule exists to prevent. (System freetype for *coverage only* was considered and rejected for the same determinism reason; swash renders the exact bundled bytes.)
(F) **Do what web did — zero rasterizer, text as placeholder only** — *kept as the owner's zero-new-PD-7 option* (Option B): if the owner declines all crate additions, the fallback posture is: rect/clip/opacity painter hand-written (fine), `DrawText` ⇒ labelled `TextPlaceholder` + diagnostics counter (exactly the web impl-1 posture before impl-2), `native_slots` stays false. Painless to specify; visibly crippled UI text (Latin UI unreadable); recorded as a legitimate, honest, reversible v0.1.

## Revisit criteria

- Any commission needing non-axis-aligned transforms, curves, AA paths or gradients (then tiny-skia proposal reopens — new ADR/amendment).
- Any performance evidence demanding SIMD or partial texture upload (new measurements, likely 13H-adjacent — new ADR).
- swash upstream drift affecting coverage of the bundled faces (pin + revisit; `Cargo.lock` is the tripwire).
- Owner decides for **Option B** zero-dep placeholder mode (then this ADR is superseded-in-effect by implementation reality, recorded in DESKTOP_RENDERER.md).

## Consequences

- impl-1..3 can proceed with one locked display crate (ADR-0061) and, for text, one locked rasterizer (ADR-0063). Rect semantics reuse the web/Android interpretation rules — one mental model, three dispatchers.
- Binary stays static-friendly (no system font/GL libs): the vendored faces are `include_bytes!`d exactly as on Android/web.
- No `Display`/`Surface` abstraction beyond what ADR-0061 fixes; the backend is the same on Xvfb and on a real X11 session — one code path, two displays.
- Determinism is CI-observable; **correctness of rasterization is not cross-verified anywhere and is not claimed.**

## Frozen allowlist

**NONE.** Runtime-layer only; no compiler/frozen-stage edits.
