# Nexa Phase 09 9B.3c-2 Report — Re-render Schedule Execution

## 1. Executive Summary

Implements execution of the deterministic re-render schedule computed by
9B.3c-1 (`STATE_MODEL.md` §§4, 5, 8, 11; `UI_LANGUAGE.md` §8.1), completing
9B.3: render in schedule order (skipping descendants already rebuilt by an
ancestor), replace committed subtrees in place, unmount/drop disappeared
subtrees (parent-before-children `on unmount`, clear erased hooks, reverse
declaration-order state slot drops, remove dependency edges, unregister render
closures, free detached nodes, release retained erased handler refs), preserve
old subtrees on failed renders (§4), clear dirty flags at render-attempt begin
(§5.1), and fire `on mount` / `on update` hooks in committed-tree post-order
(children first, siblings in source order; §8.1).

During generated-C ASan + LSan (`detect_leaks=1`) integration testing, two
real bugs were uncovered and fixed cleanly:
1. `nx_ui_context_child` / `nx_ui_context_keyed` in `runtime/nexa-ui/nxr_ui.c`
   allocated a new context handle on every render instead of interning
   `(parent, slot, key)`, causing nested components to lose state and
   unmount/remount on every parent re-render.
2. `RuntimeOp::UiElement` in `compiler/nexa-codegen-c/src/emit.rs` did not
   release by-value moved `NX_UIV_HANDLER` handles (leaving `refs == 1` after
   node detach) or by-value moved `NX_UIV_NODES` buffers (leaking 32 bytes per
   `Toggle` render in LSan).

## 2. Session Status

**COMPLETE** — ready for handoff to 9B.4 (`ui::run` and event dispatch).

## 3. Baseline Verification

- rustc: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: **PASS** (1 pre-existing `W1002` warning in
  `compiler/nexa-sema/src/diag_codes.rs`).
- Baseline `cargo test --offline --workspace --lib --tests`:
  **745 passed / 0 failed across 65 suites** — exact match with
  `reports/PHASE_09_9B3C1_REPORT.md`.

## 4. Step Breakdown

### Step 0 — Normative Execution Semantics Check (§5 / §8)

No blocking ambiguity found in `STATE_MODEL.md` §5/§8 or `UI_LANGUAGE.md` §8.1:
- **Subtree replacement order:** parent-before-child in schedule order;
  descendants covered by an already-rendered ancestor in the same frame are
  skipped (§5.2, §11 rule 6) and their dirty flags cleared before hooks run.
- **Detach vs attach:** the new subtree is built completely before swapping
  into `parent->children[i]` (or committed root). A failed/aborted render
  (returning `0` / `None`) leaves the old subtree, state, hooks, and read set
  intact (§4).
- **Hook timing and ordering:** all renders, commits, and unmounts finish
  before post-commit hooks run (§5.3, §8.1). Disappeared instances run
  `on unmount` parent-before-children before teardown drops hooks and state
  slots (reverse declaration order). Surviving re-rendered instances run
  `on update` and newly created instances run `on mount` in post-order
  (children first, siblings in tree source order). Hook writes enqueue for the
  next frame tick (§5.1).
- **Concrete API names:** §5/§8 specify semantics without naming functions;
  names follow the 9B.3a/b/c-1 pick-and-document pattern.

### Step 1 — C Runtime Schedule Execution + ASan/LSan ABI Tests (commit `028cad8`)

- `runtime/nexa-ui/nxr_ui.h` — declared `nx_ui_render_fn`,
  `nx_ui_component_register`, `nx_ui_component_unregister`,
  `nx_ui_tree_set_root`, `nx_ui_tree_root`, `nx_ui_node_for_component`,
  `nx_ui_node_is_alive`, `nx_ui_tree_replace_node`, and
  `nx_ui_schedule_execute`; documented `nx_ui_element` erased-handler retain
  semantics (`gen != 0` retained, legacy `gen == 0` untouched).
- `runtime/nexa-ui/nxr_ui.c` — node lifecycle fields (`owner_ctx`,
  `is_render_owner`, `parent`, `alive`), erased-handler retain/drop on
  `nx_ui_element` / `nxui_node_free_single`, state-slot `destroyed` guard and
  reverse-ordinal teardown (`nxui_state_destroy_for_ctx`), render-closure
  registry with temporary retain, `nxui_commit_trace` (with wrapper
  shared-node rebinding when `bound == 0 || nxui_id_set_contains(&old_nodes,
  bound)`), subtree diffing, unmount/detach cleanup, and post-order hook
  firing in `nx_ui_schedule_execute`.
