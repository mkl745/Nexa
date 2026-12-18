# Nexa Phase 09 9B.1d Report — Non-Copy for State::replace/with

## 1. Executive Summary

**COMPLETE WITH DOCUMENTED LIMITATIONS — all 9B.1d Steps 0–5 are implemented.**
The generated-C backend now supports replace/with for Copy payloads and the
tested non-Copy non-enum shapes String, Vec<I32>, and owned structs. A mandatory
recursive gate keeps nominally non-Copy Option/Result/user enums and nested enum
payloads at E0920. Get/set/update remain Copy-only; get_clone has no backend
operation. The three conflicting tests were updated, not deleted, and the current
contract is documented.

The unmodified baseline was **628/0/0 across 58 test binaries**. Step 0 reached
**638/0/0 across 59**. Step 1's intentional intermediate run was **637/3/0**,
with only the three reserved old assertions failing. Step 2 restored **640/0/0**.
Steps 3–5 remain **652 passed / 0 failed / 0 ignored across 60 binaries**. Offline
`cargo build -p nexa` passes. Hook registration is tested, but hook dispatch is
not implemented; sanitizer runs are not leak-free claims; the Core enum defect
and non-Copy set/update/get_clone lifecycle work remain open.

## 2. Session Status

- Status: **COMPLETE WITH DOCUMENTED LIMITATIONS**.
- Steps 0–5: **complete**, each with its own tested commit and report section.
- Final verification: **652 passed / 0 failed / 0 ignored across 60 binaries**.
- 9B.1e, 9B.1f, 9B.1g, 9B.2, and 9B.3: **not started**; this session stops after
  the Step 5 report commit.
- No parser, sema, HIR-lowering, MIR, runtime executable code/ABI, or other
  frozen-stage source was changed. Runtime header/test edits are comments only.

## 3. Toolchain

- rustc: `rustc 1.97.0 (2d8144b78 2026-07-07)`.
- cargo: `cargo 1.97.0 (c980f4866 2026-06-30)`.
- Environment: `PATH=/tmp/arena-rust-installed/prefix/bin:$PATH` and
  `CARGO_HOME=/tmp/cargo-home`; no reprovisioning was performed.
- Baseline build: `cargo build --offline -p nexa` — passed; log
  `/tmp/nexa-9b1d-baseline-build.log`.
- Baseline tests: `cargo test --workspace --lib --tests` — **628/0/0**, 58
  result lines; log `/tmp/nexa-9b1d-baseline-tests.log`.
- Step 0 build: `cargo build --offline -p nexa` — passed; log
  `/tmp/nexa-9b1d-step0-build.log`.
- Step 0 tests: `cargo test --workspace --lib --tests` — **638/0/0**, 59 result
  lines; log `/tmp/nexa-9b1d-step0-tests.log`.
- Step 1 build: `cargo build --offline -p nexa` — passed; log
  `/tmp/nexa-9b1d-step1-build.log`.
- Step 1 tests: `cargo test --offline --workspace --lib --tests --no-fail-fast`
  — exit 101 with **637/3/0**, 59 result lines; only the three expected Step 2
  conflicts failed; log `/tmp/nexa-9b1d-step1-tests.log`.
- Step 2 tests: `cargo test --offline --workspace --lib --tests` — **640/0/0**,
  59 result lines; log `/tmp/nexa-9b1d-step2-tests.log`.
- Step 3 build: `cargo build --offline -p nexa` — passed; log
  `/tmp/nexa-9b1d-step3-build.log`.
- Step 3 tests: `cargo test --offline --workspace --lib --tests` — **652/0/0**,
  60 result lines; log `/tmp/nexa-9b1d-step3-tests.log`.
- Step 4 build: `cargo build --offline -p nexa` — passed after the header-comment
  update; log `/tmp/nexa-9b1d-step4-build.log`.
- Step 4 tests: `cargo test --offline --workspace --lib --tests` — **652/0/0**,
  60 result lines; log `/tmp/nexa-9b1d-step4-tests.log`. Documentation
  cross-reference target checks also passed.
- Step 5 build: `cargo build --offline -p nexa` — passed; log
  `/tmp/nexa-9b1d-step5-build.log`.
