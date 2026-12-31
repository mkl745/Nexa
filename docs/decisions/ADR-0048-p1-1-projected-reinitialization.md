# ADR-0048: P1.1 — Projected Reinitialization of Moved Static Aggregate Paths (13A)

- **Status:** Accepted for 13A-impl-2 / P1.1 only (2026-12-27), by owner
  authorization recorded in the 13A-impl-2 session brief. The Proposed →
  Accepted transition applies to this item only; ADR-0049 (P0.3) and
  ADR-0050 (P0.2) remain Proposed until their own 13A-impl sessions.
- **Date:** 2026-12-26
- **Status transition:** Proposed → Accepted (2026-12-27), by explicit owner authorization in the 13A-impl-2 session brief.
- **Decision owners:** Compiler Core maintainers
- **Related:** ADR-0034, ADR-0037, ADR-0038, ADR-0040, ADR-0047, ADR-0049; `docs/compiler/CORE_DEBT_PLAN.md` §3.2, §3.3, §4 step 4, §5; `docs/specification/MEMORY_MODEL.md` §§1, 4; `reports/PHASE_10_5E_REPORT.md`, `reports/PHASE_10_5F_REPORT.md`; `reports/PHASE_12_12E_REPORT.md` §4; `docs/architecture/PHASE_13_13A_DESIGN.md`.

## Context

P1.1 (Phase 10.5e / ADR-0037) closed the partial-move/remainder family for
**reads and whole-local remainder drops**: static `Field` paths rooted in
non-`Drop` struct/tuple locals are tracked by the MIR verifier
(`values_paths`/`consumed_paths`), disjoint siblings remain usable, branch
joins conservatively union may-be-moved paths, and the C backend drops only
still-owned leaves.

The debt is **not** fully closed: **writes to a moved path are rejected
fail-closed today**, including the write that would *reinitialize* the moved
path:

- Verifier: a place overlapping a `consumed_paths` entry is rejected
  (`use or drop of … overlaps previously moved path …`, `E0913` for static
  overlap; `E0915` when a dynamic/dereference projection is involved).
  `rejects_write_overlapping_a_moved_static_field` pins this behavior.
- `docs/specification/MEMORY_MODEL.md` and `docs/compiler/CORE_DEBT_PLAN.md`
  §3.2 require the opposite end-state for the supported shapes: **assignment
  to a path must reinitialize that path and update the drop state**, and a
  whole-value reinitialization may restore the aggregate when all subpaths
  become valid.
