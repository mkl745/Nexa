# Layout Engine (Phase 09 9C — Design and Implementation Contract)

- **Status:** Design accepted; the 9C measure/arrange engine and producer-owned
  Layout IR are implemented. V-LAY-A through V-LAY-D and the listed local
  invariant/edge tests pass; see `reports/PHASE_09_9C_IMPL_REPORT.md` for the
  verified baseline, exact commands, remaining open questions, and platform
  limits. The approved V-LAY-C rule is recorded in §7.3.1 and INV-3. Production
  text-geometry parity remains pending 9E.
- **Date:** 2026-12-19
- **Owner:** Phase 09 9C (`UI_LANGUAGE.md` §1.2). 9C owns and versions the
  Layout IR schema; 9D and Phase 10 consume it losslessly. 9D may change the
  schema only for a documented reason. See §1.3.
- **Decision record:** `docs/decisions/ADR-0023-layout-model-and-cross-host-parity.md`
  (Accepted). Parity requirements: `docs/specification/NON_FUNCTIONAL_REQUIREMENTS.md`
  NFR-LAY-01 and NFR-LAY-02.
- **Report:** `reports/PHASE_09_9C_IMPL_REPORT.md`.

## Markers used in this document

| Marker | Meaning |
|---|---|
| **[Decided]** | Backed by an existing normative document. Cited inline. Not a new choice. |
| **[Proposed]** | This design's choice. Must be accepted (ADR-0023 covers the model choices). |
| **[OPEN OQ-LAY-nn]** | Cannot be decided from existing evidence. Listed in §12 with options. Not decided here. |

Normative keywords MUST, MUST NOT, and SHOULD carry their usual meaning.

---

## 1. Scope

### 1.1 In scope

The pure layout function that maps a committed UI tree, a root viewport, and
text and image measurements to a deterministic geometry result. This covers the
data model, the constraint model, the algorithm for each primitive in
`UI_LANGUAGE.md` §4.7, the invariants, the rounding rules, the text-measurement
interface, and the test and benchmark requirements.

### 1.2 Out of scope

- Reactive scheduling, dirty sets and render pruning (STATE_MODEL §5, §11).
  Layout reads the committed tree and never writes state. See §3.4.
- Accessibility semantics and the RTL policy beyond geometry (9E,
  `UI_LANGUAGE.md` §1.2). Layout honours logical direction (§6) because
  NFR-I18N-02 requires it. Policy details stay with 9E.
- Navigation and animation (9F).
- Rendering, the render tree and the Vector Scene Graph (9D).
- Host widgets, host text rendering and pixel snapping (9D and the host shells).
- Adding source-language properties. Layout works within the §4.7 property set.
  New sizing vocabulary is OPEN (OQ-LAY-04). No new builtin is added. Sema,
  parser and HIR lowering are frozen.

### 1.3 Boundary with 9D

**OQ-LAY-15 RESOLVED (approved 2026-12-19).** 9C owns the canonical Layout IR
schema and its in-memory semantics (§4.3). 9D and Phase 10 consume that schema;
serialization must preserve every field losslessly. A 9D implementation may not
silently redefine or remove a field. Any schema change requires a documented
reason and a versioning decision. This ownership split does not choose 9D's
rendering architecture, which remains open until Phase 09 9D.

---

## 2. Requirements

### 2.1 Normative requirements

- **LAY-R-01 (Purity).** Layout MUST be a pure function of its inputs (§3):
  the committed tree, the root viewport, the text-measure results, and the
  metrics-table identifier. It MUST NOT read clocks, environment, random state,
  locale, device configuration, or host layout state. *[Decided: NFR-LAY-02;
  Proposed here.]*
- **LAY-R-02 (Determinism).** The same inputs MUST produce bit-identical output
  across runs, processes, and builds of the same engine version. *[Decided: the
  `UI_ARCHITECTURE.md` §4 wording "identical geometry inputs"; NFR-LAY-02.]*
- **LAY-R-03 (Platform agnostic).** Layout MUST NOT call a platform layout or
  text-layout API to compute geometry on any host, including Android and iOS.
  *[Decided for Android: ADR-0008 decision 1 ("one pure-CPU … layout tree").
  Extended to iOS by NFR-LAY-01, Proposed here.]*
- **LAY-R-04 (Cross-host parity).** For identical inputs, the output MUST be
  bit-identical on Android and iOS hosts. *[Proposed: NFR-LAY-01. Verification of
  iOS is Tier 3 (`COMPATIBILITY_STRATEGY.md` §3), so it is specified here and
  not yet verifiable.]*
- **LAY-R-05 (Logical direction).** Flow MUST be expressed in logical
  start/end terms and mirrored by direction (§6.4). *[Decided: NFR-I18N-02;
  `UI_ARCHITECTURE.md` §4 "never hardcoded left/right for flow layout".]*
- **LAY-R-06 (Density independence).** Layout MUST run in density-independent
  units (dp). Viewport density MUST NOT change any layout result. Conversion to
  physical pixels is a host or 9D concern. *[Decided: `UI_LANGUAGE.md` §4.7
  "Numeric sizes are F32 in logical pixels (dp)"; the `density` field exists
  only in the preview viewport, `PREVIEW_ARCHITECTURE.md` §3.]*
- **LAY-R-07 (No writes).** Layout MUST NOT write state, schedule a render, or
  mutate the committed tree. *[Proposed; follows from STATE_MODEL §5 (layout
  reads the committed tree) and §11 (updates are explicit slot writes).]*

### 2.2 Non-requirements (explicitly not promised)

- Bit-identical **pixel** output across platforms. *[Decided: `PRODUCT_VISION.md`
  §4 and ADR-0008 decision 3 reject universal pixel parity.]* This design
  promises identical **geometry**, not identical pixels.