- Step 5 tests: `cargo test --offline --workspace --lib --tests` — **652/0/0**,
  60 result lines; log `/tmp/nexa-9b1d-step5-tests.log`.

## 4. Step 0 — Mandatory Option/Result Gate

### Implementation

`compiler/nexa-codegen-c/src/emit.rs` now has two additive helpers:

- `state_payload_contains_non_copy_enum` recursively walks owned payload
  structure: ADT fields, tuples, arrays, vectors, boxes, shared/mutex wrappers,
  ranges, futures, and closure environments. Borrows, slices, raw pointers, and
  function signatures are not owned enum storage and are not traversed. A
  visiting set handles recursive type graphs without infinite recursion.
- `check_state_enum_payload` emits **E0920** at the State operation when the
  walk finds an enum for which MIR `types().is_copy` is false. The diagnostic
  names the complete payload type and references the existing Core-enum cleanup
  report.

At the Step 0 commit, the gate ran before the existing temporary Copy guard for
`State::replace` and for `State::with`. `State::update` deliberately retained
its older guard and diagnostic path. Get/set guards were untouched. No MIR or
codegen `get_clone` operation was found; its sema registration remains unchanged.

The exact new diagnostic form is:

```text
State<T>::METHOD does not support payloads structurally containing non-Copy enums; T = PAYLOAD (Core enum bug; see PHASE_09_9B1D_CLEANUP_REPORT.md)
```

The pre-existing `check_enum_payloads` user-declaration workaround is unchanged
and still runs at its original location after `check_supported`. Consequently,
a retained user enum with a non-Copy variant field can still fail at that older
declaration diagnostic before operation emission. A drop-free but nominally
non-Copy user enum passes that older workaround and is rejected by the new
State gate, which directly tests the additive path.

### Required behavior verified

At Step 0, new `compiler/nexa-codegen-c/tests/state_enum_gate.rs` contained ten
emission tests:

| Test | Verified result |
| --- | --- |
| `option_string_replace_is_rejected_by_state_enum_gate` | New E0920 gate fires for `Option<String>::replace`. |
| `option_string_with_is_rejected_by_state_enum_gate` | New E0920 gate fires for `Option<String>::with`. |
| `result_string_replace_is_rejected_by_state_enum_gate` | New E0920 gate fires for `Result<String, I32>::replace`. |
| `vec_option_string_replace_is_rejected_by_state_enum_gate` | Recursion through `Vec<Option<String>>` rejects replace. |
| `struct_option_string_replace_is_rejected_by_state_enum_gate` | Recursion through a struct containing `Option<String>` rejects replace. |
| `drop_free_non_copy_user_enum_is_rejected_by_state_enum_gate` | Additive gate rejects a nominally non-Copy user enum even when its fields are drop-free scalars. |
| `user_enum_state_replace_remains_rejected_by_existing_workaround` | Existing declaration diagnostic and precedence remain unchanged for `Choice::Text(String)`. |
| `string_replace_still_uses_the_existing_copy_guard` | `State<String>::replace` still hits the old Copy guard, not the enum gate. |
| `copy_option_replace_and_with_remain_emittable` | Copy `Option<I32>` replace/with remains emittable. |
| `ordinary_non_state_option_and_result_use_remains_emittable` | Non-state functions, structs, locals, arguments, and returns using `Option<String>`/`Result<String, I32>` still emit. |

Focused runs also passed all eight existing `enum_payload_workaround` tests and
all 23 filtered native State tests. The three conflicting non-Copy replace/with
tests were not edited in Step 0.

### Scope and evidence limits

At Step 0, these were compile/emission tests, not claims that non-Copy State
operations now run; the replace/with Copy guards remained present. No sanitizer
or runtime soundness claim was made for the rejected enum cases. Ordinary
non-state Option/Result coverage is intentionally emission-only because the
separately documented Core enum ownership defect remains out of scope.

## 5. Step 1 — Per-Operation Guard

### Implementation

- `RuntimeOp::UiStateReplace` no longer checks `types().is_copy(dest_ty)`. Its
  read-old/write-new emission is unchanged, and the Step 0 structural enum gate
  still runs before any C is emitted.
- `ui_state_adapter` now applies its Copy check only when `update` is true.
  `with` retains the structural enum gate, closure/parameter validation, and
  the result-view escape check; its synchronous `const T *` adapter is unchanged.
