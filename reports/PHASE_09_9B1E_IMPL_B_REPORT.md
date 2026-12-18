# Nexa Phase 09 9B.1e-impl-b Report — Wire Drop Fn into State::set

## 1. Executive Summary

Provisioned the requested Rust 1.97.0 toolchain; verified the untouched 662/0 baseline before changes; accepted all five Part A resolutions and committed them before implementation. Added per-slot drop callback registration, fresh/initialized tracking, drop-before-write runtime ABI, drop-aware non-Copy State::set codegen, partial-move and Mutex payload E0920 guards, regression tests, and implementation documentation. All work is committed.

## 2. Session Status

PASSED_WITH_DOCUMENTED_LIMITATIONS

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: passed.
- `cargo test --workspace --lib --tests`: baseline 662 passed / 0 failed; final 670 passed / 0 failed (61 test-result summaries).
- Baseline verified (662/0): yes.
- `cargo fmt --all -- --check`: not clean due existing repository-wide formatting drift in untouched legacy regions (including prior `emit.rs`/`native_tests.rs` sections and parser/sema/MIR files); newly added Rust sections were formatted manually. No unrelated formatter rewrite was applied.

## 4. Part A — 5 Design Resolutions

- Q1 (drop order): accepted default — drop the previous initialized value before copying the incoming owned value into the slot. MIR provides a materialized incoming temporary, so it remains available throughout the old-value destructor.
- Q2 (slot teardown): accepted default — defer slot teardown to 9B.4. This session makes no claim of leak-free State lifetime or final slot-value destruction.
- Q3 (destructor reentrancy): accepted default — same-slot access during drop panics, including reads and writes; access to other slots remains independent. The runtime marks the slot as dropping before invoking user cleanup.
- Q4 (Mutex<T>): accepted default — no Mutex payload support is added; an additional recursive State-payload E0920 guard rejects Mutex wrappers at slot emission, without changing the existing Option/Result/enum gate. OQ-UI-18 remains open and MIR `needs_drop` is not changed.
- Q5 (non-Copy move transfer): accepted default — pass `&_tmp` to `nx_ui_state_write_drop`; runtime drops the previous slot value then copies the temp into the slot; MIR move state suppresses local cleanup of the transferred temporary.
- Any BLOCKED: no.

---

## 5. Step 1 — Slot ABI

- New function signature (header): `uint64_t nx_ui_state_slot_with_drop(uint64_t ctx, uint64_t ordinal, size_t size, nx_ui_drop_fn drop_fn)`; `nx_ui_drop_fn` is `void (*)(void *)`.
- Implementation details: slot records now retain a fixed nullable callback and a separate `initialized` bit. Existing `(ctx, ordinal)` lookups validate both size and callback identity. Legacy `nx_ui_state_slot` registers a null callback; the additive API rejects null.
- Fresh-guard interaction: first raw initializer write marks initialized after copying; `fresh` remains independently consumed by `nx_ui_state_is_fresh`.
- Codegen emission change: at `UiStateSlot`, `needs_drop(T)` payloads call `nx_ui_state_slot_with_drop(..., nx_drop_<MirTyId>_void)`; other payloads retain `nx_ui_state_slot`.
- Focused validation: `cargo test -p nexa-codegen-c --test state_noncopy_runtime` passed (6/6), including sanitized existing State<String>/Vec/struct replace/with fixtures.
- Commit hash: `ec56064`.

## 6. Step 2 — Write_drop ABI

- New function signature (header): `void nx_ui_state_write_drop(uint64_t state, const void *value, size_t size)`.
- Drop-before-write logic: validates handle/access/size/with borrow/drop callback first; when initialized, clears the initialized bit, marks the slot dropping, calls its callback on the old slot bytes, then reacquires the slot and copies the incoming bytes. Fresh slots skip the callback. Raw `nx_ui_state_write` remains unchanged in meaning and marks initialized after the copy.
- Reentrancy check (per Q3): shared access checks reject the same slot while dropping, including reads and access routed through `with`/`update`; the existing write-in-with guard remains before any destructor call.
- Rust mirror added: no; this session's ABI is the C runtime, and the separately documented Rust API mirror is intentionally not changed.
- C ABI smoke test: verifies initialized overwrite calls once, the fresh first write does not call, subsequent overwrite calls once, and the new bytes are current. `cargo test -p nexa-ui --test c_abi_smoke` passed (2/2).
- Commit hash: `5d02d92`.