- Minimal relayout work across all layout systems. *[Decided: STATE_MODEL §11,
  "not a promise of minimal work across all platform/layout systems".]*

---

## 3. Inputs

### 3.1 Root viewport

The host supplies:

| Field | Type | Meaning |
|---|---|---|
| `width` | `LU` (§5) | Exact root width in dp. Derived from the host window or preview viewport. |
| `height` | `LU` | Exact root height in dp. |
| `dir` | `ltr` \| `rtl` | Inline direction of the root. *[Decided: the preview viewport has `dir`, `PREVIEW_ARCHITECTURE.md` §3.]* |
| `metrics` | `MetricsId` | Identifier of the text-metrics table used for every text measurement. Recorded in the output (§4.3). OQ-LAY-01 is resolved: 9C uses the Latin stub and 9E targets embedded HarfBuzz. |

The root is laid out with the tight constraint `min = max = viewport` (§7.1).
**[OPEN OQ-LAY-10]** How a host supplies a viewport that changes size or
orientation. Layout is a pure function of the viewport, so a change simply
re-runs the function. Whether any source-level responsive rule exists is not
defined (no breakpoint or responsive vocabulary exists in the spec).

### 3.2 Committed tree

Layout runs on the **committed** tree after a schedule commit (STATE_MODEL §5,
"render/commit" then "next frame"). Each node carries:

- its element kind (one of the §4.7 elements, or `Fragment`);
- its props in declaration order (§4.7), with `Option` absent as `None`;
- its children, in committed order;
- its committed identity (`NodeId`), which keys reconciliation and is passed
  through to the output (§4.3). Identity never changes geometry. *[Decided:
  `UI_LANGUAGE.md` §4.6 keys govern reconciliation only.]*

Component boundaries are **[Proposed]** not layout boxes: a component
contributes the nodes of its view, and its root element is the component's root
(`UI_LANGUAGE.md` §2.9). Confirmation of the root-level multi-node case is part
of OQ-LAY-13.

### 3.3 Measurements

Text and images have no intrinsic size without a measurement. Layout consumes
measurements through the interfaces in §8. Layout MUST NOT measure text by any
method other than the metrics table named in §3.1.

### 3.4 Timing

**[Proposed]** Layout runs once per committed tree, after schedule execute and
before the frame is presented. It never runs inside render (E1016 already
forbids spawning there, `UI_LANGUAGE.md` §7.4 negative case X-28; render-time layout would have
the same ordering hazard). Full relayout per commit is the MVP strategy (§10).

---

## 4. Output data model

### 4.1 Coordinates

All output coordinates are **absolute**, relative to the root origin `(0, 0)`
at the top-left of the physical viewport, after direction mirroring (§6.4).
Renderers do not need to accumulate offsets. *[Proposed.]*

### 4.2 Node result

Each emitted box has:

| Field | Type | Meaning |
|---|---|---|
| `node` | `NodeId` | Committed identity of the element. |
| `kind` | element kind | One of `Column`, `Row`, `Stack`, `Scroll`, `Spacer`, `Text`, `Button`, `TextField`, `Image`. `Fragment` never appears (§5.8). |
| `frame` | `Rect { x, y, w, h }` in `LU` | Border box, absolute. `w`, `h` ≥ 0. |
| `clip` | optional `Rect` | Present for `Scroll`: its viewport in absolute coordinates. Children outside it are clipped. |
| `overflow` | `bool` | True when the content along an axis exceeds the box's constraint maximum (§7.5). |
| `children` | ordered list | Committed child order, `Fragment` flattened (§5.8). |

### 4.3 Result envelope

| Field | Meaning |
|---|---|
| `model_version` | Version of this layout data model. Proposed: starts at `1`. |
| `viewport` | The root viewport used (§3.1). |
| `metrics` | The metrics-table identifier used. Required so any parity claim names its inputs. |
| `root` | The root box (§4.2). |

The canonical 9C schema stores every `LU` field as an exact signed integer
(1/64 dp); the `dp` form (`LU / 64`) is exact because the scale is a power of
two (§5.1). `viewport.density` is not a layout input and MUST NOT change these
values. The JSON preview shape in `PREVIEW_ARCHITECTURE.md` §3 is a 9D consumer;
its adapter must identify units and preserve the integer LU value losslessly
(either directly or through the exact decimal dp representation). The schema
owner/consumer split is resolved under OQ-LAY-15; a downstream schema change
requires a documented reason and versioning decision.

---

## 5. Units, scale and arithmetic

### 5.1 Layout unit

**[Proposed]** The layout unit `LU` is **1/64 dp**, stored as a signed 32-bit
integer.

Rationale:
- The scale is a power of two, so converting an `F32` dp value is an exact
  multiplication. Rounding then happens only at the 1/64 boundary (§5.2).
- It represents every dyadic fraction down to 1/64 exactly (0.5, 0.25, 0.125 …),
  which covers the common values in the fixtures (`gap: 4.0`, `padding: 12.0`).
- The range is ±33,554,431 dp, far beyond any screen.
- Integer geometry removes FMA contraction and transcendental-function
  differences between Android and iOS toolchains, which would otherwise be a
  parity risk.

The scale 1/64 is **[Proposed]**. It is a design parameter recorded in
ADR-0023, and a change to it is a model-version change.

### 5.2 Conversion from `F32`

For a finite `F32` value `v`:

1. Let `s = v * 64` (exact in binary32 unless it overflows; overflow is an error).
2. Round `s` to an integer with **round-half-to-even**.
3. The result must lie in the `i32` range; otherwise it is an error.

`NaN` and `±Inf` are errors. Negative `gap`, `padding`, or `size` values are
errors. **[OPEN OQ-LAY-11]** whether an error aborts the frame, is recorded as a
diagnostic, or is clamped. The recommended default is in §12.

