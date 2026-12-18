# Diagnostic Report — 9B.1a Scope Assessment

## 1. Baseline

- 595/0 tests verified: yes (57 suites)
- Build: `cargo build --offline -p nexa` passed
- Toolchain: rustc/cargo 1.97.0
- Relevant files read: `compiler/nexa-mir/src/ir.rs` (RuntimeOp), `compiler/nexa-mir/src/lower.rs` (UI method lowering), `compiler/nexa-codegen-c/src/emit.rs` (UI emission and closure helper), `runtime/nexa-ui/nxr_ui.h`, `runtime/nexa-ui/nxr_ui.c`, `docs/ui/STATE_MODEL.md` §3, plus current closure environment emission in codegen.

## 2. Per-Operation Classification

### State::replace

- **Classification: A — only a new MIR RuntimeOp + codegen emission rule.**
- Evidence: `compiler/nexa-mir/src/ir.rs` `RuntimeOp` currently has `UiStateGet` and `UiStateSet` (around lines 862–865), not replace. `compiler/nexa-mir/src/lower.rs` `lower_builtin_method` maps `State::get` / `State::set` to those ops (around lines 4288–4300). `compiler/nexa-codegen-c/src/emit.rs` emits read and write via `nx_ui_state_read` / `nx_ui_state_write` (around lines 1689–1708). C state records have size-checked byte storage (`runtime/nexa-ui/nxr_ui.c`, `nx_ui_state_read/write`, lines 232–249).
- Notes: For a Copy `T`, codegen can emit a read into the operation's result temporary followed by a write of `v` using the existing ABI; this is an ordinary value swap at the language level. No extra runtime primitive, pointer-to-slot exposure, drop glue, or general type analysis is needed. One new RuntimeOp, lowering arm, and emission rule are needed. This assumes the Copy-only scope is enforced by the language/type checking path; replacing non-Copy values remains unsupported and must not be claimed.

### State::update

- **Classification: B — a new codegen capability (medium), plus a RuntimeOp/lowering arm.**
- Evidence: no `UiStateUpdate` variant exists in `compiler/nexa-mir/src/ir.rs`; method mapping is in `compiler/nexa-mir/src/lower.rs::lower_builtin_method`; codegen dispatch is in `compiler/nexa-codegen-c/src/emit.rs` around the UI runtime-op arms. Runtime state stores opaque bytes and exposes only read/write (`runtime/nexa-ui/nxr_ui.c:193–249`), not a mutable typed value pointer. `State::update` is synchronous exclusive mutation by STATE_MODEL §3.1–3.2.
- Closure representation question: Existing generated closure values have a typed environment struct `nx_cl_N` emitted by `define_closure` (`emit.rs:892+`) and a concrete `call_fn`; `ui_thunk_expr` packages entrypoint + env pointer + size into `nx_ui_thunk` (`emit.rs:424–450`). The runtime header explicitly says that erased `nx_ui_thunk` is not invoked because OQ-UI-16 is open (`nxr_ui.h:69–79`). That opaque thunk by itself is insufficient: runtime cannot safely invoke an arbitrary closure with `&mut T` from only its current generic handler signature.
- Notes: For synchronous update, this need not resolve OQ-UI-16. Codegen can generate a per-operation typed adapter (known closure call function, environment type, and concrete `T`) conforming to a small C callback ABI, then pass the value address and closure environment for the duration of the call. Runtime can guard same-slot reentrancy, invoke the adapter, and mark the write once. No escaping/general handler dispatch is required. This adapter generation and mutable value access are additional codegen/runtime capabilities, beyond merely emitting a call. Must ensure update closure parameters are represented/lowered as a mutable reference, and same-slot read/write reentrancy matches the specified panic contract.

### State::with

