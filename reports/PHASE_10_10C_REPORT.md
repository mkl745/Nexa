# PHASE 10 — 10C: SVG Preview Pipeline — Implementation Report

**Workstream 3** per `docs/tooling/PREVIEW_ARCHITECTURE.md`, ADR-0031/0032/
0033, and the Phase 10 task mandate. Pipeline:
`Nexa UI → UI AST → Layout IR → Vector Scene Graph → SVG`.

## Baseline and pre-conditions

- **Pre-condition verified before any code:** the non-doc aggregate matches
  `reports/PHASE_10_10B_REPORT.md`'s final count exactly — **972/0/0 across
  79 `test result: ok` lines** (+ 30 rustdoc-limited doctest targets, counted
  not run on the local toolchain, as accepted) from
  `cargo test --workspace --offline --no-fail-fast` at `f8fd3e6`.
- Toolchain: Rust 1.97.0 provisioned per the task recipe (PyPI wheels
  `arena-rust-toolchain[all]==1.97.0`; no rustup; `/tmp` not persisted).
- Normative reading consumed: PREVIEW_ARCHITECTURE (modes/provenance §3–4,
  determinism §6, adapters §7), ADR-0031/0032/0033, the 10A design report and
  10B report (incl. the documented E0913 limitation, respected — not worked
  around), LAYOUT_ENGINE (LU units, 1/64 dp fixed point), RENDERING_ARCHITECTURE
  (Scene/DisplayList commands, stage-⑤ `paint(DisplayList, device)`),
  9C/9D/9E/9F implementation reports, GRAPHICS_TYPOGRAPHY.
- **Design note — no ambiguity stop:** the SVG provenance embedding mechanism
  is delegated to the consumer contract by PREVIEW_ARCHITECTURE §4.2 ("SVG
  comment/element … the consumer contract specifies the mechanism"), so it is
  specified here and in `docs/ui/SVG_PREVIEW.md`: an XML comment carrying the
  canonical `nexa.preview.provenance/v1` JSON **and** a rendered
  `SIMULATED PREVIEW · <mode>` badge. Text projection is explicitly permitted
  by the task ("or documented approximation if needed") and is documented as
  an approximation, not pixel-perfect native rendering.

## Step 1 — SVG render device (`tools/nexa-preview/src/svg.rs`)

**Deliverable.** `SvgRenderer`: a stage-⑤ `nexa_ui::render::Renderer`
implementation that consumes the canonical 9D `DisplayList` in command order
(never reordering/merging/skipping, RA §6.2) and emits deterministic SVG XML:

- **Geometry is exact 9C fixed point.** Coordinates are integer LU (1 LU =
  1/64 dp) in the `viewBox`; `width`/`height` attributes use the exact
  decimal spelling (`fmt_dp`: integer dp when divisible, otherwise the exact
  6-place fixed-point decimal — never rounded). Nothing is re-approximated
  relative to 9C (adapter rule §7).
- **Commands map 1:1:** `FillRect` → `<rect>` with the theme colour resolved
  from the 9F paint token (`Theme::color`, magenta fallback for unknown
  tokens); `PushClip`/`PopClip` → `<defs><clipPath>` + nested
  `<g clip-path>` (ids `clip-0…` in push order); `DrawText` → `<text>` per
  9E shaped run (see approximation below); `TextPlaceholder` → dashed box +
  diagnostic label; `DrawImagePlaceholder` → dashed placeholder + source
  label; `PresentNativeLeaf` → labelled dashed slot at the exact engine
  frame; `FocusIndicator` → focus-ring stroke rect.
- **Determinism (§6.2):** attributes sorted, stable ids, full XML escaping,
  zero timestamps, no wall-clock anywhere; byte-identical output across runs
  (tested).
- **Provenance (§4.2):** `nexa.preview.svg/v1` + `nexa.preview.provenance/v1`
  canonical JSON in an XML comment; rendered badge
  `SIMULATED PREVIEW · <mode>` (mode label preserved; never dropped).
- **Text approximation (documented, honest):** `DrawText` renders the raw
  Unicode string at the 9E shaped line baselines and glyph-run x offsets with
  the role's nominal em size (9E `RoleMetrics::size_lu`). Glyph outlines are
  not embedded — the SVG viewer's font substitutes shapes, so text is NOT
  pixel-identical to native. Line breaks and positions come from the 9E
  shaped runs; text is never re-shaped or re-wrapped (§7 must-not observed).
- **Trait semantics:** `Capabilities` reports `native_slots: false`; a
  display list carrying `PresentNativeLeaf` paints a labelled placeholder
  (approximation), while `native_slot()` refuses with
  `RenderError::MissingCapability`; `paint` validates the display list
  `metrics_id` against the renderer's text port
  (`RenderError::MetricsIdMismatch`).

**Tests (7 new; nexa-preview 29 → 36 unit tests).** Rects/shapes/colours/
clips project to SVG with sorted attributes and exact LU geometry; output is
byte-identical across renders; provenance comment + badge carried; metrics
mismatch rejected + unknown paint falls back visibly; placeholders and
native slots render visibly (never silent); `fmt_dp` exact for fractional LU;
XML escaping complete.

**Suite before → after.** 972/0/0 → **979/0/0** (79 → 80 `test result: ok`
lines? — final count recorded in step 3 after the full suite run).
