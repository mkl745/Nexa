# Nexa Phase 09 9B.3c-2 Report — Re-render Schedule Execution

## 1. Executive Summary

*(Work in progress — completed across Steps 1–3.)*

Implements execution of the deterministic re-render schedule computed by
9B.3c-1 (`STATE_MODEL.md` §§4, 5, 8, 11; `UI_LANGUAGE.md` §8.1): render in
schedule order (skipping descendants already rebuilt by an ancestor), replace
committed tree subtrees in place, unmount/drop disappeared subtrees (state
slots in reverse declaration order, erased hook envs, owned erased handler
refs, dependency edges, detached nodes), preserve old subtrees on failed
renders, clear dirty state at render-attempt begin, and fire `on mount` /
`on update` hooks in post-order (children first, siblings in source order)
after all commits and unmounts complete.

## 2. Session Status

**IN_PROGRESS** (Step 1 complete; Steps 2–3 next)

## 3. Baseline Verification

- rustc: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: **PASS**
- Baseline `cargo test --offline --workspace --lib --tests`:
  **745 passed / 0 failed across 65 suites** — exact match with
  `reports/PHASE_09_9B3C1_REPORT.md`.

## 4. Step 0 — Normative Execution Semantics Check (§5 / §8)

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

## 5. Step 1 — C Runtime Schedule Execution + ASan/LSan ABI Tests

- **Files changed:**
  - `runtime/nexa-ui/nxr_ui.h` — declarations for `nx_ui_render_fn`,
    `nx_ui_component_register`, `nx_ui_component_unregister`,
    `nx_ui_tree_set_root`, `nx_ui_tree_root`, `nx_ui_node_for_component`,
    `nx_ui_node_is_alive`, `nx_ui_tree_replace_node`, and
    `nx_ui_schedule_execute`; documented `nx_ui_element` erased-handler
    retain semantics.
  - `runtime/nexa-ui/nxr_ui.c` — node lifecycle metadata (`owner_ctx`,
    `is_render_owner`, `parent`, `alive`), erased-handler retain/drop on
    `nx_ui_element` / node free (legacy `gen == 0` handles untouched),
    state slot `destroyed` flag and reverse-ordinal teardown, render-closure
    registry with temporary retain, `nxui_commit_trace`, subtree diffing,
    unmount/detach cleanup, and post-order hook firing in
    `nx_ui_schedule_execute`.
  - `runtime/nexa-ui/tests/schedule_abi_smoke.rs`,
    `runtime/nexa-ui/tests/schedule_embedded.c`,
    `runtime/nexa-ui/tests/test_nxr_ui_schedule.c` — ASan + LSan
    (`detect_leaks=1`) C ABI harness covering empty schedule, single dirty
    owner, parent reconciliation (C) and both-dirty (G), sibling
    reader-not-covered (D) with tree source-order hooks, detached subtree
    teardown + mount/unmount lifecycle + reverse-ordinal slot drops +
    re-mount fresh init, failed render preserving old subtree/deps, hook
    write scheduling next frame, dirty child with clean parent (F), wrapper
    `view { D() }`, replace edge checks, and subprocess abort checks for
    stale detached handler, stale detached state, and execute-during-render.
- **Verification:** `cargo test --offline -p nexa-ui --lib --tests` (43 passed /
  0 failed, including `schedule_abi_smoke` under ASan + LSan with
  `detect_leaks=1`) and `cargo test --offline -p nexa-codegen-c --test
  native_tests v01_toggle` (1 passed / 0 failed; V-01 printed handle
  unchanged).

## 6. Step 2 — Safe-Rust Mirror (`runtime/nexa-ui/src/lib.rs`)

- **Files changed:**
  - `runtime/nexa-ui/src/lib.rs` — mirrored 9B.3c-2 without altering `Node`'s
    public fields: added `destroyed` + `Option<T>` teardown on `StateCell<T>`
    (reverse-ordinal slot destruction via `destroy_states_for_ctx`),
    `component_register`, `component_unregister`, `tree_set_root`, `tree_root`,
    and `schedule_execute` (with `RefCell`-backed commit tracing so
    `render_commit(&self, ...)` remains backwards-compatible, plus drop-guard
    reentrancy protection and render-frame unwinding on failed renders).
  - Unit tests (7 new): empty & single dirty owner, parent reconciliation (C)
    + both-dirty (G) + dirty child / clean parent (F), reader-not-covered (D)
    with tree source-order hooks, unmount/reverse-ordinal slot drop/stale-slot
    panic/fresh re-mount, failed render preserving old subtree & read set, hook
    write enqueueing next frame + wrapper `view { D() }` hook order, and
    execute-during-active-render panic.
- **Verification:** `cargo test --offline -p nexa-ui --lib` (45 passed /
  0 failed, +7 from Step 1).
