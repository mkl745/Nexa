# Phase 09 9B.5 Report — `ui::spawn`, Instance Task Scopes, Async State

Date: 2026-12-19
Branch: `arena/ff995e4a-nexa` (base `a6e84fa`)
Status: **PARTIAL — 9B.5a COMPLETE (C-ABI slice); 9B.5b NOT STARTED (UNMET).**
Not PASSED. The spec's generated-code items are not met; see §3 and §6.

## 1. Pre-conditions and baseline

- Toolchain: `arena-rust-toolchain[all]==1.97.0` wheels, extracted to
  `/tmp/arena-rust-installed/prefix/bin` (no rustup). rustc/cargo 1.97.0.
- **rustdoc is absent by design.** The package's METADATA lists `rustdoc`
  under "What is NOT included". Doctests of the 28 doctest targets therefore
  cannot execute here.
- **Baseline gate (user decision, recorded):** the non-doc aggregate is the
  required baseline. The doctest gap is environment-limited, not a regression,
  and is recorded in KNOWN_LIMITATIONS.md.
- Pre-change baseline (9B.4 handoff): **765 passed / 0 failed / 69 binaries**
  (non-doc). Reproduced at branch base before edits.

## 2. Design (what was built)

C ABI in `runtime/nexa-ui/nxr_ui.{h,c}` (documented in RUNTIME_API.md,
"Instance task scopes and `ui::spawn`"):

- `nx_ui_spawn(ctx, poll, drop, env, env_size)`: copies `env` into runtime
  storage. The instance scope is created lazily on the first spawn.
  Spawns from the instance's own on-unmount hook, or into a cancelled scope,
  are no-ops (the future is dropped unpolled, §7.4.2).
- Executor ABI `poll(env, cancelled)` → `NX_UI_TASK_PENDING` / `READY`.
  `nx_ui_task_poll_turn` runs in the frame loop between event dispatch and
  schedule execution.
- Unmount (§8): cancel the scope **before** the on-unmount hook. If tasks are
  live, the instance's state slots are retired to the draining scope
  (`retired_scope` tag): readable, writable, not dirty. Storage drops in
  reverse declaration order when the scope drains.
- Root exit (`nx_ui_tree_shutdown`): cancel every scope, unmount, then drain
  with `NX_UI_SHUTDOWN_DRAIN_TURNS = 50`. A task still pending after that
  panics, naming the instance (ADR-0005).
- Async state uses an ordinary enum `State<T>` slot (§9). Errors are values
  (§10). No error boundary. No async syntax (OQ-UI-20 stays OPEN).

Fixes made during verification (both in this step):

- `nxui_spawn_future` detached path and completion path no longer call the
  drop glue with a NULL env when `env_size == 0`. A zero-size env owns no
  captures, so there is nothing to drop. Header comment updated to match.

## 3. Steps and commits (HARD GATE: code + tests + report per commit)

| Step | Commit | Contents |
|---|---|---|
| 9B.5a | this commit | C runtime scope/task/drain (`nxr_ui.{h,c}`); C tests (`tests/test_nxr_ui_spawn.c`, `tests/spawn_embedded.c`, `tests/spawn_abi_smoke.rs`); docs (RUNTIME_API.md, KNOWN_LIMITATIONS.md); this report |
| 9B.5b | **not started** | Generated-code `ui::__spawn` emission; async handler (`Handler::new_async`) lifetime test; end-to-end Nexa-source async sample |

## 4. Test matrix (9B.5a)

All C tests run under ASan + LSan (`detect_leaks=1`, `exitcode=23`), built
from `spawn_embedded.c` with `-Wall -Wextra -Werror`.

| Required category (spec) | Covered by | Result |
|---|---|---|
| loading → ready | scenario A (mount spawn, poll, write `Ready`, re-render shows "Ready") | pass |
| loading → error | scenario A2 (`Error` write, re-render) and scenario H (owned `Error` payload: write drops the `Loading` value once, shutdown drops `Error` once) | pass |
| spawn cancellation on unmount | scenario C (child unmount cancels; busy worker keeps the scope draining across frames; drop once at drain) | pass |
| cancellation during drain / re-mount | scenario D (old scope draining while same identity re-mounts; new slots are fresh; old future completes cancelled and writes nothing) | pass |
| root exit cancels pending task | scenario F (pending task cancelled at root exit, completes without write) | pass |
| spawn from unmount is a no-op | scenario E (dropped unpolled; no scope; slots drop immediately) | pass |
| error-state rendering | scenario A2 and H (`Error` text rendered through ordinary node tree) | pass |
| zero-size env / empty regression | scenario G (completion path and detached path; glue never called with NULL); `nx_ui_task_poll_turn()` on an empty table returns 0 | pass |
| bounded drain diagnostic | `--undrained-shutdown` probe; exits nonzero with "did not drain within 50 shutdown turns" | pass |
| async handler lifetime + completion → state write → re-render | **ABI level only** (scenario A, C, D). The generated `Handler::new_async` path does not exist. | **UNMET (9B.5b)** |
| end-to-end Nexa-source sample | **not produced.** No codegen emits `ui::__spawn`; async lowering is E0801. | **UNMET (9B.5b)** |

