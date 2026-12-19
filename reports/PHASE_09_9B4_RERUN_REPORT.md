# Phase 09 9B.4 Re-Run Report — Provisional `ui::run` + Event Dispatch + Lifecycle

Date: 2026-12-19
Status: **COMPLETE** (all three steps landed; no blockers)
Branch: `arena/10e57b0d-nexa`
Basis: re-run authorization — provisional `ui::run` contract explicitly
documented; OQ-UI-21 stays OPEN; §8/§5/§6/§7 normative. The prior 9B.4
session's BLOCKED question is preserved at `reports/PHASE_09_9B4_REPORT.md`.

## 1. Pre-conditions verified

- Toolchain: `arena-rust-toolchain[all]==1.97.0` PyPI wheels provisioned to
  `/tmp` (no rustup; /tmp re-provisioned per turn). rustc/cargo 1.97.0.
- Baseline: `cargo test --workspace --offline` → **755 passed / 0 failed / 67
  test binaries**, matching the blocked 9B.4 session's recorded baseline
  exactly. No STOP required.
- Fresh branch state: this checkout was re-cloned from `6049ece`, so the
  prior blocked-session commit (`77d4426`) is absent; its report file
  (`reports/PHASE_09_9B4_REPORT.md`) and doc annotations survived in the
  working tree and are carried in the step-3 commit below.

## 2. Authorized provisional contract (recorded, not an OQ resolution)

`ui::run` **provisional per 9B.4; OQ-UI-21 stays OPEN — revisit in 9G/Phase
10** (STATE_MODEL §13.2 note added; the [OPEN] marker is kept):

- Blocking; returns `i32` (0 clean, nonzero error; no handle).
- One root per call; multiple roots deferred.
- The runner owns the application task scope (ADR-0011; no `ui::spawn`
  exists before 9B.5, so nothing cancels yet).
- Internals: initial render, frame loop, event dispatch, schedule execution
  (9B.3c-2).
- Shutdown = program exit / host termination via the host event pump
  returning end-of-input; **no signal API** in 9B.4.
- Preview (Phase 10) uses schedule-compute/execute directly, not `ui::run`
  (out of scope).
- §8/§5/§6/§7 semantics are normative and unchanged (mount post-order,
  update after each re-render, unmount parent-first + hook clear, empty-dirty
  no-op ticks, runaway N=50 provisional guard).

## 3. Steps and commits (HARD GATE: code + tests + report per commit)

| Step | Commit | Contents |
|---|---|---|
| 1 | `f196394` | C runtime: `nx_ui_event{target,kind,payload,payload_size,payload_drop}`, `nx_ui_event_make`, `bool nx_ui_event_dispatch(nx_ui_event)`, `nx_ui_event_pump`, `int nx_ui_run(...)`, `void nx_ui_tree_shutdown(void)` in `runtime/nexa-ui/nxr_ui.{h,c}`; tests `runtime/nexa-ui/tests/test_nxr_ui_run.c` (scenarios + runaway probe), `tests/run_embedded.c`, `tests/run_abi_smoke.rs` |
| 2 | `0725065` | Rust mirror (`runtime/nexa-ui/src/lib.rs`): `Event` (+manual `Debug`), `UiRuntime::event_dispatch`, `tree_shutdown`, `run`, `render_component`, `handlers()`; 8 parity unit tests |
| 3 | this | Generated-C end-to-end sample `compiler/nexa-codegen-c/tests/ui_run_e2e.rs`; docs (STATE_MODEL §13.2 provisional note, RUNTIME_API event-dispatch/runner section, KNOWN_LIMITATIONS updates); reports |

### Step 1 — C runtime (ASan + LSan, `detect_leaks=1`)

Harness `test_nxr_ui_run.c` (embedded single-TU runner) — all pass,
`UI_RUN_OK`, exit 0, leak-check clean:

1. initial render + mount; 2. handler → state write → re-render → update;
3. multi-event; 4. unmount clears hooks/handles; 5. empty-dirty no-op +
   error paths; 6. dispatch routing/discards; 7. shutdown path (drain).
Plus `--runaway-update-loop` probe (exit 134): §5.3 guard panics after 50
input-free frames — "ui frame loop exceeded 50 consecutive input-free frames
(runaway update loop); pending component ctx 1".

### Step 2 — Rust mirror (8 new unit tests, no warnings)

Same scenario matrix as C: `run_initial_render_mount_and_shutdown`,
`run_dispatch_state_write_rerender_update`,
`run_multi_event_two_handlers_independent_state`,
`run_unmount_clears_hooks_and_drops_state`,
`run_empty_dirty_noop_no_events_and_failed_initial_render`,
`event_dispatch_routing_and_discards`,
`run_mount_write_schedules_post_mount_update_render`,
`run_runaway_update_loop_trips_guard` (should_panic, 50-frame message).

### Step 3 — Generated-C end-to-end reactive sample

