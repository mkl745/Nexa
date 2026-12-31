# Graphics and Typography (Phase 09 9E — Design Contract)

- **Status:** Design complete; **PROPOSED**. No implementation exists. Acceptance is
  pending a user decision (`ADR-0025` text pipeline, `ADR-0026` paint/theme model).
  This document **resolves OQ-LAY-02** (host draws what the engine measured) and
  **OQ-RND-01** (paint/style is runtime-level; no source syntax in MVP 4), and it
  defines the interfaces 9D-impl and 9E-impl consume.
- **Date:** 2026-12-19
- **Owner:** Phase 09 9E (`UI_LANGUAGE.md` §1.2: "Graphics, typography, theming,
  accessibility model, RTL"). The accessibility model is in
  `docs/ui/ACCESSIBILITY.md`.
- **Decision records:** `ADR-0025` (shared HarfBuzz text pipeline and
  host-draws-measured-glyphs), `ADR-0026` (runtime theme tokens; no source style
  syntax), `ADR-0023` (layout model/parity — unchanged), `ADR-0024` (rendering model —
  unchanged), `ADR-0008` (hybrid rendering — unchanged).
- **Report:** `reports/PHASE_09_9E_DESIGN_REPORT.md`.
- **Normative inputs:** `LAYOUT_ENGINE.md` §§3, 8 (text-metrics interface),
  `RENDERING_ARCHITECTURE.md` §§7.2, 7.3, 10 (text/graphics ports), `UI_LANGUAGE.md`
  §§1.3, 4.7, `NON_FUNCTIONAL_REQUIREMENTS.md` (NFR-A11Y-01/02, NFR-I18N-01/02,
  NFR-LAY-01/02, NFR-PRT-03), `PREVIEW_ARCHITECTURE.md` §§3, 5, 7,
  `PERFORMANCE_TARGETS.md` §4.

## Markers used in this document

| Marker | Meaning |
|---|---|
| **[Decided]** | Backed by an existing normative document. Cited inline. |
| **[Proposed]** | This design's choice. Needs acceptance (ADR-0025/ADR-0026). |
| **[OPEN OQ-TXT-nn / OQ-GFX-nn]** | Cannot be decided from existing evidence. §17 lists the exact question. Not decided here. |

`OQ-TXT-nn` and `OQ-GFX-nn` are new identifiers introduced by this document. They do not
resolve, rename, or supersede any `OQ-UI-nn`, `OQ-LAY-nn`, `OQ-RND-nn`, or `OQ-A11Y-nn`
question except where stated explicitly.

---

## 1. Scope

### 1.1 In scope

1. The **text pipeline**: font loading, script/itemisation, bidirectional reordering,
   shaping, line breaking, metrics, caching, and the shaped output the display list
   consumes (§3–§11).
2. The **measurement provider** for 9C's `TextMetrics` interface, including the
   measurement-provenance handoff that lets the renderer reproduce exactly what layout
   measured (§8).
3. The **glyph-run output** the 9D text port draws (§9).
4. **Metrics identity**: the digest rule that makes a parity claim name its inputs (§10).
5. **Graphics**: colour model, paint tokens, theme structure, drawing primitives, image
   and vector-asset scope (§12–§13).
6. The **paint/style vocabulary decision** that resolves OQ-RND-01 (§13, ADR-0026).
7. Determinism, parity scoping, failure policy, and the verification obligations for
   9E-impl (§14–§16).

### 1.2 Out of scope

- The accessibility model — `docs/ui/ACCESSIBILITY.md` (resolves OQ-RND-02).
- Navigation, routes, transitions, animation (9F).
- Android/iOS host shells, IME plumbing, platform a11y node mapping, asset packaging
  (9G), and APK/AAB integration.
- Any parser, sema, or HIR change. **No source-level style, font, or weight property is
  added** (§13, ADR-0026). Any later language-level style property is a §4.7
  specification change plus a sema change in frozen stages; a change scope is sketched
  but not proposed for implementation (§17, OQ-GFX-01).
- Implementation of any kind. No HarfBuzz build, no font is bundled, no code is written.
- 9D-impl and 9F–9H work.

### 1.3 Ownership boundary

| Concern | Owner | 9E's relationship |
|---|---|---|
| Layout IR schema, geometry, `TextMetrics` trait shape | 9C | 9E **implements** the trait and proposes one additive handoff (§8.4); it does not change the schema. |
| Scene, display list, renderer interface, text/graphics port shape | 9D | 9E fills the ports; the port *shape* stays 9D's. |
| Text shaping, fonts, BiDi, line breaking, metrics, theme/paint values, a11y model | **9E (this document, `ACCESSIBILITY.md`)** | Owned here. |
| Platform text/graphics/a11y APIs, IME, asset loading | 9G | 9E defines the normal form 9G implements. |
| TUI/SVG/Web renderers | Phase 10 | Consumers of the display list; may use exact dp instead of device pixels. |

---

## 2. Requirements

### 2.1 Text

- **TXT-R-01 (One shaper).** Every host in the parity path MUST measure and draw UI text
  with the same shaper, the same font bytes, and the same configuration.
  *[Decided: NFR-LAY-01/NFR-LAY-02, ADR-0023 decision 5, LAYOUT_ENGINE §8.3 option A.]*
- **TXT-R-02 (No platform measurement).** No platform layout/text API (Android
  `StaticLayout`/`Paint`, iOS CoreText/Auto Layout) may produce a measurement used by
  layout. *[Decided: LAY-R-03, NFR-LAY-02.]*
- **TXT-R-03 (Host draws what was measured — resolves OQ-LAY-02).** The host MUST draw
  the engine's shaped glyph runs at the engine's positions and line breaks. It MUST NOT
  re-shape, re-wrap, or re-position them. *[Proposed; ADR-0025 decision 1. Resolves
  OQ-LAY-02 with the recommended answer recorded in LAYOUT_ENGINE §12.]*
- **TXT-R-04 (Determinism).** The same `TextRequest` MUST produce the same metrics and the
  same shaped output on every host, in every build, forever for a given `metrics_id`.
  *[Decided: LAY-R-01/02; Proposed for the shaped output.]*
- **TXT-R-05 (Metrics identity).** Every measurement and shaped result MUST be
  reproducible from the `MetricsId` alone, and the identifier MUST change whenever any
  input that can change a measurement changes. *[Decided: LAYOUT_ENGINE §8.2; Proposed:
  the digest rule in §10.]*
- **TXT-R-06 (No naive measurement).** Shaping MUST support RTL scripts and complex
  shaping; ASCII glyph-width × character-count is permitted only in the TUI monospace
  preview. *[Decided: NFR-I18N-01.]*
- **TXT-R-07 (Integer arithmetic).** The metrics path MUST NOT use floating point after
  the exact `F32`→`LU` conversion of style sizes. *[Proposed; follows LAYOUT_ENGINE §5
  and ADR-0023 decision 3.]*
- **TXT-R-08 (Explicit unsupported text).** Text the bundled stack cannot shape MUST
  produce a labelled placeholder and a diagnostic; never silently substitute a system
  font, and never silently draw `.notdef` boxes without a label. *[Proposed; follows
  `RENDERING_ARCHITECTURE.md` RND-R-10.]*
- **TXT-R-09 (No host state in measurement).** Shaping MUST NOT read locale, clock,
  device configuration, or user font settings. *[Decided: LAY-R-01, NFR-LAY-02.]*
- **TXT-R-10 (Pure and memoizable).** Shaping and measurement MUST be pure; caching MUST
  NOT change any result. *[Proposed; mirrors LAYOUT_ENGINE INV-11.]*

### 2.2 Graphics

- **GFX-R-01 (Paint only).** The graphics layer MUST NOT compute geometry. Every filled
  or clipped rectangle comes from the Layout IR; decoration is inset within the frame it
  decorates. *[Decided: NFR-LAY-02 as applied by RND-R-03; Proposed for the inset rule.]*
- **GFX-R-02 (Token identity).** The scene and display list carry paint **token
  identities**, never colour literals; values live in one theme table.
  *[Proposed; ADR-0026 decision 2.]*
- **GFX-R-03 (No source style syntax in MVP 4).** The UI source language gains no colour,
  font, weight, radius, or theme property. *[Proposed; ADR-0026 decision 1. Consistent
  with `UI_LANGUAGE.md` §1.3 "No styling language, selector system, theme DSL".]*
- **GFX-R-04 (Deterministic tokens).** A token resolves to the same value on every host
  for the same theme identity. *[Proposed; NFR-COR-03.]*
- **GFX-R-05 (Contrast floor).** The default light, dark, and high-contrast themes MUST
  meet the contrast targets in `docs/ui/ACCESSIBILITY.md` §8 for text-on-surface pairs.
  *[Proposed; NFR-A11Y-02 and `PREVIEW_ARCHITECTURE.md` §3 contrast lint.]*
- **GFX-R-06 (No colour-only meaning).** Colour MUST NOT be the only carrier of state or
  diagnostics. *[Decided: NFR-A11Y-02.]*
- **GFX-R-07 (Host rasteriser freedom, scoped).** Anti-aliasing, hinting, and subpixel
  coverage are the host's; they are outside every parity claim. *[Decided: ADR-0008
  decision 3.]*
