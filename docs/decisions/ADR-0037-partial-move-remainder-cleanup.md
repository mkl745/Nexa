# ADR-0037: Partial-Move Remainder Cleanup for Static Aggregate Paths (P1.1)

- **Status:** Accepted for Phase 10.5e / P1.1 only (2026-12-19)
- **Date:** 2026-12-19
- **Decision owners:** Compiler Core maintainers
- **Related:** ADR-0034 (P0.1 only), ADR-0035 (P0.2 only), ADR-0036 (P0.3 only); `docs/compiler/CORE_DEBT_PLAN.md` §1 items 4–5, §§2–5; `reports/PHASE_09_9B1E_IMPL_A_REPORT.md` §4.6; `docs/specification/MEMORY_MODEL.md` §§1, 4.

## Context

P1.1 is the partial-move/remainder-cleanup debt, separate from P1.2 owned
reassignment. MIR represents places with `Field`, `VariantField`, `Index`, and
`Deref` projections, but its general initialization state is per local. A move
such as `holder.name` can therefore leave the root `holder` considered
initialized. C cleanup can subsequently drop the moved String through the
aggregate and again through its new owner. The historical
`Holder { name: String }` reproducer is recorded in the 9B.1e report.

The current C backend also fails closed for a partial-move operand to
`State::set`/`State::replace` with E0920. That fence is a P1.1 workaround, not
a fix for ordinary partial moves. It must remain until the ownership tracking
and remainder cleanup below pass. P1.2's initialized-value overwrite cleanup
is independent and is not authorized here.

P0.1's enum-match path rules and P0.3's closure-environment capture flags are
separate ownership mechanisms. Neither ADR-0034, ADR-0035, nor ADR-0036 is
carried forward as a P1.1 freeze approval. This ADR is the complete new P1.1
authorization.

## Decision

Implement path-aware move validation and remainder cleanup for an owned
struct/tuple local or `take` parameter when the moved path consists only of
statically named `Field` projections. The root and every strict aggregate
container along the path must not have a user-defined `Drop` implementation.
Nested structs/tuples are supported. A whole field may itself be an enum,
array, vector, box, or another owning type and may be moved as a whole. Partial
user-visible partial moves through indices and dereferences, and moves from
closure-environment captures, remain fail-closed. Preserve the existing
compiler-generated owned `for` iteration over drop-free indexed elements as a
separate compatibility pattern: it is accepted only when MIR has the canonical
induction-local, `Len`-bounded, increment-by-one loop shape, and the indexed
element needs no drop glue. This is not general dynamic-index move support and
authorizes no dynamic-index remainder cleanup, overlap tracking, or projected
write/reinitialization. Preserve the existing P0.1 match-only `VariantField`
proof unchanged; extending general partial moves through enum variants is
outside this ADR.

The MIR verifier will track moved field paths in addition to root-local
initialization. Accesses that overlap a moved path are rejected while disjoint
sibling fields remain usable. Compiler-generated whole-local scope cleanup is
allowed after a partial move and means "drop the remaining initialized parts";
it must not be diagnosed as an access to the moved field. At branch joins,
may-be-moved paths are conservatively unioned, so a possibly moved path cannot
be read. Writes to a path recorded as moved remain rejected. This ADR adds no
projected reinitialization or projected/dereference old-value destruction;
those behaviors are outside P1.1 and must not be used to start P1.2 owned
reassignment. Existing whole-local assignment/drop lowering remains unchanged;
P1.1 does not add a new assignment contract.

Generated C will maintain internal ownership bits for each drop-bearing leaf
path of eligible struct/tuple locals. A complete local initialization sets
its owned-leaf bits, a whole or projected move clears the moved subtree's bits,
and a compiler-generated root drop invokes typed drop helpers only for the
still-owned leaves. Nested struct/tuple paths are tracked to the depth needed
for supported field moves; an owning field treated as an indivisible value
continues to use its existing typed drop helper. Scope exit drops fields in
declaration order, and locals in the existing reverse initialization order
required by `MEMORY_MODEL.md` §4. Async-frame drop glue carries the same bits
and drops only the still-owned leaves on cancellation. The bits are internal
C-backend bookkeeping and do not change the Nexa or runtime ABI. Panic/abort
cleanup is exempt under `MEMORY_MODEL.md` §4; no unwinding cleanup is claimed.

After the complete implementation and verification gates pass, remove only
the C backend's P1.1 `State::set`/`State::replace` partial-move E0920
workaround and replace its two negative tests with positive coverage. Keep the
closure-environment partial-move E0920 check, the P0.1 enum and
interior-mutability State-operation gates, the non-Copy `State::update` guard,
and every unrelated E0920/E0801 limitation unchanged.

The overall `CORE_DEBT_PLAN.md` describes reinitialization and old-value
destruction as shared future ownership work (§3.2 and §4 step 4). This P1.1
decision deliberately does not authorize projected reinitialization or
projected/dereference old-value destruction. Existing whole-local
assignment/drop lowering remains unchanged; no new assignment contract is
claimed. P1.2 owned reassignment and its gates remain untouched. The plan-only
editorial alignment is limited to §1 item 4 (**Phase 10.5e / P1.1**) and item 5
(**P1.2 / next**); no technical-plan wording is authorized to change.

## Frozen-stage file allowlist

This is the complete frozen-stage allowlist for P1.1:

