# Nexa Phase 09 9B.1c Report — State::update (Mutable Reentrancy)

## 1. Executive Summary
Copy-only update is implemented through MIR, generated C and the C/Rust runtimes. The original specification blocker below was resolved by approval.

## 2. Session Status
PASSED_WITH_DOCUMENTED_LIMITATIONS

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

**Historical blocker (resolved):** Neither the mutation list nor UI_LANGUAGE §6.2 line 764 specifies `get` or `with` on the same handle from inside update. Exclusive access suggests rejection, but the explicit panic list covers only writes. Subsequent visibility does not define a nested read during an unfinished update. §3.3 describes shared reads during `with`, not during `update`. Neither permission, UB nor a runtime panic for those reads can safely be assumed. Proposed clarification for approval only: require both same-slot reads to panic during update, consistent with an exclusive Rust RefCell borrow. No such policy implemented.

## Unblock and implementation

The approved §3.2 addition (`ec0145d`) resolves both reads:

> While an `update` closure holds exclusive mutable access, any `get`, `get_clone`, `with`, `set`, `replace`, or `update` operation targeting the same slot MUST panic at runtime. Operations targeting other slots remain permitted.

§3.1 previously listed signatures without the symmetric rule; §3.3 described existing shared behavior but omitted nested update. §3.1 now explicitly permits shared get/with and requires panic for set/replace/update during with. See §13 for implementation commits.

## 7. Step 3 — MIR RuntimeOp
`00778ef`: `RuntimeOp::UiStateUpdate { slot, closure }` (MirTyIds), `[state, closure]` operands, unit result. `lower_builtin_method` extracts T from the typed closure. Receiver agreement relies on sema; no independent MIR verifier check. Temporary diagnostic arm kept the compiler buildable.

## 8. Step 4 — Codegen
`4113d72`: `emit.rs::ui_state_adapter` verifies mutable parameter, matching payload and result; emission checks unit destination and rejects non-Copy T with E0920. Representative capturing body:

```c
static void adapter(void *env, void *slot) {
    (void)nx_fn_closure_N((nx_cl_N *)env, (int32_t *)slot);
}
```

Empty captures omit the typed env argument and pass NULL at runtime. Stack captures are used synchronously. No output pointer; status checked before producing MIR unit.

## 9. Step 5 — Runtime C ABI
`f744e7d`: §6 handle signature implemented. `updating` excludes read, write, with and update; replace hits read first. `with_depth` excludes update. Invalid handle/size/adapter return nonzero; generated callers panic. Inline mutation uses stable slot bytes, reacquiring the record after possible arena growth. Rust mirror holds `borrow_mut` across FnMut.

## 10. Step 6 — Tests
`e1e299b`: 615 → **620 passed, 0 failed across 57 binaries** (`cargo test --workspace --lib --tests`). Five new tests:

- Native Copy component: I32 increment then multiply, captured delta, nested other-slot Bool toggle, F32 doubling, unit binding and rendered output. Includes an on-mount update; hook registration compiles and runs, not dispatch.
- Borrow property capture and resulting tree.
- String rejection at codegen.
- Six subprocess diagnostics: get/with/set/replace/update inside update, and update inside with.
- Rust mirror mutation, other-slot access and conflicting read.

Existing C smoke driver additionally tests mutation, invalid arguments and nested update abort. V-01, replace, Copy guards and with regressions passed. Offline build and diff check passed. An extra unfiltered `cargo test -p nexa-ui` reached doctests but rustdoc was absent; the requested lib/tests suite does not require it.

## 11. Step 7 — Documentation
`c1aa307`: RUNTIME_API adapter, ABI and conflict rules; STATE_MODEL implementation status.

## 12. Spec Corrections Made
Only the approved reentrancy clarifications above changed normative rules.

## 13. Commits Created
- `3ada7e5`, `98b143f`: original design and blocker (this report).
- `ec0145d` docs(ui): clarify nested reads during update (§3.2) — STATE_MODEL.md.
- `00778ef` feat(mir): add UiStateUpdate RuntimeOp and lowering arm — ir.rs, lower.rs, emit.rs.
- `4113d72` feat(codegen-c): emit State::update with mutable adapter — emit.rs.
- `f744e7d` feat(runtime): add nx_ui_state_update C ABI and Rust mirror — nxr_ui.c/.h, lib.rs.
- `e1e299b` test(codegen): State::update end-to-end and reentrancy tests — native_tests.rs, lib.rs, c_abi_smoke.rs, test_nxr_ui.c.
- `c1aa307` docs(runtime): document State::update adapter and reentrancy — RUNTIME_API.md, STATE_MODEL.md.
- HEAD: docs: finalize 9B.1c implementation report — this file.

## 14. What Was NOT Done
No hook execution or escaping handler dispatch. Native mutation assertions run through component bindings, not a dispatched hook. Dirty scheduling and dependency tracking remain deferred. No frozen frontend changes.

## 15. Remaining Open Items for 9B.1d
UNBLOCKED for design, not started. State records lack lifecycle metadata. Plan clone glue for get_clone (including exclusive guard), drop glue for displaced set values and update overwrites, and ownership transfer rather than dropping the returned replace value.

## 16. Next Session Handoff (9B.1d)
Re-provision wheels, verify file contents and 620-test baseline, then design per-slot lifecycle metadata before relaxing Copy checks.

## 17. Final Honest Assessment
Copy-only synchronous mutation and approved conflicts verified. The hook execution boundary remains untested by design; no runtime dispatch added.
