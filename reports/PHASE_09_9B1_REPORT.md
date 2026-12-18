# Nexa Phase 09 9B.1 Report — State Operations

## 1. Executive Summary

The prescribed Rust toolchain was successfully provisioned from PyPI. The prerequisite build and full workspace test suite were verified: 595 passed, 0 failed. Inspection established that the generated-C state path remains byte-oriented and that ownership operations cannot be safely introduced as a local C ABI substitution: current codegen emits only `UiStateSlot`, `UiStateGet`, and `UiStateSet` operations and has no type-directed drop/clone glue or generated synchronous update/with thunks. Per the explicit frozen-HIR gate, implementation stopped before changing runtime/codegen semantics. This report is committed as the smallest safe, honest deliverable.

## 2. Session Status

**BLOCKED** — no state-operation implementation was made. Adding typed callbacks to the ABI without corresponding compiler-generated type glue would claim ownership guarantees that are not actually met.

## 3. Toolchain

- rustc version: `1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: passed
- `cargo test --workspace --lib --tests`: passed; 595 passed / 0 failed across 57 test suites
- Prior state verified (595/0, STATE_MODEL, 9B0 report): yes; `runtime/nexa-ui/src/lib.rs` also exists

## 4. Step 1 — Ownership-Safe State Storage

- Current memcpy path: `runtime/nexa-ui/nxr_ui.c`, `nx_ui_state_read` and `nx_ui_state_write`; the slot record stores `size` and an untyped zero-initialized `bytes` allocation. `compiler/nexa-codegen-c/src/emit.rs` emits those functions directly for state reads/writes.
- New typed storage design: not implemented; blocked pending type-directed ownership glue from compiler/codegen.
- Drop/clone mechanism: none in generated-C runtime today. Rust `State<T>` in `runtime/nexa-ui/src/lib.rs` uses `Rc<RefCell<StateCell<T>>>`, but its current `get` is `T: Clone`, and current `set` assignment has no explicit operation contract surface for replace/update/with or dirty marking. It is not a substitute for generated-C ownership semantics.
- C ABI changes: none. Existing ABI remains `nx_ui_state_slot(ctx, ordinal, size)`, `nx_ui_state_read(state, out, size)`, and `nx_ui_state_write(state, value, size)`.
- Rust surface changes: none.
- HIR/codegen gap: no parser/sema/HIR files were changed. Frozen HIR currently lowers state slot/get/set only. `UiStateSlot` exposes the initializer closure's return type to codegen, but generated code passes only `sizeof(T)` to the runtime; there is no emitted drop/clone function pointer or established per-type drop/clone glue. `UiStateGet` emits a byte read without enforcing `T: Copy`; `UiStateSet` emits a byte write. `UiStateReplace`, `UiStateUpdate`, and `UiStateWith` runtime operations/emissions are not present in the inspected codegen dispatch. A safe implementation needs codegen/MIR type-directed glue and operation representations (including non-escaping callback thunks for update/with); if those operations are not represented in frozen HIR/MIR, HIR/MIR lowering must add them and carry the callable/type information. The session instruction forbids those changes, so Step 1 is blocked before ABI changes.
- Commit hash: see §10.

## 5. Step 2 — Codegen

- Codegen changes: none; blocked by §4.
- Each operation's C emission: existing slot/get/set only; get uses `nx_ui_state_read`, set and initializer use `nx_ui_state_write`. `get_clone`, `replace`, `update`, and `with` are not emitted by this runtime-op switch.
- V-01 regression: prerequisite full tests pass, but no separate V-01 re-run/change was made in this blocked session.
- Commit hash: N/A (no codegen changes).

## 6. Step 3 — OQ-UI-18 Decision

- Option chosen: C — defer; interior-mutability mutation tracking is not implemented.
- OQ-UI-18 remains OPEN. State payload mutation through interior mutability cannot be observed by state write operations without a type policy or mutation interception.
- STATE_MODEL §2 update: none.
- Commit hash: N/A.

## 7. Step 4 — Tests

- Unit tests per operation: none added; blocked implementation.
- Non-Copy payload tests: none added.
- Copy payload regression: existing workspace suite passed; no new targeted tests.
- Drop semantics tests: none added.
- Immediate read-after-write: none added.
- Update reentrancy: none added. Normative STATE_MODEL §3.2 specifies same-slot reentrancy during update as runtime panic; no behavior change made.
- Per-instance slot preservation: existing tests were not modified; no non-Copy-specific test.
- C ABI smoke test: existing suite included in 595/0; no ownership/drop smoke test added.
- End-to-end tests: no new E2E; no separate V-01 execution beyond workspace test suite.
- Regression: all 595 pre-existing pass: yes
- Total new tests: 0
- Total workspace (before → after): 595 → 595

## 8. Step 5 — Documentation

- RUNTIME_API.md updated: no; documenting a nonexistent ownership-safe ABI as available would be misleading.
- Drop semantics documented: existing normative contract is in STATE_MODEL §3.2; generated C runtime still does not provide it.
- STATE_MODEL.md §2 update: none; OQ-UI-18 remains open.

## 9. Spec Corrections Made

- None.

## 10. Commits Created

- See current-session commit for this report. Files changed: `reports/PHASE_09_9B1_REPORT.md` only. No implementation changes are represented as complete.

## 11. What Was NOT Done

- Typed ownership-safe C storage, destroy/drop behavior, clone path, set/replace/update/with/get_clone semantics, generated callback glue, C ABI smoke tests, non-Copy tests, and new E2E were not implemented because codegen lacks the typed ownership glue/operation lowering required to make them correct under the frozen frontend constraint.
- No parser, sema, HIR, or MIR changes were made.

## 12. Remaining Open Items for 9B.2

- 9B.2 is **BLOCKED by completion of 9B.1's prerequisites**, not by OQ-UI-16 itself. The state path must first gain compiler-generated typed drop/clone operations and the operation representations needed by runtime/codegen.
- OQ-UI-18 remains OPEN (Option C). OQ-UI-16 and OQ-UI-19 through OQ-UI-23 remain untouched/open.
- Exact 9B.1 blocker: frozen HIR/MIR currently provides slot/get/set but no fully specified codegen representation for state drop/clone glue or update/with closure thunks. Either add those operation/type-glue representations in a permitted future compiler phase or explicitly constrain this implementation to a smaller surface before claiming non-Copy safety.

## 13. Next Session Handoff (9B.2)

- 9B.2 needs no evidence about OQ-UI-16 from this session; this session did not alter handler representation or invocation.
- Recommended first task: unblock and implement the ownership-safe typed state path before attempting handler invocation; preserve the normative operation semantics in STATE_MODEL §2–§3.
- Reminder: re-provision Rust 1.97.0 from PyPI per the repository/session instructions and verify the baseline with file contents and tests. Do not assume `/tmp` persists.

## 14. Final Honest Assessment

Toolchain provisioning and all prerequisite checks succeeded. The workspace is unchanged except for this report; baseline tests remain green. No ownership-safe state operation is claimed. The immediate next requirement is a compiler/codegen design that supplies type-specific drop/clone glue and synchronous update/with thunks without violating the frozen-HIR boundary. Until then, non-Copy state in generated C remains unsupported/unsafe as noted by the prior report and normative specification.