Mutation check: changing an expected write count in scenario A caused an
abort (exit 134), so the assertions are live.

Counts (non-doc, `cargo test --workspace --offline --no-fail-fast`):

- Before (9B.4 handoff): 765 passed / 0 failed / 69 binaries.
- After: **766 passed / 0 failed / 70 binaries.** The delta is +1 test
  (`ui_spawn_abi_runs_clean_under_asan_and_lsan`) in one new binary
  (`spawn_abi_smoke`). The 765 baseline is unchanged.
- V-01 (`v01_toggle_end_to_end_dumps_tree`, `v01_toggle_rerenders_open_closed_open_under_asan_lsan`) passes.
- Workspace exit is still 101, from the 28 doctest targets that need rustdoc
  (same as baseline; no non-doc failure).
- Sibling suites rerun: nexa-ui (53 unit, `c_abi_smoke` 2, `handler_abi_smoke` 2,
  `run_abi_smoke` 1, `schedule_abi_smoke` 1); nexa-codegen-c `native_tests` 36,
  `state_enum_gate` 23, `ui_run_e2e` 1. All pass.

## 5. Contract and semantics notes

- Drop-glue rule: `drop(env)` runs exactly once per spawned task with the
  owned copy. A zero-size env is never passed to drop as NULL.
- Writes to retired (draining) slots are accepted, read back, and mark
  nothing dirty.
- Spawns after the instance's cancellation are no-ops, including from a
  task in a cancelled scope.
- Tasks are not de-duplicated. The §7.4.5 generation-counter idiom remains
  the app's responsibility.
- Executor is single-threaded. Futures are `!Send` by convention. X-29 /
  E0603 is out of scope and not implemented. No Core Send classifier was
  added, and Core was not modified.

## 6. What was NOT done

- **9B.5b (UNMET, deferred per user decision):**
  1. Codegen/MIR emission for `ui::__spawn` (`ui::spawn` is registered in
     sema, but no codegen path emits `nx_ui_spawn`).
  2. Async lowering beyond E0801 for a supported profile/path (needed for
     `Handler::new_async` and async handler lifetime tests in generated C).
  3. The end-to-end Nexa-source sample: component with async state,
     loading → ready/error rendering, and cancel on unmount.
- **Rust mirror (`runtime/nexa-ui/src/lib.rs`):** no spawn, task-scope, or
  drain API. The Rust `run` mirror is the parity surface for 9B.4 and is
  unchanged here. Spawn parity is therefore C-only.
- **Frozen areas untouched:** parser, sema, HIR lowering, Core. No MIR change.
- **OQ-UI-20 (first-class async state)** and **OQ-UI-21 (`ui::run`)** remain OPEN.
- **Not started:** 9B.6, and no further sub-steps.

## 7. Handoff

- **9B.6 dependency (my reading of STATE_MODEL §12):** §12 assigns "async
  executor, send-boundary E0603, cancellation/stale completion/errors" to 9B.5,
  and "runner/shutdown/fixture and end-to-end consistency" to 9B.6. 9B.6's
  runner and shutdown work can build on 9B.5a's C ABI. Its end-to-end
  consistency item overlaps 9B.5b, since it needs generated async components.
  So **9B.6 is blocked only on the async portion (9B.5b)** for end-to-end
  consistency. The runner/shutdown/fixture part is not blocked. This is an
  inference; confirm before scheduling 9B.6.
- Prerequisites for 9B.5b, in order: (1) codegen emission of `ui::__spawn`
  to `nx_ui_spawn`; (2) async lowering for the supported profile; (3) the
  generated-C async sample and handler-lifetime test, reusing the
  `spawn_abi_smoke.rs` and `ui_run_e2e.rs` patterns.
- OQ-UI-21 remains tied to 9B.6 + 9G/Phase 10. The Rust mirror needs a spawn
  API before any Rust-side parity claim.

## 8. Honest assessment

The C-ABI slice is implemented and tested under ASan + LSan. It covers
spawn-on-mount completion, Ready and Error transitions, cancel on unmount with
drain across frames, re-mount during drain, unmount no-op spawns, root-exit
drain, owned error-value drop, and the bounded-drain diagnostic. The
non-doc baseline grew by exactly one passing test, and V-01 is unchanged.

It is not the full 9B.5. The generated-code parts are unmet: no `ui::__spawn`
emission, no async handler codegen, and no Nexa-source end-to-end sample.
These are recorded as UNMET rather than covered by the C tests. The
completion path is verified only with manual futures, so the claim "async
state works in compiled Nexa" is not made.
