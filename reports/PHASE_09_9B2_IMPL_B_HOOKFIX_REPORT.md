# Nexa Phase 09 9B.2-impl-b-hookfix Report — Hook Erased-Env Migration

## 1. Executive Summary

Lifecycle-hook registration now uses an erased-environment ABI parallel to the
9B.2 Handler path. Generated C passes a closure-specific adapter, the existing
9B.1e erased drop function when needed, and the closure environment's
stack-local address/size. The runtime heap-copies the environment, owns it
until replacement or clear, and safely defers destruction across a reentrant
invocation. Mount, update, and unmount all use this path. The legacy thunk API
is retained for compatibility, but current codegen no longer emits it.

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

The dangling hook-environment path is fixed and the hook runtime API is ready
for later lifecycle integration. The generated-C lifecycle loop, real
mount/update/unmount timing, dependency tracking, and `ui::run` remain out of
scope. The open owned-event temporary leak is unchanged.

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: **passed** (pre-existing `nexa-sema` warning: `W1002` is unused)
- `cargo test --workspace --lib --tests`: **727 passed / 0 failed** (65 test suites)
- Baseline verified (723/0): **yes**
- Final workspace count: **723 → 727 passed; 0 failures**

## 4. Step 0 — Current Hook Path + Spec

- **STATE_MODEL §14 hook adapter shape:** §14.1 normatively specifies the
  three-argument `(env, event_ptr, event_size)` adapter for `Handler<E>` only.
  It does not specify a hook adapter signature, hook env ownership/drop ABI,
  reentrant replacement behavior, or empty-slot invocation behavior. §8 does
  establish lifecycle timing and the source hooks are zero-argument blocks:
  `on mount { ... }`, `on update { ... }`, and `on unmount { ... }`. The natural
  hook ABI is therefore `void (*)(void *env)`, not the Handler event adapter.
  This gap and resolution are documented here and in `docs/runtime/RUNTIME_API.md`.
- **Current codegen for a String-capturing `__hook_mount`:** before the change,
  a representative host C emission contained:

  ```c
  nx_cl_1 _a6 = _l13;
  nx_ui_hook(_a5, 0, (nx_ui_thunk){ .fn = (uint64_t)(uintptr_t)(nx_fn_closure_1), .env = (void *)&(_a6), .env_size = sizeof(struct nx_cl_1) });
  ```

  The thunk itself is copied by value, but `.env` points to `_a6`, a local in
  the rendered component function. The local ceases to exist when render
  returns, while the stored thunk retains the pointer.
- **Current mangled closure signature:** for that captured zero-argument hook,
  the generated function was
  `static nx_unit nx_fn_closure_1(nx_cl_1 * _l1)`. There is no event argument;
  the environment pointer is the only parameter. A capture-less hook's
  generated closure function has no parameters.
- **Current env struct:** the representative closure environment was
  `struct nx_cl_1 { nx_string f0; };` — one moved `String` capture. On the
  64-bit host toolchain `sizeof(struct nx_cl_1)` is 24 bytes (`nx_string` is a
  pointer, length, and capacity). The exact C expression emitted for the size
  was `sizeof(struct nx_cl_1)`. The sample component body had no explicit
  `nx_drop_*` call for this hook env before returning; irrespective of that
  ownership detail, `_a6`'s stack storage expired at return.
- **Current `nx_ui_hook` signature:**
  `void nx_ui_hook(uint64_t ctx, int kind, nx_ui_thunk thunk);` The legacy
  runtime stores the thunk by value in a record keyed by `(ctx, kind)` and
  replaces a matching record in place. The legacy path has no invocation or
  env-drop path; the lifecycle dispatcher is not wired in this build.
- **Hook kind values:** mount = `0`, update = `1`, unmount = `2`
  (`NX_UI_HOOK_MOUNT`, `NX_UI_HOOK_UPDATE`, `NX_UI_HOOK_UNMOUNT`). Identity is
  the stable `(ctx, kind)` pair, so a generation counter is unnecessary.
- **STATE_MODEL silence and resolution:** the hook-specific adapter ABI is
  silent in §14.1, which covers handlers. Given §8's zero-argument hook
  blocks, the implementation uses the one-parameter `void (*)(void *env)`
  adapter. Invocation of an empty slot is a no-op; clear is idempotent; these
  choices are documented in the runtime header/API. No normative spec text was
  changed.