- `runtime/nexa-ui/tests/schedule_abi_smoke.rs`,
  `runtime/nexa-ui/tests/schedule_embedded.c`,
  `runtime/nexa-ui/tests/test_nxr_ui_schedule.c` — ASan + LSan
  (`ASAN_OPTIONS=detect_leaks=1:abort_on_error=1`, `LSAN_OPTIONS=exitcode=23`)
  C ABI harness covering empty no-op, single dirty owner, parent reconciliation
  (Case C) and both-dirty (Case G), sibling reader-not-covered (Case D) with
  tree source-order hooks, detached subtree teardown + mount/unmount/re-mount
  lifecycle + reverse-ordinal slot drops + handler ref drops, failed render
  preservation, hook write enqueueing next frame, dirty child / clean parent
  (Case F), wrapper `view { D() }`, replace edge checks, and 3 subprocess abort
  probes (stale detached handler, stale detached state, execute-during-render).
- Verification: `nexa-ui` 43 passed / 0 failed; `v01_toggle` passed (printed
  handle unchanged).

### Step 2 — Safe-Rust Mirror (commit `1a294e5`)

- `runtime/nexa-ui/src/lib.rs` — mirrored 9B.3c-2 without altering `Node`'s
  public fields: `Option<T>` + `destroyed` teardown on `StateCell<T>`
  (reverse-ordinal slot destruction via `destroy_states_for_ctx`),
  `component_register`, `component_unregister`, `tree_set_root`, `tree_root`,
  and `schedule_execute` (with `RefCell`-backed commit tracing keeping
  `render_commit(&self, ...)` backwards-compatible, drop-guard reentrancy
  protection, and render-frame unwinding on failed renders).
- Added 7 unit tests covering all required cases plus wrapper order, hook write
  next-frame queueing, and execute-during-active-render panic.
- Verification: `nexa-ui` 50 passed / 0 failed (45 lib + 5 integration).

### Step 3 — Generated-C ASan+LSan Harness, Fixes, Docs & Final Report

- `runtime/nexa-ui/nxr_ui.c` — interned `(parent, slot, key)` in
  `nx_ui_context_child` / `nx_ui_context_keyed` to preserve nested component
  identity across re-renders (`UI_LANGUAGE.md` §4.6).
- `compiler/nexa-codegen-c/src/emit.rs` — released moved-by-value
  `NX_UIV_HANDLER` handles (`nx_ui_handler_drop`) and `NX_UIV_NODES` buffers
  (`nx_free`) after `nx_ui_element` retains/copies them (`lower_ui_operand`
  moves by-value args into untracked temps).
- `compiler/nexa-codegen-c/tests/schedule_execution.rs` — 2 generated-C
  integration tests compiled with `-std=c11 -Wall -Wextra -Werror` and run
  under ASan + LSan (`detect_leaks=1:abort_on_error=1`,
  `LSAN_OPTIONS=exitcode=23`):
  - `v01_toggle_rerenders_open_closed_open_under_asan_lsan`: compiles the real
    `compiler/nexa-hir/tests/fixtures/ui/v01_toggle.nx` fixture, toggles
    open→closed→failed-render→closed→open by invoking the actual retained
    `Button.on_click` handler, checks empty no-op, dirty clearing, node
    liveness, and exact handler refcounts (`refs == 1` while mounted,
    `refs == 0` after detach) with zero leaked bytes.
  - `generated_schedule_execution_covers_all_required_cases_under_asan_lsan`:
    compiles a multi-component `.nx` program (`Leaf` with non-Copy `String`
    state + `on mount` / `on update` / `on unmount` + `Button`, `ReaderComp`,
    `OwnerComp`, `ChildComp`, `ParentComp`) and asserts empty no-op, Case D
    source-order `on update` (`U:reader` before `U:owner`), Case C parent
    reconciliation (`U:child` once before `U:parent`), Case G both-dirty
    (`U:child` once before `U:parent`), detach `Leaf` (`X:leaf` + non-Copy
    `String` drop + handler drop), re-mount `Leaf` (`M:leaf`), and clean
    ASan + LSan exit.
- `docs/runtime/RUNTIME_API.md` — documented 9B.3c-2 C ABI, Rust mirror,
  context interning, and `RuntimeOp::UiElement` prop cleanup.
- `docs/release/KNOWN_LIMITATIONS.md` — added 9B.3c-2 boundaries, including
  the pre-existing `borrow State<T>` parameter lowering quirk.

## 5. Tests Before → After

| Stage | Passed | Failed | Suites |
| --- | ---: | ---: | ---: |
| Baseline (9B.3c-1, `c7bdef7`) | 745 | 0 | 65 |
| After Step 1 (`028cad8`) | +1 (`schedule_abi_smoke`, ASan+LSan) | 0 | 66 |
| After Step 2 (`1a294e5`) | +7 (Rust mirror unit tests) | 0 | 66 |
| After Step 3 (final workspace run) | **755** | **0** | **67** |

Exact final command:
`cargo build --offline -p nexa` (exit 0) and
`cargo test --offline --workspace --lib --tests` (exit 0,
`passed=755 failed=0 suites=67`).

