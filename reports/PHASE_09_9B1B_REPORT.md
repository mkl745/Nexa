# Nexa Phase 09 9B.1b Report — State::with (Typed Closure Adapter)

## 1. Executive Summary

This session implements `State::with` for Copy payloads through a
synchronous, typed C closure adapter. The frozen frontend already recognizes
`State::with`; the missing capability was in MIR lowering, C emission, and the
UI runtime, not in parser/sema/HIR.

All eight required steps are complete. The final implementation adds the
`UiStateWith` MIR operation, per-closure C adapters, the `nx_ui_state_with` C
ABI and Rust mirror, reentrancy enforcement, direct C and end-to-end tests,
and the corresponding documentation. The final workspace lib/test run is
**615 passed / 0 failed across 57 test binaries**.

## 2. Session Status

**COMPLETE** — Steps 0–8 are implemented, tested, documented, and committed.
The final report commit is the repository HEAD; implementation commits are
listed in §12. No parser, sema, or HIR-lowering files were changed.

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- Provisioned from the prescribed PyPI `arena-rust-toolchain[all]==1.97.0`
  wheels (data parts 1–3); the package installer was not used.
- `cargo build --offline -p nexa`: passed before any repository edit.
- `cargo test --workspace --lib --tests`: **605 passed / 0 failed** across
  57 test binaries before any repository edit (the required 598+ baseline is
  satisfied; the 9B.1a-fix report's 605 count is confirmed by content).
- Baseline verified: **yes**. `reports/PHASE_09_9B1A_FIX_REPORT.md` and
  `docs/ui/STATE_MODEL.md` both exist.

## 4. Step 0 — Sema Recognition Check

- Does sema recognize `State::with` as a valid method? **yes**.
  `compiler/nexa-sema/src/builtins.rs:1851–1860` registers it in the UI
  `State<T>` method block. `compiler/nexa-sema/src/check/ui.rs` performs the
  ordinary UI/component checking and does not add a separate `with` restriction.
- Signature check:
  - Receiver: `ParamMode::Borrow` on `State<T>` — **borrow self**.
  - Argument: `[(ParamMode::Borrow, with_fn)]`, where `with_fn` is a closure
    with one `borrow T` parameter and return `R` — **a borrowed synchronous
    closure `|borrow T| -> R`**.
  - Return: `R`.
- Bounds check:
  - `T: Copy` required by sema? **no**. The `method!` macro always installs
    `bounds: Vec::new()` (`builtins.rs:1417–1433`), just as for `replace`.
  - `R` bounds required by sema? **no**.
  - The sema registration therefore does not enforce either the Copy-only
    implementation scope or the STATE_MODEL requirement that `R` not borrow
    from `T`.
- Closure shape probe (before code changes): both an omitted parameter type
  (`|v| *v + captured`) and an explicit `|v: borrow I32|` type check; a closure
  capturing an outer `I32` also checks. The existing sema UI suite passes
  **49/49**, including its `with` fixtures.
- Additional limitation confirmed by probes: sema currently accepts a
  same-slot `set` inside a `with` closure and accepts `|v| v` as a borrowed
  result. Those are runtime/escape-contract cases, not reasons to modify the
  frozen sema in this session. Codegen will enforce the supported Copy/view
  contract and the runtime will enforce same-slot write reentrancy.

## 5. Step 1 — Current Closure Mangling Findings

- Closures are lowered in `compiler/nexa-mir/src/lower.rs::lower_closure_expr`
  (around lines 2948–3070). Each closure gets a `ClosureDef` containing
  `env_fields`, `param_tys`, `ret_ty`, and `call_fn`; its body is a separate
  internal MIR function named `nx_fn_closure_N`.
- Exact generated C shape (from `emit.rs::emit_fn_sig` and `c_ty`):
  - No captures: `static R nx_fn_closure_N(<param types>)`.
  - With captures: `static R nx_fn_closure_N(nx_cl_N *env, <param types>)`.
  - A `with` closure has one explicit parameter, so the relevant shapes are
    `static R nx_fn_closure_N(const T *v)` and
    `static R nx_fn_closure_N(nx_cl_N *env, const T *v)`.
  - These are per-closure typed signatures, not a uniform
    `void(void *, void *)` entry point.
- Environment struct: `struct nx_cl_N` is emitted by `define_closure`; captured
  fields are `f0`, `f1`, …, and an empty environment contains `uint8_t _zst`.
  The call function receives a mutable pointer to that struct when captures
  exist.
- Stored thunk: `nx_ui_thunk` is `{ uint64_t fn; void *env; size_t env_size; }`.
  `emit.rs::ui_thunk_expr` populates it for handlers/hooks with the concrete
  closure function cast to `uint64_t`, `NULL`/0 for no environment, or
  `&(closure)`/`sizeof(struct nx_cl_N)` otherwise. The C runtime stores but
  never invokes these escaping thunks (OQ-UI-16 remains open).
- `UiStateSlot` already demonstrates direct synchronous closure invocation:
  it calls `fname()` for an empty environment or `fname(&closure)` otherwise.
- **Case identified: 2 (medium — per-site typed adapter).** The existing
  closure function can be wrapped without changing HIR or sema; the erased
  escaping thunk itself is not being invoked.

## 6. Step 2 — Design Note

- **MIR shape:** add `RuntimeOp::UiStateWith { slot, closure, dest_type }`.
  `slot` is the payload `T` type, `closure` is the lowered closure value's
  `MirTy::Closure` type, and `dest_type` is `R`. As with the existing runtime
  ops, the actual state handle and closure value remain call operands
  `[state, closure]`; the destination of the MIR call is `R`.
- **Adapter signature:** one generated helper per concrete closure/T/R:

  ```c
  typedef void (*nx_ui_with_adapter)(void *env, void *slot, void *out);
  static void _ui_with_adapter_N(void *env, void *slot, void *out) {
      *(R *)out = nx_fn_closure_N((nx_cl_N *)env, (const T *)slot); /* captures */
      /* or nx_fn_closure_N((const T *)slot) for an empty environment */
  }
  ```

  The adapter is emitted into the generated helper section, after closure
  forward declarations and type definitions. It is used only as an argument
  to the synchronous runtime call; it is never stored in a handler/hook thunk
  or otherwise allowed to escape.
- **C ABI:** this checkout's existing `nx_ui_state_read/write` take a state
  handle, not `(ctx, ordinal)`. The prompt's illustrative `(ctx, ordinal)`
  signature cannot be supplied by the existing `UiStateGet`/`UiStateSet`
  operands without a frozen-stage representation change. The design therefore
  uses the established handle convention:

  ```c
  int64_t nx_ui_state_with(uint64_t state, size_t size,
                           nx_ui_with_adapter adapter,
                           void *env, void *out);
  ```

  It returns 0 on success and nonzero for C ABI validation failures (unknown
  handle, size mismatch, or missing required adapter/output pointer). Generated
  code checks a nonzero status and panics, preserving STATE_MODEL §3.2's
  programmer-contract violation behavior.
- **Runtime operation:** look up the slot by its existing state handle, check
  its stored size, invoke `adapter(env, rec->bytes, out)` synchronously, and
  return. No clone/drop glue or general erased-thunk invocation is involved.
- **Reentrancy:** each state record gets a shared-`with` depth. Nested `get`
  and nested `with` on the same slot are shared reads and are allowed. A
  `set`/`replace` (and any future `update`) that reaches `nx_ui_state_write`
  while that depth is nonzero is a same-slot mutation and panics immediately,
  as required by STATE_MODEL §3.2 and UI_LANGUAGE §6.2. Writes to other slots
  remain permitted. The normative panic rule takes precedence over the
  prompt's illustrative recoverable-status wording for this case.
- **Payload/result guards:** codegen checks `T: Copy` using the existing E0920
  pattern. Since frozen sema does not enforce the `R`-escape rule, codegen
  conservatively rejects an `R` containing a view/reference with E0920 rather
  than emitting a potentially dangling result; this limitation will be
  documented rather than patched in sema.
- **Frozen stages:** no parser, sema, or HIR lowering change is required or
  planned. If implementation exposes a need for one, work will stop and the
  exact gap will be reported instead of patching it silently.

## 7. Step 3 — MIR RuntimeOp

- Added `RuntimeOp::UiStateWith { slot, closure, dest_type }` in
  `compiler/nexa-mir/src/ir.rs`; the fields carry payload `T`, closure value
  type, and result `R`, respectively.
- Added the `("State", "with")` arm in
  `compiler/nexa-mir/src/lower.rs::lower_builtin_method`, beside `get`, `set`,
  and `replace`. It materializes `[state, closure]` through the existing UI
  operand helpers and emits the call with destination `R`.
- Expected contract: closure parameter `&T`, closure return `R`, destination
  `R`, and payload `T`. `verify.rs` has only a generic `Callee::Runtime(_)`
  arm (no per-runtime-op checks), so these invariants are not independently
  enforced by MIR verification; codegen checks them at emission.
- A temporary E0920 codegen stub keeps the exhaustive match buildable for this
  MIR-only commit. The full 605-test workspace suite was green at that point.
- Commit: `9d29a4d` (`feat(mir): add UiStateWith RuntimeOp and lowering arm`).

## 8. Step 4 — Codegen

- Replaced the temporary stub in `compiler/nexa-codegen-c/src/emit.rs` with
  `ui_with_adapter` and a `RuntimeOp::UiStateWith` emission arm.
- The generated adapter has the exact `void(void *env, void *slot, void *out)`
  shape. It casts the slot to `const T *`, passes the captured environment when
  present, calls the concrete `nx_fn_closure_N`, and writes `R` through `out`.
  Empty environments pass `NULL`; capturing environments pass the generated
  closure object's address.
- The call site allocates an `R` temporary, calls `nx_ui_state_with`, checks
  its status, and assigns the result to the MIR destination. The adapter is
  emitted only into the helper section and is synchronously consumed; no
  escaping thunk is stored (OQ-UI-16 remains open).
- The Copy guard uses `slot` (payload `T`), not `dest_type` (`R`), and emits
  the same E0920 family as get/set. A conservative view/reference result
  check is also present because frozen sema does not enforce the escape rule.
- Verified a server-profile `--emit c` probe with both capturing and
  non-capturing closures: the expected typed adapters and calls were emitted.
  The complete workspace suite was **605/0** immediately after this step and
  is **615/0** after the new tests were added.
- Commit: `f699405` (`feat(codegen-c): emit State::with with typed closure adapter`).

## 9. Step 5 — Runtime C ABI

- Added `nx_ui_with_adapter` and
  `int64_t nx_ui_state_with(uint64_t state, size_t size, nx_ui_with_adapter adapter, void *env, void *out)`
  to `runtime/nexa-ui/nxr_ui.h`. The handle-based signature intentionally
  follows the existing read/write ABI; see the Step 2 checkout discrepancy
  note for why the illustrative `(ctx, ordinal)` form was not used.
- `nxr_ui.c` looks up the state record without panicking for a C validation
  error, checks size and required pointers, increments a per-slot shared-borrow
  depth, invokes the adapter synchronously, reacquires the record after the
  call (arena growth is possible), decrements the depth, and returns 0. Invalid
  handle/size/callback/output return nonzero; generated code turns that into
  the specified panic.
- `nx_ui_state_write` now panics on a same-slot write while `with_depth > 0`.
  This covers `set` and `replace` (and future `update`) without changing reads;
  nested `get`/`with` and writes to other slots remain allowed.
- Added the safe Rust mirror `State<T: Copy>::with`, holding a shared
  `RefCell` borrow for the synchronous closure. Nested reads/with calls work;
  same-slot `set` naturally panics through `borrow_mut`.
- `cargo build --offline -p nexa` and `cargo test -p nexa-ui --lib --tests`
  pass after the runtime change. The final runtime suite has 9 Rust unit tests
  and 2 C integration tests (the C driver contains the direct ABI assertions).
- Commit: `b246029` (`feat(runtime): add nx_ui_state_with C ABI and Rust mirror`).

## 10. Step 6 — Tests

- Added nine native codegen tests in
  `compiler/nexa-codegen-c/tests/native_tests.rs`:
  - Copy payloads with `I32`, `Bool`, and `F32` results, including `R != T`
    and the unit result `R = ()`;
  - capturing closures, explicit `borrow` parameters, nested same-slot reads,
    and capture of a `borrow` property;
  - an owned non-`Copy` result (`String`) to check that the result type is not
    confused with the Copy payload type;
  - generated-adapter shape checks for typed slot/result casts and
    `nx_ui_state_with` calls;
  - non-`Copy` `String` and `Vec<I32>` payload rejection through the existing
    `E0920` (`E_CODEGEN`) path;
  - rejection of a borrowed/view-containing result;
  - end-to-end same-slot `set` reentrancy panic.
- The successful end-to-end tests use the UI-capable `Server` runtime profile,
  append a small C harness to the emitted C, compile it with the project's
  `-Wall -Wextra -Werror` profile, and execute it. This avoids the standalone
  file-mode core-profile `E0801` gate, which is unrelated to `with` lowering.
- Extended `runtime/nexa-ui/tests/test_nxr_ui.c`, compiled and run by
  `runtime/nexa-ui/tests/c_abi_smoke.rs`, with direct C ABI checks for a typed
  adapter, no mutation of the source slot, nested shared reads, invalid
  handle/size/callback/output arguments, and a permitted write to another
  slot. A separate subprocess verifies that same-slot reentrant write aborts
  with `reentrant ui state write during with`.
- Added the Rust mirror unit test
  `state_with_supports_shared_reentrancy_and_rejects_write`: it covers nested
  `get`/`with`, verifies that a same-slot `set` panics, and verifies that the
  forbidden write did not change the value.
- Regression checks passed for V-01 (`v01_toggle_end_to_end_dumps_tree`), all
  existing `replace` tests, the `I32`/`Bool`/`F32` get/set/replace cases, and
  the existing String/Vec non-Copy get/set guards.
- Commit: `d58aea4` (`test: cover State::with adapters and reentrancy`).

## 11. Step 7 — Documentation

- Updated `docs/runtime/RUNTIME_API.md` with the `with` ABI row, the
  `nx_ui_with_adapter` shape, environment/result pointer conventions,
  synchronous non-escaping behavior, Copy-only scope, and same-slot versus
  other-slot reentrancy rules. It also documents the Rust mirror.
- Updated the implementation-status paragraph in `docs/ui/STATE_MODEL.md` to
  record the 9B.1b Copy-only `with` implementation and its guards. The
  normative signatures and reentrancy rules were not rewritten.
- No parser, sema, HIR-lowering, handler invocation, dependency-tracking, or
  OPEN-question specification was changed.
- Commit: `d73dde8` (`docs: document State::with runtime contract`).

## 12. Step 8 — Final Report and Verification

- Final validation command:

  ```text
  cargo test --workspace --lib --tests
  ```

  Result: **615 passed, 0 failed, 57 test binaries**. The increase from the
  verified 605-test baseline is exactly the ten new Rust test cases (nine
  native codegen tests and one Rust mirror unit test); the direct C assertions
  run inside the existing C ABI integration test.
- `cargo build --offline -p nexa`: passed.
- `git diff --check`: passed.
- `git diff --name-only 2165576..HEAD` confirms that parser, sema, and HIR
  lowering are untouched; changes are limited to MIR, C codegen, the UI C/Rust
  runtime, tests, documentation, and this report.
- Completed unit commits:
  - `c3a35c2` — Step 2 design report;
  - `9d29a4d` — Step 3 MIR operation and lowering;
  - `f699405` — Step 4 typed C adapter and Copy guard;
  - `b246029` — Step 5 C ABI and Rust mirror;
  - `d58aea4` — Step 6 tests;
  - `d73dde8` — Step 7 documentation;
  - final report commit: repository HEAD (created by the commit containing
    this file).
- Deliberate exclusions remain unchanged: no `update`, non-`Copy` payload
  implementation, `get_clone`, OQ-UI-18, handler invocation/OQ-UI-16, or
  dependency tracking. No general `nx_ui_thunk` dispatch was added.
- The frozen sema does not enforce the Copy or result-escape bounds, so the
  codegen guards are intentional. A result containing a view/reference is
  conservatively rejected with E0920; this is narrower than trying to infer a
  more general escape analysis in the frozen frontend. Invalid C ABI inputs
  return a nonzero status to direct C callers, while generated code converts
  that status to the specified panic/abort behavior.