- **GFX-R-08 (Placeholder honesty).** An unresolvable image or asset renders a visibly
  distinct placeholder with a diagnostic, never a blank area that looks intentional.
  *[Proposed; RND-R-10, `PREVIEW_ARCHITECTURE.md` §4.]*

**Non-requirements.** Pixel parity, glyph rasterisation identity, shadow/elevation
fidelity, wide-gamut colour, animation, and any performance figure. No number is claimed;
`PERFORMANCE_TARGETS.md` §4 budgets stay **Estimate**.

### 2.3 Invariants

| ID | Invariant |
|---|---|
| TXT-INV-1 | **Purity.** Measurement and shaping depend only on the `TextRequest` and the identity inputs of §10. |
| TXT-INV-2 | **Determinism.** Equal inputs give equal `TextResult` and byte-identical `ShapedText`, across runs, processes, debug/release builds, and hosts. |
| TXT-INV-3 | **Integer output.** Every metric and glyph position is an integer in LU; no floating point appears after the exact `F32`→`LU` style conversion. |
| TXT-INV-4 | **Identity closure.** A result is reproducible from `metrics_id` alone, and any identity input change changes the identifier. |
| TXT-INV-5 | **Measurement agreement.** `shape(request).metrics == measure_text(request)` for every request; a shaped result never disagrees with the geometry it was placed with. |
| TXT-INV-6 | **No host input.** Shaping reads no platform metric, font, locale, or device setting. |
| GFX-INV-1 | **Token closure.** Every paint reference resolves in the active theme, or is a diagnostic. |
| GFX-INV-2 | **Token equality.** For the same theme identity, a token resolves to the same value on every host. |
| GFX-INV-3 | **Inset only.** No draw command's geometry leaves its node's Layout IR frame. |
| GFX-INV-4 | **Paint does not move boxes.** A theme or contrast change alters no LU value; a font-scale change alters `metrics_id` and relays out. |

---

## 3. Text pipeline overview

```text
 committed Text/Button/TextField node  (text, role)          ← 9B tree, read-only
        │
        ▼
 ① request            TextRequest { utf8, role, max_width, direction, metrics }
        │              (9C's interface; §8)
        ▼
 ② style lookup       role → face, size (LU), line-height (rational)   ← theme table (§13)
        │
        ▼
 ③ itemisation        codepoint → face (fallback order) + script + bidi level   (§5)
        │
        ▼
 ④ bidi reorder       UAX #9 → per-run visual order and levels       (§5)
        │
        ▼
 ⑤ shaping            HarfBuzz per run: glyph ids, advances, offsets (§6)
        │
        ▼
 ⑥ line breaking      UAX #14 opportunities → line assembly           (§7)
        │
        ▼
 ⑦ metrics            width, height, baseline, line_count  → TextResult  (§8)
        │
        ▼
 ⑧ shaped output      ShapedText { lines: [ GlyphRun ] }  → 9D text port (§9)
```

Stages ②–⑧ run once per distinct request; the metrics result feeds layout, and the same
`ShapedText` is what the renderer draws (TXT-R-03). One shaping pass therefore serves both
geometry and drawing, which is the only way "draw exactly what was measured" can be true.

---

## 4. Fonts

### 4.1 Bundled stack *[Proposed]*

The app artifact bundles a fixed set of faces; the engine never uses a system font for UI
text in the parity path.

| Slot | Candidate face (OFL/Apache) | Coverage | Estimate (must be measured) |
|---|---|---|---|
| `sans-latin` | Noto Sans (or a subset) | Latin, Greek, Cyrillic, punctuation, digits | ~0.3–0.6 MiB |
| `sans-arabic` | Noto Naskh Arabic | Arabic, Persian, Urdu | ~0.3–0.6 MiB |
| `sans-hebrew` | Noto Sans Hebrew | Hebrew | ~0.05–0.15 MiB |
| `sans-devanagari` | Noto Sans Devanagari | Devanagari | ~0.2–0.5 MiB |
| `sans-thai` | Noto Sans Thai | Thai | ~0.05–0.15 MiB |

