# ADR-0025: Shared HarfBuzz Text Pipeline and Host-Draws-Measured-Glyphs

- **Status:** **Proposed** — design recorded 2026-12-19 (Phase 09 9E); acceptance pending a
  user decision. Implementation is not started. The delivery mechanism is no longer open:
  **ADR-0028** resolves OQ-TXT-02 to the vendored pure-Rust HarfBuzz port (`vendor/text-shaper`,
  measured and buildable offline), which satisfies this ADR's "one embedded HarfBuzz" decision.
- **Date:** 2026-12-19
- **Resolves:** **OQ-LAY-02** (must the host draw text with the engine's measured advances
  and breaks? **Yes**), and the typography parts of OQ-LAY-07 (role sizes, line height,
  wrapping rule, BiDi order).
- **Related:** ADR-0023 (layout model and parity — its decision 5 names embedded HarfBuzz;
  unchanged), ADR-0024 (rendering model — unchanged), ADR-0008 (hybrid rendering —
  unchanged), ADR-0027 (Semantics IR, which consumes the same metrics identity), ADR-0016
  (vendored/std-only builds) and ADR-0017 (toolchain policy) for the delivery constraint.
- **Design document:** `docs/ui/GRAPHICS_TYPOGRAPHY.md`.
- **Report:** `reports/PHASE_09_9E_DESIGN_REPORT.md`.

## Context

`NFR-LAY-01` requires bit-identical layout geometry across iOS and Android for identical
inputs, and `NFR-LAY-02` forbids platform layout/text APIs in the geometry path. 9C
implemented that for the box model and left text to a labelled Latin-only stub
(`nexa-latin-stub/v1`), recording OQ-LAY-02 as a blocker for text-bearing rendering
(`LAYOUT_ENGINE.md` §8.5, `reports/PHASE_09_9C_IMPL_REPORT.md` §7). OQ-LAY-01 is already
resolved to an embedded HarfBuzz target (ADR-0023 decision 5).

Two things were therefore undecided that 9D-impl and 9E-impl both need:

1. **The drawing obligation.** If the host shapes and wraps text itself, measured frames and
   painted glyphs can disagree, and text-bearing trees leave the parity guarantee. If the
   host draws exactly what was measured, the renderer needs the measured *line structure*,
   not just the frame.
2. **What makes a measurement reproducible.** A text result is only comparable across hosts
   if the shaper, the font bytes, and every configuration input are pinned and named.

Two further facts constrain the answer: platform text stacks differ between Android
(Minikin/`StaticLayout`) and iOS (CoreText) in shaping, metrics, and fallback, so they cannot
satisfy NFR-LAY-01 for text; and the repository builds without crates.io (ADR-0016), so
whatever shaper is used must be vendored.

## Decision

1. **OQ-LAY-02 is resolved: the host draws what the engine measured.** The renderer receives
   engine-produced glyph runs with positions and line breaks and MUST NOT re-shape, re-wrap,
   reorder, or re-position them (`GRAPHICS_TYPOGRAPHY.md` TXT-R-03). A port that cannot honour
   them is a capability error, not a licence to substitute.
2. **One shaping pass serves measurement and drawing.** Stages itemisation → bidi → shaping →
   line breaking → metrics produce a single `ShapedText` value containing both the
   `TextResult` that layout consumed and the glyph runs the renderer draws, so the two cannot
   drift. The equality `shape(request).metrics == measure_text(request)` is a tested
   invariant (TXT-INV-5).
3. **One shaper on every host in the parity path.** HarfBuzz, embedded, configured with an
   integer scale equal to the role's size in LU, so positions are integers in `1/64 dp` and no
   floating point enters the metrics path. No system font fallback: the bundled stack is the
   only font source, so fallback is identical everywhere; uncovered codepoints take the
   labelled unsupported-text path.
