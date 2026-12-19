# Nexa Phase 09 9B.3c-1 Report — Re-render Schedule Computation

## 1. Executive Summary

Implemented the pure re-render schedule computation of STATE_MODEL §5/§11:
`nx_ui_schedule_compute` (C) and `DependencyTable::schedule_compute` /
`UiRuntime::schedule_compute` (Rust mirror) turn the pending owner-dirty set
(9B.3b), the committed reader index (9B.3a), and the context tree into a
deterministic, topologically ordered list of component instances to re-render
at the next host frame tick. Frame batching (multiple writes → one schedule),
parent-reconciliation coverage, reader targeting for readers not otherwise
reached, §11 pruning, and parent-before-child ordering are implemented as
pure logic: no render calls, no tree replacement, no hook firing, no state
mutation. Minimal context-tree navigation was added to the C runtime
(`nx_ui_context_is_valid` / `nx_ui_context_parent` / `nx_ui_context_depth`);
the Rust mirror gained `Context::depth` / `Context::is_ancestor_of`.
Step 0 confirmed §5's semantics from §5.1/§5.2/§11 plus UI_LANGUAGE §6.4/§6.6;
no BLOCKED ambiguity was found. Full workspace: **745 passed / 0 failed
across 65 suites** (baseline 736/0 verified against the 9B.3b report).

## 2. Session Status

**PASSED**

All requested Steps 0–4 are complete: semantics confirmed, implementation,
tests, documentation, and this report, each in its own commit.

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: **PASS**
- `cargo test --workspace --lib --tests`:
  - Full aggregate count: **745 passed / 0 failed across 65 test-result suites**
  - Baseline verified (per 9B.3b report): **yes** — the pre-change run
    matched the 9B.3b report's final count of **736 passed / 0 failed across
    65 suites** exactly; no discrepancy.
- Per-commit verification: commit `fa61974`'s tree re-tested in isolation at
  **736/0** (baseline intact); commit `dbf8002`'s tree re-tested at
  **745/0**.

## 4. Step 0 — STATE_MODEL §5 + §11 Analysis

Read in full before writing code: STATE_MODEL §4 (dependency tracking),
§5.1–§5.3 (scheduling), §11 (prevention of unnecessary updates), plus
UI_LANGUAGE §6.1 (frame model), §6.4 (parent/child re-render), §6.6 (what
triggers a re-render), and the 9B.3a/9B.3b reports.

- **Frame definition (per §5):** A frame is a host **frame tick** — §5.1:
  "The pending set is drained at the next host frame tick (the runtime's
  next scheduled UI commit opportunity)… 'Frame' is a logical host tick, not
  a wall-clock duration; the platform determines tick delivery. Several
  writes between ticks produce one render of a component." So the frame is an
  **explicit boundary delivered by the host** (options (a)/(c)): writes
  accumulate in the deduplicated pending set between ticks, and the schedule
  is computed once at the tick from the accumulated set. Per-write computation
  (b) would contradict §5's "logical frame batching" and was rejected.
  9B.4's `ui::run` will invoke the compute function at each tick; this
  session provides the compute function only. The function does **not** drain
  the set: §5.1 removes a component from the pending set "when its render
  attempt begins" (`nx_ui_dirty_take`, consumed by 9B.3c-2).
- **Parent reconciliation (per §5 + 9B.3b resolution):** When a parent
  re-renders, its children re-render as part of the parent's new subtree in
  the **same logical frame, parent first** — UI_LANGUAGE §6.4: "a child whose
  parent re-rendered is **always** re-rendered"; §6.6: "I's parent
  re-renders → I re-renders (same frame, after the parent)". The parent's
  render function produces the whole subtree, so a child component element's
  function runs again as part of the parent's reconciliation and receives
  fresh props/handles. Consequently, descendants of a scheduled entry need
  **no separate schedule entries** — that is what "coverage" means. A child
  that is a separate reader of different state is still covered when an
  ancestor is scheduled (its own read edges are refreshed when it re-renders);
  §4.2 therefore assigns the reader index the job of targeting readers
  "not already reached by ordinary parent-driven reconciliation".