- Get/set guards are untouched. Update retains its existing E0920 Copy
  diagnostic. No MIR/codegen get_clone operation exists to alter.
- No parser, sema, HIR, MIR, runtime, or frozen-stage file changed.

### Verification

At Step 1, `state_enum_gate` had **12 passing emission tests**. The temporary
Step 0 String-old-guard test became a positive String replace/with emission test,
and Vec<I32>/struct-String positive emission controls were added. All Option/Result,
nested enum, user-enum, Copy Option, and ordinary non-state controls still pass.

Focused native tests also passed for String/Vec get and set rejection, non-Copy
update rejection, Copy with execution, and Copy update execution. These tests
confirm that the retained guards still fire.

The full no-fail-fast workspace run passed every test except exactly:

- `state_replace_non_copy_payload_rejected_at_codegen`
- `state_string_with_non_copy_payload_rejected_at_codegen`
- `state_vec_i32_with_non_copy_payload_rejected_at_codegen`

Those tests explicitly require the removed Copy-only behavior and are unchanged
here by design. Their failures are the expected Step 2 input, not hidden or
ignored. Step 1's positive tests are emission-only; runtime soundness coverage
is deferred to Step 3.

## 6. Step 2 — Conflicting Test Updates

Updated all three conflicting tests in `native_tests.rs`; none was deleted,
ignored, or reduced to a compile-only assertion:

- `state_replace_non_copy_payload_rejected_at_codegen` became
  `state_string_replace_non_copy_payload_works`. Two chained String replacements
  verify the original old value and the intermediate stored value through the
  returned Strings.
- `state_string_with_non_copy_payload_rejected_at_codegen` became
  `state_string_with_non_copy_payload_works`. A component harness observes a
  five-byte String through `with`.
- `state_vec_i32_with_non_copy_payload_rejected_at_codegen` became
  `state_vec_i32_with_non_copy_payload_works`. An allocated two-element Vec is
  observed through `with`.

The shared harness was renamed from `run_state_copy_case` to `run_state_case`
and its messages/general artifact names were made payload-neutral. Its existing
`-Werror` C build, component invocation, `count=2` check, and marker assertion
are unchanged; all pre-existing Copy call sites still pass.

Focused result: **3 passed / 0 failed**. Full workspace result: **640/0/0 across
59 binaries**. These executions established the updated intended behavior; Step 3
subsequently added the broader soundness/regression matrix and sanitizer evidence.

## 7. Step 3 — Non-Copy Runtime and Regression Tests

### Sanitized component runtime matrix

New `compiler/nexa-codegen-c/tests/state_noncopy_runtime.rs` builds generated C
with strict warnings and `-fsanitize=address,undefined`, invokes the exported
component, and checks its two-node tree/marker. All six tests pass:

| Test | Coverage |
| --- | --- |
| `string_replace_and_with_are_sanitized` | String old-value return, stored replacement, borrowed `with`, and a captured Usize. |
| `vec_i32_replace_and_with_are_sanitized` | Two allocated Vec values, old/new lengths, replace/with, and a capture. |
| `struct_replace_and_with_are_sanitized` | A struct containing String and I32; old fields and new borrowed fields. |
| `with_captures_and_owned_result_are_sanitized` | Borrowed String capture, move String capture, and an owned String closure result. |
| `copy_state_operations_regress_under_sanitizers` | Copy I32 get/set/replace/with/update behavior. |
| `non_copy_component_registers_hook_and_runs_body` | Non-Copy replace/with in the component body and in an `on mount` closure; emitted C contains `nx_ui_hook(`. |

ASan address checks and UBSan remain enabled with halt-on-error. Leak checking
is disabled **only because the existing UI state/node arenas intentionally
retain process-lifetime allocations**. These runs therefore must not be cited
as leak-free state storage. They found no invalid free, double-free, or UB in
the supported cases; they are not a proof for every possible payload type.

### Enum, nested, and retained-guard controls

`state_enum_gate` expanded from 12 to **18 passing tests**. Step 3 added:

- Result<String, I32> `with` rejection.
- Vec<Option<String>> and struct-containing-Option<String> `with` rejections.
- Drop-free but nominally non-Copy user-enum `with` rejection through the
  additive gate.