4. **Metrics identity is a digest.** `metrics_id = "nexa-hb/1:" + sha256(canonical inputs)` over
   shaper version and delivery variant, font-byte digests in fallback order, shaping
   configuration (script/language policy, OpenType features), algorithm versions (UAX #9
   bidi, UAX #14 line breaking, wrap strategy), the typography table, and the font-scale
   multiplier. Any input change changes the identifier, so a parity claim names its inputs
   (`LAYOUT_ENGINE.md` §4.3).
5. **Font scale is a metrics change, not a paint scale.** A larger scale selects a different
   typography table and re-runs layout, so frames stay authoritative
   (`docs/ui/ACCESSIBILITY.md` §7).
6. **Measurement provenance is passed explicitly.** Because reproducing line breaks requires
   the request (`max_width`) that produced them, 9C is asked to return an additive
   **measurement log** (`NodeId` → request → result); 9E shapes those requests into
   `TextBindings`, which become an explicit input to 9D's `build_scene`. The Layout IR schema
   is **not** changed (OQ-LAY-15 stays intact, `model_version` stays 1).
7. **Delivery is a separate, bounded question (OQ-TXT-02).** The semantic decision is "one
   implementation everywhere"; whether that implementation is vendored HarfBuzz C++ with a
   small `unsafe` FFI wrapper or a pure-Rust equivalent, and which size budget absorbs it, is
   decided by a build-and-measure experiment in 9E-impl. A pure-Rust substitute would amend
   this ADR's named engine, not merely its packaging.

## Alternatives considered

| Alternative | Verdict | Reason |
|---|---|---|
| **Platform text stacks shape and draw** (Android `StaticLayout`, iOS CoreText) | **Rejected** | Directly breaks NFR-LAY-01 for text: different shaping engines, different metrics, different fallback. This is the option `LAYOUT_ENGINE.md` §8.3 labels C. |
| **Platform shapes, engine draws re-measured glyphs** | **Rejected** | The platform measurement would have to feed geometry to keep frames consistent, which is exactly what NFR-LAY-02 forbids. |
| **Engine measures; host may re-shape and re-wrap freely** | **Rejected** | Frames become advisory; text leaves the parity guarantee and the invariant "frames contain their glyphs" becomes untestable. That is the "No" branch 9D documented; it is not chosen. |
| **Shape then break** (shape the paragraph once, break the line boxes afterwards) | Rejected for v1 | Line-end joining and shaping context differ per line for Arabic/Indic; `wrap_strategy = v1` (break, then shape per line) is the safer default. The strategy is part of the metrics identity, so switching later is a metrics change rather than silent drift. |
| **Precomputed metrics tables shipped as data** | **Rejected** | Tables can cover glyph advances but not arbitrary string shaping (kerning, ligatures, contextual forms); dynamic text needs the shaper at runtime. |
| **Write an in-house shaper** | **Rejected** | `UI_ARCHITECTURE.md` §4 and `TECHNOLOGY_EVALUATION.md` both state the rule; complex-script shaping is a multi-year effort. |
| **Paint-time font scaling** | **Rejected** | Glyphs would leave the frames layout computed, breaking frame agreement (`RND-INV-3`) at exactly the scale accessibility users need. |
| **Measure with the engine, draw with a host font of "similar" metrics** | **Rejected** | "Similar" is not identical: widths, ascent, and line breaks would differ per host, and no test could prove otherwise. |

## Consequences

- **Positive.** Text joins the parity guarantee structurally: same shaper, same bytes, same
  configuration, integer output. Because measurement and drawing come from one pass, "draw
  what was measured" is not a convention but a data-flow property. Metrics identity makes
  every claim auditable, and font-scale/contrast changes are cleanly separable (scale
  relays out; contrast does not).
- **Negative.** The engine now carries a shaper and font bytes: build complexity (vendored
  C++ or a Rust port), an `unsafe` boundary, binary size, and a font payload — all currently
  outside the recorded mobile `.so` budget, so a budget decision is required (OQ-TXT-02).
  Hosts cannot use system fonts for UI text, which means missing-script coverage is an
  explicit product decision rather than a silent platform fallback (OQ-TXT-03). Drawing text
  through engine runs requires hosts to expose glyph-level drawing; that is available on the
  target platforms but has not been verified here.
- **Risks.** (a) If the 9C measurement log is refused (OQ-TXT-01), the fallback is a Layout IR
  v2 provenance field with golden-byte churn. (b) If the vendored shaper cannot be built
  offline for Android, the pure-Rust path changes the named engine. (c) iOS remains Tier 3:
  the decision is designed for parity but unverified there.
- **Frozen stages.** No parser, sema, or HIR change; no source property; no Layout IR schema
  change; no resolution of OQ-LAY-03/04/06/08/10–14 or OQ-UI-20/21.

## Verification obligations

- Identical `TextResult` and byte-identical `ShapedText` across runs, builds, and processes
  for a fixed `metrics_id` corpus (Latin, Arabic, Hebrew, Devanagari, Thai, empty, `\n`, tab,
  over-wide word, mixed direction).
- `metrics_id` changes when and only when an identity input changes.
- `shape(request).metrics == measure_text(request)` for the whole corpus.
- No floating point in the metrics path (review gate).
- Uncovered codepoints produce a labelled placeholder and a diagnostic, never a system font.
- Cross-host byte equality when an Android runner exists; iOS labelled Tier 3 until then.
- Measured shaper/font size recorded before any budget claim (OQ-TXT-02).
