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

## Step 2 — Pipeline driver: committed UI → 9C layout → vector scene → SVG

**Deliverable.** `render_svg(root, config, focus, provenance)` in
`tools/nexa-preview/src/svg.rs`, implementing the full W3 pipeline
*committed Nexa UI state → UI AST → Layout IR → Vector Scene Graph → SVG*
from the same deterministic 9C/9D/9E/9F artifacts (no parallel parser/UI
semantics, §7):

- **Stages:** 9C `layout_committed` at the requested viewport (exact LU) →
  9E `TextPipeline::shape` per Text/Button/Checkbox text node (`TextBinding`s;
  shaping failure is a renderable failure — recorded as a document comment,
  the 9D scene draws the placeholder) → 9D `build_scene` (the vector scene
  graph) → `emit_display_list` → the step-1 SVG device. Focus rings follow
  `emit_display_list`'s focus parameter.
- **Viewport dimensions + device presets (validated):** closed preset set
  `phone-small 360x640dp`, `phone 390x844dp`, `tablet 800x1280dp`,
  `desktop 1280x720dp`, plus explicit `WIDTHxHEIGHT` dp (integers,
  1..=8192dp per dimension). Invalid sizes (zero/negative/non-integer/
  missing `x`/oversize) are **rejected** — never silently coerced.
  Custom sizes render at 1:1 dp (`viewBox` in LU) with
  `preserveAspectRatio="none"`; no content-size adaptation is claimed.
- **Themes:** the four built-in 9F themes (`nexa-light`, `nexa-dark`,
  `nexa-high-contrast-light`, `nexa-high-contrast-dark`); unknown theme ids
  are structural errors (custom brand themes stay open under OQ-GFX-02).
- **Layout visualization (optional):** `bounds` flag renders a
  `layout-bounds` overlay group — every 9D scene node's exact frame as a
  dashed rect with `data-kind` attribute and a kind+identity label (covers
  the component-bounds/layout-visualization support item).
- **Error visualization:** renderable failures (image placeholders, native
  slots, missing shaped text) render as visible dashed placeholders from the
  9D display list (never silent); structural failures (invalid viewport,
  unknown theme, 9C `LayoutError`, 9D `SceneError`) return typed
  `SvgError`s — the CLI (step 3) turns those into an error document.
- **Text approximation** as in step 1: per-9E-run `<text>` elements at the
  shaped baselines/offsets with the role's nominal em size
  (`RoleMetrics::size_lu`); documented viewer-font substitution, no glyph
  outlines, never re-shaped/re-wrapped.

**Tests (5 new; nexa-preview 36 → 41 unit tests).** Device presets parse and
invalid sizes are rejected (8 negative cases); the pipeline projects a
committed tree to SVG with escaped text, preset viewport dims and provenance;
full-pipeline output is byte-identical across runs; bounds visualization is
optional and labels component kinds; unknown theme is a structural error.

## Step 3 — CLI integration, golden/determinism tests, docs, closeout

**Deliverable.**

- **CLI (`nexa preview`):** new flags `--device <preset|WxH>` (default
  `phone`), `--theme <id>` (default `nexa-light`), `--bounds` (all parse
  sites updated: struct, defaults, arg loop, `=value` merge, help). The
  artifact directory now also contains **`preview.svg`** — the deterministic
  SVG projection of the same committed UI state, beside `frame.txt`,
  `provenance.json`, `inspector.json`, `diagnostics.json`. Invalid
  `--device`/`--theme` values are usage errors (exit 2, rejected — never
  coerced).
- **Provenance on the SVG output:** the embedded
  `nexa.preview.provenance/v1` envelope records the SVG viewport/direction
  and exact identities via observability (no duplicated version literals):
  `svg_schema = nexa.preview.svg/v1`, `text_metrics = <the shaping metrics
  id>`; `simulated_aspects` includes the SVG text approximation. Mode labels
  are preserved on outputs (badge + envelope).
- **Error visualization:** evaluation that stops early without a committed
  tree (the 10B diagnostics contract) writes a visible `[structural-error]`
  placeholder document without changing the run's exit code; a real
  projection failure of an existing tree exits 1 with the same visible
  placeholder (never a crash, never a silent empty file).
