# Nexa Phase 09 9B.1d Report — Non-Copy for State::replace/with

## 1. Executive Summary

**BLOCKED at the mandatory Step 0 diagnostic; no implementation was applied.**
The prescribed toolchain was installed and the unmodified baseline is green:
`cargo build --offline -p nexa` passed and
`cargo test --workspace --lib --tests` reported **620 passed, 0 failed across
57 test binaries**, matching the 9B.1c report.

The diagnostic found promising operation-level results for `String`, `Vec`,
and a user struct containing `String`: in a disposable, uncommitted copy with
only the two guards relaxed, generated C compiled and ran under
ASan/UBSan, and a direct C ABI heap-payload transfer also passed. Frozen sema
accepts both methods without a Copy bound, and rejects reassignment through a
`with` borrow with E0403.

Two issues prevent honestly completing the requested session as written:

1. **The enum-inclusive ownership requirement is not verified.** An enum with
   a `String` variant double-frees when its value is observed through ordinary
   by-value or borrowed `match` lowering. The same failure reproduces on the
   unmodified baseline without any state operation, so it is a pre-existing
   enum move/drop defect, not a new memcpy defect. Nevertheless, normal use of
   an old enum value returned by `replace`, and enum payload observation through
   `with`, cannot be claimed sound in this session. Fixing that defect requires
   ownership/drop lowering work outside this task's frozen-stage and no-new-glue
   boundaries.
2. **The regression-test requirement is internally inconsistent with the
   requested guard removal.** The existing 9B.1a/9B.1b tests
   `state_replace_non_copy_payload_rejected_at_codegen`,
   `state_string_with_non_copy_payload_rejected_at_codegen`, and
   `state_vec_i32_with_non_copy_payload_rejected_at_codegen` explicitly require
   E0920. They cannot remain unchanged and pass after non-Copy replace/with is
   enabled. A disposable guard-relaxed suite run failed exactly those three
   tests in `native_tests` (32 passed, 3 failed there; Cargo stopped before the
   remaining binaries). No test was deleted or weakened on the working branch.

Per the session's explicit STOP/BLOCKED rule, Steps 1–5 implementation work was
not started. This report is the smallest committable diagnostic unit.

## 2. Session Status

**BLOCKED**

The blocker is the combination of the unverified enum ownership path and the
conflicting requirement to preserve tests that assert the old rejection
behavior. The working branch contains no guard, runtime, parser, sema, HIR, or
test implementation changes from this session.

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- Provisioning: prescribed PyPI `arena-rust-toolchain[all]==1.97.0` wheels,
  data parts 1–3, extracted into `/tmp/arena-rust-installed`; the broken
  built-in installer was not used.
- `cargo build --offline -p nexa`: **passed** before any repository edit.
- `cargo test --workspace --lib --tests`: **620 passed / 0 failed**, 57 result
  lines/test binaries, before any repository edit.
- Baseline verified: **yes**. `reports/PHASE_09_9B1C_REPORT.md` and
  `docs/ui/STATE_MODEL.md` were read and present; the 9B.1c count is 620.

## 4. Step 0 — Diagnostic

### Current emission and guard structure

- `compiler/nexa-codegen-c/src/emit.rs:1916–1951`,
  `CEmitter::emit_runtime_call`, `RuntimeOp::UiStateReplace`, currently emits:

  ```c
  { T _srN = (T){0};
    nx_ui_state_read(st, &_srN, sizeof(T));
    nx_ui_state_write(st, &v, sizeof(T));
    dst = _srN; }
  ```

  Its E0920 guard is at lines 1927–1936.
- `UiStateGet` and `UiStateSet` have separate guards at lines 1864–1878 and
  1889–1906. `UiStateUpdate` and `UiStateWith` share the arm at lines
  1953–2007 and call `ui_state_adapter`; that helper's payload guard is at
  lines 568–577. Thus the guard is already per-arm for get/set/replace, but
  shared by update/with in the adapter helper. There is no single uniform
  guard covering all operations.
