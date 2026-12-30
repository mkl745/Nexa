# ADR-0058: Web renderer — Canvas 2D with DOM native-leaf overlay; pull (command-buffer) boundary; JS painter; zero new dependencies (Phase 13D)

- **Status:** **Accepted — 13D-impl-1 scope only** (2026-12-29, owner; PD-36). Scope: the 13D web-renderer sub-milestone only (`PHASE_13_PLAN.md` §5.13D), and within it solely the impl-1 slice: crate `runtime/nxr-web`, the pull (command-buffer) boundary, the JS Canvas-2D painter with fail-closed `draw_text` handling (labelled placeholder + diagnostics counter until 13D-impl-2), the additive §6.5 DisplayList serialization payload, the Leg-A recording-shim CI job, the 1.100.1 CI wasm32 rustup leg, and the PD-38 pixel job (CI-authoritative). Authorizes no code beyond impl-1: the DOM native-leaf `<input>` proxy and event path are 13D-impl-3; the per-cluster text port is 13D-impl-2; the a11y projection is 13D-impl-4; `docs/ui/WEB_RENDERER.md` lands at impl closure (PD-36).
- **Date:** 2026-12-29 (UTC)
- **Related:** `docs/architecture/PHASE_13_13D_WEB_RENDERER_DESIGN.md` (§3–§5, §10–§12); `docs/architecture/PHASE_13_PLAN.md` §5.13D/§9.3; ADR-0024 (render tree/display list); ADR-0028 (vendored rustybuzz); ADR-0035 (Renderer pixel workstream — Android reference); ADR-0051 (write-then-dispatch); ADR-0052 (DisplayList v2); `docs/ui/WEB_VIEWER.md` (independent artifact, untouched); PD-7/PD-11/PD-17/PD-18/PD-19/PD-25; Contract §15
- **Resolves (proposed):** which rendering backend, which boundary direction, and which host technology the 13D web renderer uses
- **Does not resolve:** any pixel-verification policy (owner decision D3); WebGL/SVG renderer paths; any NFR wording change; the a11y mapping vocabulary (ADR-0060 scope is text; accessibility projection is §9 of the design); app-runtime-in-browser (unauthorized); any OPEN OQ; any acceptance of ADRs; release/packaging

## Context (verified on disk, this session)

- Phase 13 plan §5.13D bounds 13D: WASM Canvas 2D renderer for the Nexa UI runtime; Canvas 2D drawing of the DisplayList; DOM embedding; keyboard/pointer events; headless CI smoke; bundled vendored shaper subset for text limited to the supported codepoint set — "no missing-glyph substitution claims". Plan §9.3's gating unknown (wasm32 std availability) was probed and is resolved in the affirmative for the 1.97.0 wheel; the 1.100.1 wheel lacks it; CI (rustup) can add it (design §2.2/§2.4, ADR-0059).
- The 9D/9E/9F pipeline is pure Rust with vendored dependencies and compiles to `wasm32-unknown-unknown` today (`cargo check -p nexa-ui --target wasm32-unknown-unknown` → FINISHED, warnings only). Fonts are embedded at compile time (`include_bytes!`); no runtime filesystem is needed.
- The DisplayList is ordered, deterministic, integer-LU; v2 adds saturating-add translation and permille opacity scopes (ADR-0052); `metrics_id` rides on the viewport; hit testing inverse-maps v2 translation scopes (`render/input.rs`).
- Android 10.5i (ADR-0035 Renderer) is the established native-host dispatcher of the same list (fail-closed, theme-resolved, per-glyph glyph drawing API); the web host would be the second in-tree dispatcher.
- `canvas@3.2.5` does not install in the sandbox (prebuild/headers unreachable); no browser exists; `jsdom` rasterizes nothing. A pure-node recording-shim verification leg is fully available locally and in CI (node is present here and on GitHub ubuntu-latest).
- Workspace `[workspace.lints.rust] unsafe_code = "forbid"` — new member crates inherit a mechanical ban on `unsafe`.

## Decision (Proposed)