- **Two latent committed-tree contract bugs fixed (surfaced by projecting
  the interp trees through 9C/9D for the first time):**
  1. MIR float constants evaluated as `Value::F64` regardless of their
     declared `MirTy` (`gap: F32` packed as `PropValue::F64`); constants are
     now coerced to their declared type at the operand site
     (`const_value_for`).
  2. `is_option_prop` omitted `Column/Row/Stack.padding`, `Scroll.axis`,
     `Spacer.size`, `Text.role`, so `Option::None` defaults packed as
     `U32(0)`; the tag-test now covers the full frozen schema. Additionally
     the generic `Text<T: Display>(text: T)` prop packs as its Display string
     (matching the native emit), so `Text(text: count.get())` produces a real
     string prop. (Fixes are confined to `tools/nexa-preview` — no frozen
     crate touched.)
- **Docs:** `docs/ui/SVG_PREVIEW.md` (consumer contract: pipeline,
  provenance embedding mechanism with parsing rules, device presets +
  validation, determinism guarantees, **honest SVG-vs-native differences** —
  viewer-font text substitution, native slots as placeholders, clip
  antialiasing, built-in themes only, structural vs renderable failure,
  layout visualization, CLI). `docs/release/KNOWN_LIMITATIONS.md` gained the
  10C section (text approximation, native placeholders, no content
  adaptation, themes-only, 10B E0913 limitation preserved).

**Tests (9 new: 1 golden + 3 CLI + fixes to 5 pipeline tests landed in step
2; suite = 42 unit + 12 engine_session + 14 interp_core + 13 cli_tests in
the preview surface).** Golden snapshot: sha256 of a fixed tree's projection
is pinned
(`0d937f2588dab037001c5663b3a4b14a1633d4c63775801b4fa696ce7621e466`) —
any projection change must update the constant deliberately. CLI tests:
`preview.svg` is byte-identical across identical runs; device presets
(tablet/custom) validated with 8+ invalid-size rejections and unknown-theme
rejection (exit 2); `--bounds` overlay labels component kinds.

## Final status

- **Verdict: PASSED_WITH_DOCUMENTED_LIMITATIONS.**
- **Tests before → after:** 972/0/0 → **988/0/0 across 79 `test result: ok`
  lines** (+ 30 rustdoc-limited doctest targets, counted not run locally —
  no rustdoc; CI runs them) from `cargo test --workspace --offline
  --no-fail-fast`. Preview surface: nexa-preview 68 (42+12+14), nexa CLI
  tests 13.
- **Commits:** step 1 `a63cfec` (SVG render device + 7 tests + report),
  step 2 `c32e358` (pipeline driver + presets + bounds + 5 tests + report),
  step 3 (this commit: CLI export + golden/CLI tests + contract docs +
  contract bug fixes + closeout).
- **Determinism:** identical inputs → byte-identical SVG, tested at device
  level (render twice) and CLI level (two full `nexa preview` runs); golden
  sha256 snapshot pinned. Canonical XML: sorted attributes, integer LU
  geometry, stable ids, full escaping, zero timestamps.
- **Honesty:** SVG ≠ native pixel output — text uses viewer-font
  substitution at 9E shaped positions (documented approximation), native
  slots are placeholders, themes are built-ins only. Provenance mode labels
  and the `SIMULATED PREVIEW` badge are carried on every output; no
  pixel-perfect claim is made anywhere.
- **OPEN items stay OPEN:** OQ-UI-21 (text measurement beyond the bundled
  table), OQ-UI-22 (inspector transport), OQ-UI-23 (fixture coverage),
  OQ-PRV-01..04 (provenance evolution), OQ-GFX-02 (custom brand themes),
  OQ-LAY/OQ-RND/OQ-GFX items as recorded. The 10B E0913 keyed `view for`
  limitation is respected, not worked around.
- **Out of scope respected:** 10D screenshot CLI, 10E web viewer, 10F
  Studio, native host pixel renderer, Android, 9B.1g, Core debts, frozen
  parser/sema/HIR — none started.

## Handoff — is 10D/10E unblocked?

**Yes, with the documented contract.** 10D (screenshot CLI) and 10E (web
viewer) can consume `preview.svg` + `nexa.preview.provenance/v1` per
`docs/ui/SVG_PREVIEW.md`: byte-stable outputs for golden snapshots, explicit
device presets, and visible placeholders where the SVG is an approximation.
The MVP4 gate ("golden TUI & SVG snapshots headless in CI") is unblocked for
the SVG half. The web viewer must preserve (not crop) the provenance badge
and comment.
