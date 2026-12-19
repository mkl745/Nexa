# ADR-0027: Semantics IR Beside the Layout IR, and the NFR-A11Y-01 Wording Revision

- **Status:** **Proposed** — design recorded 2026-12-19 (Phase 09 9E); acceptance pending a
  user decision. No implementation is started.
- **Date:** 2026-12-19
- **Resolves:** **OQ-RND-02** (does accessibility data live in the Layout IR or beside it?).
  Also resolves OQ-RND-03 (derived focus order), OQ-RND-08 (role vocabulary), and OQ-RND-09
  (font scale versus metrics identity) at the model level; those ride on ADR-0025 and this
  record.
- **Revises:** `NON_FUNCTIONAL_REQUIREMENTS.md` NFR-A11Y-01 **wording only** (location of the
  data; the requirement is unchanged in substance).
- **Related:** ADR-0023 (layout schema ownership), ADR-0024 (scene/display list — semantics
  already attached to scene nodes), ADR-0025 (metrics identity, used by the font-scale rule),
  ADR-0026 (theme tokens, used by contrast/high contrast).
- **Design documents:** `docs/ui/ACCESSIBILITY.md`, `docs/ui/RENDERING_ARCHITECTURE.md` §9.
- **Report:** `reports/PHASE_09_9E_DESIGN_REPORT.md`.

## Context

NFR-A11Y-01 requires that "every interactive UI node **in Layout IR** MUST carry optional/defaulted
semantic role, label, state (`checked`/`disabled`/`expanded`), and focus order".

The 9C v1 Layout IR has no such field: `LayoutBox` is `{ node, kind, frame, clip, overflow,
children }` plus an envelope of `model_version`, `viewport`, `metrics`, `root`
(`runtime/nexa-ui/src/layout/ir.rs`). It is deliberately a geometry model
(`LAYOUT_ENGINE.md` §1.1, §4.2), and OQ-LAY-15 (resolved) makes 9C the schema owner while 9D
and Phase 10 must consume it losslessly and change it only with a documented reason and a
versioning decision.

9D therefore kept semantics out of the IR and put them beside it, keyed by `NodeId`, and
recorded the conflict honestly as OQ-RND-02 rather than editing either the schema or the
requirement. 9E now has to settle it, because the accessibility model, its versioning, and
its tests all need a home.

Three placements are credible:

1. Extend the Layout IR to a v2 with an `a11y` field per node (what the original wording
   implies).
2. A sibling, separately versioned **Semantics IR** keyed by the same `NodeId`, produced by a
   pure function from the committed tree (plus focus and the metrics/theme identity).
3. Platform-side only: derive semantics inside 9G for each platform.

## Decision

1. **Accessibility data lives in a Semantics IR (v1) beside the Layout IR, keyed by the same
   `NodeId`.** It is produced by `build_semantics(committed, layout_ir, dir, focus,
   metrics_id) -> SemanticsIr`, a pure function, and it is a value like the Scene and display
   list (ADR-0024). Schema in `docs/ui/ACCESSIBILITY.md` §3.
2. **The Layout IR is not modified.** `model_version` stays 1, `LayoutBox` gains no field, the
   V-LAY-C golden JSON bytes are unaffected, and the Phase 10 schema-freeze gate (`ROADMAP.md`
   gate 4) keeps its current subject.
3. **NFR-A11Y-01 is reworded, not weakened.** "…in Layout IR…" becomes "…in the Semantics IR
   keyed by that node's Layout IR identity…". Completeness (role, label, state, focus order)
   and the platform-mapping obligation are unchanged, and the revision is annotated in the
   requirement with its date and rationale.
4. **The model is derived by default, and closed by construction.** Roles come from element
   kind, labels from existing props (`a11y_label` → `label`/`placeholder`/content), state from
   committed props plus the focus input, and focus order from the committed preorder. Missing
   labels and unknown kinds are diagnostics, not silence.
5. **Focus order is derived, not declared** (OQ-RND-03): preorder over focusable nodes, the
   same order as paint and semantics. A source-level focus-order property would be an additive
   §4.7 + sema change and is not proposed (OQ-A11Y-01).
6. **The role vocabulary is a closed v1 set** (OQ-RND-08): `button`, `text_input`, `text`,
   `heading`, `image`, `scroll_view`, plus a reserved `container` that no primitive can emit
   today. Adding a role is an additive Semantics IR version change; the platform projection is
   9G's.
7. **Font scale selects a metrics table** (OQ-RND-09): it changes `metrics_id` and relays out,
   rather than scaling at paint time, so frames stay authoritative and any parity claim names
   the scale it used. Theme and contrast changes are paint-only.