### 5.3 Integer arithmetic

- Sums and products are computed in `i64`. Storing a result into a box
  coordinate that does not fit in `i32` is an **error**. Results MUST NOT wrap
  or silently saturate. *[Proposed.]*
- Division uses **floor** division. In every place the algorithm divides, the
  dividend is non-negative (§7.4), so floor and truncation agree. The rule is
  stated to make that agreement a checked requirement.
- The layout core uses no floating-point arithmetic after conversion (§5.2).
  *[Proposed; NFR-LAY-02.]*

### 5.4 Remainders

When a centred offset is odd (`free` is odd, in `LU`), the offset is `floor(free / 2)`
and the extra `LU` falls at the **end** side. *[Proposed.]*

---

## 6. Direction

### 6.1 Inline and block axes

For `dir = ltr`, the inline axis is horizontal, left to right. For `dir = rtl`,
it is horizontal, right to left. The block axis is vertical in both. *[Decided:
logical properties, NFR-I18N-02.]*

### 6.2 Main and cross axes

- `Column`: main axis = block (vertical); cross axis = inline (horizontal).
- `Row`: main axis = inline (horizontal); cross axis = block (vertical).
- `Stack`: no main axis (overlay). Children share one origin (§7.3).
- `Scroll`: one scroll axis from `axis` (§7.6).

### 6.3 Mirroring rule

Mirroring applies only to the inline axis. The block axis is never mirrored.
Arrangement is first computed in logical coordinates, where `start` is the
inline start offset. The physical `x` of a child whose logical start is `s`,
width `w`, inside a parent content box at `cx` with width `cw`, is:

- `ltr`: `x = cx + s`
- `rtl`: `x = cx + cw - s - w`

### 6.4 Mirror invariant

For every tree, `layout(rtl)` equals `layout(ltr)` with each inline-axis
frame mirrored by `x' = W - x - w` relative to the root width `W`, and every
other value unchanged. This is a testable invariant (§13.2, INV-7).

---

## 7. Layout algorithm

### 7.1 Constraints

A constraint is `{ min_w, max_w, min_h, max_h }`, with each `max` optionally
unbounded.

- Invariant: `min ≤ max` on each axis when `max` is bounded. A parent MUST
  never generate a violating constraint; if it does, that is a layout error.
- The root uses `min = max = viewport`.
- A child constraint's `min` is `0` on each axis **[Proposed]**.

### 7.2 Two passes: measure and arrange

`measure(node, constraint) → size` returns a size within the constraint.
`arrange(node, origin, size)` writes the frames of the node and its descendants.
Both are pure. Measurement MAY be memoized by
`(NodeId, constraint, dir, metrics)`, provided memoized and fresh results are
identical (INV-11).

The size returned by `measure` for any box is:

`size = clamp(content_size + padding_total, min, max)`

On each axis, where `padding_total` is `2 × padding` for that axis and
`content_size` is defined per primitive (§7.3–§7.7).

### 7.3 Column and Row (flow)

Let `p` be the padding (uniform in the source language). Let `g` be the `gap`
(absent means `0`, as resolved under OQ-LAY-09). Let `children` be the flattened
child list (§5.8).

**Measure:**