## 5. Step 1 — Hook Runtime C ABI

- **Files changed:**
  - `runtime/nexa-ui/nxr_ui.h` — legacy API note, hook adapter typedef, and
    erased hook declarations/contracts.
  - `runtime/nexa-ui/nxr_ui.c` — erased hook storage, copy, invoke, replacement,
    clear, and deferred drop.
  - `runtime/nexa-ui/src/lib.rs` — public `HookTable` host mirror and
    `UiRuntime` hook delegation/invoke/clear methods.
  - `runtime/nexa-ui/tests/test_nxr_ui.c` — C smoke assertions for copy,
    replacement/drop, reentrant replacement, clear, and empty-slot behavior.
- **New C ABI signatures:**

  ```c
  typedef void (*nx_ui_hook_adapter)(void *env);

  void nx_ui_hook_set_erased(uint64_t ctx, int kind,
                             nx_ui_hook_adapter adapter,
                             nx_ui_erased_drop drop_fn,
                             const void *env, size_t env_size);
  void nx_ui_hook_invoke(uint64_t ctx, int kind);
  void nx_ui_hook_clear(uint64_t ctx, int kind);
  ```

- **Env heap-copy:** `set_erased` validates the adapter and env pointer/size,
  allocates a closure record and an `env_size`-byte env copy, then installs the
  copy in the `(ctx, kind)` slot. Capture-less envs use `NULL` and zero size.
- **Replace semantics:** the new env is copied first and published in the slot;
  the previous slot reference is then released. Its drop callback receives the
  old copied env and runs once when the old closure's final reference is gone.
- **Reentrancy:** invoke takes a temporary reference to the closure object
  before calling its adapter and releases it afterward. Reentrant replacement
  or clear detaches the slot but cannot free the active env; drop is deferred
  until the adapter returns. The table record is not held across the callback,
  so table growth/replacement cannot invalidate the active closure object.
- **Empty/clear semantics:** invoke on a missing or cleared slot is a no-op;
  clear on a missing or cleared slot is a no-op.
- **Rust mirror:** `HookTable` is keyed by context path + `HookKind`, moves an
  owned `Fn()` closure into an `Rc`, and exposes `set_erased`, `invoke`, and
  `clear`. It releases replaced/cleared closures outside the `RefCell` borrow
  and clones an `Rc` across invocation, matching deferred-drop/reentrancy
  semantics without pretending to model C env bytes.
- **Legacy `nx_ui_hook` unchanged:** **yes**. Its API and by-value storage
  behavior remain available in a separate legacy table; smoke tests continue
  to call it. Codegen no longer uses it.
- **Commit:** `5634aed` — `feat(runtime): add erased-env lifecycle hooks`.

## 6. Step 2 — Codegen Wiring

- **Files changed:**
  - `compiler/nexa-codegen-c/src/emit.rs`
  - `compiler/nexa-codegen-c/tests/get_clone_wiring.rs`
  - `compiler/nexa-codegen-c/tests/state_noncopy_runtime.rs` (updated legacy
    expectations)
  - `compiler/nexa-mir/src/ir.rs` (RuntimeOp documentation only)
- **Adapter generation:** `ui_hook_glue` checks that the closure takes no
  parameters and returns unit, then emits one adapter per closure:

  ```c
  static void _nx_hook_adapter_1(void *env) {
      (void)nx_fn_closure_1((nx_cl_1 *)env);
  }
  ```

  For a capture-less closure the adapter ignores `env` and calls
  `nx_fn_closure_N()`.
- **Env drop function:** for a closure type where `needs_drop` is true, codegen
  passes the existing `nx_drop_<MirTyId>_void` adapter from 9B.1e (for the
  example, `nx_drop_13_void`). Otherwise it passes `NULL`. No hook-specific
  destructor mechanism was added; this follows the established 9B.2 Handler
  codegen pattern and the required 9B.1e drop capability.
