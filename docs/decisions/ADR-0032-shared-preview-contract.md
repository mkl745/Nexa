# ADR-0032: Shared Preview Contract — One Pipeline, Declared Subset, Deterministic Envelope

- **Status:** Accepted (Phase 10 W1 design decision; implementation lands in
  W2–W7)
- **Date:** 2026-12-20
- **Related:** `docs/tooling/PREVIEW_ARCHITECTURE.md` §1.2/§2/§4/§6 (normative
  detail); UI_LANGUAGE §9 (`P2`: UI constructs desugar to ordinary functions;
  §9.8 "the Phase 10 bounded MIR interpreter"); STATE_MODEL §12–§13 (manual
  frame-step determinism; preview uses schedule-compute/execute, not
  `ui::run`); LAYOUT_ENGINE §4/§5 (LayoutIr, integer LU); RENDERING_ARCHITECTURE
  §3.1/§6.2 (stage-⑤ consumers; display-list command order); ROADMAP Phase 10
  MVP 4 gate; ADR-0023/0024/0025/0027/0029 (the 9C–9F contracts being reused)
- **Resolves:** how Phase 10 preview consumers (TUI W2, SVG W3, screenshot W4,
  Web viewer W5, Studio W6) share one language/compiler/layout/UI contract —
  *"Reuse the same language and layout contracts. Do not build a parallel
  parser or independent UI semantics"* (Phase 10 Required inputs) — including
  the supported-subset declaration, the fixtures/mocks model, and the
  determinism requirements
- **Does not resolve:** the per-consumer subset *contents* (each W2–W6 engine
  publishes its own `nexa.preview.subset/v1` manifest); OQ-UI-21 (`ui::run`;
  preview side-steps it per STATE_MODEL §13.2); OQ-UI-16 (closure
  representation; interpreter-internal); OQ-UI-23 (fixture encoding beyond
  JSON-compatible values); OQ-PRV-03 (hot-reload semantics)
- **Evidence:** `reports/PHASE_10_10A_DESIGN_REPORT.md`; UI_LANGUAGE §9.8
  (preview needs no UI-specific IR); the 9C/9D/9E/9F impl reports' contract
  tables

## Context

Phase 09 froze the contracts a preview must consume: the front end (parser →
sema → HIR, frozen), the reactive state model (9B.0), LayoutIr (9C, integer
LU), Scene/DisplayList (9D, versioned, canonical JSON), the shared HarfBuzz
text pipeline (9E), SemanticsIr (9E), and NavStack/AnimationClock (9F). The
Phase 01 preview baseline sketched a pipeline but left the trust/contract
layers informal (TOML fixtures that predate STATE_MODEL §16's JSON schema; no
subset declaration; no determinism key). Phase 10 W2–W6 would each risk
re-deriving semantics if the shared contract is not fixed first.

## Decision

1. **One pipeline.** Preview consumes the shared artifacts at their versions
   (PREVIEW_ARCHITECTURE §1.2 table). The interpreted/mocked execution tier is
   a **bounded MIR interpreter** — the substitute for `nexa-codegen-c` *after*
   the shared front end — per UI_LANGUAGE §9.8 ("UI constructs reach HIR as
   ordinary functions … need no UI-specific IR"). There is no preview parser,
   no preview type system, and no preview layout engine.
2. **Declared subset.** Each preview engine publishes a versioned
   `nexa.preview.subset/v1` manifest (§4.1). Subset ⊆ front-end-accepted
   programs; anything outside produces an `UnsupportedInPreview` diagnostic
   with code+span and a labelled placeholder — never a silent approximation.
   The Phase 10 acceptance criterion "TUI preview evaluates the declared
   supported subset" is defined against this manifest.
3. **Fixtures/mocks.** STATE_MODEL §16's `nexa.ui.state-fixture/v1` JSON is
   the fixture contract (superseding the Phase 01 TOML example); mocked
   providers (`Clock`, `Random`, `Http`, `Fs`, `Env`) are deny-by-default with
   explicit `MockNotConfigured` errors; fixture clocks are logical counters
   (STATE_MODEL §12). Invalid fixtures are diagnostics; unsupported types stay
   initializer-driven (`NotFixtureable`).
4. **Consumers are adapters.** TUI/SVG/screenshot/viewer/Studio render or
   project stages ⑤–⑥ of the shared pipeline (`DisplayList`, `SemanticsIr`,
   inspector envelope); they may not change geometry, semantics, diagnostics,
   command order, or labels (RENDERING_ARCHITECTURE §6.2 ordering norm).
5. **Determinism is a contract.** Identical (source, fixtures, mocks, mode,
   limits, engine versions, `metrics_id`, viewport/dir, theme, font scale,
   logical ticks) ⇒ byte-identical outputs; the canonical
   `determinism_key` in `nexa.preview.provenance/v1` makes the MVP 4 gate's
   "fixture swap updates rendered state identically in TUI/SVG/Web"
   automatable. Anchors: integer LU, integer permille + host-supplied logical
   `AnimationClock`, logical sequence counters, canonical `to_json`,
   `SOURCE_DATE_EPOCH=0`, sorted attributes, zero timestamps.
6. **Inspection and errors are shared surfaces.** The state/component
   inspector is exactly STATE_MODEL §15's `nexa.ui.state-inspector/v1`
   (read-only, redacted by default); error visualization is a projection of
   `nexa-diag` diagnostics plus engine error codes, with preview-owned
   partial-build placeholder tolerance (UI_LANGUAGE §806/§9.8) that never
   relaxes "recovered trees refuse emission" for real builds.

## Alternatives considered

| Option | Why rejected |
|---|---|
| AST-walking evaluator (simpler, no MIR) | Second semantics for desugared UI constructs; diverges from the native path exactly where parity matters; UI_LANGUAGE §9.8 names the MIR interpreter |
| Per-consumer fixture formats (Phase 01 TOML per surface) | STATE_MODEL §16 fixed JSON v1; multiple encodings break the fixture-swap identity gate |
| Consumers derive SVG/TUI directly from the committed tree | Skips LayoutIr/Scene/DisplayList invariants (staleness check, command order, a11y/paint correspondence) that Phase 10 golden diffs rely on |
| Wall-clock-based determinism (fixed sleeps) | Forbidden by STATE_MODEL §12 and NAVIGATION_ANIMATION §6.2; breaks byte-identical outputs |

## Consequences

- W2–W6 deliverables are smaller: engines implement the interpreter/adapters,
  not languages; their test suites share goldens (the canonical `to_json`
  vocabulary).
- `execution_divergences` (ADR-0031) must track the gap between what the
  interpreter can run and what native codegen supports (e.g. async) until the
  gap closes.
- Any future change to LayoutIr/Scene/DisplayList versions is a documented,
  versioned change (9C/9D rules) and flows into `engine_versions` automatically.
