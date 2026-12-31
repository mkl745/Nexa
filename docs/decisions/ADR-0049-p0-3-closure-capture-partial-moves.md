# ADR-0049: P0.3 — Partial (Static-Field) Moves Out of Closure-Environment Captures (13A)

- **Status:** Accepted for 13A-impl-3 / P0.3 only (2026-12-27), by owner
  authorization recorded in the 13A-impl-3 session brief. The Proposed →
  Accepted transition applies to this item only; ADR-0050 (P0.2) remains
  Proposed until its own 13A-impl session.
- **Date:** 2026-12-26
- **Status transition:** Proposed → Accepted (2026-12-27), by explicit owner authorization in the 13A-impl-3 session brief.
- **Decision owners:** Compiler Core and UI runtime maintainers
- **Related:** ADR-0036 (Accepted, P0.3 only), ADR-0037 (P1.1), ADR-0048 (P1.1 reinitialization), ADR-0047 (P0.1), ADR-0050 (P0.2); `docs/ui/STATE_MODEL.md`; `docs/specification/MEMORY_MODEL.md` §§1, 4; `reports/PHASE_10_5D_REPORT.md`; `reports/PHASE_12_12E_REPORT.md` §4; `docs/architecture/PHASE_13_13A_DESIGN.md`.

## Context

Phase 10.5d (ADR-0036) closed the one-shot leak for `UiStateSlot`
initializers, `State::with` and `State::update`: consumed closure
environments carry per-field `._ownedN` bits; complete capture moves clear
the bit; closure drop glue drops only still-owned captures; the environment
is dropped after freshness resolution / synchronous adapter return.

