# Nexa Phase 09 9B.1a-fix Report — Copy Guard for State::get/set

## 1. Executive Summary

Closed the pre-existing codegen soundness gap for `State::get` and
`State::set`. Both operations now check the MIR payload type with the same
`is_copy` property used by `State::replace`; non-Copy payloads fail emission
with the existing `E0920` diagnostic instead of reaching the bytewise
`nx_ui_state_read`/`nx_ui_state_write` path. Copy payloads retain their
previous behavior.

Added seven granular tests: three end-to-end Copy-payload tests covering
`get`/`set`/`replace` for `I32`, `Bool`, and `F32`, and four negative tests
covering `String` and `Vec<I32>` with `get` and `set`. The final workspace
result is **605 passed / 0 failed** (598 baseline + 7 new). No parser, sema,
HIR, or MIR files were changed; `get_clone`, `with`, and `update` were not
changed.

## 2. Session Status

**PASSED**

All requested code, tests, regression checks, and commits completed. Non-Copy
payload support with drop/clone glue remains out of scope (9B.1c), and no OQ
was resolved.

## 3. Toolchain

- rustc/cargo version: `rustc 1.97.0 (2d8144b78 2026-07-07)` /
  `cargo 1.97.0 (c980f4866 2026-06-30)`, provisioned from the prescribed
  PyPI wheels.
- `cargo build --offline -p nexa`: passed before the test additions and after
  the codegen change.
- `cargo test --workspace --lib --tests`: **598 passed / 0 failed** at
  baseline (57 test binaries), verified before any edit.
- Final `cargo test --workspace --lib --tests --offline`: **605 passed / 0
  failed** (57 test binaries).
- Baseline 598/0 verified: **yes**.

## 4. Step 1 — Copy Guard

- Files changed (path, function, line):
  - `compiler/nexa-codegen-c/src/emit.rs`, `CEmitter::emit_runtime_call`:
    `RuntimeOp::UiStateGet` at lines 1689–1713 and `RuntimeOp::UiStateSet` at
    lines 1714–1740.
  - `get` checks `dest_ty` (the returned payload type). `set` checks the
    reference-stripped value argument type because its destination is `()`.
- Diagnostic code used: **E0920** (`E_CODEGEN`; no new diagnostic code).
- Message wording:
  - `State<T>::get requires a Copy payload; T = {payload} is not Copy`
  - `State<T>::set requires a Copy payload; T = {payload} is not Copy`
  - For example, the tests observe `T = String` and `T = Vec<I32>`.
- Existing `replace` guard untouched: **yes**. Its emission arm and diagnostic
  were not edited; all three pre-existing replace tests still pass.
- Commit hash: `7a5071f9b099756939ca9ce2775893b02131f8d5`.

## 5. Step 2 — Tests

- Positive tests (Copy types): **3 / 3 passed**.
  - `state_i32_get_set_replace_copy_payload_works`
  - `state_bool_get_set_replace_copy_payload_works`
  - `state_f32_get_set_replace_copy_payload_works`
  - Each compiles and runs a component through `get -> set -> get -> replace
    -> get`; its marker node is emitted only when all observed values match.
- Negative tests (non-Copy): **4 / 4 passed**.
  - `state_string_get_non_copy_payload_rejected_at_codegen`
  - `state_string_set_non_copy_payload_rejected_at_codegen`
  - `state_vec_i32_get_non_copy_payload_rejected_at_codegen`
  - `state_vec_i32_set_non_copy_payload_rejected_at_codegen`
  - Each asserts the operation/type-specific E0920 message and that no object
    artifact is produced.
- Regression: all **598 pre-existing tests pass: yes**.
- V-01 regression: **yes** — `v01_toggle_end_to_end_dumps_tree` passes with
  its canonical dump unchanged.
- 9B.1a replace regression: **yes** — emission, end-to-end, and non-Copy
  rejection tests pass unchanged.
- Total new tests: **7**.
- Total workspace (before → after): **598/0 → 605/0**.
- Commit hash: `4f086e15e7137ded76096e28cb676329192445d1`.

## 6. Commits Created

| Hash | Message | Files changed |
| --- | --- | --- |
| `7a5071f9b099756939ca9ce2775893b02131f8d5` | `fix(codegen): enforce Copy bound on State::get and State::set` | `compiler/nexa-codegen-c/src/emit.rs` |
| `4f086e15e7137ded76096e28cb676329192445d1` | `test(codegen): Copy guard tests for State::get/set` | `compiler/nexa-codegen-c/tests/native_tests.rs` |
| This report commit | `docs(report): record 9B.1a-fix Copy guard results` | `reports/PHASE_09_9B1A_FIX_REPORT.md` |

## 7. Remaining Open Items for 9B.1b

- The typed synchronous closure adapter for `with`/`update` remains 9B.1b
  work. `get_clone` and non-Copy drop/clone glue remain 9B.1c work; their
  behavior was deliberately left unchanged here.
- Is 9B.1b UNBLOCKED? **yes**, for its existing scoped adapter work.
- Any new limitations introduced: **none for Copy payloads**. Non-Copy
  `get`/`set` are intentionally unsupported and now fail closed with E0920
  rather than emitting an ownership-aliasing bytewise operation; full
  non-Copy support remains deferred to 9B.1c.

## 8. Final Honest Assessment

The requested `get`/`set` soundness gap is closed at the C emission boundary,
and the positive tests demonstrate that Copy state transitions still execute
correctly. The negative tests demonstrate that both owned non-Copy payload
shapes are rejected before an artifact is produced. The replace guard and
V-01 behavior are unchanged, and the complete workspace suite is green.

This is not a claim of general non-Copy `State<T>` support: drop/clone glue,
`get_clone`, `with`, `update`, dirty tracking, and the other previously
documented UI limitations remain outside this micro-fix. No OQ was resolved
and 9B.1b was not started.
