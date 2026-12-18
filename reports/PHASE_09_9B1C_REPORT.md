# Nexa Phase 09 9B.1c Report — State::update (Mutable Reentrancy)

## 1. Executive Summary
The frontend and adapter pattern are sufficient. The mandatory specification gate stops implementation: same-slot reads during mutable access have no explicit disposition.

## 2. Session Status
BLOCKED

## 3. Toolchain
Prescribed three-wheel data extraction, rustc 1.97.0 (2d8144b78), cargo 1.97.0 (c980f4866). `cargo build --offline -p nexa` passed. `cargo test --workspace --lib --tests`: 615 passed, 0 failed, matching the 9B.1b final baseline. Both prerequisite reports present.

## 4. Step 0 — Sema Recognition Check
Yes. `compiler/nexa-sema/src/builtins.rs:1828–1830,1871–1879` registers borrowed self, a borrowed closure taking `RefMode::Mut` T and returning unit, and a unit method result. `check.rs::check_closure` uses expected parameters; closure unification checks arity, parameter types and result. This is the requested callable shape, not a separate FnMut trait bound. No Copy bound or extra update restriction in `check/ui.rs`. Plan E0920 for non-Copy T.

## 5. Step 1 — 9B.1b Adapter Review
`UiStateWith { slot, closure, dest_type }` carries three MirTyIds; lower_builtin_method passes `[state, closure]` and returns R. `emit.rs::ui_with_adapter` generates `static void _ui_with_adapter_N(void *env, void *slot, void *out)` calling a concrete closure on `const T *` and writing R through out. Captures use the closure object's address cast to `nx_cl_N *`; otherwise env is NULL and the typed call omits it. `int64_t nx_ui_state_with(uint64_t state, size_t size, nx_ui_with_adapter adapter, void *env, void *out)` calls inline without retaining pointers, increments shared depth and reacquires the record after possible arena growth. No stored thunk dispatch.

## 6. Step 2 — Design Note
Medium. Propose `UiStateUpdate { slot, closure }`, same operands, unit destination. Generate `static void _ui_update_adapter_N(void *env, void *slot)` with `T *` and no output, retaining the synchronous capture convention. Use `int64_t nx_ui_state_update(uint64_t state, size_t size, nx_ui_update_adapter adapter, void *env)` consistent with existing handle operands rather than absent ctx/ordinal. Casting a shared adapter would neither establish exclusivity nor match the callback ABI.

STATE_MODEL §3.2 verbatim:

> - `update(f)` gives `f` exclusive mutable access to the current value synchronously, returns `()`, and marks the owner dirty once after normal completion. `f` may mutate in place; there is no implicit clone/copy of `T`. A panic follows ADR-0005 (abort); no rollback guarantee is made. It MUST NOT reenter `set`/`update`/`replace` for that same slot while its mutable access is active; current §6.2 specifies a runtime panic for such reentrancy. Updates to other slots are allowed.
> - A write becomes visible to a subsequent `get`/`with` immediately, before the next render; only tree work is deferred. Several writes do not create several renders in one frame.

A per-record active-update flag alongside with_depth can enforce the required runtime panics at write and update entry, including update during with. Reacquire after callback before clearing. ADR-0005 §3 of the decision list confirms abort, not unwind.

**BLOCKED:** Neither the mutation list nor UI_LANGUAGE §6.2 line 764 specifies `get` or `with` on the same handle from inside update. Exclusive access suggests rejection, but the explicit panic list covers only writes. Subsequent visibility does not define a nested read during an unfinished update. §3.3 describes shared reads during `with`, not during `update`. Neither permission, UB nor a runtime panic for those reads can safely be assumed. Proposed clarification for approval only: require both same-slot reads to panic during update, consistent with an exclusive Rust RefCell borrow. No such policy implemented.

## 7. Step 3 — MIR RuntimeOp
Not implemented; stopped at §6.

## 8. Step 4 — Codegen
Not implemented.

## 9. Step 5 — Runtime C ABI
No C or Rust changes.

## 10. Step 6 — Tests
615 → 615, zero new tests. Existing workspace including V-01, replace, Copy guards and with unchanged and passing. No update behavior, unit, mutation, capture, rejection, reentrancy, ABI or end-to-end tests run; read expectations require §6 resolution.

## 11. Step 7 — Documentation
Neither RUNTIME_API nor STATE_MODEL changed.

## 12. Spec Corrections Made
None.

## 13. Commits Created
- 3ada7e5 — docs: record State::update design and unresolved nested reads (this report only).
- HEAD — docs: finalize blocked 9B.1c report (this report only).

## 14. What Was NOT Done
Steps 3–7 deferred by the mandatory stop. Frozen stages untouched.

## 15. Remaining Open Items for 9B.1d
BLOCKED for full update support pending read semantics and 9B.1c implementation. `nx_ui_state_rec` stores bytes and size without lifecycle callbacks. Add per-slot or type-table glue for get_clone and destruction. Set drops displaced ownership; replace transfers it to the caller; update needs correct drops on overwrites inside the closure, not unconditional destruction after mutation.

## 16. Next Session Handoff (9B.1d)
Resolve both nested reads explicitly and finish 9B.1c first. Re-provision wheels and verify files and baseline. Then design lifecycle metadata and ownership tests before lifting Copy guards.

## 17. Final Honest Assessment
Design review only. No executable update support claimed.