The one-shot contract is deliberately narrow: **a move rooted *inside* a
captured aggregate is rejected fail-closed with `E0920`** ("partial moves
from a closure-environment capture remain unsupported; move the complete
captured value instead"), and the MIR verifier keeps closure-environment
places out of the general P1.1 static-field move state machine
(`is_closure_capture_place`). 12E classifies P0.3 as **closed-with-evidence
(bounded) + fenced elsewhere**; the residual fence is exactly this
capture-partial-move case. This is the P0.3 debt remainder §5.13A names
("one-shot UI closures capture cleanup").

The shape being rejected is structurally identical to the one ADR-0037
already handles for ordinary owned locals: a move through statically named
`Field` projections rooted at an owned aggregate with no user-`Drop` in any
strict container. The only new element is the root: the hidden closure
environment object reached through `Deref` of the closure's environment
parameter.

## Decision

13A-impl-3 will extend the bounded one-shot cleanup to **partial moves
through static `Field` projections rooted at a closure-environment capture**:

1. **Moves.** A `Move` whose place is rooted at the closure environment
   (place projections `Deref(local = env-param) . Field(capture_index)` …)
   and whose remaining projections are all static `Field`s, and whose strict
   aggregate containers (the captured type's strict prefix, excluding the
   final value) lack user-defined `Drop`, is a **supported static-field
   partial move**. Whole-capture moves keep the existing clear-`._ownedN`
   behavior; a static-field sub-move clears the moved subtree's leaf bits
   (see 2).
2. **Codegen (`compiler/nexa-codegen-c/src/emit.rs`).** Generalize the
   per-capture `._ownedN` bit into per-**leaf** bits for captures whose type
   is an aggregate: one bit per drop-bearing leaf at static `Field` paths
   under each captured field. Construction sets all leaf bits; a complete
   capture move clears all of the capture's leaf bits; a static-field
   sub-move clears exactly the moved subtree's bits; closure drop glue
   (the generated closure destructor) drops only still-owned leaves, in
   declaration order, after which the environment continues to the existing
   post-adapter cleanup points (UiStateSlot freshness branch, with/update
   adapter completion). `PartialDropLeaf` bookkeeping already exists for
   locals; the same mechanism is reused for capture leaves, keyed by
   `(ClosureId, capture_index, leaf_path)`.
3. **Verifier (`compiler/nexa-mir/src/verify.rs`).** Places rooted at a
   closure-environment capture deref are lifted out of the
   `is_closure_capture_place` exclusion and handled by the **same**
   `consumed_paths` rules as ordinary owned locals (disjoint siblings,
   overlap/read-after-move rejection, conservative branch joins, whole-move
   remainder drop allowed). The pre-existing P0.1 match-only `VariantField`
   proof and all borrow exclusivity checks are unchanged.
4. **Reinitialization.** After an ADR-0048-style write reinitializes a
   moved capture-leaf (or the whole capture), the corresponding leaf bits
   are re-set. If ADR-0048 is not yet accepted when this debt is implemented,
   the reinitialization write stays fail-closed here (E0913) and is enabled
   only after ADR-0048 lands; do not implement a second, divergent reinit
   rule for captures.
5. **Gate narrowing.** The capture-partial-move `E0920` in `emit.rs` fires
   only for the *unsupported* remainder: `Index`, `Deref` (non-env),
   `VariantField`, user-`Drop` containers, borrowed-place capture roots.
   Borrowed capture roots (e.g. a captured `borrow String` view) remain
   non-movable. Moves of the **complete** captured value are unchanged from
   10.5d. The `E0920` diagnostic text is kept for the unsupported set.
6. **No other behavior change.** Persistent `Handler`/hook environments
   stay runtime-owned (ADR-0036 stands); State enum/interior-mutability
   gates stand; panic/abort exemption per `MEMORY_MODEL.md` §4 stands.

## Frozen-stage allowlist

**None.** `compiler/nexa-codegen-c/src/emit.rs` and
`compiler/nexa-mir/src/verify.rs` are not frozen under PD-11. This ADR
consumes **no** freeze lift. If the capture handling proves to require a
frozen-stage change (e.g. sema borrow-mode work), stop and amend this ADR
with exact files or mark P0.3 capture-partial-moves BLOCKED — never widen.

## Non-frozen allowlist (exact)

| Path | Authorized change |
|---|---|
| `compiler/nexa-codegen-c/src/emit.rs` | §Decision 2 and 5 only: per-leaf capture bits, narrowed `E0920` for unsupported capture roots |
| `compiler/nexa-mir/src/verify.rs` | §Decision 3 only: capture-rooted static paths enter the ordinary moved-path state machine; `is_closure_capture_place` narrowed accordingly; tests extended, not weakened |
| `compiler/nexa-codegen-c/tests/state_one_shot_cleanup.rs` | Add static-field capture-partial-move regressions; keep all existing tests (incl. `partial_moves_inside_nested_captures_remain_fenced` for the *unsupported* subset — retargeted, not deleted) |
| `docs/release/KNOWN_LIMITATIONS.md` | P0.3 entry only: lift the capture-partial-move boundary for the static shape set; retained boundaries restated |
| `reports/PHASE_13_13A_IMPL_3_REPORT.md` | Create the 13A-impl-3 report — normalized to the delivered path by the 13A closure session (owner decision, 2026-12-26); sub-allowlist description unchanged |

No other path is authorized. `MEMORY_MODEL.md` needs no normative change
(the move-place rules are already uniform); if the session finds wording
that misstates the new behavior, a *separate documentation ADR* must
authorize it — do not edit it here.

## Gate removals / narrowing

- The `E0920: partial moves from a closure-environment capture` diagnostic
  is **narrowed**, not removed: it no longer fires for the supported static
  shape set after the regression matrix passes; it remains for `Index`,
  `Deref`, `VariantField`, user-`Drop` and borrowed roots.
- No `E0920` State-enum/interior-mutability gate, State backstop, `E0801`,
  `E0913` (for unsupported projections), `E0201` or `E0412` is touched.
- Closure-capture places no longer bypass the ordinary moved-path verifier
  for the supported shapes; the bypass remains only for the unsupported
  shapes above.

## Verification and stop gate

13A-impl-3 may be reported `PASSED` only when all hold:

1. **Fail-before** recorded on the current tree: the new static capture
   sub-move fixture is rejected with the `E0920` capture diagnostic and/or
   reports an ASan/LSan leak — attributable to the unsupported partial-move
   path, not to an unrelated UI arena allocation (UI one-shot cases must run
   with LSan enabled, per ADR-0036 §5).
2. **Pass-after** at O0 and O2, ASan+UBSan with LSan: partial move out of a
   `String`/`Vec`/nested-struct capture leaves the capture's remaining
   leaves exact (custom `Probe` counters: remainder dropped exactly once,
   moved subtree exactly once by its destination), for fresh **and** skipped
   `UiStateSlot` initializers, `State::with` and `State::update`, early
   return paths, and nested captures.
3. Moved subtree forwarded onward (moved into a result/local/`State::set`)
   is not dropped by the environment; remaining captures are released; the
   environment itself is released exactly once by the existing one-shot
   cleanup.
4. Negative matrix green and unchanged in strength: `Index`/`Deref`/
   `VariantField`/user-`Drop` partial capture moves still `E0920`; reads of
   moved subtrees still rejected; borrowed capture roots still immovable;
   persistent Handler/hook environments still runtime-owned until their
   existing release path and dropped exactly once.
5. ADR-0048 ordering respected: capture reinitialization either depends on
   ADR-0048 (if accepted) or stays fail-closed here; no divergent reinit
   semantics introduced.
6. Both baselines re-verified (1.97.0: 1,248/0/128; 1.100.1: 1,318/0/164,
   doctests included) or an explained per-suite delta; no test weakened,
   deleted or quarantined; no frozen-stage path in the diff.

## Revisit criteria

- If supported-shape detection needs frozen sema/HIR work ⇒ amend with
  exact files or mark the sub-item BLOCKED-PD-11; the bounded 10.5d contract
  is retained unchanged in that case.
- If capture `VariantField` partial moves are ever to be supported ⇒ new
  ADR; this one does not enable them.
- Whole-capture moves stay exactly as ADR-0036; no regression of the 10.5d
  matrix is acceptable.

## Non-claims

- No general closure-call ownership claim (that is ADR-0050's bounded
  generalization, still not a Rust-equivalence claim).
- No claim about persistent Handler/hook environments beyond their existing
  runtime-owned release path.
- No PD-2/"memory-safe" wording upgrade is authorized here.
