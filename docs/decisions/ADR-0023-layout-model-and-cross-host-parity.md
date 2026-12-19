# ADR-0023: Layout Model and Cross-Host Layout Parity

- **Status:** Accepted as-is (approved 2026-12-19, Phase 09 9C).
  The model and arithmetic decisions are accepted; implementation follows the
  fixed-size Spacer overflow rule recorded in `LAYOUT_ENGINE.md` §§7.3.1, 7.5,
  and INV-3.
- **Date:** 2026-12-19
- **Related:** ADR-0008 (hybrid rendering, pure-CPU layout), `UI_LANGUAGE.md`
  §§1.2, 4.7, `UI_ARCHITECTURE.md` §§3–4, `NON_FUNCTIONAL_REQUIREMENTS.md`
  NFR-I18N-01, NFR-I18N-02, NFR-LAY-01, NFR-LAY-02, ADR-0014 (no desktop proxies
  for Android metrics), ADR-0005 (abort on unhandled panic).
- **Design document:** `docs/ui/LAYOUT_ENGINE.md`.
- **Resolved alongside acceptance:** OQ-LAY-01 (embedded HarfBuzz target in 9E;
  deterministic Latin-only stub in 9C), OQ-LAY-05 (absent alignment = Start;
  unbounded Stretch = content cross), OQ-LAY-09 (gap/padding defaults = 0;
  Stack children at top-start), and OQ-LAY-15 (9C producer / 9D consumer).
- **Still open:** OQ-LAY-02 (host text rendering), OQ-LAY-03, OQ-LAY-04,
  OQ-LAY-06–08, and OQ-LAY-10–14. OQ-UI-20 and OQ-UI-21 stay OPEN.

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
4. **Parity.** Box-model geometry is bit-identical across hosts for identical
   inputs (NFR-LAY-01), and platform layout/text-layout APIs are forbidden in
   the geometry path (NFR-LAY-02). NFR-LAY-01 applies unconditionally in 9C;
   production text-geometry parity is pending 9E and is not claimed by the 9C
   stub.
5. **Text metrics.** The production target is one shared embedded HarfBuzz
   shaper and bundled metrics/font table in 9E. 9C uses a deterministic
   ASCII-Latin-only `TextMetrics` stub, identified as `nexa-latin-stub/v1`;
   this is an interface/test implementation, not a production font or a
   resolution of text shaping and BiDi policy (OQ-LAY-07 remains open).

## Layout IR producer/consumer boundary

9C is the producer and version owner of the canonical in-memory Layout IR
schema (§4.3 of `LAYOUT_ENGINE.md`). 9D and Phase 10 are consumers and must
preserve the schema losslessly. A 9D schema change requires a documented reason
and versioning decision. This boundary note does not choose whether 9D renders
with custom, native, or hybrid controls.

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
- **Text limitation.** OQ-LAY-01 is resolved to the embedded-HarfBuzz target
  in 9E. The 9C Latin stub does not establish production text-geometry parity;
  that portion of NFR-LAY-02 is pending 9E. NFR-LAY-01 box-model parity is
  unconditional in 9C.
- **Fixed-size overflow rule (approved after clarification).** V-LAY-C takes
  precedence for `Spacer(Some(s))`: its actual main-axis constraint is tight
  (`min = max = s`) and it retains that extent even when it exceeds its flow
  parent's maximum. The parent clamps its own frame and reports `overflow =
  true`; when parent overflow is false, fixed child extents fit the parent
  content bound. See `LAYOUT_ENGINE.md` §§7.3.1, 7.5, INV-3.
- **Layout IR.** 9C produces and versions the schema; 9D/Phase 10 consume it.
  No rendering approach is selected here.
- **Platform scope.** iOS parity is specified, not verified. iOS is Tier 3
  (`COMPATIBILITY_STRATEGY.md` §3). Verification is deferred until an Apple
  runner exists. No iOS UI guarantee is made (`PRODUCT_VISION.md` §7).
- **Frozen stages.** No change to parser, sema, or HIR. No new builtin.

## Implementation verification obligations

- Test the resolved fixed-size Spacer overflow rule in §7.3.1/INV-3 together
  with the parent overflow flag and non-overflow constraint case.
- Hand-derived vectors `V-LAY-A`–`V-LAY-D` (`LAYOUT_ENGINE.md` §13.4) become golden
  tests.
- Property tests for INV-3 through INV-7 and INV-9.
- Byte-identical output across at least two build configurations of the same
  host before any cross-platform claim.
