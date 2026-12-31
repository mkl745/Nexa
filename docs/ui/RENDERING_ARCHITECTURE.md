# Rendering Architecture (Phase 09 9D — Design Contract)

- **Status:** Design complete; **PROPOSED**. No implementation exists. Acceptance is
  pending a user decision (`docs/decisions/ADR-0024-render-tree-and-hybrid-presentation.md`).
  The 9D-impl structural (non-text) slice is unblocked by this document; text-bearing
  rendering is deferred to Phase 09 9E, because OQ-LAY-02 remains OPEN and the 9C text
  metrics provider is a labelled deterministic stub.
- **Date:** 2026-12-19
- **Owner:** Phase 09 9D (`UI_LANGUAGE.md` §1.2). 9D consumes the 9C Layout IR
  losslessly and does not own its schema (`LAYOUT_ENGINE.md` §1.3, OQ-LAY-15).
- **Decision records:** `ADR-0008` (hybrid rendering, pure-CPU layout — unchanged),
  `ADR-0023` (layout model and cross-host layout parity — unchanged),
  `ADR-0024` (value-based render tree, display list, and hybrid presentation — Proposed).
- **Report:** `reports/PHASE_09_9D_DESIGN_REPORT.md`.
- **Normative inputs:** `LAYOUT_ENGINE.md` (Layout IR v1), `UI_LANGUAGE.md` §§4, 7,
  `STATE_MODEL.md` §§5, 7, 11, `UI_ARCHITECTURE.md` §§1–4, `PREVIEW_ARCHITECTURE.md`
  §§1–4, `NON_FUNCTIONAL_REQUIREMENTS.md` (NFR-A11Y-01, NFR-I18N-01/02, NFR-LAY-01/02),
  `docs/specification/COMPATIBILITY_STRATEGY.md` §3 (tiers).

## Markers used in this document

| Marker | Meaning |
|---|---|
| **[Decided]** | Backed by an existing normative document. Cited inline. Not a new choice. |
| **[Proposed]** | This design's choice. Needs acceptance (ADR-0024 covers the model choices). |
| **[OPEN OQ-RND-nn]** | Cannot be decided from existing evidence. Listed in §13 with the exact question. Not decided here. |

Normative keywords MUST, MUST NOT, and SHOULD carry their usual meaning. `OQ-RND-nn`
identifiers are new to this document; they index the 9D open questions and do not
resolve, rename, or supersede any existing `OQ-UI-nn` or `OQ-LAY-nn` question.

---

## 1. Scope

### 1.1 In scope

The architecture that turns a **committed** UI tree and its **Layout IR** into
presentable output, input dispatch, and accessibility semantics on a host:

1. The separation of the six concerns Workstream 4 requires: UI description, layout
   computation, render tree, platform renderer, event/input handling, and
   accessibility semantics (§3).
2. The custom / native / hybrid rendering decision, with trade-offs and the parity
   consequence of each (§4, ADR-0024).
3. The **render tree** (the *Scene*): what it contains, how it is derived from the
   Layout IR, and how it produces draw commands (§5, §6).
4. The **platform-renderer interface**: what a host must implement, and what 9E must
   supply in text/typography and graphics (§7).
5. The **event/input contract**: how host input becomes a dispatch to an element
   handler, with 9B.4's `event_dispatch` as the consumer (§8).
6. The **accessibility semantics foundation** (§9).
7. The **text-rendering deferral** decision under the still-open OQ-LAY-02 (§10).
8. Determinism, parity scoping, and verification obligations (§11, §12).

### 1.2 Out of scope

- Text shaping, font selection, BiDi and line-breaking implementation; glyph runs;
  theme and colour values; the concrete accessibility model and platform mapping
  (Phase 9E, `UI_LANGUAGE.md` §1.2 — `docs/ui/ACCESSIBILITY.md`).
- Navigation, routes, transitions, animation (9F).
- Android/iOS host shells, JNI, IME plumbing, Activity lifecycle, packaging (9G).
- Headless preview renderers (TUI/SVG/Web) and Studio (Phase 10). They are **consumers**
  of the display list defined here, not part of 9D.
- Scheduling, dirty sets, commit/diff policy, and `handler` replacement timing (9B,
  `STATE_MODEL.md` §§5, 11).
- Any change to the Layout IR schema (`LAYOUT_ENGINE.md` §1.3: 9D consumes losslessly;
  a change requires a documented reason and a versioning decision — none is proposed).
- Any parser, sema, or HIR change. No new source property or builtin is introduced.
  Adding a style or a11y property to the source language is a §4.7 specification change
  owned upstream, and is recorded as OPEN rather than invented (§13).
- **Implementation.** This is a design deliverable; no code accompanies it.

### 1.3 Ownership boundary

| Concern | Owner | 9D's relationship |
|---|---|---|
| Committed `ui::Node` tree, identity, handler replacement | 9B (`STATE_MODEL.md` §5, §7.1) | Read-only input. 9D never renders, commits, or writes state. |
| Layout IR schema, units, algorithm, text-metrics interface | 9C (`LAYOUT_ENGINE.md`) | Read-only input, consumed losslessly (OQ-LAY-15). |
| Render tree, display list, renderer interface, input contract, a11y foundation | **9D (this document)** | Owned here. |
| Text shaping, fonts, theme/colour, a11y model, RTL policy, focus model details | 9E | 9D defines only the *shape* of the interfaces 9E fills. |
| Platform surfaces, input sources, IME, platform a11y nodes | 9G | 9D defines the normal form 9G must produce and consume. |
| TUI/SVG/Web renderers | Phase 10 | Additional `Renderer`/display-list consumers (no new model). |

**No circular ownership.** 9D may not change 9B, 9C, or the frozen compiler stages, and
9E may not change the scene/display-list model without the same documented-reason rule
that binds 9D against the Layout IR.

---

## 2. Requirements

