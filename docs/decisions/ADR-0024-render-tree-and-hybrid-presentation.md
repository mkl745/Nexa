# ADR-0024: Value-Based Render Tree, Platform-Agnostic Display List, and Hybrid Presentation

- **Status:** **Proposed** — design recorded 2026-12-19 (Phase 09 9D); acceptance pending
  a user decision. Implementation is not started.
- **Date:** 2026-12-19
- **Related:** [ADR-0008](ADR-0008-ui-rendering-strategy.md) (hybrid rendering over a
  canonical layout tree — refined here, not superseded), [ADR-0023](ADR-0023-layout-model-and-cross-host-parity.md)
  (layout model and cross-host parity — unchanged), [ADR-0005](ADR-0005-error-handling-model.md)
  (abort semantics), [ADR-0020](ADR-0020-erased-escaping-closures.md) (erased `Handler<E>`
  dispatch ABI).
- **Design document:** `docs/ui/RENDERING_ARCHITECTURE.md`.
- **Report:** `reports/PHASE_09_9D_DESIGN_REPORT.md`.
- **Constraints:** `NON_FUNCTIONAL_REQUIREMENTS.md` NFR-LAY-01, NFR-LAY-02, NFR-A11Y-01,
  NFR-I18N-01/02, NFR-COR-03/05; `ROADMAP.md` gate 4; `COMPATIBILITY_STRATEGY.md` §3.
- **Still open after this ADR:** OQ-LAY-02 (text drawing obligation) and the new
  `OQ-RND-01`–`OQ-RND-10` recorded in `RENDERING_ARCHITECTURE.md` §13. No existing
  `OQ-UI-nn`/`OQ-LAY-nn` question is resolved here.

## Context

ADR-0008 chose **hybrid rendering** over one pure-CPU layout tree, and Phase 09 9C
implemented the producer side: a deterministic, integer-fixed-point Layout IR whose
geometry is bit-identical for identical inputs, with platform layout and text-metric APIs
forbidden (NFR-LAY-01/NFR-LAY-02). 9C leaves the rendering architecture deliberately
undecided (`LAYOUT_ENGINE.md` §1.3, OQ-LAY-15).

9D must now decide how geometry becomes pixels, events, and accessibility semantics.
Three decisions in the existing documents do not reach the level needed to build:

1. `UI_ARCHITECTURE.md` §3 names a "Positioned Scene Tree + Display List" but does not say
   what either contains, whether either is mutable, or how it relates to the Layout IR.
2. `UI_ARCHITECTURE.md` §4 and ADR-0008 name platform text stacks for text and native
   views for controls, while NFR-LAY-02 forbids platform layout/text metrics — the
   boundary between "painting glyphs" and "measuring glyphs" is unstated.
3. Nothing says where accessibility semantics, hit-testing identity, focus, and paint
   attributes live. The Layout IR carries geometry only, and 9D may not silently extend
   the 9C schema.

Two structural questions follow, each with credible alternatives:

- **Render tree shape:** reuse the Layout IR as the render tree, keep a mutable retained
  scene graph, or derive an immutable scene value per commit plus a display list.
- **Presentation split:** how much of each primitive is drawn by the engine versus hosted
  as a native platform view, without a native view ever determining geometry.

## Decision

1. **Render tree shape — a pure value, not a mutable tree.** Rendering adds two stages
   after layout: `build_scene(committed, LayoutIr, tokens, dir) -> Scene` and
   `emit_display_list(Scene, focus) -> DisplayList`. Both are pure functions; the scene
   is *pure retained* (a value held across frames for diffing, never edited in place).
   Platform handles live in the host keyed by `NodeId` and never enter the core model.
2. **One identity space.** Scene nodes are keyed by the 9C `NodeId`, which is the same
   identity as the runtime `Context`. The scene joins the committed tree (content,
   props, handlers) with the Layout IR (frames, clips, overflow) on that identity, and
   refuses a mismatched pair rather than rendering a mixed-era frame.
3. **Hybrid presentation with native leaf slots.** A primitive may be engine-painted or
   presented as a native platform view at an engine-computed frame
   (`PresentNativeLeaf`). Native leaves are presentation-only: they may not report a
   size, and the core never resizes geometry to accommodate a widget. Which primitives
   are native is left open (`OQ-RND-04`); text editing is expected to be native.
4. **Text drawing is delegated to a text port supplied by 9E, and text-bearing rendering
   is deferred to 9E.** The display list carries the layout-measured result with the text
   item. Whether the host *must* draw the engine's advances and breaks is OQ-LAY-02 and is
   **not** resolved here; 9D-impl ships a labelled structural mode (`TextPlaceholder`)
   until 9E exists.
5. **Paint is an opaque token reference.** The scene and display list carry token
   identities, never colour values. Theme/paint values are 9E's (`OQ-RND-01`); no
   source-level style vocabulary is invented, because the source language has none
   (`UI_LANGUAGE.md` §1.3).