All sizes are **Estimate**; `TECHNOLOGY_EVALUATION.md` §99 records `hb-subset` as available
in the planned HarfBuzz, and 9E-impl MUST subset at build time and record the measured
size. Total font payload is **Estimate 0.8–2.0 MiB** before subsetting.

Rules:

1. Faces are identified by **content digest**, not by file name. The digest is part of the
   metrics identity (§10).
2. The stack **order is fixed and versioned**; fallback picks the first face covering a
   codepoint. Fallback is therefore deterministic and identical on every host.
3. **No system font fallback** in the parity path (TXT-R-01/TXT-R-02). A codepoint no
   bundled face covers produces the unsupported-text path (TXT-R-08): a labelled
   placeholder and a diagnostic.
4. **Emoji and CJK are not in the MVP 4 stack** (OQ-TXT-03). Emoji requires a colour-font
   pipeline (CBDT/COLR) and CJK faces are large; neither has a source-level trigger today.
5. Faces carry a **weight axis only where the bundled file contains it**; the role table
   (§13.2) selects a face and a weight, and both are part of the metrics identity.

### 4.2 Loading

- Bytes are loaded once per app process from the artifact, parsed to an immutable
  font-face object, and never mutated. Failure to load a face is a startup error naming
  the face digest (RND-R-10), not a silent fallback to another face.
- The font bytes MUST be the same bytes the renderer draws with (TXT-R-03). A host that
  cannot draw a bundled face must report the missing capability rather than shape a
  substitute.
- Loading performs no network access (NFR-PRT-04).

---

## 5. Itemisation and bidirectional reordering

1. **Base direction** comes from `TextRequest.direction`; nothing else may select it
   (TXT-R-09 — no locale reads).