- `runtime/nexa-ui/nxr_ui.c:253–300` implements size-checked `memcpy` read/write
  and invokes the `with` adapter inline with `rec->bytes`; the adapter receives
  a pointer, not a payload copy. State records currently contain bytes, size,
  freshness, `with_depth`, and `updating`, but no type/drop metadata.

### `(T){0}` initialization results

The actual Backend 0 representations were inspected rather than assuming a C
`enum` representation.

| Payload | Actual C representation and result |
| --- | --- |
| `String` | `nx_string { uint8_t *ptr; size_t len; size_t cap; }`. `(nx_string){0}` is the empty representation (`NULL, 0, 0`). Strict C11 compilation and generated execution probes passed. |
| `Vec<T>` | Generated `nx_vec_N { T *ptr; size_t len; size_t cap; }`. Zero is the empty vector representation. `Vec<I32>` and `Vec<String>` probes passed. |
| User struct with `String` | Generated struct with an `nx_string` field. Zero initializes the field to empty String. The generated struct replace/with probe passed under ASan/UBSan. |
| Enum with non-Copy variant | Generated struct containing `uint32_t tag` and a payload union, not a C enum. For the tested `Choice::Text(String)` first variant, zero selects tag 0 and gives its String field the empty representation. Emission and an operation-only replace/with run passed; ordinary enum payload observation exposed the separate drop defect below. |

A standalone strict-C probe also compiled at both `-O0` and `-O2` with
`-Wall -Wextra -Werror`, comparing zero-initialized temporaries with
uninitialized temporaries overwritten by a full `memcpy`. No compiler
initialization diagnostic occurred. This is evidence for the tested
representations only, not a proof that zero is a valid semantic value for every
possible user-defined `T`. No emission initializer was changed.

### `replace` transfer and `with` borrow checks

- **Direct C ABI:** a heap-owning `{ pointer, length }` payload was initialized,
  read into a distinct old temporary, replaced by a second heap payload, and
  read through a typed `with` adapter. The old contents and new length were
  correct; each allocation was released once. The probe passed with
  `-fsanitize=address,undefined` and printed `DIRECT_NONCOPY_ABI_OK`.
- **Generated String/Vec/struct probes:** in a disposable copy with only the
  replace guard removed and the shared adapter guard conditioned on `update`,
  String, `Vec<I32>`, `Vec<String>`, and `MyStruct { field: String }` replace
  and with cases compiled and ran with the expected old/new lengths and capture
  result. ASan/UBSan reported no error in those cases (leak checking was
  disabled because the existing process-lifetime UI arenas intentionally retain
  allocations). The emitted replace sequence had no intermediate drop between
  read, write, and destination assignment.
- **With immutable borrow:** generated adapters cast `slot` to `const T *` and
  call the concrete closure; no payload memcpy occurs in the adapter. Owned
  scalar and owned String results were also probes. Direct reassignment probes
  `title.with(|v| *v = String::from("b"))` and the I32 equivalent were rejected
  by sema with **E0403** (`cannot assign to v, which is not declared mut`).
- **Sema cross-check:** yes for method recognition. `builtins.rs:1851–1860`
  registers `with` as borrowed self plus a borrowed closure `|borrow T| -> R`;
  lines 1881–1890 register `replace` as borrowed self, `take value: T`, result
  `T`. The method macro supplies no Copy bound. `nexa check` accepted a component
  containing String replace/with and Vec with before codegen rejected it with
  the existing E0920 guards. No parser, sema, or HIR file was changed.
- **Enum qualification:** simple enum replace followed by dropping the old value
  and a constant-result `with` ran successfully. Observing the enum payload via
  `match`, either in a by-value helper or a `borrow Choice` helper, produced an
  ASan double-free. The same by-value helper test without any state operation
  failed identically on the unmodified baseline. Therefore the memcpy primitive
  itself passed, but the requested end-to-end enum ownership claim is not
  established.