- **Classification: B — a new codegen capability (medium), plus a RuntimeOp/lowering arm.**
- Evidence: no `UiStateWith` in `RuntimeOp` or codegen dispatch; current ABI only copies bytes. STATE_MODEL §3.1–3.2 requires a synchronous shared borrow and disallows a result borrowing from `T`.
- Closure representation question: Same as update: `nx_ui_thunk` is an erased function/environment record and the C runtime intentionally does not invoke it while OQ-UI-16 remains open (`nxr_ui.h:69–79`). It cannot simply be passed to a generic runtime invocation routine. The generated closure's concrete call target and environment are available to codegen (`emit.rs:424–450`, closure metadata), however.
- Notes: OQ-UI-16 is not inherently required for this synchronous, non-escaping operation. A codegen-generated typed adapter can receive a const pointer to `T`, invoke the concrete closure call function with its environment, and transfer its known `R` into an output location. The adapter must be specialized for the concrete closure/T/R types (or use a generic out-pointer protocol), and codegen/type validation must guarantee `R` does not borrow from `T`. This is additional codegen capability, not just an ABI call emission.

## 3. Closure Representation Analysis

- Generated closure values are represented by a generated environment struct (`struct nx_cl_N`) plus a concrete generated call function; `nx_ui_thunk` packages an entry function pointer, environment pointer, and environment size. Handler and hook APIs store this record, but do not invoke it. The C header explicitly leaves general invocation open as OQ-UI-16.
- This representation is adequate as *input material* for codegen to create synchronous typed adapters, but the existing erased `nx_ui_thunk` representation alone does not suffice for runtime invocation with arbitrary typed arguments/results.
- Therefore update/with do not necessarily depend on resolving OQ-UI-16 if the 9B.1a implementation generates local typed adapters and does not persist or invoke general escaping closures. If the implementation instead proposes runtime invocation of arbitrary `nx_ui_thunk` values, that does depend on OQ-UI-16 and must not be folded into 9B.1a.

## 4. Recommendation

- Smallest safe 9B.1a scope: Copy-bound `get` and `set` contract correction if needed, plus Copy-only `replace` implemented by new RuntimeOp + lowering + codegen read-then-write using existing ABI. The explicitly asked operation in this diagnostic that fits this narrow scope is **replace**.
- Operations requiring a new capability: `update` and `with` need specialized typed callback adapters (or an equivalent explicitly designed ABI/codegen protocol); include as a separate scoped extension only if the adapter design is accepted. They need not wait for 9B.2/OQ-UI-16 if adapters are synchronous and non-escaping.
- Operations that must defer to 9B.1b: none of these operations for Copy-only `T` intrinsically needs drop/clone glue. Non-Copy replace/update/with must defer until typed ownership and drop/clone are available (9B.1b/9B.1c).
- 9B.1a status: **UNBLOCKED** for the smallest safe Copy-only scope (replace; existing get/set regression coverage). The broader scope including update/with is not “only new MIR op + emission”; it requires the medium codegen adapter capability described above.
- Frozen-stage note: this task necessarily adds a RuntimeOp and method-to-op mapping in MIR lowering, as the diagnostic’s definition of A anticipates. It does not require HIR or sema change if the methods are already available/type-checked by the frozen language surface. If `replace/update/with` are not semantically registered in the frozen frontend, adding their method typing/bounds would be a sema/HIR blocker; verify before implementation rather than extending frontend stages silently.

## 5. Next Step

- For an unblocked 9B.1a implementation prompt, explicitly limit initial implementation to Copy-only `State::replace` (and Copy get/set regressions), add `UiStateReplace`, lower it in MIR, and emit a read-then-write using the current checked ABI. Verify whether frozen sema already accepts the operation and preserves the Copy bound; do not broaden to non-Copy values.
- Plan update/with as a separately reviewed codegen capability: define synchronous callback adapter signatures, borrowed-value lifetimes, return-out handling, reentrancy guard behavior, and tests. Do not route them through general handler invocation or silently resolve OQ-UI-16.
