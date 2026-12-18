# Nexa Phase 09 9B.2-impl-b Report — Handler Codegen (Erased Handle)

## 1. Executive Summary

Wired generated `Handler<E>` creation to impl-a's generation-checked erased
handle table. Codegen emits a typed-closure adapter with the required
three-argument ABI, passes the closure environment to the runtime heap-copy
path, registers the existing erased drop helper when captures need drop, and
emits scope-drop glue through `nx_ui_handler_drop`. `Handler::call` was
recognized by sema but had no MIR lowering; an additive MIR op and codegen
emission now support it. Calls with droppable event types select
`nx_ui_handler_call_with_drop`.

The C handle representation was already `uint64_t` through the opaque UI
handle mapping; it is now the representation used by the generated create,
call, and drop path. The legacy thunk API remains for lifecycle hooks, which
are outside this handler migration.

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

Handler creation, adapter execution, capture lifetime, scope drop, and
non-Copy environment cleanup are covered by generated-C tests under ASan. The
source-level `Handler::replace` method is absent from sema, so no MIR/codegen
method can be added without violating the frozen-sema boundary. Real committed-
tree event routing remains 9B.4. One ASan experiment invoking a generated
`Handler::call` with a non-Copy event exposed a leak in the existing generated
owned-argument temporary; that execution was not added to the passing test, and
no Core ownership debt was changed.

## 3. Toolchain