- **RND-R-01 (Separation and one-way flow).** The six Workstream 4 concerns MUST be
  separate components with the dependency direction of §3.2. No component may do
  another's job: layout MUST NOT paint, the renderer MUST NOT compute geometry, the
  scene builder MUST NOT read state or platform APIs.
  *[Decided: Phase 09 Workstream 4; `NEXA_MASTER_PROMPTS.md` "Workstream 4: Rendering
  architecture".]*
- **RND-R-02 (Scene purity and determinism).** The scene and the display list MUST be
  pure functions of their declared inputs and MUST be reproducible bit-for-bit.
  *[Proposed; follows `NFR-COR-03` and `LAYOUT_ENGINE.md` LAY-R-01/02.]*
- **RND-R-03 (Geometry has exactly one source).** Every painted rectangle, clip, and
  hit-test bounds MUST come from the Layout IR. The rendering layers MUST NOT measure
  text, break lines, apply intrinsic sizing, or otherwise compute layout.
  *[Decided: NFR-LAY-01/NFR-LAY-02; `LAYOUT_ENGINE.md` LAY-R-03, INV-10.]*
- **RND-R-04 (Lossless Layout IR consumption).** Every Layout IR field used for
  presentation MUST be preserved exactly (`NodeId`, `frame`, `clip`, `overflow`, kind,
  child order, `model_version`, `viewport`, `metrics`). 9D MUST NOT redefine or drop a
  field. *[Decided: OQ-LAY-15 resolved; `LAYOUT_ENGINE.md` §1.3.]*
- **RND-R-05 (No writes).** Scene build and paint MUST NOT write state, invoke a
  handler, schedule a render, or mutate the committed tree.
  *[Proposed; follows `LAYOUT_ENGINE.md` LAY-R-07 and `UI_LANGUAGE.md` §6.6.]*
- **RND-R-06 (Text is a port, not a renderer feature).** Text drawing MUST be delegated
  to the text port supplied by 9E and MUST carry the layout-measured result it was
  placed with. Whether the host must *use* the engine's advances and breaks is
  OQ-LAY-02 and is not decided here. *[Decided: NFR-I18N-01 permits platform text stacks
  for glyph rendering; `LAYOUT_ENGINE.md` §8.5 leaves the obligation OPEN.]*
- **RND-R-07 (Dispatch only through the runtime).** Input handling MUST resolve a target
  committed element and MUST deliver it through the existing runtime dispatch path
  (`STATE_MODEL.md` §7.1; `UiRuntime::event_dispatch`). No rendering component may call
  a `Handler` directly. *[Decided.]*
- **RND-R-08 (Semantics are structured, not strings).** Accessibility data MUST be
  carried as a typed semantic node attached to a stable element identity, not as
  platform strings embedded in draw commands. Platform mapping is 9E/9G.
  *[Proposed; NFR-A11Y-01 requires role, label, state, focus order.]*
- **RND-R-09 (Honest parity scope).** Structural/geometry parity is required; pixel and
  visual parity are **not** promised; native presentation leaves are outside visual
  parity by construction. Every claim MUST name its scope (§11).
  *[Decided: ADR-0008 decision 3; `PRODUCT_VISION.md` §4; NFR-LAY-01.]*
- **RND-R-10 (Explicit failure).** Unsupported kind, stale/mismatched Layout IR, absent
  paint token, or unsupported renderer capability MUST produce an explicit error or a
  labelled placeholder — never a silently wrong frame. *[Proposed; follows
  NFR-COR-05, `PREVIEW_ARCHITECTURE.md` §4 (partial-build placeholder).]*
- **RND-R-11 (Native leaves cannot determine geometry).** A native platform view may be
  *presented* inside an engine-computed frame. Its intrinsic or measured size MUST NOT
  feed back into layout or into the scene's geometry. *[Decided: NFR-LAY-02 as applied
  to rendering in `NON_FUNCTIONAL_REQUIREMENTS.md` §5 and `ROADMAP.md` gate 4.]*

**Non-requirements (explicitly not promised).**

- Identical pixels, anti-aliasing, font rasterisation, or IME behaviour across hosts
  *[Decided: ADR-0008 decision 3]*.
- A GPU pipeline, damage-region minimality, or a frame-time figure. No number is
  claimed; `PERFORMANCE_TARGETS.md` §4 budgets remain **Estimate** until measured.
- iOS verification. iOS is Tier 3 with no runner (`COMPATIBILITY_STRATEGY.md` §3).
- Consistency between a simulated preview and device rendering
  *[Decided: `PREVIEW_ARCHITECTURE.md` §7 "SIMULATED PREVIEW".]*

---

## 3. Separation of concerns

### 3.1 The seven stages

```text
 ① UI description               committed ui::Node tree  (+ slot/key identity, props, children)
        │                          owner 9A/9B · read-only for 9D
        ▼
 ② Layout computation            layout(committed, viewport, metrics, measurements) -> LayoutIr
        │                          owner 9C · pure, integer LU, no platform calls
        ▼
 ③ Render tree  ("Scene")        build_scene(committed, LayoutIr, tokens, dir) -> Scene
        │                          owner 9D · pure value, LU geometry, semantics + interaction attached
        ▼
 ④ Draw commands ("Display list") emit_display_list(Scene, focus) -> DisplayList
        │                          owner 9D · pure, ordered, device-independent
        ▼
 ⑤ Platform renderer             paint(DisplayList, device) -> pixels / SVG / ANSI cells
        │                          text port + graphics port from 9E · surface from 9G
        ▼
   frame presented

 ⑥ Event / input handling        raw platform input -> NormalizedInput -> target resolve
        │                          -> UiRuntime::event_dispatch(target, kind, payload)    (9B.4)
        └─ may schedule the next frame; never calls layout or paint directly

 ⑦ Accessibility semantics       Scene semantics -> SemanticsTree -> platform a11y nodes
                                   foundation 9D · model 9E · platform mapping 9G
```

Stages ②–⑦ are **per-frame pipeline stages**, not objects that call each other:
a host drives ②→③→④→⑤ in order, and ⑥/⑦ read the outputs of ③/④.

### 3.2 Allowed edges

| From | May read | May NOT |
|---|---|---|
| ③ Scene builder | committed tree, Layout IR, resolved token table, `dir` | read `State<T>`, call handlers, call platform APIs, write anything, allocate platform handles |
| ④ Display list | Scene, current focus identity | change geometry, re-order children, measure text, read state |
| ⑤ Renderer | Display list, device metrics (density, pixel ratio), focus identity, text/graphics ports | compute geometry, break lines, measure text for layout, mutate the display list, re-order commands, call ②③④, call handlers |
| ⑥ Input | hit-test data from ④/③, focus state, committed identity | call handlers directly, mutate the scene, run during a render |
| ⑦ A11y | Scene semantics, focus identity | change geometry, call handlers |

Each edge is one-directional. A renderer that needs geometry the display list does not
carry is an architecture defect, not a reason to add a platform call.

### 3.3 Why the split is at these seams

- Geometry ends at ② because NFR-LAY-01/NFR-LAY-02 make it the only cross-host invariant
  that is structurally guaranteed today (`LAYOUT_ENGINE.md` §11, ADR-0023).
- Structure ends at ③ because paint values, glyphs, and platform nodes all introduce
  host freedom; keeping them out of the scene preserves structural parity and keeps the
  scene golden-testable (RND-R-02).
- Commands end at ④ because Phase 10's TUI/SVG/Web consumers and the Android host
  should not need a per-host model (`PREVIEW_ARCHITECTURE.md` §3,
  `ROADMAP.md` gate 4).
- Dispatch ends at ⑥'s runtime call because the runtime already owns handler identity,
  last-committed semantics, and serialization with render/hooks/tasks
  (`STATE_MODEL.md` §7.1, `UI_LANGUAGE.md` §7.5).

---

## 4. Rendering strategy: hybrid, with a shared structure

### 4.1 Decision

**Hybrid rendering, refined.** The pipeline above is shared and platform-agnostic; the
*presentation* of individual primitives may be either engine-drawn (custom vector
painting on a canvas) or a **native leaf slot** hosted inside an engine-computed frame.
The choice per primitive is an OPEN question (OQ-RND-04), but the architecture fixes the
invariant: **a native leaf is a presentation leaf, never a geometry author**
(RND-R-11). *[Proposed; refines ADR-0008 decisions 1–3, recorded in ADR-0024.]*

### 4.2 Trade-offs

| Model | Structure parity | Visual parity | Accessibility / IME / BiDi | Binary & effort | 9D verdict |
|---|---|---|---|---|---|
| **Pure custom GPU renderer** (Flutter/Impeller-style) | Highest | Highest | Must re-implement IME, autofill, screen reader, BiDi selection, overscroll | +5–15 MiB/ABI (Skia + HarfBuzz + ICU) and multi-year work | Rejected for MVP 4 — unchanged from ADR-0008 |
| **Pure native controls** (one view per element) | Only if every control accepts an externally computed frame *and* exposes no intrinsic sizing; risky and unverifiable today | Lowest | Native out of the box | Smallest `.so` | Rejected as the *primary* model: it puts platform metrics one call away from geometry and makes headless parity impossible (`UI_ARCHITECTURE.md` §2) |
| **Hybrid (chosen)** — shared scene + display list, custom painting for boxes/graphics, native leaf slots where the platform must own the interaction (text editing/IME, optionally other controls) | **Required by NFR-LAY-01: geometry is always engine-computed** | **Not promised**; explicit per-primitive scoping (§11) | Native for the primitives that are native | Lean core `.so` + thin host | **Selected** (ADR-0008, refined here) |
| **Reuse the Layout IR as the render tree** (no scene stage) | Parity holds | n/a | n/a | Smallest model | Rejected — see ADR-0024 alternatives: no place for paint, semantics, interaction, focus, or native slots; and it would tempt consumers to mutate the 9C schema |

