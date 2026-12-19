# Nexa Phase 09 9B.3b Report — Dirty Marking

## 1. Outcome

**COMPLETE.** Implemented the queryable, deduplicated owner-dirty set and wired successful state writes to it. Generated slot initialization remains distinct from user writes and is safe during the first render. The runtime continues to reject user writes during render. The committed reader index is unchanged and is not used to dirty readers directly.

The user resolved the initial owner-versus-reader ambiguity: follow the normative owner-only rule in `STATE_MODEL.md` §§4.2, 5, and 11. A successful state write dirties its slot's owner, not every committed reader. The reader index remains available for later scheduler targeting when owner-subtree reconciliation does not already reach a reader. No specification change was needed.

## 2. Toolchain and Regression

Rust 1.97.0 was provisioned and used:

- `rustc 1.97.0 (2d8144b78 2026-07-07)`
- `cargo 1.97.0 (c980f4866 2026-06-30)`

The pre-change baseline was verified against `reports/PHASE_09_9B3A_RERUN_REPORT.md`: `cargo build --offline -p nexa` passed, and `cargo test --workspace --lib --tests` matched **733 passed / 0 failed across 65 test-result suites**.

Final full regression:

```text
cargo test --offline --workspace --lib --tests
736 passed / 0 failed across 65 test-result suites
```

The three additional passing tests are the new dirty-set, state-write, and render-write runtime coverage. All 65 suites pass.

## 3. Normative Semantics Applied

- Successful `set`, `replace`, and `update` dirty the state slot's owner only.
- Every successful write dirties, including equal-value writes; no equality check or `Eq` bound is used. `update` marks once after normal completion.
- `get`, `get_clone`, and `with` do not dirty.
- Pending owner IDs are deduplicated. Taking one ID removes only that entry; writes after a render attempt begins can insert it again.
- 9B.3b does not directly dirty committed readers and does not change 9B.3a dependency collection or commit behavior.
- State writes during render remain forbidden. Fresh-slot initialization is a separate internal path and is not a user write.

## 4. Implementation

### Step 1 — Dirty-set storage and query API

- C stores owner context handles in a deduplicated insertion-ordered ID set. The header exposes `nx_ui_dirty_count`, `nx_ui_dirty_is_dirty`, `nx_ui_dirty_at` (zero when out of range), and `nx_ui_dirty_take`.
- Rust `DependencyTable` and `UiRuntime` expose `dirty_is_dirty`, `dirty_count`, `dirty_components` (a non-consuming snapshot), and `dirty_take` over a `BTreeSet`.
- `take` does not schedule work, start a render, drain other owners, or clear the set on render commit.

### Step 2 — Write-path wiring and initialization split

- C `nx_ui_state_write`, drop-aware `nx_ui_state_write_drop`, and `nx_ui_state_update` mark `rec->ctx` only after a successful write/update. `replace` continues to use its untracked old-value read followed by the normal write path.
- Rust `State::set`, `replace`, and `update` mark the slot's owning context after successful completion, without equality comparison.
- C and Rust ordinary write paths reject writes while rendering. C coverage verifies plain writes, drop-aware writes, and update all panic with `state written during render`; Rust coverage exercises `set`, `replace`, and `update`.
- Added `nx_ui_state_initialize` for generated first-slot initialization. Codegen calls it only after `nx_ui_state_is_fresh` succeeds. Initialization is render-safe and non-dirty; it does not weaken the prohibition on user writes.
- Component fixtures and manual C harnesses that used to mutate during render now perform those mutations from explicitly invoked mount hooks, followed by a second render where needed. This preserves the render-write prohibition rather than relaxing it.

## 5. Tests and Documentation

- `cargo test --offline -p nexa-ui --lib --tests`: **33 passed / 0 failed** (29 unit, 2 C ABI smoke, 2 handler ABI smoke). Coverage includes owner-versus-reader marking, equal writes, set/replace/update, deduplication, reads-not-dirty, query/enumeration/take, initialization, and render-write rejection.
- `cargo test --offline -p nexa-codegen-c --lib --tests`: **130 passed / 0 failed** across its test binaries, including `get_clone_wiring` 18/18, `native_tests` 36/36, and `state_noncopy_runtime` 11/11. The generated initialization assertion remains covered.
- `docs/runtime/RUNTIME_API.md` now documents the C and Rust dirty APIs, owner-only marking, the initialization exception, render-write rejection, and the 9B.3c scheduling boundary.
- No normative UI document was changed. `STATE_MODEL.md` and `UI_LANGUAGE.md` remain the semantic authorities.
- `git diff --check` passes. Workspace formatting checks remain non-clean because of existing formatting diffs in multiple files; no broad unrelated reformatting was applied.

## 6. Scope Boundary

No scheduling, frame draining, `ui::run`, handler dispatch, runtime hook invocation, pruning, 9B.1g, Core debt fix, parser/sema/HIR lowering change, or OQ resolution was implemented. This work consumes but does not modify 9B.3a read tracking. Lifecycle and teardown behavior remain outside this milestone.

## 7. Completion and Handoff

The implementation, focused tests, runtime API documentation, and this report are committed on the active branch. The verified workspace result is **736 passed / 0 failed across 65 suites**, versus the verified 9B.3a baseline of **733/0 across 65 suites**. Work stops here; 9B.3c is not started.