- rustc version: `1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: passed
- Baseline `cargo test --workspace --lib --tests`: **722 passed / 0 failed**
  (65 suite summaries)
- Final `cargo test --workspace --lib --tests`: **723 passed / 0 failed**
  (65 suite summaries)
- Baseline verified (722/0): **yes**
- Prerequisite ADR-0020 and impl-a report files: present

## 4. Step 0 — Sema + MIR Support Check

- Handler::new in sema? **yes** — associated function in
  `compiler/nexa-sema/src/builtins.rs`. In MIR? **yes** — lowered by
  `RuntimeOp::UiHandlerNew` before this session.
- Handler::call in sema? **yes** — `Handler<E>::call(take event) -> ()` is a
  builtin method. In MIR before this session? **no** — no `Handler::call`
  lowering arm existed. Added the additive `RuntimeOp::UiHandlerCall` and
  lowering/emission in this session.
- Handler::replace in sema? **no** — no associated method or method definition
  exists in the builtin method set. In MIR? **no**. Skipped; sema was not
  changed. Replacement remains runtime-internal/9B.3 work as applicable.
- Handler::drop explicit method in sema/MIR? **no**. Handler is automatically
  dropped using ordinary scope cleanup; prior to this session its MIR type
  predicate did not classify the opaque Handler as drop-needing. Added it to
  `needs_drop`, so existing scope-exit and reassignment drop paths now emit
  cleanup.
- Wired in this session: `Handler::new`, `Handler::call`, and automatic drop.
  BLOCKED at the frozen sema boundary: user-callable `Handler::replace`.

## 5. Step 1 — Handler Type + Emission

- Handler C type change: Handler already mapped to `uint64_t` by the existing
  opaque UI-handle C type mapping (ADR-0020 / STATE_MODEL §14.1). No new
  `nx_ui_thunk` type was introduced for Handler values.
- Files changed: `compiler/nexa-codegen-c/src/emit.rs` (adapter, erased create,
  capture-drop registration, Handle clone retains); no type mapper change was
  necessary because it already returned the required `uint64_t`.
- Adapter generation:
  - Required signature emitted: `static void
    _nx_handler_adapter_N(void *env, void *event_ptr, size_t event_size)`.
  - Adapter casts `event_ptr` to the concrete event C type and calls the
    closure's mangled typed function. Capturing closures cast `env` to
    `nx_cl_N *`; capture-less closures ignore `env`.
  - Representative emitted form:

    ```c
    static void _nx_handler_adapter_N(void *env, void *event_ptr,
                                      size_t event_size) {
        (void)event_size;
        (void)nx_fn_closure_N((nx_cl_N *)env, *(size_t *)event_ptr);
    }
    ```

- Env drop fn generation: reuses 9B.1e's typed `nx_drop_<MirTyId>` plus erased
  `nx_drop_<MirTyId>_void` adapter. It is registered only when the closure
  environment's MIR type `needs_drop`; capture-less/all-Copy environments use
  `NULL`.
- Handler::new emission:
  - Before: `nx_ui_handler_new((nx_ui_thunk){ .fn = ..., .env = ..., ... })`.
  - After: `nx_ui_handler_new_erased(_nx_handler_adapter_N,
    nx_drop_<closure-type>_void-or-NULL, (const void *)&env_local,
    sizeof(env_local))`.
  - The stack-local environment is still passed by address. Impl-a's runtime
    owns the heap copy; codegen does not try to repair the lifetime by changing
    the source pointer.
- Legacy thunk retired or kept parallel: **kept**. Lifecycle `nx_ui_hook`
  still consumes `nx_ui_thunk`; generated `Handler::new` no longer emits the
  legacy thunk call.
- Commit hash: `faedc79` (`feat(codegen-c): wire handlers to erased handle ABI`)

## 6. Step 2 — Handler Drop

- Handler added to `needs_drop`: **yes**, as an opaque owning MIR ADT.
- Drop fn emission: generated `nx_drop_<Handler MirTyId>(uint64_t *p)` calls
  `nx_ui_handler_drop(*p)`. Handler clone glue, when reached by the existing
  clone generation path, uses `nx_ui_handler_retain` rather than copying
  handle bits without retaining ownership.
- Where fired: normal MIR scope-exit cleanup, including reassignment cleanup.
  The generated-C end-to-end test exercises scope exit; ASan/LSan verifies the
  non-Copy environment is finally released.
- Commit hash: `faedc79` (same implementation commit as Steps 1 and 3; shared
  MIR/codegen emission changes were committed together so that the commit is
  buildable and tested).

## 7. Step 3 — Handler::call / replace

- Was Step 3 reached? **yes for call; replace skipped**.
- Handler::call now lowers to `RuntimeOp::UiHandlerCall`. Generated code passes
  the borrowed handle and address/size of the concrete event to
  `nx_ui_handler_call`. If `MirTypeArena::needs_drop(event)` is true, it emits
  `nx_ui_handler_call_with_drop` with the existing erased event drop helper.
- Handler::replace skipped because sema does not define the method. No sema
  changes were made; runtime `nx_ui_handler_replace` remains available for the
  future runtime/re-render path.
- Commit hash: `faedc79`.

## 8. Step 4 — Tests

- Handler::new emission: **passed** — generated code contains a per-closure
  three-parameter adapter and calls `nx_ui_handler_new_erased`, not the legacy
  thunk constructor. A V-01-style all-Copy capture uses NULL env drop glue; a
  String capture registers the generated erased drop helper.
- C-level end-to-end invocation: **passed** — a C harness calls the exported
  generated factory, invokes the returned handle through
  `nx_ui_handler_call`, and drops it. The closure asserts both the event value
  and access to its captured String after the factory has returned.
- Non-Copy capture + drop: **passed** under AddressSanitizer/LeakSanitizer;
  runtime-owned env survives the source function return and is freed at final
  handle drop.
- Handler drop at scope exit: **passed** — generated language-level
  `Handler::call` test returns from its function with the handle in scope;
  cleanup runs and ASan/LSan reports no leak.
- Handler::replace: **not applicable** — missing sema method.
- Stale check after drop: impl-a's unchanged C ABI integration tests exercise
  stale call/drop/replacement abort modes; all pass in the final suite. The
  generated-code harness verifies the generated handle is explicitly dropped.
- Droppable event branch: generated C compilation and emission assertion
  verify `Handler::call` selects `nx_ui_handler_call_with_drop`. Runtime
  execution with a non-Copy event was not retained as a passing test: an
  attempted ASan run exposed a 1-byte leak from the generated owned event
  temporary in the existing call-argument ownership path. This is Core
  ownership debt outside the allowed scope; see §12.
- Regression: all pre-existing **722** tests pass; V-01's tree behavior is
  unchanged. Its printed opaque handle is now the generation-packed value
  (`4294967297` instead of legacy `1`), as expected for the new ABI.
- 9B.1a–h / impl-a runtime tests: unchanged and pass.
- Total new tests: **1** generated-C end-to-end codegen test. Existing V-01
  codegen test was updated to assert erased creation and the generation-packed
  handle output.
- Total workspace (before → after): **722 → 723 passed**, 0 failed.
- Commit hash: `faedc79`.

## 9. Step 5 — Documentation

- `docs/runtime/RUNTIME_API.md` updated: **yes**.
- `docs/release/KNOWN_LIMITATIONS.md` updated: **yes**.
- Commit hash: `753c272` (`docs(runtime): handler codegen ABI (erased handle)`).

## 10. Spec Corrections Made

- No normative spec corrections. ADR-0020 and STATE_MODEL §14.1 remain the
  authority. The accepted `nx_ui_handler_new` spelling remains occupied by
  the legacy `nx_ui_thunk` ABI, so this implementation uses impl-a's
  `nx_ui_handler_new_erased`. `nx_ui_handler_call_with_drop` remains the
  additive impl-a path for event destruction on stale rejection.

## 11. Commits Created

| Hash | Message | Files changed |
|---|---|---|
| `faedc79` | `feat(codegen-c): wire handlers to erased handle ABI` | `compiler/nexa-codegen-c/src/emit.rs`, `compiler/nexa-codegen-c/tests/native_tests.rs`, `compiler/nexa-mir/src/ir.rs`, `compiler/nexa-mir/src/lower.rs` |
| `753c272` | `docs(runtime): handler codegen ABI (erased handle)` | `docs/runtime/RUNTIME_API.md`, `docs/release/KNOWN_LIMITATIONS.md` |
| Report commit (see `git log`; a report cannot embed its own final hash) | `docs(reports): 9B.2-impl-b handler codegen` | `reports/PHASE_09_9B2_IMPL_B_REPORT.md` |

Implementation details for Steps 1–3 share the codegen runtime-op match and
were committed together as one buildable/tested unit.

## 12. What Was NOT Done

- No user-facing `Handler::replace`: absent from sema; frozen frontend was not
  modified.
- No runtime routing from committed element event properties to handlers,
  `ui::run`, or event loop (9B.4).
- No element prop replacement/storage change (9B.3/9B.4 boundary).
- No fix to the non-Copy event argument temporary leak observed under ASan;
  that is outside this session and the prohibited Core debt scope. Generated
  `call_with_drop` selection is emitted and compile-checked.
- The source-level `.clone()` spelling was not exercised in this server-profile
  test because it resolves to a runtime-profile-dependent `::clone` path; the
  generated clone helper path itself now retains Handler handles.
- Legacy `nx_ui_handler_new(nx_ui_thunk)` was not removed because hooks still
  use the thunk form.
- No 9B.1g/Core debt/OQ work was started.

## 13. Remaining Open Items for 9B.3

- Handler values are emitted as opaque `uint64_t` handles; a handler prop's
  `NX_UIV_HANDLER` payload already carries those bits.
- The runtime has `nx_ui_handler_replace`; 9B.3 must decide where committed
  prop replacement transfers the new reference and releases the old one.
- 9B.3 still needs dependency tracking/re-render semantics and must ensure
  clone/owner references remain balanced when committed handler props change.
- Event dispatch through `nx_ui_handler_call` remains 9B.4.
- 9B.3 is **UNBLOCKED** by this session's handler codegen. No element storage or
  runtime dispatch changes were made here.

## 14. Next Session Handoff (9B.3)

- Recommended first task: define the committed-prop ownership transfer point
  for `NX_UIV_HANDLER` and wire re-render replacement to
  `nx_ui_handler_replace`, preserving outstanding retained clones.
- Re-provision the Rust 1.97.0 toolchain and verify baseline/state by file
  contents, not memory. Confirm the generated Handler path still calls
  `nx_ui_handler_new_erased` and the legacy thunk remains only for hooks.
- Keep event dispatch (`ui::run`) in 9B.4; do not start it as part of 9B.3.

## 15. Final Honest Assessment

The generated C now creates a runtime-owned erased handler environment, invokes
it through the required typed adapter ABI, and releases it on scope exit. Both
capturing String and capture-less/Copy cases compile correctly; the String
lifetime and final cleanup pass the generated-C ASan/LSan harness. Sema had a
Handler call method but MIR support was absent, so the additive call op was
implemented; replace has no sema declaration and remains intentionally
unwired. The final workspace suite is 723 passed / 0 failed.

The work does **not** make real UI events fire: the committed-tree event loop
and routing remain 9B.4. Also, the ASan-observed non-Copy call-argument leak
remains an explicit out-of-scope ownership limitation rather than being
misreported as clean. The impl-a legacy thunk and the accepted additive
`new_erased`/`call_with_drop` ABI names are retained as documented.
