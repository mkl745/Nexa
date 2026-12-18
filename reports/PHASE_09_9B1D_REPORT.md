# Nexa Phase 09 9B.1d Report — Non-Copy for State::replace/with

## 1. Executive Summary

**IN PROGRESS: Steps 0–2 are implemented and the workspace is green; Step 3 is
next.** Step 0 added the mandatory recursive State enum gate. Step 1 enabled
non-enum non-Copy replace/with while preserving get/set/update guards. Step 2
converted the three conflicting old rejection tests into successful component
executions without deleting or weakening them.

The unmodified baseline was **628/0/0 across 58 test binaries**. Step 0 was
**638/0/0 across 59**. Step 1's intentional intermediate run was **637/3/0**,
with only the three reserved old assertions failing. After their Step 2 update,
the full workspace is **640 passed / 0 failed / 0 ignored across 59 binaries**.
Offline `cargo build -p nexa` passes at each implementation step.

## 2. Session Status

- Current step: **Step 2 complete; full workspace green**.
- Next step: **Step 3**, expanding sound non-Copy runtime, rejection, capture,
  Copy-regression, V-01, and component/hook coverage.
- Steps 4–5: **not started**.
- 9B.1e and all later milestones: **not started**.
- No parser, sema, HIR-lowering, MIR, runtime, or other frozen-stage change was
  needed or made.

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

New `compiler/nexa-codegen-c/tests/state_enum_gate.rs` contains ten emission
tests:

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

`state_enum_gate` now has **12 passing emission tests**. The temporary Step 0
String-old-guard test became a positive String replace/with emission test, and
Vec<I32>/struct-String positive emission controls were added. All Option/Result,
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
59 binaries**. These executions establish the updated intended behavior, while
Step 3 remains responsible for the broader soundness/regression matrix and any
sanitizer evidence.

## 7. Step 3 — Non-Copy Runtime Tests

**PENDING.** Step 0 added only the ten enum-gate/emission tests listed above.
Sound String/Vec/struct replace/with execution, captures, retained guards,
Copy regressions, V-01, and the requested component/hook case have not yet been
added or claimed.

## 8. Step 4 — Documentation

**PENDING.** `docs/runtime/RUNTIME_API.md` and
`docs/release/KNOWN_LIMITATIONS.md` have not been changed for the final
non-Copy contract.

## 9. Spec Corrections Made

None. No normative specification or frozen compiler stage was edited. The new
check is implemented entirely in C codegen as required.

## 10. Commits Created

- Step 0: `95c6112` — `fix(codegen): gate non-Copy enum payloads from state ops`.
- Step 1: `a8e7c5a` — `fix(codegen): restrict Copy guard to get/set/update/get_clone only`.
- Step 2, this commit: `test(codegen): update 9B.1a-fix tests for non-Copy replace/with`.
- Starting HEAD for this session: `532eb16` (`docs(report): Option/Result
  non-Copy soundness probe`).
- No Step 3–5 commit exists yet.

## 11. What Was NOT Done

- Get/set/update Copy guards were not removed or weakened; get_clone remains
  unimplemented rather than silently enabled.
- No test was deleted or ignored; the broader Step 3 runtime/rejection matrix is
  not complete yet.
- No non-Copy set/get/update/get_clone support was added.
- No Core enum fix, drop suppression, OQ-UI-16/OQ-UI-18 work, handler/hook
  dispatch work, or 9B.1e/9B.1f/9B.1g/9B.2/9B.3 work was started.
- No parser, sema, HIR, MIR, or runtime source was modified.

## 12. Remaining Open Items for 9B.1e

The Core non-Copy enum ownership defect remains open and is deliberately gated
rather than fixed here. Non-Copy set/update/get_clone lifecycle semantics also
remain outside the enabled replace/with scope. These items must not be described
as resolved by the Step 0 diagnostic gate. Detailed handoff criteria will be
updated after the requested 9B.1d steps are complete.

## 13. Next Session Handoff (9B.1e)

9B.1e has not been started. The immediate continuation is **9B.1d Step 3**, not
9B.1e: add the specified sound String/Vec/struct runtime tests, closure
captures, enum/nested rejections, retained guards, Copy regressions, V-01, and
the requested component/hook case; then update this report and make the separate
Step 3 commit. Do not begin 9B.1e until the final 9B.1d report explicitly hands
off.