- **Scheduling algorithm (per §5):**
  - **Dirty owners:** every pending dirty owner appears (the pending set is
    9B.3b's deduplicated insertion-ordered set; §5.1's drain set is exactly
    the scheduled set). A dirty owner appears **even when an ancestor is also
    dirty** (task test G expects `[A, B]`, not `[A]`).
  - **Parent reconciliation coverage:** descendants of scheduled entries are
    reached through the entry's re-render, not through their own entries
    (tests C, E: `[A]`, not `[A, B]`).
  - **Reader-index targeting:** for each slot whose **owner is dirty**, every
    committed reader is a candidate; a candidate is added only when no proper
    ancestor of it lies in the dirty-union-candidate set (tests D, I add the
    uncovered readers; test E prunes the covered one).
  - **Pruning per §11:** clean components are never added; a reader candidate
    already reached by parent reconciliation is pruned (§5.2: "Subtree
    pruning is allowed only when neither a subtree root nor any descendant is
    dirty…"; §11 rule 3). Test J shows an edge removed by a branch change no
    longer targets its reader.
  - **Topological order:** parents before children — §5.2: "parent
    render/commit before descendants receive the resulting props", and "No
    cross-frame delay is permitted merely because a dependency chain has
    multiple parent/child levels" (test G: both dirty → one frame, parent
    first, regardless of write order).
- **Returned data structure (per §5 / chosen concrete shape):** an **ordered
  list** of component ids (not a set+ordering pair, not a tree). C:
  `size_t nx_ui_schedule_compute(nx_ui_component_id *out, size_t cap)` —
  writes up to `cap` handles, returns the total entry count; `out == NULL` or
  `cap == 0` is the size-query form. Rust: `Vec<ComponentInstanceId>`.
- **Tree navigation available today?** **No** — the C context record already
  stores `parent`/`slot`/`key` frames, but no accessor existed. Added the
  minimal helpers the algorithm needs: `nx_ui_context_is_valid`,
  `nx_ui_context_parent`, `nx_ui_context_depth` (ancestor checks and ordering
  walk **upward** and need only depth + identity, so children enumeration and
  path reconstruction were deliberately not added — minimal per anti-shortcut
  rule 10). The Rust `Context` already carries the full frame path; added
  `Context::depth()` and `Context::is_ancestor_of()` (proper ancestor via
  strict path prefix) as the ergonomic mirror.
- **Any §5 gap / ambiguity → BLOCKED question:** **None.** The operational
  points (frame boundary, coverage, ordering, pruning) are pinned by §5.1,
  §5.2, §11, §4.2, and UI_LANGUAGE §6.4/§6.6 read together, and by the task's
  given expectations for tests D/E/G. No BLOCKED question was raised.
