# ADR-0040: Bounded Non-Copy `State::update` (Phase 10.5h / 9B.1g)

- **Status:** Accepted for Phase 10.5h / non-Copy `State::update` only.
- **Status transition:** Proposed → Accepted (2026-12-19), by explicit user authorization.
- **Date:** 2026-12-19
- **Decision owners:** Compiler Core maintainers
- **Related:** `docs/compiler/CORE_DEBT_PLAN.md` §1 item 6 and §2; ADR-0038; `reports/PHASE_10_5F_REPORT.md`; `reports/PHASE_09_9B1F_IMPL_B_REPORT.md` §12; `docs/ui/STATE_MODEL.md`; `docs/specification/MEMORY_MODEL.md` §§1, 4.

## Context

The C backend currently rejects non-Copy `State::update` payloads with E0920.
The update adapter itself passes the slot as a synchronous mutable pointer and
does not byte-copy the payload. The original 9B.1g probe found a separate Core
problem: assigning a new owned value through that mutable reference overwrote
the old pointee without destroying it.

Phase 10.5f / ADR-0038 now emits the old-value `Drop` immediately before the
write for a bounded normal-execution surface: the whole pointee of one safe
`MutRef<T>` dereference, optionally followed by static `Field` projections,
and supported static-field paths rooted in an initialized mutable owned
struct/tuple local. Dynamic indices, moved or uninitialized projected targets,
enum/interior-mutability projections, and other unsupported paths remain
outside that proof. Phase 10.5h may rely on this committed Core/MIR behavior;
it does not reimplement or broaden it.

The State-operation enum and interior-mutability gates already protect other
State APIs. When `update` was universally Copy-only, the Copy check also
rejected non-Copy enums. Removing that check must retain the recursive enum
rejection explicitly. `get` is permanently Copy-only, and the non-Copy
`set`/`replace`/`with`/`get_clone` boundaries are independent.

## Decision and exact boundary

Authorize the generated-C backend to accept non-Copy `State::update` payloads
that pass the existing recursive State enum and interior-mutability policies.
The update remains an inline, synchronous mutable borrow of the existing slot;
no payload clone, slot transfer, new owner, ABI, or runtime mirror is added.

Remove only the `update && !is_copy(slot_ty)` E0920 gate. Apply
`check_state_enum_payload("update", slot_ty, span)` before adapter emission so
non-Copy Option/Result/user-enum payloads and nested occurrences remain E0920
rejected. Preserve the existing `check_state_interior_payload` check and the
existing MIR/verifier restrictions for partial moves, moved/uninitialized
places, and unsupported assignments. The committed ADR-0038 bounded
Drop-before-write path is the only reassignment behavior this decision relies
on.

The contract is not a universal `State<T>` ownership proof. Tests must prove
whole-pointee `String` replacement and a supported static-field replacement in
an owned struct through `State::update`; unsupported Core/MIR shapes remain
fail-closed. Panic/abort cleanup remains exempt per `MEMORY_MODEL.md` §4. Slot
teardown, reentrancy policy, State payload classification, and one-shot closure
environment cleanup are unchanged.

### Frozen-stage file allowlist

This ADR authorizes **no frozen-stage source changes**. There is no carryover
from ADR-0034 through ADR-0039.

| Frozen-stage file | Exact authorized change |
|---|---|
| None | Do not edit parser/AST, sema, HIR, MIR IR, MIR lowering, MIR verifier, or any other frozen-stage file. The existing 10.5f MIR assignment behavior is consumed as-is. |

If the implementation requires a frozen-stage edit or an extension to the
10.5f assignment boundary, stop and seek a new decision before editing.

### Non-frozen implementation, tests, and documentation allowlist