- **`__hook_*` emission:** replaced the legacy thunk call with
  `nx_ui_hook_set_erased(ctx, kind, adapter, drop_fn, env, env_size)`. For the
  same String-capturing example the emitted registration is:

  ```c
  nx_ui_hook_set_erased(_a5, 0, _nx_hook_adapter_1, nx_drop_13_void, (const void *)&(_a6), sizeof(nx_cl_1));
  ```

  The source remains a generated stack local (`&_a6`); the runtime fixes the
  dangling env by copying it. Capture-less closures pass `NULL, 0u` and a
  `NULL` drop callback.
- **Hook drop at scope exit — checked:** **no generated scope-exit drop** for
  the hook env. It is runtime-owned after registration and is released by
  replacement or `nx_ui_hook_clear`. The emitted-C test checks the component
  body has no closure-env drop call.
- **Legacy thunk:** kept in parallel for backward compatibility and the
  unchanged C ABI smoke call; no generated code call site remains.
- **Commit:** `49b34f2` — `feat(codegen-c): register hooks through erased env ABI`.

## 7. Step 3 — Tests

- **Hook emission (compile-check):** passed. Tests assert all three hook kinds
  register through `nx_ui_hook_set_erased`, use one-parameter adapters, and
  capture-less closures use `NULL` env/drop with zero size. The String-capture
  fixture asserts the adapter, closure env cast, runtime set call, and a
  generated `nx_drop_<MirTyId>_void` callback. Its generated C compiles with
  `-Wall -Wextra -Werror` (plus the repository's existing unused-generated-code
  warning suppressions).
- **C-level invocation + env ownership (ASan/UBSan):** passed. A generated
  mount hook captures a `String`, the component returns, then the harness calls
  `nx_ui_hook_invoke`; it prints the expected `hook-string-capture-ok` content
  from the runtime-owned env and clears the slot. ASan/UBSan run with
  `detect_stack_use_after_return=1`; no issue was reported.
- **Hook replace semantics:** passed in the C ABI smoke driver. Replacing a
  custom env calls the first drop callback exactly once, and invocation calls
  the second adapter/value.
- **Reentrant replace during invoke:** passed in both the C smoke driver and
  Rust `HookTable` tests. The old drop count remains zero while its adapter is
  running and increments once after return; the next invocation calls the new
  adapter.
- **Hook clear/unmount path:** passed. Clear drops the current env; repeated
  clear does not double-drop; invoking after clear is a no-op.
- **Legacy thunk regression:** **yes**. The legacy `nx_ui_hook` C entry point
  remains callable in the existing C smoke test and its by-value storage path
  is retained. Generated C no longer emits a call to it.
- **Regression — all 723 pre-existing tests:** **yes**, all pass.
- **V-01 unchanged:** **yes**; `v01_toggle_end_to_end_dumps_tree` passes.
- **9B.2-impl-a/b Handler tests:** **yes**, unchanged and pass.
- **Total new Rust tests:** 4 (two `HookTable` unit tests and two C/codegen
  integration tests); runtime C smoke assertions were added to an existing
  integration test.
- **Total workspace:** 723 → 727 passed; 0 failed.
- **Commit:** `25bd900` — `test(codegen-c): cover erased lifecycle hook ABI`.

Leak detection remains disabled in the generated-C sanitizer fixture because
UI arenas intentionally retain process-lifetime allocations. The test is
sanitizer-clean for stack/env access and drop behavior; it is not a general
leak-free UI-runtime claim.

## 8. Step 4 — Documentation

- `docs/runtime/RUNTIME_API.md` updated: **yes** — ABI, chosen adapter shape,
  env ownership, replace/clear/reentrant semantics, Rust mirror, legacy
  compatibility, and 9B.4 dispatch boundary.
- `docs/release/KNOWN_LIMITATIONS.md` updated: **yes** — erased hook path and
  remaining lifecycle integration; the fifth Core debt (owned-event temporary
  leak) remains explicitly open.
- **Commit:** `2a8ffbe` — `docs(runtime): document erased lifecycle hooks`.

## 9. Spec Corrections Made

- **None.** §14.1 remains authoritative for Handler adapters; it is silent on
  hook adapter shape. The implementation chooses and documents the natural
  one-parameter `void (*)(void *env)` ABI for zero-argument hooks. No OQ was
  changed or resolved.

## 10. Commits Created