### 4.3 Consistency with the parity constraint

The parity constraint is respected **by construction**, not by testing:

1. Geometry is produced once, by ②, in integer LU, with no platform input
   (NFR-LAY-02). Stages ③–⑦ only copy, clip (intersection of integer rectangles), and
   convert to device pixels.
2. The renderer receives absolute frames; it has no API to ask a platform widget for a
   size, and no stage accepts a platform measurement.
3. Native leaves are placed at frames the engine chose. If a platform view will not
   honour the frame, the honest outcomes are (a) the leaf overflows and is clipped
   (visible, recordable) or (b) the host rejects the frame with an explicit error
   (RND-R-10). Silently letting the platform resize anything is a defect.
4. The metric identity travels with the frame (`LayoutIr::metrics`), so any claim names
   the metrics table it was computed with (`LAYOUT_ENGINE.md` §4.3).

### 4.4 Layout parity vs visual parity

| Question | Answer |
|---|---|
| Same boxes/clips/overflow across Android and iOS? | **Required** (NFR-LAY-01), structural. iOS remains **specified, not verified** (Tier 3). |
| Same scene structure, identity, order, semantics? | **Required by this design** for identical inputs (RND-INV-1/2), proposed. |
| Same colours, radii, shadows, glyph pixels? | **Not promised.** Theme values (9E) and platform rasterisers differ. |
| Same native control appearance (EditText chrome, cursor, selection)? | **Explicitly excluded.** Native leaves are outside visual parity. |
| Same text line breaks on screen as measured? | **OPEN — OQ-LAY-02.** This document defines the data the text port receives but does not decide the obligation (§10). |

---

## 5. The render tree (Scene)

### 5.1 Shape of the decision

The scene is a **pure value derived per commit**, not a mutable retained tree: *pure
retained* — it may be held across frames for diffing, but it is never edited in place.
*[Proposed; ADR-0024 decision 1.]*

Why a value rather than a mutable node graph:

- It keeps determinism and golden testing possible with the same technique 9C uses
  (canonical serialization, byte comparison) — required for RND-R-02 and for Phase 10's
  golden SVG/TUI diffs.
- Platform handles (views, canvases, texture ids) stay in the host, keyed by `NodeId`,
  so the core never holds a platform object and cannot be tempted to read from one.
- Incremental presentation becomes a *diff between two values* (RND-INV-6), which is
  testable without a device.

### 5.2 Data model

```text
Scene {
  scene_version:   u32            // 1; owned by 9D, independent of Layout IR model_version
  layout_version:  u32            // copied from LayoutIr::model_version (provenance)
  viewport:        { w, h in LU, dir, metrics_id }   // copied from LayoutIr
  root:            SceneNode
  diagnostics:     [SceneDiagnostic]                 // ordered, deterministic
}

SceneNode {
  id:          NodeId             // exactly the Layout IR / committed identity (RND-INV-7)
  kind:        SceneKind          // mirrors LayoutElementKind; one node per Layout IR box
  frame:       Rect (LU, absolute)        // copied exactly from Layout IR  (RND-INV-3)
  clip:        Option<Rect>       // effective clip = intersection of all ancestor clips
                                  //   and this node's own Layout IR clip           (RND-INV-4)
  overflow:    bool               // copied from Layout IR (diagnostic, not a paint hint)
  paint:       PaintRef           // Option<TokenId>; opaque to 9D (9E owns values)  OQ-RND-01
  content:     Content            // Empty | Text{str, role} | Label{str} | Image{source}
                                  //   | TextInput{placeholder, bound, value(opt)}  ADR-0051
  interaction: Option<Interaction> // event property names this node can emit, enabled flag
  semantics:   Option<Semantics>  // role, label, state, focusable                  OQ-RND-02/08
  leaf:        LeafPresentation   // Painted | NativeSlot{kind}                      OQ-RND-04
  children:    [SceneNode]        // committed order, Fragment already flattened by 9C
}
```

Field rules:

- **`frame`, `clip`, `overflow`, `viewport`, `metrics_id`, child order** are copied, never
  recomputed (RND-R-04).
- **`clip` is accumulated**, not copied verbatim: an inner box inside a `Scroll` is also
  clipped by that `Scroll`'s clip (`LAYOUT_ENGINE.md` §7.6 gives the `Scroll` box a `clip`;
  children of the `Scroll` have none of their own). The intersection is exact integer
  rectangle intersection, so nesting is deterministic and associative.
- **`content`** comes from the committed tree, joined by identity, because the Layout IR
  intentionally carries geometry only. This is the one place the scene reads props, and it
  reads them read-only.
- **`paint`** is a token reference with no value in this model. `None` means "no paint
  specified", which is distinct from "paint with the default" (OQ-RND-01).
- **No floats, no device pixels, no platform handles, no state handles** appear in the
  scene. Density is not a scene input (LAY-R-06, NFR-LAY-02).
- **No synthetic identities.** `Fragment` is flattened by 9C, so it never appears. The
  only reserved identity is `NodeId::synthetic_root()`, which 9C emits when the committed
  root is not a single element (`LAYOUT_ENGINE.md` §7.10).

### 5.3 Build rules per primitive

| Layout IR kind | Scene node | Content | Interaction | Default semantics (provisional, OQ-RND-08) |
|---|---|---|---|---|
| `Column`, `Row`, `Stack` | `Flow` / `Flow` / `Stack` | — | none | none unless a label exists (no container label property exists today) |
| `Scroll` | `Scroll` (carries the clip) | — | none (scroll is not an event in UI-2027; OQ-RND-07) | none / group — provisional |
| `Spacer` | `Spacer` | — | none | none (excluded from a11y tree) |
| `Text` | `Text` | `Text{text, role}` from the committed node | none | static text; label = the text |
| `Button` | `Button` | `Label{label}` | `on_click`, `enabled` (absent = enabled) | button-like role; label = `a11y_label` else `label` |
| `TextField` | `TextField` | `TextInput{placeholder, bound}` | `on_input`, `on_submit`, `on_focus` | text-input role; label = placeholder (provisional) |
| `Image` | `Image` | `Image{source}` | none | image role; label = `a11y_label` |

Every Layout IR box produces **exactly one** scene node. Redundant nodes (for example a
zero-size `Spacer`) are kept so that identity mapping, diffing, and debugging stay total;
they emit no draw commands (§6.3).

### 5.4 Build pre-conditions and errors

The scene builder MUST verify that the Layout IR belongs to the committed tree it is
given, because `LayoutIr` carries no commit epoch:

1. every committed non-`Fragment` node has a corresponding Layout IR box, and
2. every Layout IR box's `NodeId` resolves to a committed node (the synthetic root
   excepted).

Failure is `SceneError::InputMismatch` (RND-R-10) and no frame is produced. Silent
partial scenes are forbidden: a mixed-era frame is exactly the class of bug NFR-COR-05
targets.

### 5.5 Scene invariants