| Path | Exact authorized change |
|---|---|
| `compiler/nexa-codegen-c/src/emit.rs` | In `ui_state_adapter`, remove only the non-Copy `State::update` Copy guard and run the existing recursive enum gate for `update` as well as `with`. Keep the interior-mutability check at update emission, the `get` Copy gate, `with`, `set`, `replace`, and `get_clone` behavior, result-view validation, closure validation/cleanup, runtime ABI, and unrelated diagnostics unchanged. |
| `compiler/nexa-codegen-c/tests/native_tests.rs` | Convert the existing non-Copy update rejection regression into a positive generated-C `State<String>::update` regression. Do not delete the test or remove unrelated Copy/get rejection tests. |
| `compiler/nexa-codegen-c/tests/state_enum_gate.rs` | Keep the `State<Option<String>>::get` Copy rejection and assert that non-Copy enum `State::update` remains rejected by the recursive enum E0920 gate, not by the removed Copy-only update guard. Preserve all existing enum and partial-field-transfer cases. |
| `compiler/nexa-codegen-c/tests/get_clone_wiring.rs` | In the existing combined String `get`/`update` regression, retain the Copy-only `State::get` rejection and remove only the obsolete Copy-only `State::update` rejection expectation. Preserve every `get_clone` case and all other assertions unchanged. |
| `compiler/nexa-codegen-c/tests/state_update_noncopy.rs` | Add generated-C ASan/UBSan/LSan regressions at O0 and O2 for non-Copy `State::update`: whole `String` pointee replacement and a bounded static-field replacement in an owned struct; assert RHS-once/order, exact old/final drops, replacement usability, and leak-free shutdown. Retain the existing `state_interior_gate` regression matrix unchanged and rerun it. |
| `docs/runtime/RUNTIME_API.md` | Update only the `State::update` operation row and its adjacent boundary text to describe the bounded generated-C support and retained enum/interior-mutability / unsupported-Core-shape gates. Do not change ABI documentation. |
| `docs/ui/STATE_MODEL.md` | Add a dated Phase 10.5h implementation-status note; do not change normative State signatures, ownership rules, or panic/abort policy. |
| `docs/release/KNOWN_LIMITATIONS.md` | Only after every verification gate passes, remove the current Copy-only `State::update` limitation and replace it with the exact bounded 10.5h contract. Preserve the enum/interior-mutability gates, permanently Copy-only `get`, all other State API boundaries, partial-move/reassignment limits, and unrelated E0920/E0801 findings. |
| `reports/PHASE_10_5H_REPORT.md` | Create the final report with the recovery/base, exact scope, fail-before/pass-after sanitizer evidence, toolchains and test-count reconciliation, retained-gate results, commit IDs, and handoff. |

The plan alignment is the separate docs-only commit `249cfbc`, made before this
ADR. Do not edit `CORE_DEBT_PLAN.md` again for 10.5h. No runtime, C ABI,
`runtime/nexa-ui/src/lib.rs`, parser/sema/HIR/MIR/verifier, State `get`, `set`,
`replace`, `with`, or `get_clone` implementation is authorized.

## Verification and stop gate

Phase 10.5h is complete only if all gates below pass and are recorded:

1. Record the 10.5g baseline separately under PyPI-provisioned Rust 1.97.0
   (`--workspace --lib --tests`: **1,055**) and doctest-capable Rust 1.100.1
   (`--workspace`: **1,123**, including **68 doctests across 30 targets**).
2. Before implementation, confirm the current `State<String>::update`
   reproducer stops at the existing E0920 Copy guard. In an isolated,
   temporary pre-10.5f source snapshot only, bypass that guard and run the same
   generated-C reassignment fixture under ASan+LSan to demonstrate the
   old-pointee leak. Record both facts distinctly; do not describe the current
   compile-time E0920 as a sanitizer failure.
3. After implementation, run the exact `State::update` replacement fixtures at
   O0 and O2 with ASan, UBSan, and LSan enabled (`detect_leaks=1`). Assert the
   old value is dropped before each write, the final value remains usable and
   is dropped at shutdown, and there are no sanitizer reports.
4. Rerun and retain the enum-update, interior-mutability-update, and
   non-Copy `State::get` E0920 regressions. Rerun the existing State enum,
   interior-gate, non-Copy State runtime, and `get_clone_wiring` suites without
   deleting or weakening tests. Check that Copy `State::update` and every
   unrelated State API path still work.
5. Run the focused new test, `nexa-mir`, codegen-C tests, and complete locked /
   offline workspace scopes with Rust 1.97.0 and Rust 1.100.1. Reconcile each
   suite delta against 10.5g exactly; any unexplained difference is a stop.
6. Only after all sanitizer, retained-gate, and aggregate tests pass may the
   `KNOWN_LIMITATIONS.md` update be made. Keep the implementation/tests in a
   separate commit from the report and stop after
   `reports/PHASE_10_5H_REPORT.md`.

No non-Copy `get`, `get_clone` expansion, `set`/`replace`/`with` broadening,
State enum or interior-mutability relaxation, slot teardown, renderer work,
Phase 11 work, OQ resolution, or later P2/P3 item is authorized.