## Alternatives considered

| Alternative | Verdict | Reason |
|---|---|---|
| **Layout IR v2 with an `a11y` field per node** | Rejected for MVP 4 | It is a 9C-owned schema change with a version bump, golden-byte churn (V-LAY-C asserts exact JSON), Phase 10 consumer impact, and a coupling between geometry versioning and a11y-model versioning that would force a schema bump every time the role vocabulary grows. Viable later; nothing here blocks it. |
| **Semantics only inside the 9D Scene, no separate IR** | Rejected | The scene is a presentation value; the accessibility model needs to be versioned, dumped, and golden-tested independently of paint and ordering, and phase 10 preview/agent consumers need a semantic projection without a renderer. Keeping a pruned IR gives both. |
| **Platform-side derivation only (9G per platform)** | Rejected | Each platform would re-derive labels/roles from props and could diverge; nothing would be testable headlessly; NFR-A11Y-01's "every node carries …" would have no single owner. |
| **Keep the NFR wording and treat "Layout IR" as "layout result" informally** | Rejected | Silent reinterpretation of a normative requirement is exactly what NFR-COR-05 and the project's honesty rules forbid; the wording change is small and explicit. |
| **Derive focus order from geometry (top-to-bottom, left-to-right)** | Rejected | Geometry-dependent order changes with RTL mirroring and with reflow at larger font scales, and would reorder a logical tree into a visual one unpredictably. Preorder is stable, deterministic, and matches paint order. |

## Consequences

- **Positive.** Geometry keeps one schema and one owner; accessibility versions independently;
  the model is testable headlessly (golden dumps) with no device, which matters because no
  Android/iOS runner exists. The requirement's substance is preserved and its wording becomes
  true again. The semantics join on `NodeId` is cheap and already exercised by 9D's scene.
- **Negative.** Two structures keyed by one identity must stay consistent; a mismatch is a
  bug class that needs an invariant and a test (A11Y-INV-2). A future Layout IR v2 with a11y
  fields would make part of this redundant (the Semantics IR would then project from the IR
  rather than from the committed tree), and that migration is extra work.
- **Limitations recorded, not hidden.** No source property for role, heading level, focus
  order, hint, live region, or checked/expanded exists (OQ-A11Y-01); `TextField` cannot be
  disabled and its value source is open (OQ-A11Y-02, OQ-RND-05); focus restoration on unmount
  is unspecified (OQ-A11Y-03); no platform behaviour is verified (OQ-A11Y-05).
- **Frozen stages.** No parser, sema, or HIR change; no new property; no Layout IR change.

## Verification obligations

- Golden Semantics IR dumps for a fixture tree, byte-identical across runs and builds.
- Every semantic node id exists in the scene and the Layout IR; no synthetic ids.
- Every interactive node has a role and non-empty label, or a diagnostic.
- Semantic preorder equals paint order; `focus_order` is strictly increasing over focusable
  nodes.
- Focus/theme changes leave scene and display-list geometry byte-identical; font-scale changes
  alter `metrics_id` and re-run layout.
- `NON_FUNCTIONAL_REQUIREMENTS.md` NFR-A11Y-01 text matches the reworded form exactly (a
  documentation test of the requirement's location wording, so the repo cannot drift back).

## Addendum (2026-12-19, Phase 09 9E-followup): which fields are in MVP 4

The 9E-design report recorded a finding this ADR left implicit: several fields in the Semantics
IR have **no source trigger**. `UI_LANGUAGE.md` §4.7 provides `a11y_label` only, so `checked`,
`expanded`, `busy`, `hint`, live regions, heading levels above 1, and a disabled `TextField`
cannot be produced by any MVP 4 program. Two options were on the table:

- **(a)** add an additive `UI_LANGUAGE` a11y property set (a §4.7 increment: parser, sema, and
  probably HIR lowering — all frozen, needing explicit approval);
- **(b)** keep the IR as designed and mark those fields **not MVP 4** with revisit criteria.

**Decision: (b).** `docs/ui/ACCESSIBILITY.md` §3.5 now carries the per-field scope table
(status, why there is no trigger, revisit criteria, and the approval gate), and
`NON_FUNCTIONAL_REQUIREMENTS.md` NFR-A11Y-01 gains a dated MVP 4 scope note. The decision does
not change this ADR's model: the fields stay in the schema so it does not churn when a trigger
arrives, and they are always absent rather than guessed. It does not weaken NFR-A11Y-01 —
every node the MVP 4 vocabulary can express still carries role, label, state, and focus order.
Option (a) is recorded as the deferred increment of record; nothing in the parser, sema, or HIR
is touched, and none of its semantics are invented here.