2. **Bidi levels** are resolved by the Unicode Bidirectional Algorithm (UAX #9) over the
   paragraph. The implementation is either the pinned HarfBuzz BiDi support or a vendored
   UAX #9 implementation; whichever is used is recorded in the metrics identity, so a
   change cannot silently alter geometry.
3. **Script** is resolved per codepoint (UAX #24 property) and groups adjacent codepoints
   into runs together with the face and the bidi level. A run boundary is any change of
   (face, script, level).
4. **Visual order** is produced by reordering runs by level (UAX #9 rules L1–L2). The
   logical→visual mapping is retained per cluster so selection and accessibility can map
   back.
5. **Language** passed to the shaper is **fixed by configuration** (`und` or
   script-derived), not read from the host. Any language-sensitive shaping variant is a
   metrics-table input, not a runtime decision (OQ-TXT-05).

---

## 6. Shaping

- **Engine:** one HarfBuzz implementation, embedded, per ADR-0023 decision 5 and
  OQ-LAY-01. Writing a custom shaper is forbidden (`UI_ARCHITECTURE.md` §4: "Never write a
  custom text shaper!"). **Delivery resolved (2026-12-19, 9E-followup):** the shaper is the
  vendored pure-Rust HarfBuzz port `rustybuzz` 0.20.1 plus its pinned closure, consumed as
  path dependencies from `vendor/text-shaper` (ADR-0028). Measured cost: **+548 KiB** of
  `.text` in a size-optimized mobile-style profile (`.text` 839,160 vs 278,028 for an
  I/O-identical control), **+703 KiB** in a default release profile, x86-64, font bytes
  excluded. It needs no NDK and no C toolchain (builds for `wasm32-unknown-unknown`, no build
  script invokes a C compiler), and `unsafe_code = "forbid"` still holds for every
  first-party crate; the closure's 400 third-party `unsafe` items are recorded in
  `vendor/text-shaper/README.md` and ADR-0028. Not yet measured, and not claimed: arm64/iOS
  size and cross-host bit-identity — those are 9E-impl verification.
- **Scale:** the shaper is configured with an **integer** scale equal to the role's font
  size in LU (`1 LU = 1/64 dp`), so advances and offsets come back as integers in LU and no
  floating point enters the metrics path (TXT-R-07). Positions are taken exactly as the
  shaper returns them; the engine adds no rounding of its own.
- **Features:** the OpenType feature set is a fixed configuration item (default features
  plus an explicit list), part of the metrics identity. It is not host-configurable.
- **Clusters:** retained in the output so a cluster maps to its source byte range.
- **No normalisation** of runtime strings *[Proposed]*: the bytes stored in the committed
  node are shaped as given, so what the user sees is what the app stored. Canonically
  equivalent strings can therefore shape differently; that is a documented property, not a
  bug (OQ-TXT-04 tracks whether NFC normalisation belongs in the pipeline).
- **Control characters:** `\n` forces a mandatory line break. `\t` advances by the width of
  one space in the resolved face *[Proposed — no tab stops]*. Any other C0 control
  character is an unsupported-text error, consistent with the 9C stub's contract. Carriage
  return is unsupported; `\r\n` is not normalised.
- **Empty string:** width `0`, height `0`, baseline `0`, `line_count = 0`, matching the
  interface's stated convention.

---

## 7. Line breaking

1. Break opportunities come from the Unicode Line Breaking Algorithm (UAX #14) applied to
   the logical string; mandatory breaks come from `\n`. The algorithm (and its Unicode
   version) is part of the metrics identity.
2. Wrapping is **greedy**: a line takes the longest prefix that fits `max_width` and ends
   at a permitted break. There is no hyphenation in MVP 4 (no source vocabulary and no
   locale), and no justification (no source vocabulary, `LAYOUT_ENGINE.md` OQ-LAY-04).
3. A single unbreakable unit wider than `max_width` overflows its line rather than being
   split; the box reports the overflow through the layout rules the engine already applies.
4. **Wrapping happens before final shaping per line** (`wrap_strategy = v1`), so a line
   end that changes joining behaviour is shaped correctly for that line. The strategy
   version is part of the metrics identity; a later switch to "shape-then-break" is a
   metrics change, not a silent drift.
5. **No maximum-lines, ellipsis, or truncation marker exists in the source language**
   (`UI_LANGUAGE.md` §4.7 has no such property), so none is defined or implemented. If one
   is ever added it is a §4.7 spec change plus a metrics change (OQ-LAY-07 remainder).

---

## 8. Measurement API for the 9C text-metrics interface

### 8.1 What 9E implements

9C defines (code, not prose):

```text
trait TextMetrics {
    fn metrics_id(&self) -> &MetricsId;
    fn measure_text(&self, request: TextRequest<'_>) -> Result<TextResult, TextMeasureError>;
}

TextRequest { utf8, role, max_width: Option<Lu>, direction, metrics: &MetricsId }
TextResult  { width: Lu, height: Lu, baseline: Lu, line_count: u32 }
```

9E's production provider implements this trait behind the production `MetricsId` (§10). The
trait is **not** modified, and the Layout IR is **not** modified.

### 8.2 Unit and rounding rules *[Proposed]*

| Quantity | Rule |
|---|---|
| Font size | Role → size in LU, from the theme table (§13.2). No `f32` involved. |
| Advance | Exactly the integer the shaper returns at the configured integer scale. |
| Line height | `line_height_lu = floor(size_lu × num / den)` with the role's rational factor (for example `3/2`), integer arithmetic. |
| First baseline | `baseline_lu = floor(face_ascent_units × size_lu / units_per_em)`. |
| Line *n* baseline | `baseline_lu + (n − 1) × line_height_lu` (no accumulation of remainders). |
| Height | `line_count × line_height_lu`. |
| Width | Maximum line advance over the lines (0 for no lines). |

**Metrics-table invariant:** every role's `line_height_lu` MUST be ≥ ascent + descent for
every face it can resolve to, checked when the table is built. A table that violates it is
a startup error, not a rendering artefact.

### 8.3 Equality with what the renderer draws

Because stages ⑤–⑦ produce both the metrics and the glyph runs in one pass, the following
holds by construction and MUST be asserted in tests:

```text
shape(request).metrics == measure_text(request)        (TXT-INV-5)
```

### 8.4 Measurement provenance — the one handoff 9C must add

**Problem.** `DrawText` carries the recorded `TextResult` (`RENDERING_ARCHITECTURE.md`
§6.2), but reproducing the *same* line breaks requires the **request that produced them** —
in particular the `max_width` constraint, which is not recoverable from the final frame
width. A renderer that re-shapes at the frame width can legitimately produce a different
line count.

**Delivered interface addition (9C-owned, additive, no schema change) — OQ-TXT-01
RESOLVED (2026-12-19, 9E-followup):** the layout entry points additionally return a
**measurement log** — an ordered, owned list of `MeasuredText` for every text measurement
the pass performed. 9E then shapes each request once and produces **`TextBindings`**
(`NodeId → ShapedText`), which becomes an explicit input to the 9D scene build:

```text
build_scene(committed, layout_ir, tokens, dir, text_bindings)   // 9D, additive parameter
```

Shipped shape (`runtime/nexa-ui/src/layout.rs`, `layout/engine.rs`):

```text
MeasuredText {                       // one entry per text-bearing box, layout preorder
  node: NodeId,
  text: String,                      // owned copy of the measured string
  role: TextRole,                    // Body | Heading | Caption (Button labels use Body)
  max_width: Option<Lu>,             // the constraint that produced the line breaks
  direction: TextDirection,          // resolved direction of the request
  result: TextResult,                // exactly what the provider returned
}
impl MeasuredText { fn request(&self, metrics: &MetricsId) -> TextRequest<'_> }

TextMeasureLog {
  metrics:          MetricsId,       // provider identity, so every entry is reproducible
  measurement_calls: usize,          // provider calls, ≥ entries.len() if a pass re-measures
  entries:          [MeasuredText],
}
impl TextMeasureLog { fn get(&self, node: &NodeId) -> Option<&MeasuredText>; len; is_empty }

LayoutOutput                { ir: LayoutIr, text: TextMeasureLog }
ConstrainedLayoutOutput     { root: LayoutBox, text: TextMeasureLog }
```

Additive entry points: `layout_with_text_log`, `layout_committed_with_text_log`,
`layout_under_constraints_with_text_log`. The three original entry points are thin wrappers
over them and return the same `LayoutIr`/`LayoutBox`, so no `model_version` bump and no
golden churn. `MeasuredText::request` rebuilds the exact `TextRequest` (text, role,
`max_width`, direction, metrics id), which is the whole provenance contract: a renderer that
shapes `request()` reproduces the measured line breaks by construction. The arranged frame is
that measurement clamped into the box's constraints (and widened to a tight minimum by
`Align::Stretch`), so a frame may be smaller or larger than `result`; `overflow` already
reports the clamped case.

Invariants checked by tests in `runtime/nexa-ui/src/layout/engine/tests.rs`:
`text_measurement_log_records_text_and_button_in_preorder`,
`..._entries_reproduce_the_provider_measurement` (TXT-INV-5 precondition: re-measuring a
logged request returns the logged result), `..._agrees_with_arranged_frames`,
`..._keeps_the_measurement_when_the_frame_is_clamped`, `..._covers_every_text_box_in_the_ir`
(one entry per text box, IR preorder), `..._is_empty_without_text`,
`..._is_deterministic_and_leaves_the_ir_unchanged` (byte-identical IR),
`..._records_unbounded_width_and_direction`,
`..._tracks_stretch_measurement_constraint`.

Consequences:

- The **Layout IR schema is untouched** (`model_version` stays 1; the V-LAY-C golden bytes
  are unaffected), respecting OQ-LAY-15 and the Phase 10 schema-freeze gate.
- The **scene stays a pure function of declared inputs** (RND-INV-1): the bindings are a
  value, not hidden mutable state.
- `NodeId` is already the memoization key 9C contemplates (`LAYOUT_ENGINE.md` §7.2), so the
  log is consistent with 9C's own model.
- The **Layout IR v2 provenance field** fallback (a documented 9C schema change with a
  version bump and golden updates) is recorded and *not* adopted: the additive output landed
  first, so OQ-TXT-01 closes with the additive answer.

---

## 9. Shaped output for the 9D display list

### 9.1 Schema *[Proposed]*

```text
ShapedText {
  metrics_id:   MetricsId,
  base_dir:     Ltr | Rtl,          // resolved paragraph base direction
  width, height, baseline, line_count     // == TextResult (TXT-INV-5)
  lines:        [ ShapedLine ],
}
ShapedLine {
  baseline_y: LU,                   // from the top of the text box
  advance:    LU,                   // ≤ max_width when bounded
  runs:       [ GlyphRun ],         // visual order
}
GlyphRun {
  face:    FaceIndex,               // index into the bundled stack
  script:  ScriptId,                // diagnostic/selection use
  level:   u8,                      // bidi level
  glyphs:  [ Glyph { id: u16, x: LU, y: LU, cluster: u32 } ],   // positions within the line
  advance: LU,
}
```

All positions are integers in LU. There are no device pixels and no floats, so a shaped
result is comparable byte-for-byte between hosts (TXT-R-04).

### 9.2 What the text port MUST do with it

1. Draw exactly these glyphs, from exactly this face, at exactly these positions, in this
   order (TXT-R-03). It MUST NOT re-shape, re-itemise, re-wrap, reorder runs, kern, or
   substitute a face.
2. Apply only the display-list device conversion (`RENDERING_ARCHITECTURE.md` §6.4) to
   positions and advances.
3. Clip to the item's frame and to the enclosing clip chain (§6.3 there).
4. Report a capability error if it cannot draw a face or a glyph type (colour glyphs, for
   example) rather than drawing a substitute.
5. Never feed a measurement back into layout (TXT-R-02).

### 9.3 What the port does NOT cover

- **Native leaf interiors.** A native `TextField` (OQ-RND-04) draws with the platform text
  stack inside its engine-chosen frame. That is permitted (NFR-I18N-01) and excluded from
  visual parity; the platform may wrap differently inside the leaf. The leaf's *frame* is
  still engine geometry, and the leaf MUST be clipped to it.
- **Preview monospace.** The TUI preview may measure in a monospace grid
  (`PREVIEW_ARCHITECTURE.md` §2, §7), labelled SIMULATED. It never feeds the normative
  layout.

### 9.4 Alignment

Text is drawn at the item frame's logical start edge (the layout engine already placed the
box; `LAYOUT_ENGINE.md` §7.3.1). Centring inside the frame is **not** performed by the text
port; any alignment is a layout-property question (OQ-LAY-04 family) and has no vocabulary
today.

---

## 10. Metrics identity

### 10.1 Identifier rule *[Proposed]*

```text
metrics_id = "nexa-hb/1:" + hex(sha256(canonical_bytes))
```

`canonical_bytes` covers, in fixed order:

1. shaper name and version, plus the delivery-variant tag (resolved: `rustybuzz` 0.20.1, ADR-0028);
2. the content digest of every bundled face, **in fallback order**;
3. the shaping configuration: script/language policy, OpenType feature list, wrap strategy
   version, bidi implementation version, line-break data version;
4. the typography table: role → face, size (LU), line-height rational, weight;
5. the font-scale multiplier (from the accessibility setting, §7 of `ACCESSIBILITY.md`).

Consequences: changing a font file, a size, a feature, a shaper version, or the font scale
**changes the identifier**, so a parity claim automatically names new inputs
(`LAYOUT_ENGINE.md` §4.3). Nothing may compute a metrics value without an identifier.

### 10.2 Coexistence with the 9C stub

`nexa-latin-stub/v1` remains valid for 9C's tests and for any test that does not need real
shaping. Production code MUST NOT ship the stub; a mismatched `metrics_id` between a
request and a provider is already a typed error in 9C's interface and MUST stay one.

### 10.3 What identity does not cover

Host rasterisation, hinting, gamma, and subpixel coverage — outside every claim
(GFX-R-07).

---

## 11. Caching and cost

- **Cache key:** `(utf8, role, max_width, direction, metrics_id)`. Fully deterministic, so a
  hit and a miss are indistinguishable (TXT-R-10).
- **Cache lifetime:** per process, bounded (a documented capacity chosen in 9E-impl). It may
  be cleared at any time without changing output.
- **Cost:** no figure is claimed. The relevant existing budgets are the UI frame budget and
  the mobile `.so` size budget (`PERFORMANCE_TARGETS.md` §4), which currently **excludes**
  HarfBuzz; the shaper and font payload must therefore be measured separately in 9E-impl
  and recorded as **Measured**, and the budget owner must decide whether to fold the shaper
  into it. Adding a number here would violate `PERFORMANCE_TARGETS.md` §3.
- Shaping MUST NOT run on a render-critical path more than once per distinct request; the
  display-list stage consumes cached/shaped results, never re-shapes.

---

## 12. Graphics design

### 12.1 Colour model *[Proposed]*

- sRGB, 8 bits per channel, straight (non-premultiplied) alpha in the model; a renderer may
  premultiply internally.
- No wide-gamut, HDR, or colour-profile management in MVP 4 (OQ-GFX-04).
- Colour values exist only in the theme table (§13), never in the scene or display list
  (`RENDERING_ARCHITECTURE.md` §5.2 `PaintRef`, GFX-R-02).

### 12.2 Decoration is inset

Every decoration — fill, corner radius, border, focus ring — is drawn **inside** the node's
frame from the Layout IR. Nothing may extend outside the frame, because an outside border
would be geometry that layout did not compute (GFX-R-01).

Paint order within a node, appended to the display list in this order:

```text
1. background fill        (rect / rounded rect, inset 0)
2. children
3. border                 (inset stroke, width from a token)
4. focus ring             (if this node holds focus; drawn above children)
```

### 12.3 Primitives

| Primitive | MVP 4 | Notes |
|---|---|---|
| Rect fill | **Yes** | Containers, leaves, placeholders. |
| Rounded rect | **Yes** | Corner radius from a shape token; the rect stays the frame. |
| Clip push/pop | **Yes** | From the scene's clip chain. |
| Glyph run draw | **Yes** | §9. |
| Image placeholder | **Yes** | Token fill; no decoding (§12.5). |
| Inset border | **Yes** | Width token; no dashed styles. |
| Focus ring | **Yes** | Visible focus is an accessibility requirement (`ACCESSIBILITY.md` §6). |
| Path / arbitrary bezier | **No** | Reserved; no source vocabulary triggers it. |
| Linear/radial gradient | **No** | Reserved (`UI_ARCHITECTURE.md` §4 plans them; nothing selects them yet). |
| Elevation / shadow | **No** | Not in v1; a shadow would be outside-frame drawing. |
| 2D affine transform | **No** | Reserved; the engine provides absolute frames, so no consumer needs it. |
| Bitmap draw | **No** | Arrives with the image pipeline (OQ-GFX-03). |

Adding a primitive is an additive `list_version` change on the display list
(`RENDERING_ARCHITECTURE.md` §6.2), not a Layout IR change.

### 12.4 Determinism

- Token → value resolution is a pure lookup in one table keyed by theme identity.
- No gradients, shadows, or transforms exist in v1, so there is no interpolation to make
  host-dependent.
- Alpha composition order is fixed by the display-list order; a renderer may not reorder.

### 12.5 Images and vector assets

- `Image(source, a11y_label)` (`UI_LANGUAGE.md` §4.7) is an **asset reference; placeholder
  in MVP 4**. MVP 4 renders a token-filled placeholder sized by the Layout IR — which today
  means an explicit measurement input (`LAYOUT_ENGINE.md` §7.9, OQ-LAY-08) — plus an
  accessibility image role.
- **No decoding, no formats, no density buckets, no cache** are specified here. The asset
  packaging rule (`[[assets]]`, `BUILD_ARCHITECTURE.md` §"Build Extensions Policy") exists
  as a planned build-graph feature with no defined format, and no image pipeline document
  exists. OQ-GFX-03 records the question and 9G owns the platform side.
- **Vector assets:** SVG or equivalent is treated as a **build-time** source of raster
  assets (Phase 10+), not as a runtime renderer. There is no runtime path-parse-and-draw
  requirement in MVP 4, and adding one would be a display-list primitive (path) plus an
  asset pipeline.

---

## 13. Paint and theme model (resolves OQ-RND-01)

### 13.1 Decision

**Runtime-level theme tokens. No source syntax in MVP 4.** *[Proposed; ADR-0026
decision 1.]*

The UI source language gains **no** colour, font, weight, size, radius, border, or theme
property. The scene and display list carry token identities; one theme table resolves them;
the theme is selected by the host, not by the program. Evidence for this choice:

1. `UI_LANGUAGE.md` §1.3 lists "No styling language, selector system, theme DSL" as an
   explicit non-goal, and §4.7 contains no style property.
2. The parser, sema, and HIR lowering are **frozen**; every style property would be a §4.7
   signature change validated in sema (`compiler/nexa-sema`), i.e. a frozen-stage change
   requiring separate approval.
3. Compact/Pro equivalence (`STATE_MODEL.md` §17) is trivially preserved when no syntax is
   added.
4. `UI_ARCHITECTURE.md` §1 already promises "theme tokens" as an outcome without promising
   a styling syntax.

**Known limitation, stated plainly:** an app cannot brand itself in MVP 4. Every `Button`
looks the same in a given theme, and emphasis must come from structure, text, and the three
text roles. Source-level style is a later, additive §4.7 increment (OQ-GFX-01) that needs
approval for sema/HIR work and Compact/Pro equivalence pairs; a change scope sketch is in
ADR-0026, and **no property is added now**.

### 13.2 Theme table structure *[Proposed]*

```text
Theme {
  id:        ThemeId,               // part of every paint claim; e.g. "nexa-light/1"
  mode:      Light | Dark | HighContrast,
  color:     { token -> Rgba8 },    // §13.3
  shape:     { token -> radius_lu | border_width_lu },
  typography:{ role -> { face, size_lu, line_height_num/den, weight } },
}
```

Typography defaults (v1, **provisional**; replaceable without engine change because they are
metrics-table inputs):

| Role | Size | Line height | Face/weight |
|---|---|---|---|
| `Body` | 16 dp | 3/2 → 24 dp | `sans-latin`, regular |
| `Heading` | 24 dp | 4/3 → 32 dp | `sans-latin`, semibold |
| `Caption` | 12 dp | 4/3 → 16 dp | `sans-latin`, regular |

Faces resolve per script through the fallback stack (§4.1); the role table picks the
*semantic* face slot, and itemisation substitutes the script-appropriate face.

> **Dated note (2026-12-19, Phase 09 9E-impl).** The provisional rationals above
> (3/2, 4/3) **violate** the §8.2 invariant `line_height ≥ ascent + descent` for the
> bundled Noto faces at 1.703 em worst case (`ascent + descent` in em). 9E-impl
> therefore ships **7/4 for every role** — Body 16 dp → 28 dp, Heading 24 dp → 42 dp,
> Caption 12 dp → 21 dp — one rational covering all bundled faces at every font scale,
> with the §8.2 check running inside `TypographyTable::built` and asserted by the
> T-TXT-* / T-A11Y-SCALE tests. The table above stays as the design's provisional
> record; the shipped values live in `runtime/nexa-ui/src/text/typography.rs`
> (impl report decision D-1).

### 13.3 Default token set *[Proposed — placeholder palette]*

| Token | Light | Dark | Use |
|---|---|---|---|
| `surface` | `#FFFFFF` | `#121212` | Page/container background |
| `on_surface` | `#1A1A1A` | `#E6E6E6` | Body text, glyphs |
| `primary` | `#1B5E9B` | `#7FB3E0` | Button fill |
| `on_primary` | `#FFFFFF` | `#0B1B2A` | Button label |
| `outline` | `#6E6E6E` | `#9A9A9A` | Borders, input outline |
| `focus_ring` | `#0B57D0` | `#A8C7FA` | Focus indicator |
| `disabled_surface` | `#E8E8E8` | `#2A2A2A` | Disabled fills |
| `disabled_on_surface` | `#8C8C8C` | `#6E6E6E` | Disabled text |
| `error` | `#B3261E` | `#F2B8B5` | Error accents |

These values are **placeholders** so that something can be drawn and contrast-checked. They
are not a design deliverable and carry no brand claim; replacing them changes only the theme
identity, never geometry.

> **Dated note (2026-12-19, Phase 09 9E-impl).** Two palette data points are adjusted in
> the shipped table (`runtime/nexa-ui/src/graphics`): `disabled_on_surface` is
> **`#808080`** (light) and **`#757575`** (dark) instead of `#8C8C8C`/`#6E6E6E`, because
> those pairs measured 2.74:1/2.81:1 against the §8 default floor of ≥3:1 — GFX-R-05 is a
> MUST and this table is explicitly a placeholder (impl report decision D-10, §5.2).
> The high-contrast themes are authored to §8's AAA targets and asserted by
> T-GFX-CONTRAST; every other value above ships as written.

High contrast uses the same token names with values that meet the targets in
`ACCESSIBILITY.md` §8.

### 13.4 Theme selection *[Proposed]*

- Selection is a **host/runtime input** (`ThemeId`), not a program decision. The platform
  dark-mode signal, an accessibility high-contrast signal, and the font scale (§`ACCESSIBILITY.md`
  §7) are host inputs, read by 9G and passed in.
- Built-in themes in MVP 4: `nexa-light`, `nexa-dark`, `nexa-high-contrast-light`,
  `nexa-high-contrast-dark`.
- Custom brand themes need a token-table format and a loading surface; neither exists
  (OQ-GFX-02). The engine is ready for one (a table is just data), but no format is invented
  here.
- Changing a theme changes `ThemeId` and paint values only: **no relayout**, no geometry
  change (GFX-R-01). Changing the *font scale* does change the metrics identity and
  therefore relays out (`ACCESSIBILITY.md` §7) — the two are deliberately different.

---

## 14. Determinism and parity summary

| Aspect | Claim | Status |
|---|---|---|
| Text measurement (width/height/baseline/lines) | Identical for identical `metrics_id` and request | Required (TXT-R-04/05); cross-host verification pending 9E-impl on Android; iOS Tier 3 |
| Shaped glyph runs (ids, positions, order) | Identical for identical inputs | Required by this design; verification pending |
| Line breaks | Identical | Required; `wrap_strategy` is part of the identity |
| Glyph rasterisation (pixels) | **Not claimed** | GFX-R-07, ADR-0008 decision 3 |
| Colour values across hosts | Identical **token→value** mapping | Required (GFX-R-04) |
| Colour appearance | **Not claimed** (display, gamma, wide gamut) | §12.1 |
| Native leaf interior text | **Not claimed** | §9.3 |
| Performance / size | **No figure** | Estimates only, §4.1 and §11 |

---

## 15. Failure policy

| Situation | Behaviour |
|---|---|
| Codepoint no bundled face covers | Labelled unsupported-text placeholder + diagnostic (TXT-R-08). No system font, no silent tofu. |
| Font face fails to load | Startup error naming the face digest. |
| Provider `metrics_id` ≠ request `metrics_id` | Typed error from 9C's interface (unchanged behaviour). |
| Shaped metrics ≠ layout metrics (TXT-INV-5 violated) | Invariant failure: abort the frame, report the request. |
| Text port cannot draw a face/glyph type | Capability error at frame start; no substitute rendering. |
| Token has no value in the active theme | Distinct "unresolved paint" diagnostic; the node is not silently painted with a default. |
| Image asset unresolvable | Token placeholder + diagnostic (GFX-R-08). |
| Metrics table violates the line-height invariant (§8.2) | Startup error. |
| Renderer lacks a required primitive | Frame-start error (RND-R-10). |

Diagnostic **codes are not allocated here**, following the OQ-LAY-12 precedent: the preview
lint series is `P####` (`PREVIEW_ARCHITECTURE.md` §3) and UI warnings use the `W1xxx` family
(`W1001`, `W1002`), so new text/graphics/a11y lints belong there. Allocation is deferred to
the implementation session that owns the diagnostic table; no `E####` is invented.

---

## 16. Verification obligations for 9E-impl

| ID | Obligation | Proves |
|---|---|---|
| T-TXT-DET | The same request produces identical metrics and identical `ShapedText` bytes across runs, builds (debug/release), and processes. | TXT-R-04, TXT-INV-2 |
| T-TXT-ID | Changing any identity input (font bytes, size, feature, wrap strategy, font scale) changes `metrics_id`; changing nothing leaves it stable. | TXT-R-05 |
| T-TXT-EQ | `shape(request).metrics == measure_text(request)` for a corpus including Latin, Arabic (RTL), Hebrew, Devanagari, Thai, empty, `\n`, tab, long unbreakable, and mixed-direction strings. | TXT-INV-5 |
| T-TXT-BIDI | Mixed LTR/RTL paragraphs: run order, levels, and cluster mapping match hand-derived expectations. | §5 |
| T-TXT-WRAP | Greedy UAX #14 breaking against hand-derived expectations, including mandatory breaks and over-wide single words. | §7 |
| T-TXT-INT | No floating point in the metrics path (review + a build-time lint/review gate). | TXT-R-07 |
| T-TXT-UNSUP | A codepoint outside the stack yields a placeholder and a diagnostic, never a system font or a bare `.notdef`. | TXT-R-08 |
| T-TXT-GRID | Golden `ShapedText` for a fixed corpus under a frozen `metrics_id` (the 9E analogue of 9C's V-LAY vectors). | TXT-R-04 |
| T-GFX-TOK | Every token used by the scene/display list resolves in every built-in theme; unresolved tokens are diagnostics. | GFX-R-02/R-04 |
| T-GFX-CONTRAST | Default light/dark/high-contrast themes meet the contrast targets for text-on-surface pairs, checked on token values. | GFX-R-05 |
| T-GFX-INSET | No draw command extends outside its node's frame (decoration is inset). | GFX-R-01 |
| T-PAR-TXT | Cross-host byte equality of metrics and `ShapedText` for the same fixture set, when an Android runner exists. | §14 |

Committed binaries, fonts, or corpora are **not** part of this design; 9E-impl owns them,
and font assets must follow the repository's storage conventions (no large binaries in Git
without the project's external-storage convention).

---

## 17. Open questions

| ID | Exact question | Why it is open (evidence) | Blocks | Recommendation (not a decision) | Owner |
|---|---|---|---|---|---|
| **OQ-TXT-01** | Does 9C accept an additive **measurement log** output (`NodeId` → `TextRequest`/`TextResult`) so the renderer can reproduce measured line breaks, or must provenance live in a **Layout IR v2** field? | `LayoutIr` has no request or `max_width`; re-wrapping at the frame width can legitimately change the line count; OQ-LAY-15 makes 9C the schema owner and 9D a lossless consumer, so 9D/9E may not add a field. | Text-bearing rendering (all of it); 9D-impl full. | **RESOLVED 2026-12-19 (9E-followup): additive 9C output value.** `MeasuredText`/`TextMeasureLog` + `*_with_text_log` entry points shipped behind unchanged entry points; `model_version` still 1, goldens unchanged, IR byte-identical. The v2 field fallback is recorded as not adopted. See §8.4. | 9C |
| **OQ-TXT-02** | ~~Is HarfBuzz delivered as vendored C++ plus a small `unsafe` FFI wrapper, or replaced by a pure-Rust equivalent (for example a HarfBuzz port), and which size budget absorbs it?~~ | No crates.io in the build (ADR-0016, vendored/std-only); the workspace dependency table is path-only; `unsafe_code = "forbid"` is a workspace lint; the mobile `.so` budget **excludes** HarfBuzz (`PERFORMANCE_TARGETS.md` §4); the Android NDK is unavailable in this sandbox (ADR-0014/OQ-3). A pure-Rust substitute was thought to amend ADR-0023, which names HarfBuzz; ADR-0028 records why the port satisfies it instead (same algorithm). | 9E-impl start; the `.so` size claim. | **RESOLVED 2026-12-19 (9E-followup): vendored pure-Rust HarfBuzz port (`rustybuzz` 0.20.1), no `unsafe` exception.** 12 pinned crates (4.5 MiB, digests in `vendor/text-shaper/README.md`), no C toolchain, builds offline and for `wasm32-unknown-unknown`; measured +548 KiB `.text` (size-optimized) / +703 KiB (default release); feature sub-setting is not available (does not compile) and is recorded as a maintenance cost; the `.so` budget exclusion for the shaper stands, with the measured number now recorded next to it. Cross-host and arm64 numbers are 9E-impl verification (ADR-0028). | 9E-impl + budget owner |
| **OQ-TXT-03** | Are emoji (colour fonts) and CJK in the MVP 4 bundled stack? | No colour-font pipeline and no source-level script/language selection exist; CJK faces are large; NFR-I18N-01 names CJK as expected coverage but no size budget covers it. | Script coverage claim; font payload size. | Latin/Greek/Cyrillic + Arabic/Persian/Urdu + Hebrew + Devanagari + Thai in MVP 4; emoji and CJK deferred with the labelled unsupported-text path. | 9E-impl + product |
| **OQ-TXT-04** | Should runtime strings be NFC-normalised before shaping? | The lexer normalises identifiers, not string values; NFR-PRT-03 requires valid UTF-8 but says nothing about canonical equivalence; normalising changes the bytes a user stored. | Measurement of canonically equivalent inputs. | Do not normalise in MVP 4 (this document's default); revisit with the localisation work in OQ-TXT-05. | 9E |
| **OQ-TXT-05** | Is shaping language fixed (`und`/script-derived) for every request, or may a later localisation layer select a language variant? | `TextRequest` carries no language and LAY-R-01/NFR-LAY-02 forbid reading locale; language-sensitive shaping (for example Han unification) needs an explicit, identity-carrying input. | Localisation beyond direction. | Fixed configuration in MVP 4, recorded in `metrics_id`; a later language input must be an explicit request field and a metrics-identity change. | 9E + i18n |
| **OQ-GFX-01** | Is a source-level style vocabulary ever added, and if so with what syntax, scope, and sema/HIR work? | `UI_LANGUAGE.md` §1.3 excludes styling; §4.7 has no style property; sema is frozen. A language-level design needs §4.7 signatures, sema validation, Compact/Pro pairs (`STATE_MODEL.md` §17), and probably HIR property lowering. | App branding; all source-level styling. | Defer; if required, start with a single additive token-reference property on primitives (for example a `style: Option<ui::StyleToken>`), designed as a §4.7 increment with equivalence pairs, and get explicit approval for the sema change before implementation. | UI language owner |
| **OQ-GFX-02** | How does an app supply a custom brand theme (format, loading surface, validation)? | No theme file format, no `nexa.toml` section, and no library theming API exists; `[[assets]]` is a planned build-graph rule with no defined format (`BUILD_ARCHITECTURE.md`). | Branded apps. | A validated token table (JSON or TOML) loaded by the host (9G), with unknown tokens rejected; defer the format. | 9G + 9E |
| **OQ-GFX-03** | What is the image asset pipeline: supported formats, density buckets, decode cache, and how `Image.source` resolves? | §4.7 says "asset reference; placeholder in MVP 4"; no asset format or packaging rule exists; OQ-LAY-08 leaves image sizing open. | `Image` beyond a placeholder. | Placeholder-only in MVP 4; pipeline with 9G; keep the display-list `DrawImagePlaceholder` and add a bitmap primitive when the pipeline lands. | 9G + 9E |
| **OQ-GFX-04** | Are gradients, paths, elevation, wide-gamut colour, and transforms ever display-list primitives? | `UI_ARCHITECTURE.md` §4 plans several; no source vocabulary selects any of them, and no product requirement exists yet. | Custom visuals. | Reserved, additive `list_version` changes; none in MVP 4. | 9D + 9E |

Questions this document leaves with their owners and does **not** touch: OQ-LAY-03 (Spacer
`None`), OQ-LAY-04 (flex vocabulary), OQ-LAY-06 (scroll), OQ-LAY-08 (intrinsic sizes and the
48 dp touch target), OQ-LAY-10–14, OQ-UI-20/21, 9B.1g, and the Core debts. OQ-LAY-07 is
resolved **only** for the parts this document owns (§7, §13.2); any maximum-lines,
truncation, or justification addition stays open with OQ-LAY-04/OQ-LAY-07. OQ-RND-04 (native
leaf set), OQ-RND-05 (TextField value — resolved 2026-12-26 by ADR-0051), OQ-RND-07 (scroll offset), and OQ-RND-10 (image
assets) remain open and are cross-referenced by OQ-GFX-03.

---

## 18. Relation to other documents

- `LAYOUT_ENGINE.md` §8 — the trait implemented here. **OQ-LAY-02 is resolved** by
  ADR-0025 (the host draws what was measured); OQ-LAY-07's typography parts are resolved by
  §7/§13.2; the schema is untouched and OQ-TXT-01 is the only proposed 9C interface
  addition.
- `RENDERING_ARCHITECTURE.md` §§7.2, 7.3, 10 — the ports this document fills. `DrawText`
  now carries a `ShapedText` reference (§9), and `build_scene` gains a `text_bindings`
  input (§8.4). Additive status notes were added there.
- `ADR-0023` — unchanged: the shaper is HarfBuzz and text geometry is part of layout parity.
- `ADR-0024` — unchanged: the display list and hybrid presentation model stand; paint values
  are now defined (tokens) and text drawing is now specified.
- `ADR-0008` — unchanged: hybrid strategy; platform text stacks remain permitted only inside
  native leaves and for preview, not in the parity path.
- `UI_LANGUAGE.md` §§1.3, 4.7 — **no language change**. The absence of a style vocabulary is
  now a recorded decision (ADR-0026), not a gap.
- `NON_FUNCTIONAL_REQUIREMENTS.md` — NFR-LAY-01/02 unchanged (the pending 9E note is updated
  to point at the resolution); NFR-I18N-01 scoped for the parity path; NFR-A11Y-01 wording
  revised in `ACCESSIBILITY.md`/ADR-0027.
- `PERFORMANCE_TARGETS.md` §4 — budgets cited as Estimate only. The shaper/font cost is
  **not** folded into the `.so` budget by this document; the shaper's own measured cost
  (+548 KiB `.text` size-optimized, +703 KiB default release) is now recorded next to the row
  as Measured-and-excluded (OQ-TXT-02 → ADR-0028).

---

## 19. Handoff

| Item | Status after this design | Gated on |
|---|---|---|
| Text pipeline design (fonts, bidi, shaping, wrapping, metrics, shaped output) | **Complete** | — |
| OQ-LAY-02 (host draws what was measured) | **Resolved** (ADR-0025) | — |
| OQ-RND-01 (paint/style vocabulary) | **Resolved** (ADR-0026: runtime-level) | — |
| `TextMetrics` production provider design | **Complete** | — (OQ-TXT-01 delivered, OQ-TXT-02 resolved) |
| Shaper delivery (`vendor/text-shaper`, ADR-0028) | **Vendored and buildable**; not yet a workspace dependency | 9E-impl wiring |
| Glyph-run output for the 9D text port | **Complete** (§9) | — |
| 9E-impl (font stack, provider, theme table) | **Unblocked** (shaper delivery + provenance resolved) | Bundle/font-stack decisions (OQ-TXT-03, OQ-TXT-04, OQ-TXT-05); arm64 size + cross-host verification |
| 9D-impl full (text-bearing rendering) | **Blocked** | 9E-impl |
| 9D-impl structural slice | Unaffected: still unblocked | — |

No implementation is part of this design. See `reports/PHASE_09_9E_DESIGN_REPORT.md` for the
baseline, decisions, risks, and the recommended next session.