- ADR-0037 and ADR-0038 deliberately excluded reinitialization
  ("rejected writes overlapping a moved path"; "moved/uninitialized targets
  are not reinitialized"). This ADR is the authorization for exactly that
  exclusion, narrowed to the same static-path shape set the P1.1 proof
  already covers.

Everything else about P1.1 remains as bounded in 10.5e: dynamic
index/dereference partial moves, moves from borrowed places, moves through
user-`Drop` containers, and enum `VariantField` projections (outside the
match-only P0.1 proof) stay **rejected**.

## Decision

13A-impl-2 will implement **projected reinitialization** for the supported
shape set only:

1. **Shape set (mirrors ADR-0037's static rule).** A write (`Assign`) whose
   destination place consists solely of static `Field` projections, whose root
   is an initialized-or-partially-moved owned struct/tuple local or a `take`
   parameter, and whose strict aggregate containers (every `Field` step except
   the final segment, and the root when it is itself a strict container of the
   written path) have **no user-defined `Drop` implementation**, is a
   **reinitialization**, not an overlapping access.
2. **Verifier semantics (`compiler/nexa-mir/src/verify.rs`).** Split the
   overlap rule into three cases:
   - *Full overwrite / redefinition:* the write place **is** a consumed path
     (same root, same projections, identical length), **or** the write place
     is a strict prefix of a consumed path (e.g. `holder = …` after
     `holder.name` was moved — the whole local is overwritten), **or** the
     write place is the root local and the RHS is a whole-value of the same
     type. In these cases the write **removes the covered paths from
     `consumed_paths`** (paths covered = the write place and all consumed
     paths having it as a prefix). Post-write the path is initialized.
   - *Partial overlap:* the write place strictly overlaps a consumed path
     without covering it (e.g. writing `h.a.x` when `h.a` as a whole was
     consumed, or writing `h.a` when only `h.a.x` was consumed) — **rejected
     unchanged** (`E0913` static, `E0915` dynamic/deref). Reinitializing one
     leaf of a moved composite subtree is not supported.
   - *Unchanged:* dynamic `Index`, `Deref` (non-shared), `VariantField`
     projections in the write or in the consumed path — **rejected
     unchanged**. The canonical drop-free `for`-iteration compatibility
     pattern is untouched.
3. **Lowering (`compiler/nexa-mir/src/lower.rs`).** `Assign` to such a place
   evaluates the RHS once and stores; **no old-value drop is synthesized for
   the moved leaves** (they are already consumed), and the
   still-initialized remainder of the destination path is dropped before the
   store — see (4). Where lowering currently declines to lower a write
   overlapping a consumed path, accept it under the rule above; the exact
   site(s) are confirmed in-session against the verifier's acceptance set.
4. **Codegen (`compiler/nexa-codegen-c/src/emit.rs`).** On a
   reinitializing write: (a) drop the still-owned leaves of the written path
   using the existing typed leaf helpers (exactly the `MEMORY_MODEL.md` §4
   order, declaration-order leaves), (b) store the new value, (c) set **all**
   per-leaf `_owned*` bits under the written path to owned, clearing the
   stale moved state. The bits are internal C-backend bookkeeping; the
   Nexa/runtime ABI is unchanged. Async frames apply the same rule on the
   cancellation-resume path.
5. **Branch joins.** A path reinitialized on one edge and still consumed on
   another remains consumed at the join (existing conservative union); a use
   of it on the un-reinitialized edge is rejected. Loop fixed-point
   semantics unchanged.

### Interaction with P1.2 (10.5f / ADR-0038)

ADR-0038's *old-value-drop-before-write* contract is unchanged and remains
the rule for **still-initialized** targets. This ADR adds the complementary
contract for **already-moved** targets: there is no old value to drop leafwise
for the moved subtree — only the still-owned remainder is dropped before the
store. The two compose; neither supersedes the other. `rejects_projected_reassignment_without_preceding_drop`
and `rejects_drop_bearing_dynamic_index_reassignment` stay valid negatives.

## Frozen-stage allowlist

**None.** `compiler/nexa-mir/src/lower.rs`, `compiler/nexa-mir/src/verify.rs`
and `compiler/nexa-codegen-c/src/emit.rs` are **not** in the frozen set
(`compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir` are
frozen under PD-11). This ADR consumes **no** freeze lift. If implementation
proves a frozen-stage change (sema/HIR/parser) is required, stop and amend
this ADR with the exact file and change, or record P1.1 reinitialization as
BLOCKED — never widen silently.

## Non-frozen allowlist (exact)

| Path | Authorized change |
|---|---|
| `compiler/nexa-mir/src/verify.rs` | §Decision-2 only: split the overlap rule; keep every other diagnostic, constant and proof unchanged (`E0913`, `E0915`, `VariantField` match-only proof, `ownership_path_tests` harness extended, not weakened) |
| `compiler/nexa-mir/src/lower.rs` | §Decision-3 only: accept/emit reinitializing `Assign` under the rule; no other lowering paths touched; MIR IR (`ir.rs`) unchanged |
| `compiler/nexa-codegen-c/src/emit.rs` | §Decision-4 only: reinitializing-write emission (drop still-owned leaves → store → set leaf bits; async-frame parity) |
| `compiler/nexa-codegen-c/tests/partial_move_cleanup.rs` | Add reinitialization regressions (§Verification); existing tests unchanged |
| `compiler/nexa-mir/src/verify.rs` (test module) | Add accept/reject unit tests for the three overlap cases |
| `docs/release/KNOWN_LIMITATIONS.md` | P1.1 entry only: lift the "reassignment does not reinitialize a moved/uninitialized projected path" boundary for the static shape set; state retained boundaries (dynamic/index/deref/`VariantField`/user-`Drop`/partial overlap) |
| `docs/specification/MEMORY_MODEL.md` | §1/§1.1 additive note only: static projected reinitialization is verified; normative text and §4 unchanged |
| `reports/PHASE_13_13A_IMPL_2_REPORT.md` | Create the 13A-impl-2 report — normalized to the delivered path by the 13A closure session (owner decision, 2026-12-26); sub-allowlist description unchanged |

## Gate removals / narrowing

- The **blanket write-overlap rejection** in the verifier is narrowed, not
  removed: `rejects_write_overlapping_a_moved_static_field` is superseded by
  the new accept/reject matrix and must be rewritten in-place to the new
  semantics (this test is *updated*, never weakened to deletion).
- The dynamic/dereference/`VariantField`/user-`Drop`/partial-overlap write
  rejections **stay** (`E0913`/`E0915`).
- No `E0920`, `E0801`, `E0201`, `E0412` gate is touched. The State backstop
  stays. The P1.1 `State::set`/`replace` partial-move fence was already
  lifted in 10.5e and is unaffected.

## Verification and stop gate

13A-impl-2 may be reported `PASSED` only when all hold:

1. **Fail-before** recorded: the new reinitialization regression(s) rejected
   by the current writer-overlap rule (compile/verifier diagnostic captured),
   attributable to the missing reinit semantics — not link or environment
   failure.
2. **Pass-after** at O0 and O2, ASan+UBSan with LSan: whole-local overwrite
   after partial move drops the still-owned remainder exactly once and the new
   value's leaves exactly once on scope exit; projected overwrite of a moved
   leaf (e.g. `holder.name = String::from(…)` after `let s = holder.name`)
   drops the new value exactly once; sibling field use unaffected; async-frame
   cancellation parity fixture passes; branch-join fixture: one edge
   reinitializes, other edge does not — read on the un-reinitialized edge is
   rejected.
3. Negative matrix retained and green: dynamic index write into moved
   aggregate rejected; write overlapping moved path partially rejected;
   `VariantField` write rejected; path through user-`Drop` container rejected;
   read-after-move still rejected; borrow-overlap still rejected.
4. `partial_move_cleanup.rs` remainder matrix unchanged and green;
   `ownership_path_tests` total grows only by additions; no test weakened or
   quarantined.
5. Both baselines re-verified at the session head (1.97.0: 1,248/0/128;
   1.100.1: 1,318/0/164, doctests included) or an explained per-suite delta;
   unexplained mismatch blocks completion.
6. No frozen-stage path in the diff; `KNOWN_LIMITATIONS.md` diff confined to
   the P1.1 entry.

## Revisit criteria

- If the write rule needs sema/HIR support (e.g. for drop-flag emission of a
  user-`Drop` root) ⇒ amend with exact frozen files or BLOCKED; PD-11 stays.
- If reinitialization is ever wanted for enum `VariantField` remainders or
  dynamic indices ⇒ new ADR; this ADR does not enable them.
- Revisit PD-2 wording only via a separate owner PD amendment covering P1.1.

## Non-claims

- No dynamic-index/dereference/`VariantField` reinitialization is claimed.
- No whole-program move-path proof beyond static `Field` paths is claimed;
  the MIR verifier is a lowering-time checker, not a formal soundness proof.
- No PD-2/"memory-safe" wording upgrade is authorized here; panic/abort
  cleanup remains exempt per `MEMORY_MODEL.md` §4.
