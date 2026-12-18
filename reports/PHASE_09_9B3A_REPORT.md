# Nexa Phase 09 9B.3a Report — Dependency Tracking (Read Collection)

## 1. Executive Summary

The session stopped at the mandatory Section 0.2 baseline gate. The workspace test run completed with **727 passed / 0 failed**, rather than the required **723 passed / 0 failed**. No runtime, codegen, test, or runtime-documentation implementation was started.

`docs/ui/STATE_MODEL.md` §4 was read in full before this report was written. Its read-collection semantics are recorded below, together with an implementation-readiness question; the baseline mismatch independently requires the session to remain BLOCKED.

## 2. Session Status

**BLOCKED**

Exact blocking discrepancy: `cargo test --workspace --lib --tests` produced 727 passing tests across 65 test-result blocks, with zero failures. The session pre-condition requires exactly 723 passing tests and zero failures.

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: PASS
- `cargo test --workspace --lib --tests`: **727 passed / 0 failed** (65 test-result blocks; full output was aggregated, rather than relying only on the final crate's `tail -5` output)
- Baseline verified (723/0): **no**
- `docs/ui/STATE_MODEL.md`: present
- `reports/PHASE_09_9B2_IMPL_B_HOOKFIX_REPORT.md`: present

The toolchain was provisioned using the requested `arena-rust-toolchain[all]==1.97.0` packages.

## 4. Step 0 — STATE_MODEL §4 Analysis

The complete `docs/ui/STATE_MODEL.md`, including §4, was read. The normative §4 statements relevant to a later implementation are:

- Tracking is dynamic and per component instance. State identity is `(arena, instance path, ordinal)`.
- On entering render, an empty temporary `ReadSet(C)` is created. `get`, `get_clone`, and `with` record their whole-slot reads during that render.
- On successful render/commit, the temporary set replaces the previous set; stale reverse edges are removed and current edges are added. A failed/aborted render commits no partial set.
- The logical graph is `Map<ComponentInstanceId, Set<StateId>>` for reads and `Map<StateId, Set<ComponentInstanceId>>` for readers. The reverse map is an index, not a second source of truth.
- Unmount and slot destruction must remove dead graph references.
- Hooks, handlers, and tasks are not render dependency-collection contexts.
- A task suspended at `await` has no active render read set; waiting itself creates no render dependency.
- `set`, `replace`, and `update` dirty-marking behavior belongs to later scheduling work and was not implemented.

Implementation-readiness gap observed while reading §4:

- §4 does not name a concrete render-entry/render-exit or successful-render/commit API, and does not specify a concrete storage location/layout for the two maps. §1 explicitly defers concrete data structures and algorithms.
- Exact question requiring specification before implementation: **What render-entry/render-commit API and concrete runtime storage/key layout should implement §4's temporary-read-set and committed-graph semantics without inventing a design?**

The baseline gate had already failed, so this question was not resolved and no implementation choice was made.

## 5. Step 1 — Runtime Implementation

- Files changed (path, function, line): none
- Render context marker implementation: not reached
- Per-slot reader set implementation: not reached
- Per-component read set implementation: not reached
- Read-record call added to get / with / get_clone / replace / update / set / other: none
- Branch replacement implementation: not reached
- Async waiting implementation: not reached; §4 specifies that await has no active render read set, but no async implementation was started
- Rust mirror: not reached
- Commit hash: no implementation commit

## 6. Step 2 — Codegen Markers (if per §4)

- Was Step 2 reached? no
- Render begin/end emission: none
- Component function boundaries: unchanged
- Nested component handling: unchanged
- Commit hash: none

## 7. Step 3 — Tests

- Basic read tracking (get, with, get_clone): not run; no implementation exists
- Multiple reads (A then B): not run
- Multiple components reading same state: not run
- Branch replacement: not run
- Nested components: not run
- Async waiting: not run
- Regression: all 723 pre-existing pass: **no — the actual baseline is 727/0, not 723/0**
- V-01 unchanged: not assessed because the mandatory baseline gate stopped the session
- Total new tests: 0
- Total workspace (before → after): 727/0 → no post-change test run (no implementation changes)
- Commit hash: no test commit

## 8. Step 4 — Documentation

- `docs/runtime/RUNTIME_API.md` updated: no
- Commit hash: no documentation commit

This report is the only documentation change, because the session was blocked at its pre-condition.

## 9. Spec Corrections Made

None. No specification, parser, sema, or HIR lowering file was modified.

## 10. Commits Created

- Implementation commits: none
- Test commits: none
- Documentation commits: this blocked report is the session's only commit; its hash is available from `git log -1` after the report commit

## 11. What Was NOT Done

- No runtime dependency-tracking data structures or read-record wiring
- No render-context markers or codegen changes
- No branch-replacement implementation
- No Rust mirror or host tests
- No dirty marking or re-render scheduling
- No `ui::run`, handler dispatch, lifecycle invocation, 9B.1g, or Core debt work
- No parser, sema, or HIR lowering changes
- No OQ resolution

## 12. Remaining Open Items for 9B.3b

9B.3b remains **BLOCKED** for this session because the mandatory 723/0 baseline was not met. In addition, the concrete render-entry/render-commit API and map storage/key layout question in §4 remains open.

No dirty-marking design or implementation was attempted. The logical key shape stated by §4 is `StateId = (arena, instance path, ordinal)` and `ComponentInstanceId`, but no concrete runtime representation was selected.

## 13. Next Session Handoff (9B.3b)

- Re-provision the requested Rust 1.97.0 toolchain.
- Verify the baseline by file content and by the full workspace test summary. The current observed aggregate is 727/0; do not silently treat it as the required 723/0.
- Obtain clarification of the exact §4 render-entry/render-commit API and concrete storage/key layout before implementing 9B.3a or 9B.3b.
- Re-read `docs/ui/STATE_MODEL.md` §4 and the 9B.2 hookfix handoff after the pre-condition is resolved.

## 14. Final Honest Assessment

**BLOCKED.** The exact discrepancy is 727 passed / 0 failed versus the required 723 passed / 0 failed. The required STATE_MODEL and hookfix files exist and the offline `nexa` build succeeds, but the test-count pre-condition fails. No implementation was started, and no claim of completed dependency tracking is made.
