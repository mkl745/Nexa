# Nexa Phase 09 9B.1h Report — OQ-UI-18 Resolution (Interior Mutability)

## 1. Executive Summary

The 702/0 baseline passed. Step 0 found that a `RefCell<I32>` state payload passes C emission without E0920, contrary to the session's premise. The mandatory stop condition applies: the general rejection cannot honestly be described as already enforced. OQ-UI-18 remains open; no implementation or resolution was made.

## 2. Session Status

**BLOCKED** — the required complete gate is absent. The hard deliverable requiring a committed STATE_MODEL resolution is not met. This report is a partial-work commit, not a completed resolution.

## 3. Toolchain

- rustc: `1.97.0 (2d8144b78 2026-07-07)`; cargo: `1.97.0 (c980f4866 2026-06-30)`; provisioned from the requested `arena-rust-toolchain[all]==1.97.0` wheels.
- `cargo build --offline -p nexa`: passed; existing unused `W1002` warning.
- `cargo test --workspace --lib --tests`: passed, 702 passed / 0 failed across 63 result summaries; exit 0.
- Baseline verified (702/0): yes. Both prerequisite files exist.

## 4. Step 0 — Current Behavior Verification

- `nexa-sema/src/builtins.rs` registers `Mutex<T>`, `RefCell<T>`, and `LocalCell<T>`; `Shared<T>` is a sharing wrapper, not by itself an interior-mutation primitive. ADR-0004 and the memory model describe cells, Mutex and atomics, with mutation through Shared mediated by such primitives. Searches of sema builtins found no `Cell`, `RwLock`, `UnsafeCell`, or `AtomicI32` builtin; specification-level atomics should not be confused with an implemented builtin. `LockGuard` is a lock handle, not established here as an independently constructible interior-mutation primitive. No claim is made that this exhausts possible user-defined or future primitives.
- `Mutex<I32>` → E0920: **yes**, verified by existing `mutex_state_payload_is_rejected_without_changing_enum_gate` and `mutex_get_clone_remains_e0920_without_duplicate_diagnostics` tests (both passed individually). Its separate recursive predicate walks owned ADT fields/variants, arrays, vectors, boxes, Shared, ranges, futures, tuples and closure environments. This is the **9B.1e**, not 9B.1d, Mutex gate; the 9B.1d walk detects non-Copy enums at operations and does not classify interior mutability.
- `RefCell<I32>` → E0920: **no**. An ephemeral integration probe using the existing `state_enum_gate.rs` parse → sema → HIR → verified MIR → `emit_c11` harness emitted C successfully for:

  ```nx
  use std::sync::RefCell;
  use ui::State;
  pub component Bad(take cell: RefCell<I32>) {
      state value: RefCell<I32> = cell
      view { Text(text: "x") }
  }
  ```

  This proves a gap in the State payload gate, not a working end-to-end RefCell mutation API or a runtime tracking demonstration. The temporary test was removed. A separate `RefCell {}` single-file construction probe panicked in sema and provides no evidence of successful construction.
- `LocalCell<T>`: registered in sema; no dedicated Mutex-style predicate was found. Its actual state-declaration emission was not independently verified. `Cell`, `RwLock`, `UnsafeCell`, and named atomic wrappers: no such builtin found, so E0920 behavior is not established. `Shared<Mutex<T>>` is structurally covered by the Mutex predicate; bare Shared is not rejected merely for being Shared. Other nested cells have not been dynamically verified.
- Diagnostic for Mutex: E0920 at codegen, `State<T> does not support Mutex<T> payloads; interior-mutable State payload policy remains open (OQ-UI-18); T = {payload}`. The wording explicitly says the policy is open. RefCell probe produced no diagnostic.
- Implementation: `compiler/nexa-codegen-c/src/emit.rs`, `state_payload_contains_mutex` and `check_state_mutex_payload`, called at `RuntimeOp::UiStateSlot`; `state_payload_contains_non_copy_enum` / `check_state_enum_payload` implement the distinct 9B.1d operation gate. `compiler/nexa-mir/src/lower.rs::mono_ty` has a special `MirTy::Mutex` lowering but lowers other nominal structs as ADTs; the Mutex predicate checks their fields, not their nominal RefCell identity. Semantically registered cell definitions have no fields in `builtins.rs`.
- Gap: **yes**, RefCell is accepted through C emission. No gate addition was made: the mandatory Step 0 instruction explicitly says to stop and mark the resolution BLOCKED if a type slips through.

## 5. Step 1 — Resolution Recorded

- Decision: **not recorded**; OQ-UI-18 remains OPEN pending a follow-up that addresses the discovered enforcement gap and validates the intended scope.
- Exact §19 text added: none. Exact §2 rule added: none. Revisit criteria recorded: none. `KNOWN_LIMITATIONS.md` updated: no; its statement that OQ-UI-18 remains open is still accurate.
- Code changes: none. Resolution commit hash: none.

## 6. Commits Created

This report is committed as `docs(report): record blocked OQ-UI-18 verification`; its commit contains only `reports/PHASE_09_9B1H_REPORT.md`. The commit hash can be obtained with `git log -1` (a commit cannot contain its own final hash).

## 7. What Was NOT Done

- No STATE_MODEL resolution or normative rule, limitations update, or complete deliverable: Step 0's mandatory stop condition was triggered.
- No gate, compiler, runtime, parser, sema, HIR, or Core changes; no 9B.1g or 9B.2 work. The optional tiny-fix wording elsewhere in the request conflicts with its explicit Step 0 stop instruction; the stop was followed.
- No blanket claim that all cell types, atomics, or arbitrary user-defined interior-mutable types are rejected or even implemented.

## 8. Remaining Open Items — 9B.1 and 9B.2

- 9B.1a–f: done per prerequisite and existing reports; 9B.1g: BLOCKED on Core/MIR reassignment and drop semantics; 9B.1h: **BLOCKED**, OQ-UI-18 still open. 9B.1 is not complete.
- 9B.2 readiness: not established in this decision-only investigation; do not infer it is unblocked. OQ-UI-16 and erased escaping closure representation need an ADR; assess whether the unresolved interior-mutation policy is also a prerequisite before beginning.

## 9. Next Session Handoff (9B.2)

The runtime stores `{fn, env, env_size}` thunks but does not invoke handlers (9A.1.5). OQ-UI-16 requires an ADR before/during handler invocation work. First, triage the demonstrated RefCell State gate gap and decide the policy and enforcement scope, including nested cells and available APIs; add focused regressions if implementing a follow-up. Re-provision Rust if needed, verify state from file contents and rerun the baseline. Do not treat the temporary probe as a committed regression test.

## 10. Final Honest Assessment

The baseline and targeted Mutex tests pass, but RefCell contradicts the assumed blanket rejection. A report-only partial commit documents the blocker; the requested resolution and its hard commit gate remain unmet.