1. **Backend: Canvas 2D.** Every MVP 4 command maps to a Canvas 2D operation (rect fill; save/clip/restore; translate for v2 scopes; permille-multiplied `globalAlpha`; per-cluster `fillText` for the ruled text subset (ADR-0060); image placeholder fill + label; stroke-rect focus indicator; DOM overlay for native leaves). WebGL and SVG-as-renderer are rejected (design §3.1); SVG remains a preview tool only.
2. **DOM embedding:** the renderer page is CSP-clean (external `host.js`; `script-src 'self'`-compatible; no `eval`); the canvas is the paint surface; a visually-hidden ARIA layer carries the semantics projection (design §9); `PresentNativeLeaf` maps to absolutely-positioned same-origin DOM proxies at engine rects (v0.1: `TextField` `<input>` proxy only; all v0.1 unknown kinds fail closed).
3. **Boundary: pull (command buffer).** The wasm module exports safe functions only; per frame it produces ONE canonical JSON artifact `{list_version, viewport, commands, theme, semantics, metrics_id}` in a reused `thread_local!` buffer; the JS host copies, decodes, and paints. **No `extern "C"` imports from Rust, no JS pointers, no wasm-bindgen/web-sys, no new crates** (ADR-0059). JS never reorders/merges/skips commands; unknown `cmd` ⇒ fail-closed throw + labelled `[structural-error]` overlay.
4. **Painter location:** the JS host is the dispatcher (like 10.5i's platform dispatcher); all *decisions* (capability check, metrics gate, order, composition arithmetic, hit test, dispatch) live in Rust/wasm; JS is a dumb painter + event source. Cross-host golden fixtures pin identical command interpretation.
5. **Zero new unsafe sites — by construction.** No import blocks, no pointer derefs from JS; `unsafe_code = "forbid"` inherited. Unsafe inventory stays **97/37**; no PD-3 disposition or cap move required or proposed.
6. **Verification legs (design §10):** Leg A (node recording-shim goldens — deterministic op streams, balance checks, fail-closed checks, host+wasm byte parity) is mandatory and is sufficient for v0.1 functional sign-off; Leg B (host-side Rust unit tests of the same logic) mandatory; Leg C (pixel-buffer snapshots) is **owner decision D3** and is NOT claimed until observed in CI; absent that, plan's pixel exit gate is recorded `BLOCKED-resource`.
7. **No app-runtime-in-browser.** The renderer consumes DisplayLists; running arbitrary Nexa programs in the browser would require a wasm C toolchain (absent) or a Rust app-runtime re-embedding — out of scope, not pre-committed (design §13.4).
8. **Frozen allowlist: NONE.** `nxr-web` (new), additive engine serialization (impl-1, §6.5 of design — `nexa-ui`, non-frozen), tools/web-shim (impl-1, not yet created) (new), docs, CI job. No parser/sema/HIR/MIR edits.
9. **Compatibility:** Compact/Pro twin equivalence for the web scenario fixtures (Trace equality, STATE_MODEL §12) is part of impl-3 evidence (mirrors 13C practice); v1 lists remain byte-identical.

## Alternatives considered

(A) **Push boundary with JS imports** — rejected: requires `unsafe extern "C"` blocks (violates the zero-new-unsafe posture; forces PD-3/PD-18 review), couples Rust to browser APIs (host tests need import mocks), complicates deterministic recording.
(B) **wasm-bindgen + web-sys** — rejected: new crates.io deps (PD-7), generated glue (review surface, version pinning), zero capability gain over (3).
(C) **C11→wasm (clang)** — rejected: clang absent in this sandbox; would also pull the generated-C pipeline onto wasm (out of scope).
(D) **SVG/DOM as the paint surface** — rejected: duplicates 10C/10D preview semantics, layout thrash, weaker golden testing, muddies preview/renderer boundary.
(E) **WebGL** — rejected: no gate requires it; new subsystem (shaders/atlases/GLSL), no layout-parity benefit.
(F) **Node-only "renderer" (no wasm)** — rejected: defeats "draw the same DisplayList on web" and makes the artifact CI-shim-only; the Rust engine must run on web.

## Consequences

- 13D-impl-1 can proceed after owner ratification (D1/D2/D3/D4) with a small, auditable surface; verification is fully possible in this sandbox (Legs A/B) without a browser.
- The web host becomes the second dispatcher of record; fixtures should be shared with the Android verify-app where practical (D6) without changing Android behavior.
- The 10E web viewer remains the preview/trust artifact; nothing in 10E changes; OQ-PRV-02 untouched.
- If D3 resolves to node-canvas or Playwright, the pixel leg lands in impl-5 only; until observed green in CI, no pixel claim is made anywhere.

## Revisit criteria

Revisit (with a new ADR + owner sign-off) if: (i) a second interactive web consumer requires DOM-heavy semantics where Canvas is the wrong substrate; (ii) measured artifact/frame costs breach the §11.1 budget (≤8 MiB proposal; impl-1 measures); (iii) the supported text subset proves insufficient for a commissioned script set (then ADR-0060 revisit first, not this ADR); (iv) pixel-leg CI (D3) is approved — this ADR does not need amendment for that, only the closure report records the green run.

## Implementation plan

13D-impl-1 (crate + boundary + legs A/B + serialization payload) → impl-2 (text) → impl-3 (input/DOM) → impl-4 (a11y projection + docs) → impl-5 (parity smoke + closure). Owner decisions D1–D10 (design §18) precede impl-1.

## Non-goals

No implementation; no pixel claim; no app-runtime; no a11y parity; no IME; no new OQ resolution; no ADR acceptance; no gate removal; no frozen-stage edit; no publication.


---

**ERRATUM (2026-12-30, PD-40/PD-41/PD-42).** Clause 5's "Unsafe inventory stays **97/37**; no PD-3 disposition or cap move required" is superseded: the cap is ratified at **104/38** by PD-40 — the 7 `nxr_web_*` wasm export symbols are baselined as FFI exports (`bounded`, `accepted`, PD-41). Zero new unsafe *operations*; `unsafe_code = "forbid"` unchanged; the scanner is unchanged; the JS pull boundary and no-import-block construction are unchanged. Scanner-refinement (a separate FFI-export kind) is deferred as OQ-INV-01 (PD-42). The acceptance scope of this ADR (impl-1 only) is unchanged.