| ID | Invariant |
|---|---|
| RND-INV-1 | **Input closure.** The scene is a function of *(committed tree, Layout IR, token table, `dir`)* only. |
| RND-INV-2 | **Determinism.** Equal inputs give byte-identical canonical scene serialization (field order fixed, no map iteration, no timestamps, no pointers). |
| RND-INV-3 | **Frame agreement.** Every scene node's `frame` equals the Layout IR box's `frame`; no node's `id`, kind, or child order differs from the Layout IR. |
| RND-INV-4 | **Clip monotonicity.** A node's `clip` is the intersection of its ancestors' clips and its own; a node with an empty clip emits no draw commands. |
| RND-INV-5 | **Paint order.** Paint order is the committed preorder: a parent's background precedes its children; among siblings, later children paint above earlier ones (which is what `Stack` needs, `LAYOUT_ENGINE.md` §7.7). |
| RND-INV-6 | **Diff equivalence.** Applying `diff(prev, next)` to a host in state `(prev)` yields the same host state as a full rebuild from `next`. |
| RND-INV-7 | **Identity stability.** Scene ids are `NodeId`s; no new identity space is introduced. |
| RND-INV-8 | **No writes, no platform calls.** Scene build and display-list emission read no clock, no locale, no device config, no state slot; they call no platform API. |
| RND-INV-9 | **Semantics are total where required.** Every interactive node has a semantic node with at least a role and a resolved label (NFR-A11Y-01). |
| RND-INV-10 | **Density independence.** Changing device density changes no scene field, no LU value, and no display-list geometry — only the renderer's pixel output. |
| RND-INV-11 | **No invisible text.** A text-bearing node in structural mode emits a visibly distinct placeholder; it is never drawn as an empty or indistinguishable box, so a structural build cannot be mistaken for a correct blank screen. |

---

## 6. Display list

### 6.1 Shape

```text
emit_display_list(scene, focus: Option<NodeId>) -> DisplayList

DisplayList {
  list_version: u32,            // 1 (v2 = 2, additive ADR-0052); owned by 9D
  viewport:     { w, h in LU, dir, metrics_id },
  commands:     [Command],      // canonical order, see §6.2
  diagnostics:  [SceneDiagnostic],
}
```

Focus is a **paint input**, not scene state: focusing a node changes no geometry
(RND-INV-3/10) and must not force a relayout. *[Proposed.]*

### 6.2 Command set (v1)

| Command | Fields | Notes |
|---|---|---|
| `FillRect` | `node`, `rect (LU)`, `paint` | Background/box fill. `paint = None` draws nothing and emits a diagnostic (RND-R-10). |
| `PushClip` / `PopClip` | `node`, `rect (LU)` | Balanced; derived from scene `clip` changes in paint order. |
| `DrawText` | `node`, `frame`, `text`, `role`, `dir`, `metrics_id`, `measured{w,h,baseline,line_count}` | **Deferred to the text port (9E).** §10. In structural mode it is emitted as `TextPlaceholder`. |
| `DrawImagePlaceholder` | `node`, `rect`, `source`, `paint` | MVP 4 renders a placeholder, not decoded pixels (`UI_LANGUAGE.md` §4.7). Asset policy is OQ-RND-10. |
| `PresentNativeLeaf` | `node`, `slot_kind`, `rect (LU)` | Presentation-only escape hatch (OQ-RND-04). The host must place the native view at this rect; it may not resize it. |
| `FocusIndicator` | `node`, `rect`, `paint` | Reserved. Visibility of focus is an accessibility requirement; its visual form is 9E's (OQ-RND-01). |
| `TextPlaceholder` | `node`, `rect`, `reason` | Structural-mode stand-in for `DrawText`; MUST be visibly distinct from drawn text (RND-INV-11). |

Command ordering is canonical: clip push before the clipped content, background before
children, children in committed order. A renderer MUST paint in list order and MUST NOT
reorder, merge, or skip commands, because merging changes visible stacking and skipping
changes the a11y/paint correspondence that Phase 10's golden diffs rely on.

Adding a command is an **additive, versioned** change to `list_version`; it is not a
Layout IR change and does not require repeating the 9C ownership question.

### 6.2a Command set (v2, additive — ADR-0052, 13C-animations)

Lists with **zero** of the commands below MUST carry `list_version: 1` and are
byte-identical to v1 emission. A list with **≥1** below MUST carry `list_version: 2`.

| Command | Fields | Notes |
|---|---|---|
| `PushTransform` / `PopTransform` | `node`, `offset_x_lu: i32`, `offset_y_lu: i32` | Translation scope for the subtree. `offset_y_lu` is always `0` in MVP 4 emitters. Nested scopes saturate-add. Applies to all commands in scope, including clips (uniform translation). Balanced LIFO; consumers fail closed on mismatch (`android_transform_balance`). |
| `PushOpacity` / `PopOpacity` | `node`, `opacity_permille: u32 ∈ [0, 1000]` | Opacity scope. Nested scopes multiply in permille: `floor(parent × child / 1000)`. `1000` = identity. Balanced LIFO; consumers fail closed on mismatch (`android_opacity_balance`). Hit testing ignores opacity. |

Composition rules (route transitions; `NAVIGATION_ANIMATION.md` §5.2): push paints
exiting under entering (`exiting_below = true`), pop paints entering under exiting.
The transform/opacity scopes root at the route scene root's node id (`offset_y_lu = 0`).
Input hit testing inverse-maps enclosing translation scopes (`p − Σ(scope offsets)`).

### 6.3 Emission rules

- A node with `paint = None`, no `content`, no `interaction`, and no children (for
  example a `Spacer`) emits nothing. It still exists in the scene, so identity and
  diffing are unaffected.
- A node whose effective `clip` is empty is culled together with its subtree
  (RND-INV-4). Culling is geometric and deterministic, not an optimisation.
- `overflow = true` is **not** a clip: overflow is visible unless an ancestor clip
  removes it (`LAYOUT_ENGINE.md` §7.5). The display list must not invent a clip for it.
- Text-bearing nodes in structural mode emit `TextPlaceholder`, never an empty box
  (RND-INV-11), so a structural preview never looks like a correct blank screen.

### 6.4 Device conversion

The renderer converts LU to device pixels with an exactly specified integer rule
*[Proposed]*:

```text
px(lu)   = floor(lu * density_num / (64 * density_den))        // exact integers
x0       = px(frame.x)                x1 = px(frame.x + frame.w)
w_px     = max(0, x1 - x0)            (same on the y axis)
```

- Each edge is computed from an **absolute** coordinate, so adjacent boxes share an edge
  and cannot drift apart; the rule never accumulates rounding.
- `density` is supplied as an integer ratio so the paint path contains no floating point,
  matching the philosophy of `LAYOUT_ENGINE.md` §5 (and avoiding a second rounding
  policy to audit).
- Vector consumers (SVG/TUI) may use the exact decimal dp form instead (`LU / 64` is
  exact, `LAYOUT_ENGINE.md` §4.3). Both are allowed because density is a renderer input.
- This is a **visual** rule inside the "no visual parity" scope (§4.4): it does not feed
  back into geometry (RND-INV-10).

---

## 7. Platform-renderer interface

### 7.1 Contract

A platform renderer (9G's host surface; Phase 10's TUI/SVG/Web) MUST provide:

| Member | Contract |
|---|---|
| `capabilities() -> Capabilities` | Which commands/paint features it can honour. Queried once. A missing capability is an error at frame start, not a silent omission (RND-R-10). |
| `begin_frame(viewport_px, density_ratio, focus)` | Opens a frame. Must not perform layout, text measurement for layout, or state access. |
| `paint(&DisplayList)` | Consumes commands in order. Returns `Result<(), RenderError>`. |
| `present()` | Shows the frame. Whether this is a full present or a damage update is a host choice (§7.5). |
| `native_slot(kind, rect_lu) -> Result<(), RenderError>` | Presents a native leaf at an engine-chosen rect; MUST reject a rect it cannot honour rather than resizing. |
| `text_port()` | Supplies glyph drawing (§7.2). Nothing else may draw text. |
| `graphics_port()` | Supplies vector primitives and paint values (§7.3). |