Required minimum test coverage checklist:
- [x] Single dirty owner re-renders and tree reflects new output (C ABI, Rust mirror, V-01 generated C).
- [x] Parent reconciliation — only parent scheduled, child inside new subtree; plus Case G both-dirty (C ABI, Rust mirror, generated C).
- [x] Reader-not-covered — both re-rendered in schedule order (C ABI, Rust mirror, generated C).
- [x] Update hook fires once per re-render in §8 post-order (children first, siblings in source order) (C ABI, Rust mirror, generated C).
- [x] Detached old subtree dropped — state slots (reverse ordinal + non-Copy `String`), hook envs, erased handlers (`refs: 1 -> 0`), ASan + LSan clean (C ABI, Rust mirror, V-01 & multi-component generated C).
- [x] Empty schedule is a no-op (C ABI, Rust mirror, generated C).
- [x] Frame clears dirty set after execution (C ABI, Rust mirror, generated C).
- [x] Failed re-render commits no partial set / preserves old subtree & deps (§4) (C ABI, Rust mirror, V-01 generated C).
- [x] Regression: baseline 745/0 preserved + V-01 dump test unchanged + V-01 re-render open→closed→open added.

## 6. Commits

1. `028cad8` — `feat(nexa-ui): implement C runtime re-render schedule execution (9B.3c-2 step 1)`
2. `1a294e5` — `feat(nexa-ui): mirror re-render schedule execution in Rust runtime (9B.3c-2 step 2)`
3. *(this commit)* — `feat(nexa-codegen-c,nexa-ui): generated-C schedule tests, interning/prop cleanup fixes, docs (9B.3c-2 step 3)`

## 7. What Was NOT Done

- `ui::run` outer platform event/frame loop (9B.4).
- Automatic component registration in generated C and real input-event routing
  / handler dispatch (9B.4).
- Async/error states (9B.5).
- 9B.1g (blocked on Core), the 5 Core debt items (including the 5th Core debt:
  non-Copy event temporary leak in `Handler::call`), and open questions (OQ-*).
- Parser, sema, and HIR lowering (frozen; untouched).
- Pre-existing `borrow State<T>` parameter lowering in `emit.rs` (`const
  uint64_t *` passed directly to `nx_ui_state_read`; documented in
  `KNOWN_LIMITATIONS.md`).
- Root-level teardown on process exit (remains 9B.4).

## 8. Handoff to 9B.4

9B.3 is now complete. To wire `ui::run` and real event dispatch in 9B.4:
1. Drive frame ticks with `nx_ui_schedule_execute()` (after routing input
   events to stored `Button`/widget `Handler<E>` handles via
   `nx_ui_handler_call` / `nx_ui_handler_call_with_drop`).
2. Emit or register root/component render closures with
   `nx_ui_component_register` and install the initial tree with
   `nx_ui_tree_set_root`.
3. Note the 5th Core debt (non-Copy event temporary leak on `Handler::call`)
   will be exercised once real events carry non-Copy payloads.
4. Optionally add a `nx_ui_tree_shutdown()` helper (or reuse unmount logic) to
   tear down the root tree cleanly when `ui::run` exits.
5. Optionally fix `borrow State<T>` dereferencing in `emit.rs` so components
   taking `shared: State<T>` without `take` compile cleanly.

## 9. Honest Assessment

- **What is solid:** The C runtime (`nxr_ui.c`), safe-Rust mirror (`lib.rs`),
  and generated-C integration tests agree on §4/§5/§8 semantics and pass under
  `-std=c11 -Wall -Wextra -Werror` with ASan + LSan (`detect_leaks=1`,
  `LSAN_OPTIONS=exitcode=23`). Real `v01_toggle.nx` re-renders open→closed→open
  with exact `Button.on_click` refcounts (`1 -> 0` on detach) and zero leaked
  bytes. Fixing context interning and `RuntimeOp::UiElement` moved-prop cleanup
  caught two real defects that would have bitten 9B.4 immediately.
- **Caveats / watchpoints:**
  - `nx_ui_context_child` uses a linear scan over `nxui_ctxs` (fine for current
    component tree sizes; hash index can be added later if trees grow huge).
  - `RuntimeOp::UiElement` assumes by-value (`!deref`) `Handler` and
    `Vec<Node>` props are moved into `UiElement` (which matches
    `lower_ui_operand` in `compiler/nexa-mir/src/lower.rs:3956` today). If MIR
    is ever changed to emit a separate drop for `lower_ui_operand` temporaries,
    remove the corresponding cleanup statements in `emit.rs` to avoid a
    double-drop.
  - `nx_ui_state_write` unconditionally dirties the owner (already noted by
    9B.3b); `test_nxr_ui_schedule.c` relies on this for the same-value wrapper
    re-render assertion.
  - Process-lifetime global arena arrays remain allocated at process exit
    (reachable from globals, so LSan is clean); `ui::run` shutdown remains
    9B.4.