## 7. Step 3 — Codegen for Non-Copy Set

- Files changed: `compiler/nexa-codegen-c/src/emit.rs`; `compiler/nexa-codegen-c/tests/state_noncopy_runtime.rs`; `compiler/nexa-codegen-c/tests/state_enum_gate.rs`.
- Copy path unchanged: yes; Copy `T` still emits `nx_ui_state_write`.
- Non-Copy path: recursively applies the existing non-Copy enum E0920 boundary, then uses `nx_ui_state_write_drop` for `needs_drop(T)` and raw write for a non-Copy drop-free value.
- Temp handling (move suppression): `emit_call` materializes each MIR operand into `_aN` before dispatch; `set` passes its address. MIR has already marked the moved source local/temporary as moved, so its scope cleanup is suppressed; `_aN` is a C ABI staging temporary, not a MIR-owned local.
- Slot_drop emission at state decl: yes, implemented in Step 1.
- Tests added: sanitized State<String>, State<Vec<I32>>, and owned struct set with whole local moves and immediately observable post-set values; set Option<String>/user enum stays rejected; get/update Copy guards and Copy regression retained. Focused C tests passed (State runtime 9/9; enum gate 20/20 at the Step 3 commit).
- Commit hash: `e50e873`.

## 8. Step 4 — Partial-Move Guard

- Option chosen: A (reject partial moves).
- Detection mechanism: inspect the call's MIR operand, then trace temporary local definitions through `Rvalue::Use(Operand::Move(...))` assignments to detect a projected field/index origin. This covers MIR's fresh call-argument temporary that otherwise hides `holder.field` from the final call operand. Applies to both UiStateSet and UiStateReplace.
- Files changed: `compiler/nexa-codegen-c/src/emit.rs` (guard is included with Step 3 to ensure no unsafe interim code path is committed); `compiler/nexa-codegen-c/tests/state_enum_gate.rs` now tests both diagnostics.
- Diagnostic message: E0920 — State::set/replace cannot consume a partial move from an aggregate field; move a whole owned value instead (Core drop-flag limitation).
- Note: `State<String>::replace(holder.name)` was already unsound from 9B.1d (pre-existing limitation, not new).
- Focused tests: partial field move into both set and replace rejected; whole String local set remains allowed in Step 3 sanitizer fixture. `cargo test -p nexa-codegen-c --test state_enum_gate` passed (22/22).
- Commit hash: `a43733d`.

## 9. Step 5 — Tests

- Basic non-Copy set with drop: State<String>, State<Vec<I32>>, and State<Struct{String,I32}> each ran as an ASan/UBSan component fixture; displaced values are overwritten, new values are observed through `with`, all pass.
- Drop count correctness: C ABI smoke directly counted 3 drops across initialized overwrite/repeated overwrite and a fresh-first-write case; fresh first write caused no callback. Pass.
- Copy regression: the Copy State component passes; emitted call sites use legacy `nx_ui_state_write` and contain no generated `nx_ui_state_write_drop`/drop-slot registration calls.
- Non-Copy rejections still fire: Option<String>, user enum, and Mutex State payloads fail via E0920; get/update guards remain in place. Pass. Mutex uses a separate recursive payload-policy check at UiStateSlot; the enum gate is unchanged.
- Non-Copy replace/with unchanged: existing String, Vec, and struct sanitized coverage passes.
- Partial-move guard tests: 2/2 (set and replace) reject projected Holder.name move with E0920; whole-value local set remains accepted.
- C ABI smoke test: pass; validates registration ABI, initialized/fresh drop counts, and current value after overwrite.
- Reentrancy tests: 1 C subprocess test proves same-slot read from a drop callback panics with the Q3 diagnostic; common access guard covers read/write/with/update routes.
- End-to-end: component State<String>::set compiles/runs and observes the new value; an on-mount hook body also compiles with set and emits registration. Hook dispatch remains out of scope and is not claimed.
- Regression: full workspace run passed; V-01 test remains passing and was not changed.
- V-01 unchanged: yes.
- Total new tests: 8 Rust test functions (plus C ABI assertions added to existing smoke test; two pre-existing tests updated from rejection expectations to ABI-emission expectations).
- Total workspace (before → after): 662 → 670 passed, 0 failed.
- Test commits: `f8c6424` (broad tests) and `945ef0c` (Mutex policy test/guard).

