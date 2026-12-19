# ADR-0023: Layout Model and Cross-Host Layout Parity

- **Status:** Proposed (design, Phase 09 9C). Acceptance is a user decision.
  Not yet implemented.
- **Date:** 2026-12-19
- **Related:** ADR-0008 (hybrid rendering, pure-CPU layout), `UI_LANGUAGE.md`
  §§1.2, 4.7, `UI_ARCHITECTURE.md` §§3–4, `NON_FUNCTIONAL_REQUIREMENTS.md`
  NFR-I18N-01, NFR-I18N-02, NFR-LAY-01, NFR-LAY-02, ADR-0014 (no desktop proxies
  for Android metrics), ADR-0005 (abort on unhandled panic).
- **Design document:** `docs/ui/LAYOUT_ENGINE.md`.
- **Does not resolve:** OQ-LAY-01 (text-metrics source), OQ-LAY-02 (host text
  rendering), OQ-LAY-04 (sizing vocabulary), and the other OQ-LAY items.
  OQ-UI-20 and OQ-UI-21 stay OPEN.

## Context

The layout engine is the first Phase 09 component with no existing
implementation. Three existing decisions constrain it, and they point in
compatible directions:

1. ADR-0008 decides "one pure-CPU Flexbox/Stack/Logical-RTL layout tree" for
   Android, TUI, SVG and Web.
2. `UI_ARCHITECTURE.md` §4 names the model "Flexbox + Stack + Padding/Gap +
   Logical Constraints (modeled on Taffy's well-studied layout algorithm)" and
   requires "identical geometry inputs".
3. The source language provides only `gap`, `padding`, `align`, `axis`, and
   `Spacer.size` (`UI_LANGUAGE.md` §4.7). Its `Column` and `Row` have no
   flexible sizing.

The brief adds a parity requirement that the existing docs do not record:
iOS and Android must produce the same layout result, and layout must not
delegate to platform-native engines. Two decisions follow from it: the model,
and how the engine is implemented. Each has credible alternatives.

## Decision

1. **Model.** A restricted **flex-like box model**: linear flow (`Column`,
   `Row`) with `gap`, uniform `padding`, cross-axis `align`; overlay (`Stack`);
   and a clipping `Scroll` with its geometry defined. Sizing is two-pass,
   measure then arrange, under min and max constraints. Flow is logical, and
   inline mirroring is a rule of the model (`LAYOUT_ENGINE.md` §6).
   No flex-grow, shrink, fill, or justify is included in the first increment.
   Those are added only as recorded §4.7 changes (OQ-LAY-04).
2. **Implementation.** The engine is **written in-house** as a pure function.
   It is not a platform layout engine, and it is not a new external dependency.
3. **Arithmetic.** Geometry uses **integer fixed-point** (`LU` = 1/64 dp,
   `i32`, `i64` intermediates, checked). No floating-point arithmetic occurs
   after the exact `F32` conversion. Rounding is round-half-to-even on
   conversion and floor on division. *[Proposed; scale 1/64 is a design
   parameter.]*
4. **Parity.** Geometry is bit-identical across hosts for identical inputs
   (NFR-LAY-01). Platform layout and platform text-layout APIs are forbidden in
   the geometry path (NFR-LAY-02).

## Alternatives considered

| Alternative | Verdict | Reason |
|---|---|---|
| **Vendor Taffy** (Rust flexbox solver) | Rejected for MVP, revisitable | Taffy computes in `f32` with full CSS flexbox semantics. Bit-identical output across Android and iOS toolchains would need an audit of floating-point contraction and every build flag. The workspace dependency table (`Cargo.toml` `[workspace.dependencies]`) contains only path entries, so this would be the first registry dependency in the workspace table. Its surface would far exceed the §4.7 property set. |
| **Full CSS flexbox** | Rejected | Adds grow, shrink, basis, wrap, and order, none of which the spec defines. Scope creep without evidence. |
| **Constraint solver** (Cassowary-style) | Rejected | Iterative and order-sensitive. Harder to guarantee determinism and to explain a result. The spec has no constraint vocabulary. |
| **Grid** | Deferred | No grid primitive exists in §4.7. Additive later if specified. |
| **Platform-native layout** (Android `ConstraintLayout`/Compose, iOS Auto Layout) | **Rejected** | Directly violates NFR-LAY-01. Parity cannot hold across two platform engines. |
| **Simulated or SVG-proxy geometry** | Rejected for the normative path | ADR-0014 rejects proxies for Android metrics. Simulated widths may only appear in a labelled preview (`STATE_MODEL.md` §16). |
| **Floating-point layout** | Rejected | Parity risk from FMA contraction and toolchain differences. Integer arithmetic removes the risk by construction. |

## Consequences

- **Positive.** Parity is a structural property of the design, not a test
  outcome. The model is small enough to specify fully, test exhaustively, and
  keep identical across hosts. The output is a pure value, which suits
  incremental relayout later (INV-11).
- **Negative.** No flexible sizing in the first increment. Layouts that need
  proportional space must wait for OQ-LAY-04. The in-house implementation is
  real work and must match the written rules exactly.
- **Blocking.** Text-bearing parity is blocked on **OQ-LAY-01**. Without a
  decided metrics source, text geometry cannot satisfy NFR-LAY-01. The
  structural parity of the box model is not blocked by it.
- **Platform scope.** iOS parity is specified, not verified. iOS is Tier 3
  (`COMPATIBILITY_STRATEGY.md` §3). Verification is deferred until an Apple
  runner exists. No iOS UI guarantee is made (`PRODUCT_VISION.md` §7).
- **Frozen stages.** No change to parser, sema, or HIR. No new builtin.

## Verification (required before acceptance)

- Hand-derived vectors `V-LAY-A`–`V-LAY-D` (`LAYOUT_ENGINE.md` §13.4) become golden
  tests.
- Property tests for INV-3 through INV-7 and INV-9.
- Byte-identical output across at least two build configurations of the same
  host before any cross-platform claim.
