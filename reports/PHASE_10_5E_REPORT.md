# Phase 10.5e / P1.1 Implementation Report

**Date:** 2026-12-19

**Decision:** ADR-0037 — Partial-Move Remainder Cleanup for Static Aggregate Paths

**Status:** Complete within the narrow P1.1 scope; P1.2 remains open and untouched.

## 1. Scope and outcome

P1.1 closes the supported static-field partial-move/remainder-cleanup debt without
changing the Nexa or runtime ABI. Count comparisons below use the validated
Phase 10.5d suite totals recorded in its report.

The MIR verifier now tracks moved paths made only of static `Field` projections
through owned struct/tuple roots. Nested paths are supported when the root and
each strict aggregate container have no user-defined `Drop`; an owning field may
still be moved whole. Disjoint siblings remain usable, reads and writes
overlapping a moved path are rejected, and branch joins conservatively retain
paths that may have been moved. Compiler-generated whole-local cleanup after a
partial move is treated as cleanup of the still-initialized remainder, not as an
access to the moved field. The existing P0.1 match-only `VariantField` proof is
unchanged.

The C emitter maintains internal ownership bits for drop-bearing leaves of
eligible roots. Initialization and moves update the bits; normal scope cleanup
and async-frame cancellation drop only leaves that remain owned. The generated
C changes are backend bookkeeping only. No runtime, ABI, MIR-IR, lowerer, HIR,
or sema changes were made.

The old blanket rejection for supported static-field operands to
`State::set`/`State::replace` is narrowed. These operands now use the existing
State transfer paths, including drop-aware `set` and read-then-write
`replace`. The existing State enum/interior-mutability gates and non-Copy
`State::update` restriction remain unchanged.

The only indexed-move compatibility exception is the canonical compiler-lowered
`Vec` iteration shape: a `Len`-bounded loop with a zero-initialized induction
local and increment by one, moving a non-Copy element that needs no drop glue.
This exception preserves existing drop-free iteration; it does not implement
dynamic-index remainder cleanup or general index-overlap reasoning.

## 2. Fail-before and pass-after ownership evidence

### Fail-before

Before the emitter fix, a focused generated-C fixture moved `Holder.name` from
`Holder { name: String, remainder: String }` and then reached ordinary lexical
scope cleanup. This deliberately did not use `State::set`/`replace`, which were
still fenced during the pre-fix run. The test failed at both O0 and O2 with an
AddressSanitizer **double-free** of the moved 11-byte String allocation. The
stacks show the moved String first freed through `nx_drop_7` and then freed again
when the containing `Holder` is cleaned up through `nx_drop_8`. The failure was
an attributable runtime double-free, not a compile/link failure or a leak from
the process-lifetime UI arena. Captured output: `/tmp/nexa-10.5e-fail-before.log`.

### Pass-after

`partial_move_remainder_cleanup` now runs generated C at O0 and O2 with
`-fsanitize=address,undefined`, frame pointers, ASan leak detection, and
UBSan halt-on-error. Its exact-drop assertions cover:

- moving one String field and dropping the remaining field;
- using a disjoint sibling after the move;
- nested field moves and moving a whole nested subtree;
- both branches of conditional partial-move cleanup; and
- cancellation after a field move while an instrumented await is pending.

The final 16-drop marker sequence is exact at each optimization level, with no
ASan, UBSan, or LSan report. The fixture also emits and natively compiles a
`StateTransfer` component; assertions confirm that the static-field `set` uses
`nx_ui_state_write_drop`, and `replace` retains
`nx_ui_state_read_untracked` followed by `nx_ui_state_write`. The component is
not executed by this sanitizer harness, so these State checks are codegen and
native-C compilation checks rather than a claim of runtime-executed partial
State transfer.

MIR negatives retain fail-closed behavior for dynamic-index and dereference
moves, moves from borrowed places or user-`Drop` containers, reads of a moved
static path, overlapping writes, and variant projections without the existing
P0.1 discriminant proof. Closure-environment partial moves remain E0920-gated.

## 3. Validation

All final Cargo validation runs used `--offline --locked`.