6. **Semantics and interaction travel with the scene.** Accessibility semantics (role,
   label, state, focusability, focus order) and event-target declarations are attached to
   scene nodes, so dispatch and accessibility consume one structure. Platform mapping is
   9E/9G. Where the canonical a11y data belongs (Layout IR v2 vs beside it) stays open
   (`OQ-RND-02`) because NFR-A11Y-01 says "in Layout IR" and the 9C schema has no such
   fields.
7. **Parity is scoped, not weakened.** Layout geometry parity (NFR-LAY-01) is unchanged
   and required. Scene structure, order, and semantics are required to be identical for
   identical inputs. Visual and pixel parity are explicitly not promised (ADR-0008
   decision 3), native leaves are outside visual parity, and text is outside parity until
   9E and OQ-LAY-02 settle.

## Alternatives considered

| Alternative | Verdict | Reason |
|---|---|---|
| **Reuse the Layout IR as the render tree** | Rejected | It has no place for paint, semantics, interaction, focus, or native slots, and consumers would end up either duplicating it or mutating a schema 9D does not own (OQ-LAY-15). |
| **Mutable retained scene graph** (classic UI toolkit) | Rejected for the core | Diffing, golden testing, and determinism all become properties of mutation history rather than of values; the 9C-style byte-exact testing would not be available, and platform handles would drift into the core model. |
| **Immediate-mode only, no scene** (emit commands straight from the Layout IR each frame) | Rejected | No stable place for semantics, focus, or hit-test data; loses the ability to diff and to name a node in a diagnostic or a11y dump; makes the Phase 10 consumer model implicit. |
| **Only a display list, no separate scene value** | Rejected | The display list is inherently flattened and clipped; interaction and accessibility need the structural tree, and a11y order/parenting would have to be re-derived from paint order. |
| **Fully native control tree** (one platform view per element, frames passed in) | Rejected as primary | It keeps platform metrics one call away from geometry and depends on every widget honouring an external frame — unverifiable today and a standing NFR-LAY-02 hazard; it also cannot serve headless parity (`UI_ARCHITECTURE.md` §2). |
| **Fully custom GPU renderer** (Skia/Impeller/Vello) | Rejected for MVP 4 | Unchanged from ADR-0008: +5–15 MiB per ABI and a multi-year reimplementation of IME, autofill, a11y, and BiDi. The display-list model keeps this backend swappable later. |
| **Renderer measures text to place glyphs** | Rejected | Direct NFR-LAY-02 violation; text geometry comes from 9C's `TextMetrics` only. |

## Consequences

- **Positive.** Determinism and golden testing carry over from 9C to rendering: scene and
  display-list bytes can be compared across builds and hosts, and Phase 10 can diff them
  for SVG/TUI goldens. Platform code shrinks to a display-list consumer plus native-leaf
  hosting. Hit testing, dispatch, and accessibility all read one structure keyed by an
  identity that already exists, so no second identity space can drift. Native control
  choice becomes a per-primitive presentation decision instead of an architecture-wide
  bet, and the custom-GPU backend remains swappable.
- **Negative.** Two derived structures per commit (scene, display list) cost allocation
  and time that full-relayout MVP already accepts; incremental presentation needs a diff
  with an equivalence invariant (RND-INV-6) that must be tested. Native leaves complicate
  damage tracking and focus, and they sit outside visual parity, so an app that mixes
  native and painted primitives has a mixed visual story to explain. Nothing visible can
  be produced until 9E supplies paint values and text — the design unblocks structure,
  events, and semantics, not a finished screen.
- **Risks.** (a) A host could quietly let a native view resize, violating NFR-LAY-02; the
  contract forbids it and 9D-impl must test the rejection path. (b) `OQ-RND-05`
  (`TextField` value availability) may force a small 9B/9G interface addition; that is
  recorded rather than pre-empted. (c) `OQ-RND-02` may later move accessibility data into
  a Layout IR v2, which would make the semantic join partly redundant; the design isolates
  that join so it can be replaced.
- **Frozen stages.** No parser, sema, or HIR change; no new source property or builtin; no
  Layout IR schema change; no resolution of any existing open question.

## Verification obligations (for 9D-impl)

- Golden scene and display-list bytes for the 9C vectors V-LAY-A–D and for edge trees;
  identical bytes across debug and release builds.
- Scene frame agreement with the Layout IR for every node (RND-INV-3) and density
  independence of all scene/display-list fields (RND-INV-10).
- Clip intersection, culling, and hit-test exclusion under nested `Scroll`.
- `diff(prev, next)` applied incrementally equals a full rebuild (RND-INV-6).
- Dispatch reaches exactly the last committed handler once; unmounted targets are
  discarded; disabled targets are not dispatched.
- Semantic tree dumps: role, resolved label, state, focus order, and a diagnostic for an
  unlabelled interactive node.
- A code-review/review-test gate that stages ③④ make no platform call, read no `State<T>`,
  and read no clock or locale.
- An `InputMismatch` test proving a stale Layout IR produces no frame.
- No cross-host, pixel, or performance claim without a runner and measurements
  (`LAYOUT_ENGINE.md` §14.3, ADR-0014).