| Hash | Message | Files changed |
|---|---|---|
| `5634aed` | `feat(runtime): add erased-env lifecycle hooks` | `runtime/nexa-ui/nxr_ui.h`, `runtime/nexa-ui/nxr_ui.c`, `runtime/nexa-ui/src/lib.rs`, `runtime/nexa-ui/tests/test_nxr_ui.c` |
| `49b34f2` | `feat(codegen-c): register hooks through erased env ABI` | `compiler/nexa-codegen-c/src/emit.rs`, `compiler/nexa-codegen-c/tests/get_clone_wiring.rs`, `compiler/nexa-codegen-c/tests/state_noncopy_runtime.rs`, `compiler/nexa-mir/src/ir.rs` |
| `25bd900` | `test(codegen-c): cover erased lifecycle hook ABI` | `compiler/nexa-codegen-c/tests/state_noncopy_runtime.rs` |
| `2a8ffbe` | `docs(runtime): document erased lifecycle hooks` | `docs/runtime/RUNTIME_API.md`, `docs/release/KNOWN_LIMITATIONS.md` |
| See final session handoff | `docs(reports): 9B.2-impl-b-hookfix` | `reports/PHASE_09_9B2_IMPL_B_HOOKFIX_REPORT.md` plus rustfmt-only assertion wrapping in `compiler/nexa-codegen-c/tests/get_clone_wiring.rs` and `compiler/nexa-codegen-c/tests/state_noncopy_runtime.rs` |

This report is committed separately after the implementation and documentation
commits. Its own commit hash is reported in the session handoff rather than
self-embedded here.

## 11. What Was NOT Done

- No 9B.3 dependency tracking or re-render implementation.
- No 9B.4 `ui::run`, event loop, real lifecycle timing, or handler event
  routing. The new C hook invoke/clear entry points are available for that work.
- No changes to handler C ABI or handler codegen.
- No 9B.1g, Core debt, owned-event leak, parser/sema/HIR-lowering, or OQ work.
- No source-level change to STATE_MODEL or ADR-0020.

## 12. Remaining Open Items for 9B.3

9B.3 needs to establish dependency tracking and re-render behavior. This
session provides:

- Hook registration through `nx_ui_hook_set_erased`; a re-render can call the
  same API to replace the stored hook and release the previous env.
- `nx_ui_hook_invoke` for 9B.4 to call at lifecycle points.
- `nx_ui_hook_clear` for component unmount cleanup.
- Existing `nx_ui_handler_call` and related Handler APIs from 9B.2-impl-a/b;
  this session did not alter them.

**9B.3 is UNBLOCKED** by the hook env migration. The lifecycle dispatcher and
`ui::run` remain 9B.4 work; the owned-event temporary leak is an independent
Core debt and remains open.

## 13. Next Session Handoff (9B.3)

- Recommended first task: define how a component records which state handles
  it reads during render, associate those reads with the component instance,
  and use that dependency map to schedule re-render on writes. Keep this
  separate from 9B.4 event-loop work.
- Re-provision Rust 1.97.0 and verify the current branch's status and report by
  file content before continuing.
- Confirm `nx_ui_hook_set_erased`, `nx_ui_hook_invoke`, `nx_ui_hook_clear`,
  and the one-parameter adapter remain in place. Do not start 9B.4 here.

## 14. Final Honest Assessment

The dangling-environment defect for lifecycle hooks is fixed at the runtime:
codegen still passes a stack-local env address, while `nx_ui_hook_set_erased`
heap-copies that env and owns its drop callback. Mount, update, and unmount all
emit adapters with the chosen zero-argument hook ABI; replacement, reentrant
invocation, clear, and empty-slot behavior have runtime tests. The full test
suite passes at 727/0, and the generated String-capture hook was invoked after
render return under ASan/UBSan with stack-use-after-return detection enabled.

This does not make lifecycle callbacks fire automatically: generated-C
lifecycle timing and the event loop remain 9B.4. Dependency tracking and
re-render remain 9B.3. Leak detection stays disabled for the sanitizer fixture
because existing UI arenas are process-lifetime storage; no leak-free arena
claim is made. The fifth Core debt, the owned-event temporary leak, was not
fixed and remains open for separate work.

`cargo fmt --all -- --check` remains nonzero because of pre-existing formatting
drift in the workspace, including untouched sections of changed Rust files. No
workspace-wide formatting churn was applied; the new/changed test assertions
were wrapped to rustfmt's expected shape.