- **§5-silent points → chosen resolutions + rationale:**
  1. **Concrete API names** (§5 names none): `nx_ui_schedule_compute`,
     `DependencyTable::schedule_compute`, `UiRuntime::schedule_compute`,
     `nx_ui_context_is_valid/parent/depth`, `Context::depth`,
     `Context::is_ancestor_of` — same pick-and-document pattern as 9B.3a/9B.3b.
  2. **Tie-break among equal-depth entries:** "deterministic tree order" fixes
     parents before children but not sibling order; chosen: context-arena
     creation index (C) / lexicographic path (Rust). Both are total,
     identity-derived, and independent of write/insertion order — same inputs
     always yield the same output (anti-shortcut rule 9).
  3. **Reader-targeting granularity:** the pending set records *owners*, not
     individual written slots (9B.3b's shape), so targeting considers all
     slots owned by a dirty owner. A reader of an owner's unwritten slot can
     be scheduled unnecessarily — a documented over-approximation that errs
     toward extra work, never toward a missed update (RUNTIME_API.md records
     this).
  4. **§11 rule 4's "no dirty descendant" clause:** read as the **subtree
     pruning qualification** of §5.2 ("a clean subtree of a clean parent is
     pruned"), not as a trigger that adds clean ancestors to the schedule.
     Rationale: §5.2 scopes reconciliation to "a dirty component and its
     affected descendants"; UI_LANGUAGE §6.6 re-renders only the written
     owner (never child→parent); and the task's own test D expectation — a
     clean shared parent absent from `[A, B]` — is structurally identical to
     test F's clean parent, so a clean parent of a dirty child does not
     re-render (test F = `[B]`). The dirty child schedules itself. This is
     recorded as an interpretation, not a spec change (see §8).

## 5. Step 1 — Implementation

- **Files changed (path, function, line):**
  - `runtime/nexa-ui/nxr_ui.h` — context-tree navigation declarations
    (lines 111–129), `nx_ui_schedule_compute` declaration with the §5/§11
    contract (lines 207–235).
  - `runtime/nexa-ui/nxr_ui.c` — `nx_ui_context_is_valid` (line 277),
    `nx_ui_context_parent` (line 281), `nx_ui_context_depth` (line 288);
    `nxui_sched_entry` + `nxui_sched_cmp` (lines 722–737);
    `nx_ui_schedule_compute` (line 739).
  - `runtime/nexa-ui/src/lib.rs` — `Context::depth` (line 114),
    `Context::is_ancestor_of` (line 122),
    `DependencyTable::schedule_compute` (line 484),
    `UiRuntime::schedule_compute` delegate (line 1249).
- **Tree-navigation helpers added:** C `nx_ui_context_is_valid` (live 1-based
  arena handle), `nx_ui_context_parent` (0 for root/invalid),
  `nx_ui_context_depth` (root = 0, ancestor strictly smaller than
  descendant); Rust `Context::depth`, `Context::is_ancestor_of` (proper
  ancestor, strict path prefix). No children/path enumeration was needed.
- **Schedule-computation function:**
  - **Inputs:** the pending owner-dirty set (9B.3b snapshot), the committed
    reader index (per-state `readers`), and the context tree (parent links) —
    all read-only.
  - **Output:** ordered `ComponentInstanceId` list (C: caller buffer +
    returned total count; Rust: `Vec<ComponentInstanceId>`).
  - **Algorithm (both surfaces, identical):**
    1. Snapshot the valid pending dirty owners into a `relevant` set.
    2. For every state record whose owner is in `relevant`, add each of its
       committed readers to a `candidates` set, then union candidates into
       `relevant`.
    3. Entry selection: every member of `relevant` that is a dirty owner is
       an entry; every other member (a reader candidate) is an entry only if
       it has **no proper ancestor in `relevant`** (walk parent links to the
       root).
    4. Sort entries by ascending depth; ties by context-arena creation index
       (C) / context path (Rust). Ancestors always have smaller depth, so
       every parent precedes its descendants.
    5. Copy into the caller's buffer (bounded by `cap`), free temporaries,
       return the total entry count.
  - **Purity:** only local temporaries are mutated; the dirty set, reader
    index, and tree are untouched; no render calls (anti-shortcut rule 6).
- **Frame boundary (per §5):** the function is boundary-agnostic pure
  computation; §5.1's frame tick is a host decision — 9B.4's `ui::run` will
  call it once per tick (multiple writes between ticks → one schedule).
  Draining stays with `nx_ui_dirty_take` at render-attempt begin (§5.1), not
  with compute.
- **Reader-index use (per 9B.3b resolution):** the reader index is consumed
  for targeting only — dirty marking remains owner-only; readers are added
  solely when parent reconciliation does not reach them (§4.2).
- **Pruning implementation (per §11):** (a) clean components are never
  candidates for entry; (b) a reader candidate with a relevant proper
  ancestor is skipped (covered by that ancestor's reconciliation); (c) the
  dirty-ancestor coverage check uses the fixed `relevant` set, so the result
  is independent of iteration order (deterministic).
- **Commit hash:** `fa61974` (`feat(runtime): re-render schedule computation
  per STATE_MODEL §5`).

## 6. Step 2 — Tests

C coverage lives in `test_schedule_computation`
(`runtime/nexa-ui/tests/test_nxr_ui.c`, line 287, 46 asserts, invoked from
`main` at line 767, executed by the existing `c_abi_builtins_build_and_dump_tree`
C ABI smoke); Rust coverage is 9 new unit tests in
`runtime/nexa-ui/src/lib.rs`.

- **Empty dirty set → empty schedule:** result — PASS (C: after drain,
  `nx_ui_schedule_compute(NULL, 0) == 0`; Rust: `schedule_compute()` empty).
- **Single dirty owner:** result — PASS (both surfaces return `[owner]`;
  size-query form agrees).
- **Parent reconciliation (child covered):** result — PASS (`[parent]`, not
  `[parent, child]`; the child's read edge is to a clean owner's slot).
- **Reader not covered by parent:** result — PASS (`[owner, reader]`,
  same-depth tie broken by creation/path order).
- **Reader covered by parent:** result — PASS (`[owner]`, not
  `[owner, reader]` — candidate pruned by §11/§4.2 coverage).
- **Pruning (child dirty, parent not):** result — PASS (`[child]` only; the
  clean parent is not scheduled — §5.2 reconciles dirty components and their
  descendants, UI_LANGUAGE §6.6 re-renders the written owner; see §4 point 4).
- **Topological order:** result — PASS (child written first, schedule still
  `[parent, child]`; C additionally asserts the pending set's insertion order
  was child-first to prove the sort is tree-derived, not write-derived).
- **Frame batching:** result — PASS (two writes → `dirty_count == 1` → one
  schedule entry; recomputation deterministic; compute never mutates the
  pending set).
- **Multiple readers on same slot:** result — PASS (`[owner, reader1,
  reader2]`, deterministic order; C `reader_count == 2` asserted).
- **Reader edge removed (branch change):** result — PASS (second render
  commits with no read → `reader_count == 0` → schedule `[owner]` only).
- **Regression: all pre-existing pass:** **yes** — full run
  **745 passed / 0 failed across 65 suites**; commit-level re-runs: `fa61974`
  tree 736/0, `dbf8002` tree 745/0.
- **V-01 unchanged:** **yes** — `v01_toggle_end_to_end_dumps_tree` passes.
- **Total new tests:** 9 Rust test functions + 1 C test function
  (`test_schedule_computation`, 46 asserts) inside the existing C ABI smoke.
- **Total workspace (before → after):** **736/0 → 745/0** (65 suites both
  before and after).
- **Commit hash:** `dbf8002` (`test(runtime): schedule computation tests`).

## 7. Step 3 — Documentation

- **RUNTIME_API.md updated:** **yes** — new subsection "Re-render schedule
  computation (STATE_MODEL §5 / 9B.3c-1)" (line 370) documents the C
  signature and size-query form, schedule contents (dirty owners, reader
  targeting, no-clean-components, ordering), the §5.1 frame-boundary rule
  (compute does not drain; `ui::run` calls at the tick; `take` at
  render-attempt begin), the tree-navigation helpers, the Rust mirror, the
  owner-level reader-targeting precision note, and the explicit
  9B.3c-2 execution boundary. The 9B.3b section's "still out of scope" note
  was narrowed accordingly (line 364).
- **Commit hash:** `eb92d2b` (`docs(runtime): re-render schedule computation
  API`).

## 8. Spec Corrections Made

None. `STATE_MODEL.md` and `UI_LANGUAGE.md` were not changed. The Step 0
interpretation of §11 rule 4's "no dirty descendant" clause (subtree-pruning
qualification, not a clean-ancestor scheduling trigger) is an implementation
reading documented in §4 above and in RUNTIME_API.md; no normative text was
edited, and no OQ was resolved.

## 9. Commits Created

| Hash | Message | Files changed |
| --- | --- | --- |
| `fa61974` | `feat(runtime): re-render schedule computation per STATE_MODEL §5` | `runtime/nexa-ui/nxr_ui.h`, `runtime/nexa-ui/nxr_ui.c`, `runtime/nexa-ui/src/lib.rs` (implementation hunks) |
| `dbf8002` | `test(runtime): schedule computation tests` | `runtime/nexa-ui/tests/test_nxr_ui.c`, `runtime/nexa-ui/src/lib.rs` (test hunks) |
| `eb92d2b` | `docs(runtime): re-render schedule computation API` | `docs/runtime/RUNTIME_API.md` |
| (this commit) | `docs(reports): 9B.3c-1 re-render schedule computation` | `reports/PHASE_09_9B3C1_REPORT.md` |

## 10. What Was NOT Done

- Re-render execution (calling render functions on scheduled ctxs, replacing
  tree nodes) — 9B.3c-2, explicitly out of scope.
- Update-hook firing during re-render — 9B.3c-2.
- `ui::run` host loop / frame-tick delivery / event dispatch — 9B.4.
- Async state and error states — 9B.5.
- 9B.1g (still BLOCKED on Core), Core debt fixes (5 items), any
  parser/sema/HIR lowering change (frozen), any OQ resolution — untouched.
- Slot-level write tracking (which exact slots were written this frame) —
  not present in 9B.3b's shape; the owner-level over-approximation is
  documented rather than extended (extending the pending set would change a
  committed 9B.3b API).
- Children-enumeration / ctx-path APIs in C — deliberately omitted as not
  needed by the algorithm (see §4).

## 11. Remaining Open Items for 9B.3c-2

- **Schedule-computation function (name + signature + return shape):**
  - C: `size_t nx_ui_schedule_compute(nx_ui_component_id *out, size_t cap)`
    — returns total entry count, fills `out` up to `cap` (NULL/0 = size
    query); pure, non-draining.
  - Rust: `DependencyTable::schedule_compute(&self) -> Vec<ComponentInstanceId>`
    and `UiRuntime::schedule_compute(&self) -> Vec<ComponentInstanceId>`.
- **Tree-navigation helpers (names):** C `nx_ui_context_is_valid`,
  `nx_ui_context_parent`, `nx_ui_context_depth`; Rust `Context::depth`,
  `Context::is_ancestor_of`.
- **How the scheduler output maps to render calls:** iterate the returned
  list in order; for each entry, if an ancestor was already re-rendered this
  frame, skip it (its subtree was rebuilt by the ancestor — §11 rule 6:
  one component-body invocation per frame); otherwise `nx_ui_dirty_take(ctx)`
  at render-attempt begin, invoke the component's render (with
  `nx_ui_render_begin`/`nx_ui_render_commit` markers already emitted by
  codegen), replace the ctx's subtree in the committed tree, then fire the
  update hook per UI_LANGUAGE §8.1 ordering.
- **Whether a tree replacement API exists:** **No.** `nx_ui_element` builds
  nodes but there is no ctx→node index and no "replace the subtree rooted at
  ctx" operation. 9B.3c-2 must add: a node lookup by ctx (the node record
  already stores its `ctx`) and subtree replacement/removal, or adopt an
  explicit host-rebuild contract. This is the main new surface for 9B.3c-2.
