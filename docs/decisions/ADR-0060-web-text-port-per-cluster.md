# ADR-0060: Web text port — per-cluster Canvas `fillText` over the supported codepoint subset; fail-closed placeholder otherwise (Phase 13D)

- **Status:** **Accepted — contract only; impl-2 scope NOT started (PD-36/PD-37).** (2026-12-29, owner; PD-36). Scope: 13D only, and within it solely the impl-1-carried obligations this ADR attaches to the boundary: the additive §6.5 glyph-payload serialization (engine-side, additive, `list_version` unchanged), the fail-closed placeholder rule for `draw_text` in the impl-1 painter (labelled placeholder + counter; RND-INV-11/TXT-R-08), the metrics-id gate posture, and the PD-37 ratification of the subset/placeholder contract. The text port itself (subset classifier, FontFace loading, per-cluster painter path, ligature/BiDi fixtures) is **13D-impl-2** and is **not authorized** by this record; it requires its own commission.
- **Date:** 2026-12-29 (UTC)
- **Related:** `docs/architecture/PHASE_13_13D_WEB_RENDERER_DESIGN.md` (§4, §6); `docs/ui/GRAPHICS_TYPOGRAPHY.md` §3–§10 (9E; TXT-R-01/02/03/05/08); `docs/ui/NATIVE_PIXEL_RENDERER.md` (Android `drawGlyphs` reference); ADR-0025/ADR-0028; ADR-0058; ADR-0052 (DisplayList v2); `docs/ui/WEB_VIEWER.md` (boundary); OQ-LAY-02 (resolved: host draws what the engine measured — ADR-0025), OQ-TXT-03 (emoji/CJK excluded — unchanged)
- **Resolves (proposed):** how the web Canvas text port draws engine-shaped text without re-shaping, without a new rasterizer, and without claiming substitution fidelity
- **Does not resolve:** BiDi/RTL UI support; complex scripts (Arabic/Hebrew/Devanagari/Thai) on web; cross-engine kerning drift guarantees; any new shaper features or `metrics_id` change; accessibility announcement of text (§9 of the design); any OQ

## Context (verified on disk, this session)

- The engine shapes with vendored rustybuzz 0.20.1 (ADR-0028) over bundled Noto faces (OFL; 11 TTFs; ≈788 KB embedded via `include_bytes!`; fallback order fixed; no system fallback — TXT-R-01). Shaped output is `ShapedText` (integer LU positions; per-line baselines; per-run visual order; `Glyph{id,x,y,cluster}`; metrics id `nexa-hb/1:<sha256(...)>` on `DisplayListViewport`).
- **Android 10.5i** can consume glyph IDs natively (`Canvas.drawGlyphs` API 31+). **Browsers cannot**: Canvas 2D has no glyph-id primitive; only string/codepoint drawing (`fillText`/`strokeText`) or DOM text exists.
- TXT-R-03 forbids re-shaping; TXT-R-08 mandates a labelled placeholder + diagnostic for unsupported coverage (RND-INV-11: never an empty box that looks correct).
- The canonical `DisplayList::to_json` currently serializes `DrawText` with `frame/text/dir/paint/metrics_id/line_count` but **not** the glyph payload — an additive payload extension is specified in design §6.5 (payload only; `list_version` unchanged; non-frozen code).
- Shaping context dependence is per-run script: Latin/Greek/Cyrillic cluster shaping is context-free (a cluster string shapes identically standalone for the closed feature set HarfBuzz defaults on), whereas Arabic/Hebrew/Devanagari/Thai are context-joining or BiDi-ordered — a browser drawing an isolated cluster of those scripts cannot reproduce the run (wrong joining forms / reordering).
- Browsers load faces via the FontFace API from same-origin static assets — the same bytes the engine shaped with (satisfied by the artifact; no network).

## Decision (Proposed)

