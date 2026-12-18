# Nexa Phase 09 9B.3a Re-run Report — Dependency Tracking (Read Collection)

## 1. Executive Summary

Implemented the 9B.3a read-collection foundation after correcting the session's baseline to the verified **727/0** aggregate. The C runtime and Rust host mirror now maintain committed per-component read sets and per-slot reverse reader sets, collect reads only in active component renders, replace stale edges on commit, preserve the old graph on abort, and support independent nested render contexts.

Generated C emits `nx_ui_render_begin`, `nx_ui_render_commit`, and `nx_ui_render_abort` at component boundaries. `get`, `get_clone`, and `with` record reads; `replace` uses an explicitly untracked old-value ownership read. Graph-only cleanup hooks are available for later unmount/slot teardown. Dirty marking, re-render scheduling, real lifecycle/event dispatch, and payload/context teardown were not implemented.

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

All requested Steps 0–5 are complete. The documented limitations are the intentionally deferred 9B.3b/9B.3c/9B.4 work, graph-only rather than payload-destroying cleanup hooks, and no async executor/suspension tracking.

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: **PASS**
- `cargo test --workspace --lib --tests`:
  - Full aggregate count (sum across all 65 test binaries): **733 passed / 0 failed**
  - Baseline verified (727/0): **yes** (727 passed / 0 failed before this session's changes)
- Note: the previous session was BLOCKED because its prompt incorrectly required 723/0 while the actual baseline was 727/0. This re-run uses the verified 727/0 baseline, as corrected by the new prompt.
- Final regression: all 727 pre-existing tests pass; V-01 passes unchanged.

## 4. Step 0 — Concrete Names + Layout Choices

- **Render-entry/exit API names (exact):**
  - `nx_ui_render_begin(ctx)` pushes an independent empty temporary `ReadSet(C)`.
  - `nx_ui_render_commit(ctx)` commits that temporary set and pops the frame.
  - `nx_ui_render_abort(ctx)` discards the temporary set and pops without graph changes.
- **Storage location for the two maps:**
  - C: the existing process-global UI arena family. `nxui_reads` holds committed per-component reads; each `nx_ui_state_rec.readers` holds the reverse index; `nxui_render_stack` holds active temporary frames.
  - Rust: a `DependencyTable` owned by each `UiRuntime` and shared with its `State<T>` handles through `Rc<RefCell<...>>`.
- **Key shapes (StateId, ComponentInstanceId — concrete types):**
  - C: `typedef uint64_t nx_ui_component_id;` and `typedef uint64_t nx_ui_state_id;`. These are stable arena-local handles, not pointers. A context handle identifies the context record containing the full parent/slot/key path; a state handle identifies the state record containing `(ctx, ordinal)`.
  - Rust: `ComponentInstanceId = Context` (the complete path), and `StateId { context: Context, ordinal: u64 }`.
- **Rationale:** stable handles avoid retaining pointers into reallocating arenas and give 9B.3b a direct state-handle lookup for the reverse reader set. Temporary sets make commit/abort atomic with respect to the committed graph. The C handle representation is the concrete encoding of the logical `(arena, instance path, ordinal)` identity in the current single-arena ABI; the Rust mirror exposes the path/ordinal fields directly.
- **Read-operation choice:** `get`/`get_clone` use tracked `nx_ui_state_read`; `with` records in `nx_ui_state_with`. `replace` uses `nx_ui_state_read_untracked` for its old-value ownership transfer because §4.1 explicitly lists `get`, `get_clone`, and `with`, not the internal read portion of `replace`.
- **Async choice:** a suspended task has no active render frame and creates no dependency. No async executor or suspension tracker was added in this session.
- **Reference:** `reports/PHASE_09_9B3A_REPORT.md` §4 (the previous blocked report) remains valid for the semantic contract. The new prompt explicitly makes the lack of concrete names a design choice, not a blocker.

## 5. Step 1 — Runtime Implementation

- **Files changed:**
  - `runtime/nexa-ui/nxr_ui.h` — identity typedefs, render/inspection/cleanup declarations, and tracked/untracked read ABI (around lines 98–183).
  - `runtime/nexa-ui/nxr_ui.c` — `nx_ui_id_set`, `nxui_reads`, `nxui_render_stack`, `nxui_record_read` (line 414), render markers (lines 548/567/602), inspection (line 613), and cleanup (line 634).
  - `runtime/nexa-ui/src/lib.rs` — `StateId` (line 252), `DependencyTable` (line 284), render methods (lines 306/320/355), `State::get_clone`/`with` (lines 513/546), and `UiRuntime` host delegation (lines 1062–1078).
- **Per-component read set implementation:** committed `BTreeMap<ComponentInstanceId, BTreeSet<StateId>>` in Rust and `nxui_reads` dynamic records in C.
- **Per-slot reader set implementation:** reverse `BTreeMap<StateId, BTreeSet<ComponentInstanceId>>` in Rust and `nx_ui_state_rec.readers` in C. The committed read map is the source of truth; the reverse map is maintained as its index.
- **Read-record added to:** `get` / `with` / `get_clone`: **yes**. `set`, `update`, and `replace`'s internal old-value copy do not record.
- **Render context markers:** begin/commit/abort implemented in both C and Rust; reads go only to the innermost active frame.
- **Branch replacement semantics:** commit removes stale reverse edges and installs the new temporary set; abort leaves the previous committed set unchanged.
- **Nested components handling:** independent stack frames attribute reads to the innermost component context.
- **Cleanup hooks:** `nx_ui_dependency_remove_component` / `nx_ui_dependency_remove_state` and Rust equivalents remove graph references, including in-flight temporary references. Actual unmount and payload/arena destruction remain deferred to 9B.4.
- **Rust mirror:** complete host-side graph, render API, inspection, cleanup, and state-read integration.
- **Commit hash:** `fce397e` (`feat(runtime): dependency tracking — read collection per STATE_MODEL §4`). The test commit `6d173d5` also tightens Rust borrow validation before recording.

## 6. Step 2 — Codegen Markers

- **Files changed:** `compiler/nexa-codegen-c/src/emit.rs`; `compiler/nexa-codegen-c/tests/native_tests.rs` updates the existing replace-emission expectation for the untracked ABI.
- **Render begin emission (component entry):** `CEmitter::component_context` (line 1823) recognizes the hidden first `__ctx: ui::Context` parameter without changing HIR/MIR; `emit_fn_def` emits `nx_ui_render_begin(_l1)` after emitter-only local initialization (lines 1852–1855).
- **Render commit emission (normal exit):** every ordinary component `TerminatorKind::Return` emits `nx_ui_render_commit(_l1)` before returning (lines 1896–1899).
- **Render abort emission (early exit, if applicable):** explicit component `TerminatorKind::Abort` emits `nx_ui_render_abort(_l1)` before the panic/abort path (lines 1908–1911). Component render has no recoverable error return, so ordinary returns commit.
- **Nested components:** each component function emits its own markers; the runtime stack provides independent contexts.
- **Replace read:** `UiStateReplace` now emits `nx_ui_state_read_untracked` (line 2665), preventing an ownership-transfer copy from becoming a §4 dependency read.
- **Commit hash:** `ad9f2f6` (`feat(codegen-c): emit render begin/commit markers`).

## 7. Step 3 — Tests

- **Basic read tracking (get, with, get_clone):** 1 dedicated Rust test plus C smoke assertions: **PASS**. The generated-C end-to-end test also verifies tracked `get` emission/execution.
- **Multiple reads / components:** 1 Rust test plus C smoke assertions: **PASS**; duplicate reads deduplicate and two components can share a slot's reverse reader set.
- **Render commit replaces previous set:** 1 Rust test, 1 generated-C end-to-end test, and C smoke assertions: **PASS**.
- **Branch replacement:** the generated short-circuit render and C branch-style renders verify that the skipped slot's forward and reverse edges are removed: **PASS**.
- **Render abort (if applicable):** 1 Rust test and C smoke assertions: **PASS**; the old committed set remains intact.
- **Nested components:** 1 Rust test and C smoke assertions: **PASS**; child reads belong to the child context, not the parent.
- **Non-render reads don't track:** 1 Rust test invoking actual handler and hook closures, plus C smoke assertions invoking actual handler/hook adapters: **PASS**.
- **Regression: all 727 pre-existing pass:** **yes**.
- **V-01 unchanged:** **yes** (`v01_toggle_end_to_end_dumps_tree` passes).
- **Total new tests:** 6 new Rust test functions (4 `nexa-ui` unit tests and 2 codegen integration tests), plus C smoke assertions in the existing C test.
- **Total workspace (before → after):** **727/0 → 733/0**.
- **Commit hash:** `6d173d5` (`test(runtime): dependency tracking tests`).

## 8. Step 4 — Documentation

- `docs/runtime/RUNTIME_API.md` updated: **yes** — concrete ABI names, key/layout choices, tracked versus untracked reads, commit/abort/nesting semantics, inspection/cleanup APIs, Rust mirror, async boundary, and explicit 9B.3b/9B.3c/9B.4 non-goals.
- **Commit hash:** `81c5398` (`docs(runtime): dependency tracking read collection`).

## 9. Spec Corrections Made

None. `STATE_MODEL.md` was not changed. The concrete API names and storage layout are implementation choices documented in this report and `RUNTIME_API.md`; the previous blocked report is preserved unchanged as history.

## 10. Commits Created

| Hash | Message | Files changed |
| --- | --- | --- |
| `fce397e` | `feat(runtime): dependency tracking — read collection per STATE_MODEL §4` | `runtime/nexa-ui/nxr_ui.c`, `runtime/nexa-ui/nxr_ui.h`, `runtime/nexa-ui/src/lib.rs` |
| `ad9f2f6` | `feat(codegen-c): emit render begin/commit markers` | `compiler/nexa-codegen-c/src/emit.rs`, `compiler/nexa-codegen-c/tests/native_tests.rs` |
| `6d173d5` | `test(runtime): dependency tracking tests` | `runtime/nexa-ui/src/lib.rs`, `runtime/nexa-ui/tests/test_nxr_ui.c`, `compiler/nexa-codegen-c/tests/get_clone_wiring.rs` |
| `81c5398` | `docs(runtime): dependency tracking read collection` | `docs/runtime/RUNTIME_API.md` |
| See final `git log -1` | `docs(reports): 9B.3a re-run dependency tracking` | this report |

## 11. What Was NOT Done

- No dirty marking (9B.3b) or dirty-set re-render scheduling (9B.3c).
- No `ui::run`, real handler event dispatch, lifecycle hook invocation timing, or automatic unmount.
- No actual context/state payload destruction; cleanup entry points are graph-only by design.
- No 9B.1g, Core debt fixes, parser/sema/HIR lowering changes, or OQ resolution.
- No async executor or dependency tracking for suspended tasks; §4 assigns awaited tasks no active render read set.

## 12. Remaining Open Items for 9B.3b

**9B.3b is UNBLOCKED by this read-collection session.**

- The committed read map and reverse reader index are in place in both surfaces.
- C writes can resolve a slot's readers directly through `nx_ui_state(state)->readers` using the stable state handle; Rust writes can use `DependencyTable::reader_set(&StateId)` / `reader_count` / `has_reader`.
- Existing write hook points are `nx_ui_state_write`, `nx_ui_state_write_drop`, and `nx_ui_state_update` in C, and `State::set` / `State::update` in Rust.
- The next implementation must preserve §4.2/§5 semantics: writes dirty the **owner** instance; the reader index is for inspection and any later scheduler targeting, not a replacement for owner dirty marking.

## 13. Next Session Handoff (9B.3b)

- Recommended first task: implement unconditional owner dirty marking for `set`, `replace`, and `update`, with per-frame deduplication, without starting the 9B.3c scheduler or 9B.4 host loop in the same step.
- Re-provision Rust 1.97.0 and verify the full aggregate baseline is **733/0** before changes.
- Re-read `docs/ui/STATE_MODEL.md` §§4–5, this report, and `docs/runtime/RUNTIME_API.md` §“Render dependency collection”.
- Confirm the render markers, tracked/untracked read split, and graph cleanup hooks are present by file content; do not modify frozen frontend stages or resolve OQs.

## 14. Final Honest Assessment

The requested read-collection infrastructure is implemented and tested. The final offline build succeeds, the full workspace aggregate is **733 passed / 0 failed**, and V-01 remains passing. Commit replacement, abort preservation, nested attribution, shared readers, non-render exclusion, generated-C markers, and graph cleanup are covered. The implementation does not claim dirty marking, scheduling, real lifecycle dispatch, async tracking, or leak-free payload/arena teardown.