Rules:

- The renderer MUST NOT call ②③④, MUST NOT read `State<T>`, and MUST NOT modify the
  display list (RND-R-01, RND-R-05).
- Failure to paint a command MUST abort the frame with an error; partial silent frames
  are forbidden (RND-R-10). `ADR-0005` abort semantics apply only to internal invariant
  violations, not to recoverable host errors.
- Renderer-side caches (glyph atlases, native views) are host-owned and keyed by
  `NodeId`; they must not survive into the core model.

### 7.2 What 9E's text/typography subsystem must supply

> **Additive 9E-design note (2026-12-19):** this interface is now specified concretely in
> `docs/ui/GRAPHICS_TYPOGRAPHY.md` §9 (`ShapedText`, glyph runs, integer LU positions) with
> OQ-LAY-02 resolved to "the host draws what the engine measured" (ADR-0025). Items 1–4 below
> are satisfied by that design; item 3's conditional is no longer conditional.

9D defines the *shape*; 9E supplies the implementation and owns every value. The text
port must be able to:

1. **Draw a measured text item** into a frame: given `(text, role, dir, metrics_id,
   measured{w,h,baseline,line_count})`, produce glyphs consistent with the frame it was
   placed in.
2. **Report the metrics identity it can draw with**, so the renderer can refuse a display
   list measured by a different metrics table (`metrics_id` equality check, RND-R-10).
3. **Expose the shaped line structure** the engine measured — per-line break offsets,
   advances, and baselines — *if and only if* OQ-LAY-02 resolves to "the host draws what
   the engine measured". Under the other resolution the port needs only the raw string.
   This conditional input is the reason text rendering is deferred (§10).
4. Serve every script the metrics table claims (NFR-I18N-01). A port that can draw only
   the 9C Latin stub's repertoire MUST say so and let the renderer emit an explicit
   unsupported-script placeholder rather than tofu boxes.

The port is **not** allowed to report a measurement back into layout. Text metrics come
from 9C's `TextMetrics` interface only (`LAYOUT_ENGINE.md` §8.1–8.3).

### 7.3 What 9E's graphics subsystem must supply

- **Paint values** for `PaintRef` tokens (colour, opacity, corner radius, stroke, image
  tint). 9D carries only token identity. Where those values come from is OQ-RND-01.
- **Vector primitives** the display list requires. MVP 4 needs only axis-aligned
  rectangles, clips, and text; `UI_ARCHITECTURE.md` §4 additionally plans rounded rects,
  paths, linear/radial gradients, bitmaps, and 2D affine transforms. Adding those is an
  additive `list_version` change, and none of them may carry geometry that the engine did
  not compute.