- **Render-function registry:** the runtime currently has no way to call a
  component's render body by ctx (host tests drive renders manually).
  9B.3c-2 must either add a per-ctx render-closure registry or define the
  host-driven execution contract (the host supplies the render callable).
- **Confirm whether 9B.3c-2 is UNBLOCKED or BLOCKED:** **UNBLOCKED** — the
  schedule function, its ordering/coverage contract, and the navigation
  helpers are committed and tested; the two items above (tree replacement,
  render registry) are additions of 9B.3c-2 itself, not missing prerequisites
  from this session.

## 12. Next Session Handoff (9B.3c-2)

- **Recommended first task:** execute the schedule — for each ctx returned by
  `nx_ui_schedule_compute` in order, skip entries covered by an ancestor
  already rendered this frame, `nx_ui_dirty_take` at render-attempt begin,
  run the component render (begin/commit markers), replace its node subtree,
  and fire the update hook; add the minimal ctx→node lookup and subtree
  replacement API plus a render-callable registry/host contract first.
- **Reminders:**
  - Re-provision the Rust toolchain (Section 0 of the next prompt) and
    verify the full aggregate baseline is **745 passed / 0 failed across 65
    suites** (this report's final count), not an earlier report's number.
  - Verify runtime state by file content: `nx_ui_schedule_compute` in
    `nxr_ui.h`/`nxr_ui.c`, `schedule_compute` in `src/lib.rs`, the nav
    helpers, and `test_schedule_computation` in `test_nxr_ui.c`.
  - Re-read `docs/ui/STATE_MODEL.md` §5/§11, this report, and
    `docs/runtime/RUNTIME_API.md` §"Re-render schedule computation".
  - Do not modify frozen frontend stages, do not resolve OQs, and keep
    execution pure-of-scope creep: no `ui::run` (9B.4), no async (9B.5).

## 13. Final Honest Assessment

The session delivered exactly its scope: a tested, deterministic,
side-effect-free schedule computation over the committed dirty set, reader
index, and context tree, plus the minimal C tree navigation it required,
with documentation and per-step commits (four commits; both implementation
and test commits were re-tested in isolation at 736/0 and 745/0). The
semantic choices forced by Step 0 — clean parents are not scheduled when
their child is dirty, dirty owners always appear even when covered, reader
candidates are pruned by dirty-ancestor coverage, ordering is depth with an
identity tie-break, and owner-level reader targeting over-approximates — are
documented with their normative basis. Known limitations are explicit: no
execution (9B.3c-2), no frame loop (9B.4), no per-slot write precision, and
a §11 rule-4 reading that is an interpretation rather than edited normative
text. No claim is made about render counts, hook timing, or loop guards
until 9B.3c-2/9B.4 implement them.