1. Measure ordinary children in source order with the **same** cross-axis
   constraint (`min = 0`, `max` = the parent's content cross maximum) and the
   same main-axis constraint (`min = 0`, `max` = the parent's content main
   maximum, unbounded when the parent is unbounded). Each is measured against
   the full content box, not the space remaining after siblings, so siblings
   never affect another ordinary child's constraint.
2. A flow child `Spacer(size: Some(s))` has an explicit fixed main-axis extent.
   Its **actual child constraint** is tight on that axis (`min = max = s`),
   even when `s` exceeds the parent's bounded main-axis maximum. Its cross-axis
   constraint is the same as other children, or tight to the content cross
   size when `align = Stretch`. The Spacer keeps its requested extent; it is
   not clamped or shrunk to the parent's main-axis maximum. All children are
   still measured independently of remaining sibling space.
3. Children with `align = Stretch` are measured in a second pass (§7.3.2).
4. `content_main = sum(child_main) + g × (n − 1)` for `n ≥ 1`, and `0` for
   `n = 0`. `content_cross = max(child_cross)` over non-stretch children, `0`
   if none. The parent computes its size by clamping `content_size + padding`
   against its constraints (§7.2).
5. If fixed child extents make aggregate content exceed a bounded parent
   maximum, the **parent** sets `overflow = true` and clamps its own frame to
   that maximum; fixed children retain their measured frames and may extend
   beyond the parent content box (V-LAY-C). `overflow = false` means aggregate
   content does not exceed the bounded maximum; fixed main-axis children
   therefore remain within the parent's content bounds. This is the approved
   9C-impl resolution for the §7.3.1 / INV-3 case.

#### 7.3.1 Cross alignment

For each child, let `free = content_cross − child_cross` (in `LU`, ≥ 0 after the
clamp below):

| `align` | Cross offset |
|---|---|
| `Start` (or absent, as resolved under OQ-LAY-05) | `0` (inline-start for `Column`; top for `Row`) |
| `Center` | `floor(free / 2)` (§5.4) |
| `End` | `free` |
| `Stretch` | the child is measured again with tight cross constraint `= content_cross` (§7.3.2) |

For a `Column`, cross `Start` is the inline start, so it mirrors with `dir`.
For a `Row`, cross alignment is vertical and does not mirror.

If `child_cross > content_cross` can occur (it cannot for non-stretch children,
because `content_cross` is their maximum), `free` is `0`.

#### 7.3.2 Stretch

**[Proposed]** Stretch children are sized after the container's own cross size
is known from non-stretch children. The container's cross content size is
computed first from the non-stretch children (stretch children contribute
zero). Each stretch child is then measured with a tight cross constraint equal
to that content cross size. This removes the circular dependency between a
stretch child and its container. As resolved under OQ-LAY-05, an unbounded
cross maximum uses the computed content cross extent (zero when there are no
non-stretch children).

**Arrange:** the main-axis cursor starts at the padding start and advances by
each child's main size plus `g`. Children are packed from the start. There is no
main-axis justification property in the §4.7 set (OQ-LAY-04).

### 7.4 Non-negative arithmetic

All sizes and offsets are non-negative in the arrangement domain, so the
floor-division requirement in §5.3 holds. A negative `free` is impossible under
§7.3.1, so a negative value is a violated invariant (INV-4), not a case to
handle silently.

### 7.5 Overflow

If `content_size + padding_total > max` on an axis (bounded `max`):

- the box's size on that axis is `max` (the clamp),
- `overflow = true` on that axis for that box, and
- children are still positioned using the full measured content size. Explicit
  fixed-size flow children such as `Spacer(Some(s))` keep their size and may
  extend beyond the parent's frame; the parent overflow flag reports this
  exceeded bound. Ordinary children use the constraints specified in §7.3.

When `overflow = false`, aggregate content is within the bounded parent maximum,
and fixed-size main-axis children remain inside the parent's content bounds.
Overflow is **visible** unless the box is inside a `Scroll` viewport, where it
is clipped (§7.6). Each overflow emits a lint or diagnostic whose code is
allocated in OQ-LAY-12.

### 7.6 Scroll

`Scroll(axis: Option<Axis>)`. The axis default is OQ-LAY-06.

- The child is measured with an **unbounded** `max` on the scroll axis, and the
  cross constraint is bounded to the scroll box.
- The scroll box's size on the scroll axis is its constraint `max` when that is
  bounded. When unbounded, it is the child's measured size (no scrolling). This
  case is **[OPEN OQ-LAY-06]**.
- The scroll offset is **not** part of the layout function. Its value and owner
  are **[OPEN OQ-LAY-06]**. A scroll offset is an input, not a result of layout.
- Output sets `clip` to the scroll box viewport. The offset is a non-negative
  distance from logical scroll start: for vertical scrolling,
  `child_y = viewport.y − offset`; for horizontal LTR,
  `child_x = viewport.x − offset`; for horizontal RTL,
  `child_x = viewport.x + viewport.w − child.w + offset`. The horizontal RTL
  form preserves the mirror invariant (INV-7).

### 7.7 Stack (overlay)

`Stack(padding)`:

- Each child is measured with constraint `max = content max` on both axes.
  *[Proposed.]*
- `content_w = max(child_w)` and `content_h = max(child_h)`; `0` with no children.
- All children are placed at the content origin (top-start), as resolved under
  OQ-LAY-09.

### 7.8 Fragment

`Fragment` has no box. Its children are inserted into the enclosing child list
in place (§5.8), so a `Fragment` is transparent to layout. *[Decided:
`UI_LANGUAGE.md` §4.7 "transparent to layout"; §2.9 implicit Fragment.]*

### 7.9 Leaves

- `Spacer(size: Option<F32>)`: `size = Some(s)` gives extent `s` along the
  **parent's** main axis and `0` along the cross axis. The parent-axis dependence
  is **[Proposed]**. `None` is **[OPEN OQ-LAY-03]**. A nonzero fixed Spacer
  outside a flow parent has no main axis (for example, in a Stack or at a
  single-node root); 9C returns a typed layout error rather than inventing an
  axis. `Some(0)` remains a zero-size box.
- `Text(text, role)`: intrinsic size from the text measurement (§8) with
  `max_width` equal to the constraint maximum on the inline axis.
  **[OPEN OQ-LAY-07]** font size per `role`, line height, wrapping, truncation.
- `Button(label, …)`: intrinsic size from the label measurement.
  **[OPEN OQ-LAY-08]** whether padding or a minimum size applies.
- `TextField(value, …)`: **[OPEN OQ-LAY-08]** intrinsic size.
- `Image(source, …)`: **[OPEN OQ-LAY-08]** placeholder size (MVP 4 placeholder,
  `UI_LANGUAGE.md` §4.7).

The 48×48 dp touch-target rule is a **lint** (`PREVIEW_ARCHITECTURE.md` §3),
not a layout rule. Whether layout enforces it is **[OPEN OQ-LAY-08]**.

### 7.10 Root

The root box is measured with `min = max = viewport` and arranged at `(0, 0)`.
If the root is not a single element, the root's child list is laid out as a
`Column` with zero gap and zero padding. **[Proposed; OPEN OQ-LAY-13.]**

---

## 8. Text measurement interface

### 8.1 Requirement

Text measurement is part of the layout pass. It therefore falls under LAY-R-03
and LAY-R-04. Platform text stacks (Android `StaticLayout`/`Paint`, iOS
CoreText) MUST NOT be used to produce layout measurements.

### 8.2 Request and result

```text
measure_text(request) -> TextResult

TextRequest {
  utf8:       string          // NFR-PRT-03: valid UTF-8
  role:       Body | Heading | Caption        // ui::TextRole, UI_LANGUAGE §4.7
  max_width:  LU | unbounded  // from the constraint (§7.9)
  dir:        ltr | rtl
  metrics:    MetricsId       // §3.1
}

TextResult {
  width:      LU              // ≤ max_width when bounded
  height:     LU
  baseline:   LU
  line_count: u32
}
```

- Same request, same result (LAY-R-01). A result must not depend on locale,
  time, or host font fallback. Font fallback is part of the metrics table.
- Results MUST be reproducible from the `metrics` identifier alone.
- The wrapping and BiDi rules are **[OPEN OQ-LAY-07]**. Candidates are the
  Unicode line-breaking and bidirectional algorithms, which are the usual
  references, but the choice is not made here.

### 8.3 Source of the metrics table: accepted decision

**OQ-LAY-01 RESOLVED (approved 2026-12-19).** The production target is one
shared embedded HarfBuzz shaper with a bundled metrics/font table in 9E
(Option A). 9C implements the deterministic `TextMetrics` interface with an
ASCII-Latin-only fixed table behind it (Option B) as a stub. The stub is not a
production font and does not claim final bit-identical text geometry; that
portion of NFR-LAY-02 is **pending 9E**, not permanently blocked. The
box-model/structural parity requirement in NFR-LAY-01 applies unconditionally
to 9C. Platform text stacks remain prohibited from producing geometry.

The alternatives considered when resolving the question were:

| Option | Description | Parity | Evidence and cost |
|---|---|---|---|
| **A** | One shared shaper (HarfBuzz, embedded) and a bundled font. Every host measures the same way. | Holds by construction | `NFR-I18N-01` allows "HarfBuzz"; `UI_ARCHITECTURE.md` §4 plans HarfBuzz for precision work. Binary-size cost. Exp 9A still asks "HarfBuzz vs Android text shaping" (`ROADMAP.md` Phase 09). |
| **B** | A bundled metrics table, Latin-only in the MVP. Complex scripts are unsupported until A. | Holds | Cheap. Violates NFR-I18N-01 for complex scripts unless the limit is documented as a known limitation. |
| **C** | Platform text stacks (`StaticLayout` on Android, CoreText on iOS). | **Breaks** for text-bearing trees | Matches `UI_ARCHITECTURE.md` §4 and `ADR-0008` today. Prohibited for the layout pass by LAY-R-03 and NFR-LAY-01. Could only be used for a non-parity mode, labelled as such. |

**Decision:** A is the parity-normative production target for 9E; B is the
approved 9C interim stub, clearly identified by `nexa-latin-stub/v1`. Option C
is incompatible with NFR-LAY-01/NFR-LAY-02 for geometry and is not used.

### 8.4 Simulated measurements

`UI_ARCHITECTURE.md` §4 allows "approximate monospace/font-metric widths clearly
marked as simulated" for headless preview. That is permitted only for a
preview mode that is labelled simulated (`STATE_MODEL.md` §16, "SIMULATED
PREVIEW"). It MUST NOT feed the normative layout result or any parity claim.
ADR-0014 rejects desktop or SVG proxies for Android metrics. *[Decided.]*

### 8.5 Host text rendering

**OQ-LAY-02 RESOLVED (2026-12-19, Phase 09 9E-design).** The host MUST draw the
text the engine measured: the renderer receives engine-shaped glyph runs with
positions and line breaks and MUST NOT re-shape, re-wrap, or re-position them.
The recommendation recorded here ("the host draws what was measured") was
adopted as the stricter of the two options, because the shared shaper can emit
drawable glyph runs (ADR-0025; `docs/ui/GRAPHICS_TYPOGRAPHY.md` §§6–9).

Consequences for this document: no geometry rule changes. Text measurement
remains a pure function of the §8.2 request, and the production provider is the
one embedded HarfBuzz pipeline of §8.3 with a digest-based `MetricsId`.
Non-text geometry is unaffected. One additive interface handoff was proposed —
9C returning a measurement log (`NodeId` → request → result) so the renderer can
reproduce the measured line breaks without a Layout IR schema change. It is now
**delivered** (OQ-TXT-01 RESOLVED, 2026-12-19): `layout_with_text_log`,
`layout_committed_with_text_log`, and `layout_under_constraints_with_text_log`
return `LayoutOutput`/`ConstrainedLayoutOutput` carrying a `TextMeasureLog`
(`MeasuredText { node, text, role, max_width, direction, result }`, preorder,
one entry per `Text`/`Button`). The original entry points are wrappers that
return the identical `LayoutIr`, so `LAYOUT_MODEL_VERSION` is unchanged and no
golden bytes move. Provenance is an output value, not a schema field: §8.2
requests remain the only input, and this schema is untouched.

---

## 9. Primitive property reference

| Element | Property | Type | Semantics | Status |
|---|---|---|---|---|
| `Column` / `Row` | `gap` | `Option<F32>` | Space between children along the main axis. Absent is `0`. | Decided shape; default resolved under OQ-LAY-09 |
| `Column` / `Row` | `padding` | `Option<F32>` | Uniform inset on all four edges. | Decided shape; default resolved under OQ-LAY-09 |
| `Column` / `Row` | `align` | `Option<ui::Align>` | Cross-axis alignment (§7.3.1). | Decided shape; semantics §7.3 |
| `Stack` | `padding` | `Option<F32>` | As for flow. | Decided shape |
| `Scroll` | `axis` | `Option<ui::Axis>` | Scroll axis. | OQ-LAY-06 |
| `Spacer` | `size` | `Option<F32>` | Extent on the parent's main axis. | OQ-LAY-03 |
| `Text` | `text`, `role` | — | §8.2, §7.9. | OQ-LAY-07 |
| `Button` | `label`, `enabled`, `a11y_label` | — | Intrinsic size from `label`. | OQ-LAY-08 |
| `TextField` | `value`, `placeholder` | — | Intrinsic size. | OQ-LAY-08 |
| `Image` | `source`, `a11y_label` | — | Placeholder size. | OQ-LAY-08 |

**Not present in the source language** (and therefore not in this design): width,
height, flex grow or shrink, fill, min and max, weight, justify, grid, absolute
positioning, and per-edge padding. Each would be an additive §4.7 property,
which `UI_LANGUAGE.md` §4.7 allows 9C to add as a recorded spec change. None is
proposed in this design. See OQ-LAY-04.

---

## 10. Performance strategy

- **MVP:** full relayout of the committed tree after each commit that changes
  structure or a layout prop. Simple to make correct.
- **Later (Proposed):** incremental relayout of dirty subtrees. It MUST produce
  output bit-identical to full relayout (INV-11). Shipping it requires the
  benchmark evidence in §14 first.
- **Budget:** the UI frame budget in `PERFORMANCE_TARGETS.md` §4 (≤16.6 ms at
  60 Hz, ≤11.1 ms at 90 Hz, ≤8.3 ms at 120 Hz), which is a **provisional
  estimate**. Layout's share of that budget is measured, not assumed (§14).
- Memoization (§7.2) is an optimization that MUST NOT change results (INV-11).

---

## 11. Invariants

Each invariant is required of every implementation and is a test target (§13).

| ID | Invariant |
|---|---|
| INV-1 | **Purity.** Output depends only on the §3 inputs (LAY-R-01). |
| INV-2 | **Bitwise determinism.** Equal inputs give equal serialized output (LAY-R-02). |
| INV-3 | **Constraint compliance.** Every box size lies within its actual measurement constraint (§7.1, §7.3.1). Ordinary flow children receive the parent's content maximum; a fixed-size `Spacer(Some(s))` receives a tight main-axis constraint `min = max = s`, even when `s` exceeds that parent maximum. The parent clamps its own frame and sets `overflow = true` when aggregate content exceeds its bound. Therefore `overflow = false` on a flow parent guarantees its aggregate content and fixed-size child extents do not exceed that parent bound; `overflow = true` explicitly declares the excess. |
| INV-4 | **Non-negative geometry.** `w ≥ 0` and `h ≥ 0`. A negative offset or extent is a violated invariant. |
| INV-5 | **Containment or declared overflow.** A child lies within its parent's content box, or the parent has `overflow = true` on that axis, or the parent is a `Scroll` with a clip. |
| INV-6 | **Fragment transparency.** Wrapping children in a `Fragment` gives identical geometry to not wrapping them. |
| INV-7 | **Mirror.** `layout(rtl)` equals the mirrored `layout(ltr)` (§6.4). |
| INV-8 | **Order.** Output children follow committed order. Traversal is preorder. |
| INV-9 | **Idempotence.** Laying out an unchanged committed tree yields identical output. |
| INV-10 | **No platform calls.** Geometry never depends on a platform API (LAY-R-03). |
| INV-11 | **Memoization and incremental equivalence.** Memoized or incremental results equal full relayout. |
| INV-12 | **No writes.** Layout performs no state write and schedules no render (LAY-R-07). |

---

## 12. Open questions and accepted resolutions

OQ-LAY-01, OQ-LAY-05, OQ-LAY-09, and OQ-LAY-15 are resolved by the approved
9C-impl decisions dated 2026-12-19, and OQ-LAY-02 is resolved by the Phase 09
9E-design decision dated 2026-12-19 (ADR-0025; see §8.5). All other rows remain
open; their recommendations are not decisions.

| ID | Question | Why it is open (evidence) | Blocks | Recommendation (not a decision) |
|---|---|---|---|---|
| **OQ-LAY-01 RESOLVED** | Embedded HarfBuzz is the production target for 9E; 9C uses the deterministic ASCII-Latin stub behind `TextMetrics`. | Approved 2026-12-19; see §8.3. The stub is not a production font and does not claim final text-geometry parity. | Production bit-identical text geometry is pending 9E (NFR-LAY-02); NFR-LAY-01 box-model parity applies unconditionally in 9C. | Embedded HarfBuzz plus bundled metrics/font table in 9E; `nexa-latin-stub/v1` in 9C. |
| **OQ-LAY-02 RESOLVED** | Must the host draw text with the engine's measured advances and breaks? | Approved 2026-12-19 (9E-design); see §8.5. | No longer open: the host draws the engine's glyph runs (ADR-0025). Text parity remains pending 9E-impl verification. | Yes — host draws what was measured; the renderer may not re-shape or re-wrap. |
| **OQ-LAY-03** | What is `Spacer` with `size: None`? | `size` is `Option<F32>`, with no meaning for `None`. A flexible spacer needs sizing vocabulary (OQ-LAY-04). | Spacer `None` only. | Zero extent until OQ-LAY-04 is decided. |
| **OQ-LAY-04** | Should the source language gain width, height, min, max, fill, or flex properties? | Absent from §4.7. Adding them is a recorded spec change. MVP_DEFINITIONS lists "flex" in Layout IR scope but the source has no flex property. | Any proportional or flexible sizing. | None in the first increment. Add later, one property at a time. |
| **OQ-LAY-05 RESOLVED** | Stretch with an unbounded cross maximum; default `align` when absent. | Approved 2026-12-19; see §7.3.2. | No longer open for 9C. | Absent `align` = `Start`; unbounded cross `Stretch` = content cross (zero when there are no non-stretch children). |
| **OQ-LAY-06** | `Scroll`: default axis when absent; scroll offset owner; nested scroll; size when unbounded; scroll events. | UI_LANGUAGE §7.2 hands "scroll … events" to 9C/9E. The offset is UI state, and where it lives is undecided. | `Scroll` beyond geometry. | Default `Vertical`. Offset is host or state-owned, decided with 9E. |
| **OQ-LAY-07** | Text: font size per `role`, line height, wrapping rule, maximum lines, truncation marker, BiDi visual order. | No font-size vocabulary in the source (the preview JSON has `font_size`, not the source). | Text measurement content. | Defer to the metrics table (OQ-LAY-01). |
| **OQ-LAY-08** | Intrinsic size and minimum size for `Button`, `TextField`, `Image`; whether the 48 dp touch target is enforced. | §4.7 gives shapes only. The touch-target rule is a lint (`PREVIEW_ARCHITECTURE.md` §3). | Those three leaves. | Lint, not enforced layout, until decided. |
| **OQ-LAY-09 RESOLVED** | Absent-prop defaults: `gap`, `padding`; `Stack` child placement. | Approved 2026-12-19. | No longer open for 9C. | `gap = 0`, `padding = 0`, `Stack` children at top-start. |
| **OQ-LAY-10** | Responsive layout: is any source-level rule defined, and how does a host change the viewport? | No breakpoint or responsive vocabulary exists. | Responsive behaviour. | Viewport-driven only. No source rule. |
| **OQ-LAY-11** | Runtime invalid numeric values: `NaN`, `±Inf`, negative `gap`/`padding`/`size`, `i32` overflow, recursion-depth overflow. Abort, diagnose, or clamp? | ADR-0005 aborts on unhandled panic. §5.2 and §5.3 say "error" without choosing an outcome. | Error handling in every primitive. | Abort the frame for `NaN`, `±Inf`, and overflow (consistent with ADR-0005). Diagnose negative values. Depth limit with a diagnostic; value to be chosen. |
| **OQ-LAY-12** | Diagnostic codes for layout errors and the overflow lint. | NFR-MNT-03 requires a stable `E####`. The preview uses a `P####` form (`PREVIEW_ARCHITECTURE.md` §3). No code is allocated here. | Stable error contract. | Allocate in 9C-impl. Do not invent codes here. |
| **OQ-LAY-13** | Does a component instance contribute a box? How is a multi-node root laid out? | §2.9 says a non-single root is wrapped in an implicit `Fragment`, and that Fragment is transparent. A multi-node root has no box of its own. §7.10 is Proposed. | Root-level results. | Transparent components. Multi-node root as a zero-gap `Column`. |
| **OQ-LAY-14** | Is the layout output identity stable enough to diff between frames? | Renderers and 9D may need stable box identity across frames. | 9D diffing. | `NodeId` is the identity. Confirm with 9D. |
| **OQ-LAY-15 RESOLVED** | Boundary with 9D on Layout IR schema ownership. | Approved 2026-12-19; see §1.3. | No longer open: 9C produces/version-controls the schema; 9D and Phase 10 consume it losslessly. | A 9D schema change requires a documented reason and versioning decision. |

---

## 13. Test requirements

### 13.1 Categories

| ID | Category | What it proves |
|---|---|---|
| T-DET | Determinism | INV-2. The same input twice, across process runs, gives identical bytes. |
| T-PAR | Cross-host parity | INV-10 and LAY-R-04. Shared golden vectors give identical bytes on every host. Android and iOS hosts are Tier 2 and Tier 3 respectively, so iOS runs are gated on a runner (§14.3). |
| T-EDGE | Edge cases | §13.3 list. |
| T-PROP | Property tests | INV-3, INV-4, INV-5, INV-6, INV-7, INV-9. Generated trees, bounded depth. |
| T-GOLD | Golden vectors | Hand-derived and generated expected frames in integer `LU`. No floats in expected data. |
| T-FUZZ | Fuzz | Arbitrary bounded trees and props never panic or produce a negative size, except through a defined error path (OQ-LAY-11). |
| T-INC | Incremental equivalence | INV-11, when incremental layout exists. |
| T-LINT | Lints | Overflow and touch-target lints are emitted and correct. |

### 13.2 Required invariant tests

Each invariant in §11 has at least one property test. INV-7 (mirror) and INV-6
(Fragment transparency) are the two most likely to regress.

### 13.3 Required edge cases

- Empty `Column`, `Row`, `Stack`, and `Scroll`: content size `0`, size equals padding.
- `gap` and `padding` absent, zero, and large.
- Padding larger than the constraint maximum: overflow, `overflow = true`.
- `Spacer` with `size: None` (pending OQ-LAY-03), with `Some(0)`, and in a `Stack`.
- `Fragment` nested in `Fragment`, empty `Fragment`, and a `Fragment` at the root.
- `Stretch` in a bounded container and in an unbounded one.
- `Center` with odd `free`: the remainder falls to the end (§5.4).
- A `Scroll` inside a `Scroll`; a `Scroll` with an unbounded constraint.
- Values at the `F32` conversion boundary: `0.0078125` (`s = 0.5`, ties to `0`),
  `0.0234375` (`s = 1.5`, ties to `2`), `0.0390625` (`s = 2.5`, ties to `2`), and
  values that overflow `i32`.
- `NaN`, `±Inf`, and negative props (defined error path, OQ-LAY-11).
- Text: empty string, a single ASCII-Latin character, a string that wraps to
  width `0`; complex-script/BiDi geometry remains pending 9E and OQ-LAY-07.
- Mirror of nested `Row` inside `Column` inside `Row`.
- Root that is not a single element (OQ-LAY-13).

### 13.4 Hand-derived specification vectors

These are derived by hand from §7 and §6, **not** measured. They become
golden tests. All values are in `dp`, with `LU = dp × 64`.

**V-LAY-A (Column, gap and padding, Spacer children).** Measured directly with
an unbounded constraint (a unit-level measure call, not the root). The root is
always tight to the viewport (§7.1), so this vector cannot be a root. Tree:
`Column(gap: 4.0, padding: 12.0) { Spacer(size: 10.0), Spacer(size: 20.0) }`.

- Column content: width `0` (Spacers have zero cross extent), height `10 + 4 + 20 = 34`.
- Size: `w = 0 + 24 = 24` dp, `h = 34 + 24 = 58` dp. In `LU`: `1536 × 3712`.
- Children, relative to the box origin: first `y = 12` dp, second `y = 12 + 10 + 4 = 26` dp;
  both `x = 12` dp.

**V-LAY-B (Row mirror).** Viewport exactly `38 × 20` dp. Tree:
`Row(gap: 8.0) { Spacer(size: 10.0), Spacer(size: 20.0) }`.

- Row content width `10 + 8 + 20 = 38`; cross extent `0`; the root is exact, so its frame is `38 × 20`.
- `ltr`: first child `x = 0`, `w = 10`; second child `x = 18`, `w = 20`.
- `rtl` (INV-7): first child `x = 38 − 0 − 10 = 28`; second child `x = 38 − 18 − 20 = 0`.
- Both children have `y = 0` (`Start` cross alignment).

**V-LAY-C (Overflow).** Viewport `30 × 20` dp. Tree:
`Column(padding: 0.0) { Spacer(size: 25.0) }`.

- Content height `25 > 20`, so the box height is clamped to `20` and `overflow = true` on the block axis.
- The child is still at `y = 0` with `h = 25` and extends beyond the box.

**V-LAY-D (Scroll clip).** Viewport exactly `30 × 20` dp. Tree:
`Scroll(axis: Vertical) { Spacer(size: 25.0) }`. The axis is explicit because the
default is OPEN (OQ-LAY-06).

- The root `Scroll` is exact, so its frame is `30 × 20`, and `clip` is that rectangle.
- The child Spacer has extent `25` along the scroll axis (its parent's main axis) and
  `0` across it. It is positioned at `y = 0 − offset`, and the offset is `0` here.
- The child extends beyond the clip (`25 > 20`). Renderers must clip it.

These vectors constrain implementations. The 9C tests compare the required
raw-LU frames and child positions; V-LAY-C additionally locks canonical JSON
bytes.

---

## 14. Benchmark methodology (baseline, without numbers)

### 14.1 Baseline status

**No performance measurement exists.** The in-house 9C implementation is now
present, but this document records **no** timing, memory, or throughput figure.
Every performance figure appears only after measurement, following
`PERFORMANCE_TARGETS.md` §3.

### 14.2 What is measured

| Metric | Definition |
|---|---|
| Layout pass time | Wall time of one full layout over a committed tree. Reported as median, p95, p99, IQR, min, and max. |
| Layout allocation | Heap allocations and peak bytes for one pass. |
| Frame share | Layout pass time as a fraction of the frame budget (§10). |
| Parity hash | Digest of the serialized output, compared across hosts (NFR-LAY-01). |

Tree sizes are a planned set (small, medium, large, and deep-nested). The actual
node counts are chosen by 9C-impl and recorded with the results. They are
parameters, not results.

### 14.3 Method

- Follow `PERFORMANCE_TARGETS.md` §3: at least 5 discarded warm-up runs, then at
  least 30 measured runs, reporting median, p95, p99, IQR, and min/max.
- Record the hardware profile (`HW-MOB-LOW`, `HW-MOB-MID`, or a host profile),
  the OS and API level, the build profile, the toolchain, and the commit.
- Android numbers come only from Android devices or emulators. Desktop
  Linux numbers are host proxies, not Android evidence (ADR-0014). iOS numbers
  come only from an iOS runner, which does not exist (Tier 3).
- Any published figure must carry the label **Measured** or **Estimate**.
  Budgets from `PERFORMANCE_TARGETS.md` remain **Estimate** until measured.

### 14.4 Parity check

Parity is checked by byte comparison of the serialized output (§4.3) across hosts,
using the golden vectors (§13.4) and the generated trees. A parity mismatch is
a failing test, not a performance matter.

---

## 15. Relation to other documents

- `UI_LANGUAGE.md` §4.7: the primitive shapes this design interprets. Unchanged.
- `UI_LANGUAGE.md` §1.2: 9C produces/version-controls the Layout IR schema; 9D and Phase 10 consume it.
- `UI_LANGUAGE.md` §4.6 (identity and keys), `STATE_MODEL.md` §§5, 11, 16 (commit, re-render, simulated labelling). Unchanged.
- `ADR-0008`: pure-CPU layout (kept). OQ-LAY-01 is resolved to the 9E embedded-HarfBuzz target with a 9C Latin-only stub; ADR-0008 is not otherwise edited.
- `UI_ARCHITECTURE.md` §4 Typography row: the Android `StaticLayout` assumption conflicts with LAY-R-03. Not edited here; platform text stacks remain prohibited for layout geometry.
- `NON_FUNCTIONAL_REQUIREMENTS.md`: NFR-LAY-01 box-model parity applies unconditionally in 9C; the production text-geometry portion of NFR-LAY-02 is pending 9E. A 9D renderer must preserve both parity constraints.
- `ROADMAP.md`: the 9C producer/9D consumer split and the rendering parity constraint are recorded; gate 4 requires a frozen schema before Phase 10.
- `PERFORMANCE_TARGETS.md` §§3, 4: benchmark method and provisional budgets, referenced; no layout performance number is claimed.
- `PREVIEW_ARCHITECTURE.md` §3: the Layout IR JSON shape and lints, referenced; 9D must consume the 9C schema losslessly.

---

## 16. 9C implementation handoff

The approved design decisions, including V-LAY-C precedence for fixed-size
Spacers, are implemented and verified for the supported 9C contract. The
producer/schema gate is complete. **Update 2026-12-19 (9D-design, 9E-design):**
rendering architecture is decided (ADR-0024) and OQ-LAY-02 is resolved (ADR-0025,
§8.5), so the text question no longer blocks rendering. Full text-bearing
rendering is now gated on Phase 09 9E-impl (the HarfBuzz pipeline, the font
stack, and paint tokens) rather than on an open question here; the remaining
layout-side policies are still the ones listed in
`reports/PHASE_09_9C_IMPL_REPORT.md` §6. The schema is unchanged and 9C remains
its producer. No 9D or 9E implementation is part of this handoff.