### Hidden complication / exact gap

ASan reported `attempting double-free` in `nx_string_drop`, called through the
 generated enum drop helper. In the state probe, the first free occurred in the
enum observation helper and the second during component cleanup. The baseline
no-state reproduction proves this is pre-existing enum match/move/drop lowering
behavior. It is not safe to “fix” it by adding or suppressing drop glue in this
session: that would exceed the explicit scope and could hide rather than solve
the ownership error.

The exact unresolved gap is: **normal observation/destruction of non-Copy enum
payloads after the proposed state operations needs an ownership-lowering fix and
associated regression tests outside 9B.1d's permitted changes.** In addition,
the three old E0920 tests require an explicit requirements decision because the
prompt simultaneously requests their behavior be removed and their tests remain
unchanged.

## 5. Step 1 — Per-Operation Guard

- Approach chosen: **none applied**. The minimal approach identified for a later
  approved session is (a): remove only the `UiStateReplace` arm guard and make
  the shared `ui_state_adapter` guard conditional on `update`, leaving get/set
  and update guards intact.
- Files changed: **none**.
- get/set/update guard still fires: **baseline tests passed; no new implementation
  verification was performed after a guard change**.
- replace/with guard removed: **no, deliberately not applied**.
- Commit hash: **n/a**.

## 6. Step 2 — Design Note

If the blockers are resolved in a separately approved session, the smallest
codegen design is to retain the existing read-then-write transfer for replace
and the existing `const T *` synchronous adapter for with, while making the Copy
check operation-specific. No clone or drop call is needed in those two emission
sequences themselves. The zero initializer should be revisited if support is
expected for types whose zero representation is not a valid value; the tested
String/Vec/struct/enum representations did not establish such a general proof.

`update` on non-Copy remains **BLOCKED for 9B.1g**. Its mutable closure can
reassign `*v`, so overwritten owned fields need the Core reassignment diagnostic
and, where applicable, drop handling; that is distinct from the immutable `with`
path. No new limitation was introduced into the working implementation because
no implementation was committed.

## 7. Step 3 — Tests

No repository tests were added or modified.

| Diagnostic probe | Result |
| --- | --- |
| Baseline workspace `--lib --tests` | 620 passed / 0 failed, 57 binaries |
| Direct non-Copy C ABI heap transfer | passed under ASan/UBSan |
| Generated String replace/with | passed in disposable guard-relaxed copy |
| Generated Vec<I32> and Vec<String> replace/with | passed in disposable copy |
| Generated user struct with String field | passed in disposable copy |
| Capturing with closure (`n = 5`) | passed in disposable String probe |
| Owned String result from with | passed in disposable probe |
| Immutable reassignment sema check | E0403 as required |
| Enum operation-only replace/with | passed; payload-observing enum probes failed with baseline-reproducible double-free |
| Disposable guard-relaxed `native_tests` | 32 passed / 3 failed; the three failures are the old non-Copy rejection assertions |
| V-01 and pre-existing regression suite | baseline passed; working-branch source was not changed |

- Replace with non-Copy (repository tests): **0 added / not implemented**.
- With with non-Copy (repository tests): **0 added / not implemented**.
- Copy guard still fires for get/set/update: existing baseline tests passed;
  no post-change result claimed.
- Copy types regression: baseline passed; no post-change result claimed.
- C ABI smoke test: diagnostic probe passed; repository smoke test unchanged.
- Ownership safety: partial diagnostic evidence only; enum gap remains.
- End-to-end hook test: **not added**. Hook dispatch remains outside scope.
- Total new tests: **0**.
- Total workspace (before → after): **620/0 → 620/0** on the unmodified working
  branch; no implementation result is claimed.

## 8. Step 4 — Documentation

- `RUNTIME_API.md` updated: **no**.
- `STATE_MODEL.md` §3 touched: **no**. Its current implementation-status text
  still describes Copy-only replace/with, which remains true on this branch.