| Validation | Toolchain | Result |
|---|---|---:|
| `cargo test --offline --locked -p nexa-mir --lib` | Rust 1.97.0 | 14 passed, 0 failed |
| `cargo test --offline --locked -p nexa-codegen-c --tests` | Rust 1.97.0 | 175 passed, 0 failed |
| `cargo test --offline --locked --workspace --lib --tests --no-fail-fast` | Rust 1.97.0 | 1,039 passed, 0 failed; doctests unavailable on this toolchain |
| `cargo test --offline --locked -p nexa-mir --lib` | Rust 1.100.1 | 14 passed, 0 failed |
| `cargo test --offline --locked -p nexa-codegen-c --tests` | Rust 1.100.1 | 175 passed, 0 failed |
| `cargo test --offline --locked --workspace --no-fail-fast` | Rust 1.100.1 | 1,107 passed, 0 failed, including all doctests |
| `rustfmt --edition 2024 --check` on the four changed Rust files | Rustfmt 1.97.0 | Passed |
| `git diff --check` scoped to P1.1 tracked files | — | Passed |

The current repository-wide `git diff --check` also reports a trailing-space
line in the unrelated `docs/architecture/PREVIEW_ARCHITECTURE.md:10`; it was
left unchanged because it is outside the P1.1 allowlist.

Rust 1.97.0 was `rustc 1.97.0 (2d8144b78 2026-07-07)` / Cargo 1.97.0 from
`/tmp/arena-rust-installed/prefix`; that installation has no `rustdoc`. Rust
1.100.1 was `rustc`/Cargo/rustdoc 1.100.1 from `/tmp/rust100/rust`. Its workspace
and targeted runs used:

```text
RUSTFLAGS='-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd'
RUSTDOCFLAGS='-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd'
```

The Rust 1.100.1 workspace run includes **30 doctest targets and 68 doctest
cases**; all pass. The Rust 1.97.0 workspace command intentionally covers only
`--lib --tests`, because its provisioned toolchain omits rustdoc.

## 4. Test-count reconciliation against Phase 10.5d

The final package/workspace deltas are fully explained by the P1.1 regressions:

| Suite | Phase 10.5d baseline | Final | Delta | Explanation |
|---|---:|---:|---:|---|
| `nexa-mir --lib` | 6 | 14 | +8 | Eight ownership-path verifier tests added. |
| `nexa-codegen-c --tests` | 174 | 175 | +1 | One new `partial_move_cleanup` integration test. |
| Rust 1.97.0 workspace `--lib --tests` | 1,030 | 1,039 | +9 | The same eight MIR tests and one C regression test. |
| Rust 1.100.1 full workspace | 1,098 | 1,107 | +9 | The same nine non-doctest tests; 68 doctests unchanged. |

The eight new MIR tests cover supported static-field/remainder behavior,
conservative branch joins, the canonical drop-free indexed-loop exception, and
negative moved-path, dynamic-index, dereference, user-`Drop`, and overlapping
write cases. In `state_enum_gate`, the two former partial-field-move rejection
tests were replaced with positive `set`/`replace` codegen checks; the target
remains **23 tests**, so that replacement adds no net test count. The new C
target is the only new integration-test target. Rust 1.97.0 result targets
increase from 81 to 82; Rust 1.100.1 result targets increase from 111 to 112,
with its 30 doctest targets unchanged.

Final sandbox-local logs were captured as `/tmp/nexa-10.5e-mir-197-final.log`,
`/tmp/nexa-10.5e-codegen-c-197-final.log`,
`/tmp/nexa-10.5e-workspace-197-final.log`,
`/tmp/nexa-10.5e-mir-100-final.log`,
`/tmp/nexa-10.5e-codegen-c-100-final.log`, and
`/tmp/nexa-10.5e-workspace-100-final.log`.

## 5. Retained boundaries and handoff

- Static `Field` paths through owned struct/tuple roots are the supported
  partial-move surface. Root and strict aggregate containers with user-defined
  `Drop` remain unsupported.
- General dynamic-index and dereference partial moves remain rejected. The
  canonical drop-free indexed `Vec` loop is a separate compatibility exception
  only; it does not gain dynamic-index remainder cleanup or overlap tracking.
- `VariantField` remains limited to the P0.1 match-only proof. Partial moves
  from borrowed places, user-`Drop` containers, or closure-environment captures
  remain rejected.
- Projected reinitialization and old-value destruction are not added. P1.2 and
  its `State::update`/reassignment gates remain open and unchanged.
- Panic/abort cleanup is exempt under `MEMORY_MODEL.md` §4; no unwinding cleanup
  is claimed.
- State enum and interior-mutability restrictions, non-Copy `State::update`,
  other E0920/E0801 gates, and the runtime ABI are unchanged.
- The worktree also contains unrelated in-progress changes across compiler,
  runtime, CI, and documentation paths. They were left untouched and are not
  attributed to P1.1 by this report.

This closes Phase 10.5e / P1.1 only. Do not infer general dynamic-index move
support, projected reassignment, or completion of P1.2 from this result.