- **The focus indication** (visible focus is required; its form is 9E's).
- **Backend swap point.** `Canvas` today, Skia/Vulkan/Vello later
  (`ADR-0008`, `UI_ARCHITECTURE.md` §2). A swap must not change the display-list model.

### 7.4 Threading and timing

- All of ②③④ and host presentation run on the UI thread that owns the committed tree, in
  the frame order of `STATE_MODEL.md` §5.1: commit → layout → scene → display list →
  paint. Nothing in ③–⑤ may call into the async executor or block on I/O
  (`UI_LANGUAGE.md` §7.4.3).
- A frame is presented only after its commit is complete; a display list from an older
  commit may never be painted over a newer committed tree (the `InputMismatch` check in
  §5.4 is the guard).

### 7.5 Damage and partial presentation

Full-frame presentation is the assumed MVP 4 behaviour. Partial presentation (damage
regions) is an optional host optimisation and MUST satisfy RND-INV-6: the resulting host
state is identical to a full repaint. No frame-time or minimality figure is claimed
(`PERFORMANCE_TARGETS.md` §4 remains Estimate).

---

## 8. Event / input contract

### 8.1 Normal form

A host input source (9G) produces a platform event. 9D normalises it to:

```text
NormalizedInput {
  kind:      Click | TextEdit { new_value } | Submit | Focus { focused: bool }
  point:     Option<(x_px, y_px)>     // for Click only
  target_hint: Option<NodeId>         // for input routed to a focused field
}
```

The four kinds are exactly the UI-2027 event set (`UI_LANGUAGE.md` §7.2). Pointer moves,
long-press, gestures, scroll, and key codes are **not** part of UI-2027; adding them does
not change `Handler<E>` (§7.2) and is OQ-RND-07 for scroll specifically.

### 8.2 Target resolution (hit testing)

For `Click`:

1. Convert the point to LU with the inverse of the §6.4 rule (single conversion, exact
   rational, floor).
2. Walk the display list **in reverse paint order** (topmost first) and take the first
   node that (a) has an interactive `interaction`, (b) contains the point in its `frame`,
   and (c) is not clipped away at that point (`clip` contains the point).
3. If that node is disabled, the click is dropped and the a11y layer is informed; no
   event is dispatched.
4. If no interactive node contains the point, the click is dropped.

Consequences that follow from existing documents rather than from new policy:

- Hit testing follows the **painted** area, so a fixed child that visibly overflows its
  parent (`LAYOUT_ENGINE.md` §7.5, V-LAY-C) is hittable where it is visible, and a child
  scrolled outside a `Scroll` clip is not hittable where it is invisible (§7.6, INV-5).
- There is no bubbling (`UI_LANGUAGE.md` §7.5): resolution stops at the innermost
  interactive node; ancestors never see the event.

For `TextEdit`, `Submit`, `Focus`: the target is the focused `TextField` (or the
`target_hint` the host already owns), resolved to its `NodeId`; if that element is no
longer committed, the input is discarded.

### 8.3 Mapping to dispatch

| Normalized input | Event property | Payload (`UI_LANGUAGE.md` §7.2) | Pre-dispatch step |
|---|---|---|---|
| `Click` | `on_click` | `ClickEvent {}` | none |
| `TextEdit` | `on_input` | `InputEvent { value }` | write-then-dispatch (§7.2/ADR-0051, 2026-12-26): bound `State<String>` is written before `event_dispatch`; fail-closed drop if the write cannot be made |
| `Submit` | `on_submit` | `SubmitEvent {}` | none |
| `Focus` | `on_focus` | `FocusEvent { focused }` | none |

The dispatch call is the existing runtime entry point
(`STATE_MODEL.md` §7.1; `UiRuntime::event_dispatch`):

```text
target_ctx = Context of the resolved NodeId              // NodeId is derived from Context
runtime.event_dispatch(Event { target: target_ctx, kind: "<on_*>", payload, .. })
```

`NodeId` and `Context` are the same identity in different forms
(`NodeId::from_context`, `layout/ir.rs`), so no second identity space is introduced
(RND-INV-7). The payload's byte encoding is the runtime/ABI contract of ADR-0020 and 9G,
not 9D's: 9D specifies *which* typed value is produced and *when*.

### 8.4 Guarantees

- **Serialization.** Dispatch happens on the UI thread, never concurrently with a render,
  hook, task segment, or paint (`UI_LANGUAGE.md` §7.5; `STATE_MODEL.md` §7.1). A click
  resolved against display list *n* is delivered to the handler committed in render *n*;
  after commit *n+1* the runtime's dispatch index supplies the new handler.
- **Staleness.** An input resolved against a stale display list MUST be re-resolved or
  discarded: the runtime already discards events whose target is unmounted or whose
  property is absent/`None`. 9D adds the same rule one level up — if the `NodeId` no
  longer exists in the current scene, drop the input before dispatch.
- **No event during render or scene build.** ⑥ MUST NOT run inside ③④⑤ (RND-R-05).
- **Keyboard and assistive activation.** Both collapse into `Click` for a focused
  `Button`, matching `UI_LANGUAGE.md` §7.2 ("pointer/keyboard/a11y activation collapse
  into one event"). Which platform gestures produce them is 9G's.
- **Disabled means no dispatch**, not "silently queued".
- **Focus is presentation state.** Changing focus emits `FocusIndicator`/a11y updates and
  no geometry (RND-INV-10).

### 8.5 What 9D does not define

Scroll offsets and scroll events (OQ-LAY-06 → OQ-RND-07), gestures, pointer coordinates
in handler payloads, key maps and accelerators, IME composition policy, and the ordering
between the `TextField` value write and `on_input` (resolved 2026-12-26 by ADR-0051: write-then-dispatch, fail-closed). Each is recorded rather
than guessed.

---

## 9. Accessibility semantics foundation

### 9.1 Model

Semantics are attached to scene nodes and projected into a `SemanticsTree` keyed by
`NodeId`:

```text
Semantics {
  role:      SemanticRole       // provisional identifier; vocabulary is 9E's (OQ-RND-08)
  label:     Option<String>     // text alternative, resolved (§9.2)
  state:     { disabled: bool, focused: bool, checked: Option<bool>, expanded: Option<bool> }
  focusable: bool
  focus_order: u32              // preorder index of focusable nodes (OQ-RND-03)
}
```

`SemanticsTree` is the pruned scene: nodes with `semantics = Some(..)`, in paint order,
carrying their labels and state. Pruning means the platform a11y node tree has one node
per *semantic* element, not per layout box, which is what screen readers expect.

### 9.2 Derivation rules *[Proposed]*

| Element | Role (provisional) | Label resolution order |
|---|---|---|
| `Button` | button-like | `a11y_label` → `label` |
| `TextField` | text-input-like | `a11y_label`(absent today) → `placeholder` → empty |
| `Image` | image-like | `a11y_label` → empty (an unlabelled image is a diagnostic, not silence) |
| `Text` | static text | the text content itself |
| `Scroll` | group-like (provisional) | none |
| Containers, `Spacer` | none | none |

- An interactive node with no resolvable label MUST produce a diagnostic
  (NFR-A11Y-01 requires a label; RND-INV-9 requires totality).
- Role vocabulary and its platform mapping are **9E's** (`UI_LANGUAGE.md` §1.2 assigns
  the accessibility model to 9E; `docs/ui/ACCESSIBILITY.md` is the owner document). The
  identifiers above are deliberately described by shape, not claimed as final names.
- State comes from committed props (`enabled`, `checked` if it appears later) plus the
  renderer's focus input. No state slot is read (RND-R-05).

### 9.3 Focus

- Focusable today: `Button` (when enabled) and `TextField` — the only interactive
  primitives in `UI_LANGUAGE.md` §4.7.
- Default traversal order: preorder of focusable nodes over the scene. This is a
  *derived* order, because no focus-order property exists in §4.7; whether the source
  gains one is OQ-RND-03 and belongs to 9E.
- Focus does not affect layout or scene geometry; the focused identity is an input to the
  display list (§6.1). Focus loss on unmount is explicit (the identity disappears), and
  focus changes emit no event unless the node declares `on_focus`.
- Focus visibility is required (an accessibility requirement, not decoration); the visual
  form is 9E's.

### 9.4 Platform mapping (out of scope, stated for clarity)

Android `AccessibilityNodeInfo`/`contentDescription`, iOS VoiceOver, and Web ARIA map
these semantic nodes (NFR-A11Y-01). That mapping and the platform a11y tree lifetime are
9E/9G work. 9D guarantees only that the semantic data exists, is stably keyed, and is in
paint order.

### 9.5 Known conflict with NFR-A11Y-01

NFR-A11Y-01 says "every interactive UI node **in Layout IR** MUST carry optional/defaulted
semantic role, label, state, and focus order". The 9C v1 schema
(`runtime/nexa-ui/src/layout/ir.rs`) has no such fields, and 9D may not silently extend
the 9C schema (OQ-LAY-15). This design therefore produces semantics **beside** the Layout
IR, keyed by `NodeId`, and records the location question as OQ-RND-02 rather than
resolving it by editing either the schema or the requirement.

---

## 10. Text rendering and the OQ-LAY-02 blocker

### 10.1 What this document does and does not decide

`LAYOUT_ENGINE.md` §8.5 asks: *must the host draw text using the engine's measured
advances and line breaks, so glyphs stay inside the frame?* **OQ-LAY-02 remains OPEN.**

> **Additive 9E-design note (2026-12-19):** OQ-LAY-02 is now **RESOLVED** — the host draws
> exactly what the engine measured (ADR-0025). `DrawText` therefore carries a shaped glyph-run
> reference (`ShapedText`), and `build_scene` takes a `text_bindings` input so the scene stays
> pure. The two-branch table below is retained as the record of why the choice mattered; the
> "Yes" row is the adopted one. See `docs/ui/GRAPHICS_TYPOGRAPHY.md` §§8–9. This note does not
> change any other 9D decision, and text-bearing rendering is still gated on 9E-impl.
This document does **not** resolve it. It defines only what the renderer interface must
be able to carry, so that either answer can be implemented without a redesign:

- Both answers need: text, role, `dir`, `metrics_id`, and the measured
  `{w, h, baseline, line_count}` that produced the frame. Those are in `DrawText` (§6.2).
- The answers differ in what the port must additionally consume: under "yes", shaped line
  structure (break offsets, advances, baselines) is a required input; under "no", the port
  shapes freely and the frame is advisory, which means **text-bearing frames are outside
  the geometry guarantee** and must be labelled as such.

### 10.2 Consequences of each answer (for the eventual 9D-impl)

| If OQ-LAY-02 resolves to | 9D obligation | Parity consequence |
|---|---|---|
| **Yes** — host draws what the engine measured | `DrawText` carries engine line structure; renderer MUST NOT re-wrap; a port that cannot honour the breaks is an error | Text-bearing frames join NFR-LAY-01 parity, provided the same metrics table is used (pending 9E) |
| **No** — host may shape/re-wrap | the renderer may shape freely; frames are bounds, not contracts | Text-bearing trees are **explicitly outside** layout parity; must be labelled, per `LAYOUT_ENGINE.md` §8.3 option C |

### 10.3 Deferral decision

**Text-bearing rendering is deferred to 9E.** *[Proposed; recorded in ADR-0024 decision
4.]* Reasons:

1. The metrics provider in the tree today is the labelled Latin-only stub
   `nexa-latin-stub/v1` (`LAYOUT_ENGINE.md` §8.3, 9C report §6) — not a font, not a
   shaper, not a parity claim.
2. The port's required inputs depend on OQ-LAY-02 (§10.2), so implementing `DrawText` now
   would either pre-decide the question or bake in an interface that must change.
3. Both variable inputs the interface needs — glyph structure and paint values — are 9E's
   deliverables (§7.2, §7.3).

**What 9D-impl can proceed with today** (structural scope):

- ③ Scene build for all kinds, including text-bearing nodes' *structure* (frame, identity,
  order, clip, interaction, semantics) without drawing text.
- ④ Display list with `FillRect`, `PushClip`/`PopClip`, `TextPlaceholder`,
  `DrawImagePlaceholder`, and `PresentNativeLeaf`; the paint field carrying opaque token
  references.
- ⑥ Hit testing, target resolution, and dispatch through `event_dispatch`; disabled
  handling; focus identity.