- Commit hash: **n/a**.

No normative specification was silently changed to accommodate the diagnostic.

## 9. Spec Corrections Made

None. No parser, sema, HIR, MIR, runtime, or specification source was edited.
The report records discrepancies for explicit review rather than resolving them
unilaterally.

## 10. Commits Created

- This report only: `docs(report): record 9B.1d Step 0 blockers` —
  `reports/PHASE_09_9B1D_REPORT.md`.
- No `fix(codegen)`, test, or runtime-documentation commit was created because
  the mandatory diagnostic stopped the session before Step 1.

## 11. What Was NOT Done

- Step 1 per-operation guard implementation.
- Step 3 repository tests for non-Copy replace/with, Copy regressions, hook
  end-to-end coverage, and C ABI smoke integration.
- Step 4 runtime/state-model documentation updates.
- Any non-Copy `set`, `get_clone`, `update`, or `get` support.
- Any drop/clone glue, parser/sema/HIR/MIR lowering change, OQ-UI-18 or
  OQ-UI-16 resolution, handler dispatch, dependency tracking, or re-render work.
- Any resolution of the pre-existing enum ownership defect or the conflicting
  old-test requirement.

## 12. Remaining Open Items for 9B.1e

- `set` on non-Copy does need to dispose of the previous slot value before or
  while installing the new owned value; the current `nx_ui_state_write` is only
  a byte copy and has no type-directed destructor.
- Drop functions are needed for String, Vec (including element drops), user
  structs with owned fields, and enums with owned variants. The current state
  record has no drop function/vtable or other lifecycle metadata; a future design
  must define where that metadata lives and how slot teardown uses it.
- The enum double-free must be root-caused and fixed in the appropriate ownership
  lowering stage before claiming general non-Copy enum support. Adding a state
  slot destructor alone would not fix duplicate ownership in ordinary locals.
- For `update` on non-Copy (9B.1g), determine whether Core permits
  `*v = new_value` through `&mut T`, issue the required reassignment diagnostic,
  and define destruction of the overwritten value. This remains separate from
  replace/with.
- **9B.1e status: BLOCKED for the general non-Copy contract** until the enum
  ownership defect and the required test/spec scope decision are resolved. A
  narrowly approved String/Vec/struct-only follow-up could be designed separately,
  but that would not satisfy this session's enum-inclusive request.

## 13. Next Session Handoff (9B.1e)

1. Re-provision Rust 1.97.0 using the prescribed wheels and verify the 620-test
   baseline by running the suite, not by trusting this report alone.
2. First reproduce the no-state enum ASan double-free on the unmodified baseline
   and assign its fix to the appropriate ownership/MIR/codegen milestone. Do not
   hide it by removing drop calls in the UI emitter.
3. Obtain an explicit decision on whether the three obsolete non-Copy rejection
   tests may be revised, and clarify whether the Rust `nexa-ui` mirror is in scope
   (this prompt's detailed guard instructions name only `emit.rs`, while the Rust
   mirror currently has different bounds and no replace method).
4. Only after those decisions, repeat Step 0 and, if approved, apply the minimal
   per-operation guard change with tests that preserve get/set/update E0920.
5. Do not start drop glue for `set` as a side effect of this diagnostic.

## 14. Final Honest Assessment

The baseline is healthy and the basic C mechanisms are promising: direct heap
byte transfer, String/Vec/struct generated probes, immutable pointer-based
`with`, and sema's reassignment rejection all worked in the diagnostic. Those
results are not a passed implementation. General enum payload ownership is not
sound in the existing lowering, and the requested guard change conflicts with
existing tests that the prompt says must remain unchanged. The correct outcome
under the session's anti-shortcut rules is therefore **BLOCKED with no code
changes**, rather than a claimed non-Copy implementation with hidden memory
errors or deleted regression tests.