`counter_runs_reactively_end_to_end_under_asan_lsan`: a real `.nx` Counter
(`state count: I32`, `Button(on_click: move |_| count.set(count.get() + 1))`,
conditional `Text` when `count > 0`, mount/update/unmount console markers)
compiled through parse→sema→HIR→verified MIR→C11 (Server/Object) and driven
by `nx_ui_run` with a scripted pump dispatching two clicks. Asserts:
initial tree 2 nodes → 3 after each click, handler node refs == 1 while
mounted, `M:counter` → `U:counter`×2 → `X:counter` order, rc 0, clean exit
under ASan+LSan.

## 4. Test matrix and counts (before → after)

| Scenario (required) | C harness | Rust mirror | Generated-C e2e |
|---|---|---|---|
| initial render + mount (post-order) | pass | pass | pass (`M:counter`) |
| handler call → state write → re-render → update | pass | pass | pass (2 nodes → 3, `U:counter`×2) |
| unmount clears hooks/handles | pass (drops: hook 2 / state 1 / env 1) | pass (drops: hook 2 / state 1) | pass (`X:counter`) |
| multi-event | pass | pass | pass (2 clicks) |
| empty dirty set no-op | pass | pass | pass (2nd tick no-op) |
| shutdown path (+ drain, error paths) | pass (ret 0/1/2) | pass (ret 0/1) | pass (ret 0) |
| runaway update-loop guard (§5.3, N=50) | pass (probe, exit 134) | pass (should_panic) | — |

Aggregate: `cargo test --workspace --offline` — before **755 / 0 / 67** →
after **765 / 0 / 69** (+1 `run_abi_smoke`, +8 mirror lib, +1 `ui_run_e2e`).

Regression: baseline suites all pass unchanged, including V-01
(`compiler/nexa-codegen-c/tests/schedule_execution.rs` — untouched this
session) and the 9B.3c-2 generated-C schedule tests.

## 5. Contract and semantics notes (documented in RUNTIME_API.md)

- Dispatch: routed = prop named by the event is a `NX_UIV_HANDLER` on a live
  node reachable from the committed root; payload **value ownership transfers
  into the invocation** (`_call_with_drop` on drop-needing payloads); the
  dispatcher frees only the payload container. Discarded (detached target /
  unknown kind / absent optional handler / legacy `gen == 0` thunk) = payload
  value destroyed with `payload_drop`, container freed, no call. Value drop
  glue runs exactly once on discard and exactly once on stale rejection
  (before the §14.1 abort), and never twice.
- Ownership: unmount (tree shutdown) clears hooks, drops handler-handle
  refs, drops state slots in reverse declaration order, removes dependency
  edges, unregisters render closures, frees node records — verified drop-exactly-once
  under ASan/LSan and mirror drop counters.
- Rust mirror divergences (documented): events target by `Context` (not
  arena handle); erased adapters borrow `Fn(&[u8])` so `value_drop` runs in
  both routed and discarded paths; `Node` handler props are non-owning
  (node-held retain/release is C-arena behavior); the pump-error status has
  no mirror.

## 6. What was NOT done (explicitly out of scope)

- 9B.5 (`ui::spawn` / task scope members) — not started. The runner owns the
  task scope per ADR-0011 but nothing can spawn yet.
- 9B.1g and any Core ownership debt — **not fixed**. The fifth Core debt
  (owned-event temporary leak in generated closure bodies) is exercised by
  the dispatch design but left frozen; directed tests use consuming adapters
  and copy payloads so the suite stays clean.
- Multiple roots per `ui::run` call; a handle-returning runner; signal/shutdown
  API; preview loop (Phase 10) — all deferred per the provisional contract.
- Parser/sema/HIR changes; MIR was not touched; **no OQ resolved** — OQ-UI-21
  remains OPEN with the §13.2 [OPEN] marker intact plus the provisional note.
- No docs beyond STATE_MODEL §13.2 note, RUNTIME_API.md, KNOWN_LIMITATIONS.md.

## 7. Handoff to 9B.5

- The runner owns the application task scope; 9B.5 adds `ui::spawn` members
  to that scope (cancel-on-return semantics follow ADR-0011).
- Reuse `test_nxr_ui_run.c` / `run_abi_smoke.rs` patterns for spawned-task
  tests; the mirror's `run` is the parity surface for Rust-side work.
- The provisional `ui::run` contract is recorded in STATE_MODEL §13.2 with
  OQ-UI-21 OPEN; 9G/Phase 10 settles the final type.

## 8. Honest assessment

The provisional runner is implemented as authorized and its semantics are
documented rather than guessed: §8/§5/§6/§7 behavior (mount post-order,
update per re-render, unmount parent-first + hook clear, empty-dirty no-op,
runaway N=50) is covered at three levels (C ABI, Rust mirror, real generated
`.nx` end-to-end) and is clean under ASan + LSan with `detect_leaks=1`.
The C ABI's ownership contract is exact and tested drop-exactly-once; the
mirror's two representation divergences and the pump-error non-mirror are
called out rather than papered over. What is knowingly provisional: the
blocking/one-root/shutdown shape (settled only by OQ-UI-21 in 9G/Phase 10),
the N=50 runaway constant, and the fifth Core debt that would leak a
drop-needing event value routed to a generated (non-consuming) closure —
noted, not fixed, per the ownership policy. No OQ was resolved and the
STATE_MODEL §13.2 [OPEN] marker remains.