- Explicit Option<String> get/set/update checks proving their older Copy
  diagnostics still fire.
- A derived-Copy user-enum replace/with emission control.

No MIR RuntimeOp or C codegen path for `get_clone` exists; only its frozen sema
registration is present. Consequently no backend get_clone guard or execution
test is claimed. Existing String/Vec get/set/update tests also remain green.

### Existing regressions and hook boundary

- All **23** filtered native State tests pass, including the three updated Step
  2 tests and pre-existing Copy/reentrancy coverage.
- Canonical `v01_toggle_end_to_end_dumps_tree` passes separately and in the full
  workspace; its expected tree assertion was not changed.
- The hook test proves component-body execution and hook registration only.
  `runtime/nexa-ui/nxr_ui.c` explicitly stores hook thunks and never invokes
  them. No hook dispatch, OQ-UI-16/OQ-UI-18 resolution, or escaping-handler
  claim is made.

Full workspace result: **652/0/0 across 60 binaries**. Non-Copy enum runtime
support remains rejected and untested as supported behavior; the ordinary
non-state Option/Result control remains emission-only because the separate Core
enum ownership defect is out of scope.

## 8. Step 4 — Documentation

Updated the API/limitation documents and stale comments without changing the
abstract State contract or runtime behavior:

- `docs/runtime/RUNTIME_API.md`: operation-by-operation C payload scope;
  old-ownership transfer for replace; synchronous const-borrow with; the
  recursive non-Copy enum gate and examples; retained get/set/update guards;
  unavailable get_clone; reentrancy; sanitizer/leak scope; Rust-mirror and hook
  boundaries; and a link to Known Limitations.
- `docs/release/KNOWN_LIMITATIONS.md`: new current 9B.1d section cross-linking
  the Runtime API and report. It records the tested-shape limit, process-lifetime
  arenas/no slot destructor, Core enum defect, unchanged Rust mirror, and missing
  hook dispatch. Outdated statements that String replace/with remain Copy-only
  were removed. The older user-enum workaround and its removal condition remain,
  now explicitly alongside the additive State gate.
- `docs/ui/STATE_MODEL.md`: the old Copy-only status is marked historical and a
  9B.1d implementation update records the enabled shapes and remaining deviations.
- `runtime/nexa-ui/nxr_ui.h` and `runtime/nexa-ui/tests/test_nxr_ui.c`: stale
  Copy-only comments now describe the 9B.1d scope. These are comment-only edits;
  signatures, ABI, runtime instructions, and test logic are unchanged.

Documentation cross-reference checks passed. The full workspace remains
**652/0/0 across 60 binaries** (`/tmp/nexa-9b1d-step4-tests.log`).

## 9. Spec Corrections Made

No abstract signature, ownership rule, or reentrancy rule was changed. Only
implementation-status/limitation text and comments were updated to match the
tested backend. No parser, sema, HIR, MIR, runtime executable code/ABI, or other
frozen-stage source was edited; the runtime header/test edits are comments only.

## 10. Commits Created

- Step 0: `95c6112` — `fix(codegen): gate non-Copy enum payloads from state ops`.
- Step 1: `a8e7c5a` — `fix(codegen): restrict Copy guard to get/set/update/get_clone only`.
- Step 2: `203c6ff` — `test(codegen): update 9B.1a-fix tests for non-Copy replace/with`.
- Step 3: `f6e38f0` — `test(codegen): non-Copy replace/with tests (String, Vec, Struct)`.
- Step 4: `a1a4dae` — `docs(runtime): non-Copy replace/with contract and enum gate`.
- Step 5, this commit: `docs(report): complete 9B.1d non-Copy replace/with`.
- Branch: `arena/cc28f5c6-nexa`.
- Starting HEAD for this session: `532eb16` (`docs(report): Option/Result
  non-Copy soundness probe`).

## 11. What Was NOT Done

- Non-Copy get/set/update/get_clone was not enabled. Get/set/update retain their
  Copy guards; get remains permanently Copy-only; get_clone has no backend path.
- No non-Copy enum runtime support was added. The Core enum defect was not fixed,
  and no drop was suppressed to hide it. Both the older user-enum declaration
  workaround and the additive State gate remain.