- ⑦ `SemanticsTree`, labels, roles, state, focus order — from props, with no text metrics.
- Golden tests for scene/display-list bytes, hit-test tables, and a11y dumps.

**What is deferred**: `DrawText` and real glyph output, real paint values (OQ-RND-01),
focus-ring visuals, and any visual or pixel claim. A structural-mode build must be
labelled as such wherever it is shown, exactly as `STATE_MODEL.md` §16 and
`PREVIEW_ARCHITECTURE.md` §7 require for simulated previews.

---

## 11. Determinism, parity, and verification

### 11.1 Claim table

| Aspect | Claim | Evidence status |
|---|---|---|
| Layout geometry (frames, clips, overflow) | Identical for identical inputs (NFR-LAY-01) | Verified on this host only (9C). iOS Tier 3, unverified. |
| Scene structure, identity, order, semantics | Identical by construction for identical inputs (RND-INV-1/2/3) | Design claim; to be verified by 9D-impl golden tests. |
| Display list | Deterministic; canonical serialization | Design claim; test obligation §11.2. |
| Paint values, colours, radii | **Not claimed** | 9E; OQ-RND-01. |
| Glyph pixels, line-break agreement | **Not claimed** | Pending 9E and OQ-LAY-02. |
| Native leaf appearance | **Explicitly excluded** | ADR-0008 decision 3; OQ-RND-04. |
| Pixels overall | **Not promised** | ADR-0008 decision 3; `PRODUCT_VISION.md` §4. |
| Frame time | **Not measured; no figure** | `PERFORMANCE_TARGETS.md` §4 stays Estimate. |

### 11.2 Required tests for 9D-impl

| ID | Test | Proves |
|---|---|---|
| T-9D-SCENE | Scene golden bytes for V-LAY-A–D trees and edge trees | RND-INV-1/2/3 |
| T-9D-CLIP | Nested `Scroll` clips: intersection, culling, hit exclusion | RND-INV-4, §8.2 |
| T-9D-ORDER | Preorder paint order; `Stack` stacking | RND-INV-5 |
| T-9D-DIFF | `diff(prev, next)` ≡ full rebuild | RND-INV-6 |
| T-9D-HIT | Hit-test tables: overflow-visible child, clipped child, disabled, no target | §8.2 |
| T-9D-DISPATCH | Click/input/submit/focus reach the committed handler exactly once; unmounted target discarded | RND-R-07, §8.4 |
| T-9D-A11Y | Semantic tree dumps: roles, labels, states, focus order, unlabelled diagnostics | RND-INV-9, §9 |
| T-9D-DENSITY | Scene and display-list bytes are density-independent | RND-INV-10 |
| T-9D-PURITY | Code review + review test: no platform call, no state read, no clock/locale in ③④ | RND-INV-8, RND-R-05 |
| T-9D-STALE | Mismatched committed tree / Layout IR yields `InputMismatch`, no frame | §5.4, RND-R-10 |
| T-9D-MIRROR | RTL: geometry mirrors only through the Layout IR; paint must not re-mirror | RND-INV-3, §11.3 |

### 11.3 RTL rule

Direction lives in the Layout IR (`LAYOUT_ENGINE.md` §6): frames are already absolute and
mirrored. Therefore **the rendering layers MUST NOT mirror anything**. Direction is
carried in the scene/display list only so that text (9E), directional decoration (9E), and
a11y can use it. A renderer that re-mirrors produces a double-mirrored frame — a
regression class the mirror invariant (INV-7) exists to catch.

### 11.4 Cross-host verification

Byte comparison of canonical scene/display-list output between hosts, using the 9C golden
trees, following `LAYOUT_ENGINE.md` §14.4. Android runs are Tier 2 and require a device or
emulator; iOS runs require a runner that does not exist (Tier 3). No cross-host rendering
result is claimed by this design.

---

## 12. Failure policy

| Situation | Behaviour |
|---|---|
| Layout IR does not match the committed tree | `InputMismatch`; no scene, no frame (§5.4). |
| Committed element kind outside the §4.7 set | Explicit error naming the kind. No silent skip. |
| `paint = None` on a node that needs paint | Draw nothing for that node + diagnostic (visible in structural mode as a labelled gap). |
| Text-bearing node in structural mode | `TextPlaceholder` (visibly distinct) + diagnostic. |
| Text script the port cannot render | Unsupported-script placeholder + diagnostic; never tofu without a label. |
| Renderer missing a capability the list uses | Frame-start error; no partial frame. |
| Native leaf cannot accept its frame | Host error; the core never resizes geometry to accommodate a widget (RND-R-11). |
| Internal invariant violation (RND-INV-3/4/7) | Deterministic abort per ADR-0005. |
| Duplicate/absent focus identity | Focus cleared to `None`; no panic. |

Placeholders follow `PREVIEW_ARCHITECTURE.md` §4: a broken slot renders a labelled
placeholder rather than taking the screen down.

---

## 13. Open questions

Everything below cannot be decided from the existing documents. None of these questions is
resolved here, and none is silently assumed in the sections above.

> **Additive 9E-design status (2026-12-19):** **OQ-RND-01** (paint tokens, ADR-0026),
> **OQ-RND-02** (Semantics IR beside the Layout IR, ADR-0027), **OQ-RND-03** (derived focus
> order), **OQ-RND-06** (text port inputs, ADR-0025), **OQ-RND-08** (role vocabulary), and
> **OQ-RND-09** (font scale selects a metrics table) are resolved. The rows below are retained
> as the record of why each mattered and what it blocked. Still open: **OQ-RND-04** (native
> leaf set), **OQ-RND-07** (scroll offset/events), and
> **OQ-RND-10** (image assets, cross-referenced as OQ-GFX-03 in
> `GRAPHICS_TYPOGRAPHY.md`). See `reports/PHASE_09_9E_DESIGN_REPORT.md`.