1. **Supported subset (v0.1):** scripts **Latin, Greek, Cyrillic**; direction **Ltr**; codepoint set = the closed list pinned in impl-2 (letters of those scripts, ASCII digits/punctuation, U+0020 space, U+2018/2019/201C/201D, U+2013/2014, U+2026 — reviewed in impl-2 tests). Runs outside the subset render the **`TextPlaceholder`** command path (reason `web-unsupported-script`) — visible, distinct, and counted by diagnostics; never substituted text.
2. **Drawing rule:** for each supported run, the painter draws **per cluster** — the exact cluster codepoint string from the engine's cluster map — at `(line_origin_x + glyph.x, baseline_y + glyph.y)` with the bundled face for `glyph`'s `face` index, `dir` honored within the run, `fillText` arguments derived **only** from engine integers (advances and positions are never re-measured by the painter; `measureText` is debug-only and never feeds geometry). Ligature clusters draw the full cluster string (e.g. `"fi"`) — the browser shapes it with the same face and HarfBuzz-compatible default features, producing the same glyph(s); cluster-local shaping is identical for the supported scripts.
3. **Fail-closed admission:** a run is admitted iff (i) every codepoint ∈ subset, (ii) `base_dir == Ltr`, (iii) every glyph's cluster maps to a nonempty contiguous codepoint slice, and (iv) face index ∈ bundled stack. Any failure ⇒ node renders `TextPlaceholder` with a diagnostic; the frame otherwise proceeds (no abort; §12 RA failure posture — a text node is not a frame-fatal condition) — and the diagnostic counter is exported (host surfaces "N unsupported text nodes" in the page overlay/log).
4. **Identity gate:** frame emission refuses on `metrics_id` mismatch (`RenderError::MetricsIdMismatch{expected,actual}` — existing type). A hand-built mismatch artifact is a required fixture.
5. **No measurement feedback:** `measureText` may annotate debug traces only; never alters positions, advances, line assembly, or hit targets; any code path feeding a measurement into layout is a defect.
6. **No font fallback games:** faces load once per artifact lifetime; unknown/absent face ⇒ frame refused at start (10.5i rule), not per-node substitution; emoji/CJK never enter the subset (OQ-TXT-03); unsupported-script nodes always carry the placeholder (never browser fonts).
7. **A11y text** is carried by the hidden projection (design §9) as full strings; the canvas is `aria-hidden` — SR users never receive per-glyph fragments.
8. **Non-claims (explicit):** no pixel parity (GFX-R-07); no glyph substitution fidelity within a cluster for non-default OpenType features (feature set fixed = HarfBuzz default set; recorded in the metrics identity); no BiDi/RTL UI; no complex-script rendering; no cross-engine drift guarantee beyond "positions/advances are engine-computed and asserted by shim goldens" — residual risk documented (design §15.1); ligature *advance* inside a cluster is engine-driven (correct); hyphenation/overflow identical to engine by construction.
9. **Boundary/versioning:** the §6.5 additive JSON payload is required for this ADR; it is engine-side (`nexa-ui`, non-frozen), additive-only, `list_version` unchanged; existing byte goldens are updated in the same impl-2 PR with the change documented (not weakened).
10. **Frozen allowlist: NONE.** `nxr-web` (impl-2), additive serialization in `nexa-ui::render::display_list` (impl-2; small, reviewed), tests, docs. No parser/sema/HIR/MIR/codegen edits.

## Alternatives considered

(A) **Whole-string `fillText` per line** — rejected: browser re-wraps/re-bidi/re-itemises; violates TXT-R-03; loses cluster control; indistinguishable failure modes. (B) **Per-codepoint draw** — rejected: every `fi` ligature renders as two glyphs in the width of one → visual corruption; breaks determinism claims. (C) **DOM/HTML text nodes** — rejected (ADR-0058 alternatives): re-shaping + no absolute glyph placement + a11y/layering chaos; preview stays the SVG/10E story. (D) **Engine-side raster masks (atlas)** — rejected: new rasterizer subsystem (PD-7/PD-18; months of work; no gate needs it). (E) **"Web text unsupported entirely"** — rejected: forfeits the Latin-family majority case the plan's exit gates exercise; placeholder-everything is not an MVP renderer. (F) **Wait for OpenType-in-canvas API (`fillText` with glyph offsets)** — none exists; not worth waiting on.

## Consequences

- Latin/Greek/Cyrillic UI text renders with engine-identical metrics on web with zero new deps and zero unsafe; complex scripts render visibly-labelled placeholders (honest, per plan's "limited to the supported codepoint set" wording).
- The artifact ships the 11 bundled faces (OFL; attribution satisfied by `OFL.txt` + NOTICE discipline) — no font downloads at runtime; offline-clean.
- Font-feature defaults are now part of the web port's contract; changing rustybuzz/shaping config later changes `metrics_id` and therefore the web goldens — by design (TXT-R-05).
- Android remains the glyph-faithful reference; the web report will state the subset precisely (docs/ui/WEB_RENDERER.md, impl-4).

## Revisit criteria

New script commissions (with real MVP evidence) via new ADRs that extend §Decision 1's closed list; BiDi/RTL support (own ADR; needs target author commission); Chromium/FontFace API drift observed in goldens (then affected runs move to placeholder or a new mechanism is proposed — never silent adaptation); any TXT-R change (needs Phase 09-scale review, not this ADR).

## Implementation plan

Folded into 13D-impl-2 (after impl-1's artifact + serialization payload land): subset classifier + tests, FontFace loading + face-identity check, painter path + shim goldens (ligature cluster cases, Arabic placeholder, BiDi rejection, metrics mismatch refusal), docs note in WEB_RENDERER.md (impl-4). Failure to meet §Decision 3 acceptance ⇒ node → placeholder (never partial paint-through).