| Frozen-stage file | Exact P1.1 change authorized |
|---|---|
| `compiler/nexa-mir/src/verify.rs` | Extend `FlowState` to validate statically named struct/tuple field moves, disjoint sibling access, moved-path overlap, conservative joins, and compiler-generated whole-local remainder drops. Fail closed for user-visible partial moves through `Index`/`Deref`, except preserve the canonical `Len`-bounded, increment-by-one `for`-iteration pattern when indexed elements need no drop glue; this exception adds no dynamic-index remainder cleanup or general overlap tracking. Also fail closed for moves from borrowed places or user-`Drop` containers and writes that overlap a moved path. Preserve the existing P0.1 match-only `VariantField` proof and all unrelated verifier diagnostics. |

No other frozen-stage file is authorized. Reuse the existing `Place` and
`Projection` MIR representation; do not change sema, HIR, MIR lowering, MIR IR,
MIR optimization, runtime, or ABI. In particular, do not edit
`compiler/nexa-mir/src/lower.rs`, `compiler/nexa-mir/src/ir.rs`,
`compiler/nexa-hir/`, or `compiler/nexa-sema/`. If implementation proves that
another path is required, stop and amend ADR-0037 before editing that path.

## Non-frozen P1.1 implementation, test, and documentation allowlist

These exact paths are authorized as P1.1 follow-throughs:

| Path | Exact P1.1 change authorized |
|---|---|
| `compiler/nexa-codegen-c/src/emit.rs` | Emit and maintain per-owned-leaf C bits for eligible struct/tuple locals and async frames on initialization, whole/field moves, scope cleanup, and async cancellation. Emit remaining-leaf cleanup in memory-model order. Remove only the P1.1 `is_partial_move_operand` rejection for `State::set`/`State::replace` after the complete fix passes. Keep all enum/interior State gates, `State::update`, and closure-environment E0920 checks. |
| `compiler/nexa-codegen-c/tests/partial_move_cleanup.rs` | Add generated-C ASan/UBSan/LSan regressions using the `Holder { name: String, ... }` partial-move reproducer. Record attributable fail-before evidence, then pass-after exact drop counts at O0 and O2. Cover remaining fields, sibling use, nested static fields, branch cleanup, async-frame cancellation, supported `State::set`/`State::replace` transfer, and fail-closed unsupported projections/invalid uses. Do not add projected reinitialization or projected/through-reference replacement tests. |
| `compiler/nexa-codegen-c/tests/state_enum_gate.rs` | Replace only `partial_field_move_into_set_is_rejected` and `partial_field_move_into_replace_is_rejected` with positive codegen checks for those supported partial-move operands. Retain the file's enum, interior-mutability, non-Copy `update`, and every other State-operation gate unchanged. |
| `docs/compiler/CORE_DEBT_PLAN.md` | Only the two §1 editorial labels described above; no technical-plan edits. |
| `docs/release/KNOWN_LIMITATIONS.md` | Only after every verification gate passes, close the specific supported P1.1 workaround/finding and state the precise retained boundaries. Do not relax P0.1, P0.3, P1.2, State API, or other E0920/E0801 gates. |
| `reports/PHASE_10_5E_REPORT.md` | Record exact scope, fail-before/pass-after sanitizer evidence, toolchains, all per-suite test deltas, retained boundaries, and the final handoff. |

This ADR file is itself the only decision artifact authorized for P1.1. Do not
edit `MEMORY_MODEL.md`, P0.1/P0.2/P0.3 reports or ADRs, renderer drafts, runtime
sources, or any path not listed above. If an additional file becomes
necessary, amend this ADR first.

## Verification and stop gate

P1.1 may be reported complete only when all of the following are recorded:

1. Confirm the Phase 10.5d baseline on the current source tree: Rust 1.97.0
   workspace `--lib --tests` baseline **1,030** and Rust 1.100.1 full
   workspace baseline **1,098**, including **30 doctest targets**. Keep both
   toolchain scopes distinct and reconcile the exact per-suite delta.
2. Add and run the focused partial-move ASan/LSan regression before the C
   emitter fix. Reuse the `Holder { name: String, ... }` moved-field/remainder
   shape from §4.6, but trigger scope cleanup directly rather than through
   `State::set`/`replace`, whose existing E0920 gate must stay in place for this
   run. The regression must fail due to an attributable double drop, not a
   compile/link error or unrelated process-lifetime UI allocation.
3. After the fix, run the generated-C ownership cases at O0 and O2 with ASan,
   UBSan, and LSan enabled. Assert exact destruction for the moved value and
   every still-owned remainder. Verify that a remaining sibling is usable,
   branch joins never treat a possibly moved path as initialized, and async
   cancellation drops each remaining field once. Unsupported `Index`/`Deref`
   partial moves, moves from borrowed places or user-`Drop` containers,
   invalid uses, and writes overlapping moved paths remain rejected. The only
   `Index` exception is the verified drop-free canonical `for` iteration
   pattern in item 3; it does not authorize dynamic-index remainder cleanup or
   general Index overlap reasoning. Do not add projected reinitialization or
   P1.2 old-value destruction; the existing P0.1 match-only enum path matrix
   must remain unchanged.
4. Only after the complete supported fix and tests pass, remove the specific
   P1.1 State set/replace workaround. Re-run its positive tests and prove that
   P0.1 enum/interior-mutability State gates, P0.3 closure-capture E0920,
   non-Copy `State::update`, and unrelated E0920/E0801 tests remain intact.
5. Run targeted MIR and codegen-C suites plus the complete locked/offline
   workspace suites under Rust 1.97.0 and Rust 1.100.1. Explain the exact
   per-suite test-count delta; any unexplained mismatch blocks completion.
6. Update only the P1.1 limitation after all prior evidence passes. Write
   `reports/PHASE_10_5E_REPORT.md` and stop. Do not start P1.2, native-renderer
   work, or Phase 11.

P1.2 owned reassignment remains Proposed and untouched. No prior ADR grants
any additional P1.1 scope or approval.