- No hook/handler dispatch, OQ-UI-16/OQ-UI-18 resolution, dependency tracking,
  dirty scheduling, or re-render work was added. The component test executes its
  body and registers a hook; it does not execute the hook through a dispatcher.
- No universal all-type ownership proof or leak-free State storage claim is made.
  Box/Shared/custom Drop/interior mutability remain outside the tested contract,
  and sanitizer leak checking is disabled because arenas retain allocations.
- No parser, sema, HIR, MIR, runtime executable code/ABI, or other frozen-stage
  source was modified. Runtime header/test changes are comments only.
- No test was deleted or ignored. The three conflicting tests were strengthened
  into component executions as required.
- 9B.1e/9B.1f/9B.1g/9B.2/9B.3 were not started.

## 12. Remaining Open Items for 9B.1e

1. **Core enum ownership:** borrowed observation/consumption, owned return,
   struct storage, and wildcard cleanup still have the separately reproduced
   Option/Result/user-enum defects. The proper ownership-lowering fix and its
   lifecycle matrix must land before either enum gate is removed.
2. **Non-Copy set and slot lifetime:** `nx_ui_state_write` is still a size-checked
   memcpy and State records have no type-directed drop metadata. Non-Copy set
   needs destruction of the displaced value exactly once, a defined owner for the
   new value, and an explicit slot/arena teardown policy. Replace must preserve
   its established invariant: the old allocation moves to the result, while the
   new allocation belongs to the slot.
3. **Payload boundary:** String, Vec<I32>, and the tested owned struct are not a
   proof for Box/Shared/custom Drop/interior mutability. OQ-UI-18 needs an
   explicit structural policy before those cases are claimed or dirty tracking is
   called sound for them.
4. **Later operations:** get_clone needs real Clone glue rather than bytewise
   duplication; non-Copy update needs mutable overwrite/drop semantics. These
   remain separate later-milestone decisions. Get remains Copy-only.
5. **Rust mirror:** `runtime/nexa-ui/src/lib.rs` is unchanged and has different
   bounds/API. Any mirror work requires an explicit scope decision and matching
   tests; it must not be inferred from the generated-C result.
6. **Hooks:** lifecycle thunks are stored but never invoked. Hook dispatch and
   escaping-environment lifetime remain OQ-UI-16 work, not a side effect of State
   replace/with.

## 13. Next Session Handoff (9B.1e)

**Entry state:** start from this Step 5 report commit on
`arena/cc28f5c6-nexa` with a clean tree. The verified starting suite is **652/0/0
across 60 binaries**; logs are `/tmp/nexa-9b1d-step5-build.log` and
`/tmp/nexa-9b1d-step5-tests.log`. Rust/Cargo 1.97.0 are already provisioned in
this environment; do not reprovision unless a new environment lacks them.

**First actions for the approved 9B.1e scope:**

1. Confirm the milestone's exact non-Copy set/lifecycle authorization before
   editing frozen stages. Design where type-directed drop metadata lives and how
   slot teardown owns it; currently neither exists.
2. Add lifecycle tests before relaxing set's Copy guard: displaced String/Vec/
   struct values are dropped exactly once, the new value remains owned by the
   slot, chained set/replace operations preserve ownership, and scope/slot
   teardown has defined behavior. Keep replace's old-value transfer regression
   tests unchanged and passing.
3. Keep get/set/update restrictions except for the explicitly approved set change;
   do not pull get_clone/update into 9B.1e. Keep every non-Copy enum rejection
   until the separate Core fix and its lifecycle matrix pass.
4. Run ASan/UBSan for invalid ownership and UB. Enable LSan only when arena
   teardown makes leak results meaningful; until then use `detect_leaks=0` and
   state that limitation. Re-run the 18 enum-gate tests, six sanitized runtime
   tests, 23 native State tests, canonical V-01, and the full workspace.
5. Update Runtime API, STATE_MODEL, Known Limitations, and the phase report with
   the actual implemented boundary. Obtain a separate explicit decision before
   changing the Rust mirror or starting hook dispatch/later milestones.

**9B.1e has not been started in this session.** This report is the required
stopping point; no later-milestone code, test, or documentation work was performed.
