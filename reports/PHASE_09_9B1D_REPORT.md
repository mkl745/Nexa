# Nexa Phase 09 9B.1d Report — Non-Copy for State::replace/with

## 1. Executive Summary

**IN PROGRESS: mandatory Step 0 is implemented and verified; Steps 1–5 are pending.**
This commit adds an additive, recursive, State-operation-only E0920 gate for
payloads that structurally contain non-Copy enums. It closes the builtin
`Option`/`Result` gap before the existing replace/with Copy guards can be
removed. It does not yet enable non-Copy replace/with.

The unmodified baseline was **628 passed / 0 failed / 0 ignored across 58 test
binaries**. After Step 0, the workspace result is **638 passed / 0 failed / 0
ignored across 59 test binaries**. Offline `cargo build -p nexa` passed both
before and after the change.

## 2. Session Status

- Current step: **Step 0 complete and tested**.
- Next step: **Step 1**, restricting the Copy guard to get/set/update/get_clone
  only after this Step 0 commit exists.
- Steps 2–5: **not started**.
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

The gate runs before the existing temporary Copy guard for `State::replace`
and for `State::with`. `State::update` deliberately retains its older guard and
diagnostic path. Get/set guards are untouched. No MIR or codegen `get_clone`
operation was found; its sema registration remains unchanged.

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

These are compile/emission tests, not claims that non-Copy State operations now
run. The replace/with Copy guards remain present. No sanitizer or runtime
soundness claim is made for the rejected enum cases. Ordinary non-state
Option/Result coverage is intentionally emission-only because the separately
documented Core enum ownership defect remains out of scope.

## 5. Step 1 — Per-Operation Guard

**PENDING.** The replace/with Copy guards have not been removed or restricted.
Get/set/update guards remain unchanged. No non-Copy replace/with support is
claimed yet.

## 6. Step 2 — Conflicting Test Updates

**PENDING.** The three 9B.1a-fix rejection tests remain unchanged and passing:
`state_replace_non_copy_payload_rejected_at_codegen`,
`state_string_with_non_copy_payload_rejected_at_codegen`, and
`state_vec_i32_with_non_copy_payload_rejected_at_codegen`.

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

- Step 0, this commit: `fix(codegen): gate non-Copy enum payloads from state ops`.
- Starting HEAD for this session: `532eb16` (`docs(report): Option/Result
  non-Copy soundness probe`).
- No Step 1–5 commit exists yet.

## 11. What Was NOT Done

- No Copy guard was removed or weakened.
- No conflicting old test was deleted, ignored, or rewritten.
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

9B.1e has not been started. The immediate continuation is **9B.1d Step 1**, not
9B.1e: preserve this Step 0 gate, restrict only the replace/with Copy guards as
specified, rerun the focused and workspace suites, update this report, and make
the required separate Step 1 commit. Do not begin 9B.1e until the final 9B.1d
report explicitly hands off.