| ID | Exact question | Why it is open (evidence) | Blocks | Recommendation (not a decision) | Owner |
|---|---|---|---|---|---|
| **OQ-RND-01** | Where do paint/style attributes come from? | The source language has no styling vocabulary at all: `UI_LANGUAGE.md` §1.3 lists "no styling language, selector system, theme DSL"; §4.7 has no colour, radius, or background property; `UI_ARCHITECTURE.md` §4 names "theme tokens" but no document defines them. | Every visual output; the value of `PaintRef`. | A theme table with kind-derived defaults and no source overrides for MVP 4, owned by 9E; any source-level style property is a recorded §4.7 spec change, not a 9D decision. | 9E |
| **OQ-RND-02** | Do accessibility semantics live in the Layout IR (a v2 schema addition by 9C) or beside it in the 9D semantic tree keyed by `NodeId`? | NFR-A11Y-01 requires role/label/state/focus order "in Layout IR"; the 9C v1 schema has none of these fields; OQ-LAY-15 forbids 9D from silently changing the schema. | Where a11y data is produced, versioned, and validated. | Keep semantics beside the IR keyed by `NodeId` (this design), and either amend NFR-A11Y-01's wording or have 9C version a v2 schema with an `a11y` field. | 9C + NFR owner |
| **OQ-RND-03** | Is focus order derived (preorder) or declared in source? | NFR-A11Y-01 requires focus order; `UI_LANGUAGE.md` §4.7 has no focus-order property, and adding one is a spec change. | Keyboard/assistive traversal fidelity. | Derived preorder for MVP 4; revisit with 9E. | 9E |
| **OQ-RND-04** | Which primitives are native leaf slots on Android MVP 4, and which are custom-painted? | `ADR-0008` decision 2 names `EditText` and text/IME/a11y as native and shapes as custom; `UI_ARCHITECTURE.md` §2 mentions "buttons" as native; `MVP_DEFINITIONS.md` MVP 4 says "native controls for EditText/accessibility/buttons + vector canvas". No decision fixes the set, and each choice changes the visual-parity scope. | The per-primitive visual claim; IME plumbing. | `TextField` native (IME/a11y/text selection), `Text`/`Button`/`Image`/containers custom-painted, subject to Exp 9A measurements. | 9D-impl + 9G |
| **OQ-RND-05 — RESOLVED 2026-12-26 (ADR-0051).** The native leaf owns the live edit buffer; the bound `State<String>` is written by the dispatch layer (write-then-dispatch, fail-closed `ValueNotWritten`) before `on_input` runs; the Scene/Semantics IR obtain the text via an explicit one-shot resolution map (`UiRuntime::resolved_text_values`, `build_scene_with_values`, `build_semantics_with_values`) — no `State<T>` read during scene build/paint; default builds are unchanged (`value: None`). Android JNI/EditText keystroke wiring and IME composition policy remain out of scope (9G/Phase 10). | `UI_LANGUAGE.md` §4.7 declares `value: State<String>` and §7.2 requires the state to be updated before the handler runs; the committed node carries a state *handle* (`PropValue::State`), not the string. | `TextField` content, a11y value, input ordering. | (this resolution) | 9B + 9G |
| **OQ-RND-06** | Must `DrawText` carry engine-measured line structure, or may the port shape freely? | This is the renderer-side form of **OQ-LAY-02**, which stays OPEN (`LAYOUT_ENGINE.md` §8.5, §12). | Text-bearing rendering (all of it). | Same as OQ-LAY-02's recommendation: engine-measured. Not decided here. | 9E + 9C owner |
| **OQ-RND-07** | How does a scroll offset change reach layout without a scroll event type, and who owns the offset? | OQ-LAY-06 is OPEN: `Scroll` default axis, offset owner, nested scroll, and scroll events are undecided; UI-2027 has no scroll event (`UI_LANGUAGE.md` §7.2). | Any scrollable content that actually scrolls. | Host-owned offset as a layout input, re-laid out per offset change; no new event type until OQ-LAY-06 is resolved. | 9C + 9E |
| **OQ-RND-08** | What is the semantic role vocabulary, and who owns its platform mapping? | NFR-A11Y-01 requires a role; `UI_LANGUAGE.md` §4.7 has only `TextRole` (typography) and `a11y_label`; `UI_LANGUAGE.md` §1.2 assigns the accessibility model to 9E (`docs/ui/ACCESSIBILITY.md`, not yet written). | a11y dumps becoming normative; platform mapping. | A small role set derived from element kinds (this document's provisional table), finalized in 9E. | 9E |
| **OQ-RND-09** | Does user font scaling / high contrast change the metrics table (forcing relayout) or scale only at paint time (breaking frames)? | NFR-A11Y-01/NFR-I18N work in 9E plans scalable text and high contrast; NFR-LAY-01 parity is defined for an *identical* metrics table (`LAYOUT_ENGINE.md` §3.1), and paint-time scaling would let glyphs leave their frames. | Accessible text scaling; the scope of the parity claim. | A font-scale change selects a different metrics table (relayout), keeping frames authoritative; parity claims then name the metrics id. | 9E |
| **OQ-RND-10** | How are image assets resolved, decoded, and cached, and what exactly does the MVP 4 placeholder show? | `UI_LANGUAGE.md` §4.7 says `Image` is an "asset reference; placeholder in MVP 4"; OQ-LAY-08 leaves asset sizing open; no asset pipeline, format list, or packaging rule exists. | `Image` beyond an empty placeholder. | Placeholder drawing only in MVP 4; asset pipeline with 9E/9G. | 9E + 9G |

Adjacent questions that stay with their owners and are **not** resolved here: OQ-LAY-02
(text drawing obligation), OQ-LAY-03 (Spacer `None`), OQ-LAY-04 (flex vocabulary),
OQ-LAY-06 (scroll), OQ-LAY-07 (wrapping/BiDi), OQ-LAY-08 (intrinsic sizes), OQ-UI-20/21,
9B.1g, and the Core debts.

---

## 14. Relation to other documents

- `LAYOUT_ENGINE.md` — the Layout IR consumed here; **unchanged** by this design. 9D adds
  no field, changes no unit, and keeps `model_version` untouched.
- `ADR-0023` — layout model and parity; **unchanged**. This document applies its parity
  requirements to the rendering layers.
- `ADR-0008` — hybrid rendering; **refined, not superseded**. Decision 2's native-control
  detail is narrowed: native views are presentation hosts inside engine-owned frames
  (ADR-0024). Decision 3's no-pixel-parity stance is preserved and scoped per primitive
  (§4.4).
- `UI_ARCHITECTURE.md` §3 — its "Positioned Scene Tree + Display List" pipeline is
  realised here as ③/④. §4's Typography row (`StaticLayout`) stays prohibited for
  *metrics* (NFR-LAY-02) and remains permitted for *glyph painting* (NFR-I18N-01).
- `UI_LANGUAGE.md` §§4.7, 7 — the primitives, events, and dispatch guarantees consumed
  here; no language change is proposed.
- `STATE_MODEL.md` §§5, 7, 11 — commit, dispatch, and no-unnecessary-work rules; 9D adds
  no scheduler behaviour.
- `PREVIEW_ARCHITECTURE.md` §§3, 4, 7 — Phase 10 consumes the display list; placeholders
  and the SIMULATED label policy are reused here.
- `NON_FUNCTIONAL_REQUIREMENTS.md` — NFR-LAY-01/02 (parity and purity), NFR-A11Y-01
  (semantics; see OQ-RND-02), NFR-I18N-01/02 (text and logical direction), NFR-COR-05
  (no unbacked claims). An additive parity-scope note was added in §5.
- `ROADMAP.md` — an additive 9D design-status note was added next to gate 4.
- `PERFORMANCE_TARGETS.md` §4 — frame budgets, cited as Estimate only; no figure is
  claimed here.
- `COMPATIBILITY_STRATEGY.md` §3 — platform tiers; iOS rendering remains unverified.

---

## 15. 9D-impl handoff

| Slice | Status after this design | Gated on |
|---|---|---|
| ③ Scene build (all kinds, structure only) | **Unblocked** | — |
| ④ Display list (`FillRect`, clips, `TextPlaceholder`, image placeholder, native slots) | **Unblocked** | OQ-RND-04 for which leaves are native (placeholders work regardless) |
| ⑥ Hit testing + dispatch through `event_dispatch` | **Unblocked** | OQ-RND-05 resolved 2026-12-26 by ADR-0051 (write-then-dispatch + explicit resolution map) |
| ⑦ `SemanticsTree`, labels, roles, focus order | **Unblocked** (provisional vocabulary) | OQ-RND-08/OQ-RND-03 for normative vocabularies |
| `DrawText`, real glyphs, real paint values | **Deferred to 9E-impl** (OQ-LAY-02 and OQ-RND-01/06 are now resolved; only implementation remains) | 9E-impl; OQ-TXT-01 (9C measurement log), OQ-TXT-02 (shaper delivery) |
| Scroll interaction | **Deferred** | OQ-LAY-06/OQ-RND-07 |
| Android host presentation | **Deferred** | 9G verified build/run (OQ-3 closed 2026-12-19); the on-screen host presentation itself remains unimplemented (Phase 10 scope); Exp 9A measurements (ADR-0014/OQ-3) unexecuted |

No implementation is part of this design. The report in
`reports/PHASE_09_9D_DESIGN_REPORT.md` records the baseline, the decisions, the open
questions, and the recommendation for the next session.