## 10. Step 6 — Documentation

- `RUNTIME_API.md` updated: yes — signatures, callback binding, fresh/initialized distinction, drop-before-write, reentrancy, partial-move and teardown boundaries.
- `STATE_MODEL.md` §3 touched: yes — implementation-status paragraph now reflects 9B.1e-impl-b; normative contract unchanged.
- `KNOWN_LIMITATIONS.md` updated: yes — set support, Mutex gate, partial moves, no teardown, enum boundary, no Rust mirror/hook dispatch.
- Commit hash: this documentation/report commit (non-self-referential hash is in Git history).

## 11. Spec Corrections Made

- No normative language change. The inspected 9B.1d recursive gate was specific to non-Copy enums and did not reject Mutex. To honor Q4 without modifying the protected Option/Result/enum gate, codegen adds a separate recursive State-payload Mutex E0920 check at `UiStateSlot`; `needs_drop` and OQ-UI-18 are unchanged.

## 12. Commits Created

- `d2c036a` — `docs(report): record impl-b design resolutions` — initial report containing Part A decisions.
- `ec56064` — `feat(runtime): per-slot drop callback ABI` — header, C runtime slot metadata/registration, initial codegen registration, report.
- `5d02d92` — `feat(runtime): add drop-aware state write ABI` — runtime implementation/header, C ABI smoke test, report.
- `e50e873` — `feat(codegen-c): support drop-aware non-copy State::set` — emitter, sanitized set tests, enum-gate regression updates, report.
- `a43733d` — `fix(codegen-c): reject partial moves into state operations` — set/replace partial-move E0920 tests and report.
- `f8c6424` — `test(ui): cover non-copy state set drop semantics` — C ABI counter/reentrancy coverage, end-to-end tests, updated earlier codegen expectations, report.
- `945ef0c` — `fix(codegen-c): reject mutex state payloads` — separate recursive Mutex State-payload E0920 guard and regression test.
- `docs(report): finalize impl-b documentation and report` — runtime/UI documentation and final report (the hash is shown in Git history because the report cannot contain its own commit hash).

## 13. What Was NOT Done

- Non-Copy `update` (9B.1g), `get_clone` (9B.1f), and `get` (permanently Copy-only).
- Slot teardown/final current-value destruction (9B.4); no leak-free arena lifetime claim.
- Core partial-move/drop-flag or enum ownership bug fixes; only the specified codegen rejection workaround was added.
- OQ-UI-18/OQ-UI-16 resolution or hook dispatch.
- Rust `runtime/nexa-ui` mirror changes.
- Parser, sema, HIR, or MIR-lowering changes.

## 14. Remaining Open Items for 9B.1f

- The drop-function capability is proven and can be reused to destroy cloned values under ordinary local cleanup. It does not provide cloning.
- `get_clone` needs a type-correct deep-clone function per monomorphized type; do not byte-copy non-Copy payloads.
- A clone operation is distinct from the drop callback. A future combined vtable is optional design work, not required by this implementation; the existing slot drop callback can remain independently registered.
- A clone result owns a fresh value and must be dropped by normal Core cleanup. The slot's old value is not dropped merely because it was cloned; slot replacement still uses the existing drop callback.
- 9B.1f status: **UNBLOCKED to begin design/implementation**, with enum/Mutex/partial-move and slot-teardown boundaries unchanged.

## 15. Next Session Handoff (9B.1f)

- Recommended first task: design/implement deep-clone glue for supported non-enum State payloads, beginning with String, Vec, and owned structs; specify allocation failure/recursive ownership and verify cloned results are independently mutable/droppable. Keep get permanently Copy-only and preserve existing State enum and Mutex gates.
- Reminders: re-provision Rust 1.97.0 if the environment is fresh; verify current state by file content; starting baseline after impl-b is 670/0; `get_clone` currently has no MIR RuntimeOp/C codegen path; slot teardown remains 9B.4.
- Do not start 9B.1f in this session — this report records handoff only.

## 16. Final Honest Assessment

PASSED_WITH_DOCUMENTED_LIMITATIONS. Non-Copy State::set overwrite drops are wired and tested for String, Vec<I32>, and owned structs. The supported boundary remains intentionally narrow: no teardown, enum/Mutex support, update/get_clone, Rust mirror, or Core partial-move fix.
