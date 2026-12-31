# Phase 13C-pending-future — impl-2 Report: `Handler::new_async` Frames (ADR-0056)

**Date:** 2026-12-29
**Branch:** `arena/7debe82d-nexa` (PR #49 — open; merge is owner-only; never force-push; base `15229c38d3ce5d92ba54fc4c66881ee801135687`)
**Commission:** 13C-pending-future-impl-2 (owner) — "`Handler::new_async` + Send Option A (extended)"; impl-2 slice of design §8 only.
**Status:** impl-2 COMPLETE (code + tests + report). Closure audit NOT started (separate commission). **STOP after this report.**
**Normative sources:** `docs/architecture/PHASE_13_13C_PENDING_FUTURE_DESIGN.md` (§4 impl-2 semantics, §5 async fn frames, §7.2 impl-2 test list, §8 impl-2 row, §11.1); **ADR-0056 — Accepted, impl-2 scope only** (Decision §3 as amended); **PD-30 applied** (via ADR-0056), **PD-32..PD-35** (`docs/release/PHASE_13_DECISIONS.md`).

## 1. Baselines (re-verified 2026-12-29 before implementation)

| Suite | Baseline (`086da81`, pre-impl-2) | After impl-2 (`ac85459`) |
|---|---|---|
| `cargo test --workspace` | **1365 / 0** (0 ignored; doctests included, 1.100.1) | **1376 / 0** (176 groups; 1365 + 11 new `handler_async_e2e`; flipped pin nets 0) |
| `cargo test --workspace --lib --tests` | 1295 / 0 | covered by the workspace run (1376 incl. doctests) |
| feature suites (PD-27) | reactor **84 / 0**, ws **134 / 0**, tls **89 / 0**, tls+ws+reactor **158 / 0** | **unchanged** — re-verified 2026-12-29 (see §7) |
| `unsafe_inventory.py --check` | **97 sites / 37 crates** | **97 / 37 — zero new unsafe** |

Local toolchain 1.100.1 from PyPI wheels (`/tmp/rust100/rust/bin`, `CARGO_HOME=/tmp/cargo-home100`, `CARGO_TARGET_DIR=/tmp/target-1100-impl4`, `RUSTFLAGS/RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"`). MSRV 1.97.0 remains CI-authoritative (no local wheel installed this session; impl-1 posture unchanged). `cargo fmt`/`clippy` not run locally (not shipped in the 1.100.1 package); CI is the formatter/lint authority.

**Environment events this session (recorded for reproducibility):** `/tmp` was wiped mid-session (toolchain, `CARGO_TARGET_DIR`, and earlier logs lost) — the 1.100.1 toolchain was reinstalled per `SANDBOX_RUST_SETUP.md` §2 and the full verification suite was re-run against the reinstalled toolchain (results above). Separately, the sandbox re-materialized the local branch at the base commit `15229c38d` while the worktree persisted; the branch was restored to the pushed tip `086da81` via `git fetch origin arena/7debe82d-nexa` + `git reset --mixed origin/arena/7debe82d-nexa` (no worktree file was edited or removed; remote was the source of truth; no commit was lost). Independent of both events, all results in §1's right column were produced after them.

## 2. Decision records applied

- **PD-30** — ADR-0056 acceptance, recorded not applied at impl-1; **applied at impl-2** (PD-30 amended scope: rule-H handler frames + the direct `ui::spawn(async-block-argument)` vehicle only).
- **PD-32** — E0801 removed **solely** for the impl-2 vehicle under `provides_ui()`; `nxr-core` keeps E0801 verbatim; `Handler::new` byte-identical; nothing else lifted.
- **PD-33** — Dispatch is spawn-next-turn, never inline; second event ⇒ second task, no superseding, no cancellation of an earlier invocation; unmount cancels the pending handler task (exactly-once frame drop incl. ASan-clean); UI-executor confinement (no `Send` bound anywhere); synchronous handlers unchanged.
- **PD-34** — Vehicle boundary: async blocks lowered only for (1) rule-H handler closure bodies (closure return type `Future(_)`, created under `Handler::new_async`) and (2) a direct async-block argument of `ui::spawn(async move { … })` / `ui::__spawn`. Everything else stays E0801 (incl. async blocks in ordinary `let` bindings, inside named `async fn` bodies, passed to user functions, async closures in non-vehicle positions, standalone async-block values — unnameable, E0101).
- **PD-35** — Verification posture: baselines re-verified; unsafe ceiling **97/37 intact** (Δ0); PD-7 (no dependencies); frozen allowlist **NONE** — no parser/sema/HIR edit was authorized or made; closure audit not started; X-29 stays OPEN/BLOCKED; E0603 unchanged; OQ-UI-20 stays DEFERRED.

## 3. ADR status

- **ADR-0056 — Accepted, impl-2 scope only** (`086da81`). The implementation conforms to Decision §1–§5 and the amended §3 (spawn-adapter ABI): MIR constructs the handler/async-block `async_frame` reusing the named-async-fn frame protocol verbatim; codegen emits a per-closure erased-spawn adapter `void(*)(void *env, void *event_ptr, size_t event_size, uint64_t instance_ctx)` stored as an async sibling entry in the handler slot; the adapter invokes the rule-H closure with the event **by value**, builds the frame, and hands the `Future<()>` descriptor (`poll`, `drop`, `frame`, `size`) to `nx_ui_spawn(instance_ctx, …)`, freeing the original heap frame exactly as `ui::spawn` does. Rejected design (prebuilt `{poll,drop,env,env_size}` descriptor at registration) remains rejected and unbuilt.
- ADR-0055 unchanged; ADR-0057 unchanged; no other ADR or OQ was opened, closed, or edited. `native_tests.rs` L663-class nxr-core E0801 pins untouched and green.

## 4. Implementation (MIR/codegen/runtime only; zero parser/sema/HIR diff)

| Layer | Change |
|---|---|
| `compiler/nexa-mir/src/ir.rs` | `RuntimeOp::UiHandlerNewAsync` added after `UiHandlerNew` (args `[closure]`, dest `Handler<E>`). |
| `compiler/nexa-mir/src/lower.rs` | `DISPATCH_SITE_REGISTRY` gains `("Handler", "new_async", 0)` (ADR-0035/ADR-0050 callee-cleanup registration). `PendingFn::AsyncBlock { id, output_ty, captures, body, substs, outer_fn_symbol, depth }` + drain arm (`FnBuilder::lower_async_block_body`). Two new `FnBuilder` vehicle contexts: `is_future_ret` (function's return local is `Future(_)` — true only for rule-H closure expr fns) and `rule_h` (set from the elevated `rule_h_depth` counter active while lowering a `Handler::new_async` argument, via a `rule_h` bit on `PendingFn::Closure`); plus `spawn_arg_depth` (elevated while lowering `ui::__spawn` argument lists). `HirExprKind::AsyncBlock` is framed (async-block expr fn, `is_async: true`, `nx_async_block_N`) **only** when `(is_future_ret && rule_h) || spawn_arg_depth > 0`; otherwise the `UnsupportedProfile { symbol: "async block" }` → E0801 gate is preserved verbatim. Capture forwarding mirrors closure-env rules (Copy/non-mut or by-move → by value; else `&`/`&mut`); a capture that is not a place keeps the gate. `("Handler","new_async")` builtin → `UiHandlerNewAsync` after `mark_dispatch_site_closure` (mirrors `Handler::new`). New methods `lower_async_block_expr`, `emit_direct_operands_call`, `lower_async_block_body`. |
| `compiler/nexa-codegen-c/src/emit.rs` | Core-profile gate: `UiHandlerNewAsync` → E_UNSUPPORTED_PROFILE/E0801 (mirrors the Timer arm; `provides_ui()`-scoped). New `ui_async_handler_glue`: emits `static void _nx_handler_spawn_async_N(void *env, void *event_ptr, size_t event_size, uint64_t instance_ctx)` — calls the rule-H closure with the event **by value** (`*(event_c_ty *)event_ptr`), passes `_fut.poll/_fut.drop/_fut.frame/_fut.size` to `nx_ui_spawn(instance_ctx, …)`, then `nx_free(_fut.frame)` (the runtime copies the frame at spawn; the caller frees its block — identical ownership rule to the shipped `ui::spawn` lowering, which emits the same `nx_free(_fs…frame)` after `nx_ui_spawn`). New emit arm for `RuntimeOp::UiHandlerNewAsync` registers through `nx_ui_handler_new_erased_async` (env NULL/0 for empty captures; `&env`/`sizeof` otherwise; env drop glue attached when the closure value needs drop). Sync `UiHandlerNew` emission untouched. |
| `runtime/nexa-ui/nxr_ui.h` | New typedef `nx_ui_async_spawn_adapter`; new declarations `nx_ui_handler_new_erased_async` and `nx_ui_handler_spawn` with contract notes (stale-handle posture; async slots are never invocable via the sync path and vice versa); documented on the erased-handler ABI block. |
| `runtime/nexa-ui/nxr_ui.c` | `nx_ui_hslot` gains `async_spawn` (NULL for sync slots — same table, same `gen`/`refs`/`live` discipline, heap-owned env copy). `nx_ui_handler_new_erased_async` mirrors `nx_ui_handler_new_erased` (free-list reuse / fresh `gen = 1`; `call = NULL`). `nxui_handler_call_impl` refuses async slots (event drop honored, then panic). New `nxui_handler_spawn_impl` (stale ⇒ drop event then `nxui_handler_stale("spawn")`; sync slot ⇒ drop event then panic; temporary `refs += 1` across the adapter; reacquire by index) + public `nx_ui_handler_spawn`. New `nxui_handler_dispatch` routes the event: async slots → spawn with `instance_ctx = rec->owner_ctx` (the event target node's render-owning component — the same `__ctx`); sync slots → `nx_ui_handler_call_with_drop`/`nx_ui_handler_call`, exactly the previous behavior. `nx_ui_event_dispatch` resolves `instance_ctx` once from the committed tree and calls the router. |
| `tools/nexa-preview/src/interp.rs` | Exhaustive-match arms → `Err(InterpError::Unsupported("Handler::new_async (async handler)"))` — consistent with `UiSpawn`'s TUI-v1 posture; no new preview semantics. |
| Tests | New `compiler/nexa-codegen-c/tests/handler_async_e2e.rs` (11 tests); `async_e2e.rs` pin `async_handler_stays_e0801_documented_limitation` inverted to `async_handler_e0801_lifted_by_impl2`. No other test file touched. |

No new external dependencies (PD-7). No Rust `unsafe` added; the C runtime surface is the audited `nexa-ui` area (PD-35; **97 / 37 preserved**, re-checked after all edits).

## 5. Semantics as implemented (13C design §4; PD-33)

- Registration copies the closure environment to a heap block owned by the slot (same rule as sync). The slot stores the spawn adapter (`async_spawn`) and keeps `call = NULL`.
- Event dispatch resolves the committed handler prop for the event kind from the last committed tree (unchanged §7.1 behavior), reads the target node's `owner_ctx`, and routes by slot kind. The async path never calls the closure inline and never runs the frame on the dispatch stack.
- The adapter builds a fresh frame from the event and spawns it on the owning instance's task scope; the frame is polled on the next task turn. The frame owns the moved event value; exactly-once frame drop is provided by the ordinary task-scope drop path (cancelled poll ⇒ READY; frame dropped after the final poll or at scope cancellation; ASan+LSan-verified).
- Second event while a task is pending ⇒ second task; no superseding, no cross-task cancellation; per STATE_MODEL §7.4.5/§9 the author uses the generation-counter idiom for staleness.
- Unmount of the owning instance cancels its pending handler tasks before `on unmount` runs; frames are dropped exactly once (`unmount_cancels_pending_handler_frame_once`, ASan+LSan, no leak, no detached render).
- Captured `State<T>` / `Handler<E>` / `ui::Context` handles remain legal; no `Send` bound is introduced anywhere (ADR-0057). `State<T>::get/set` from the handler body follows the ordinary UI-executor rule.
- Re-entrancy of the erased call itself (event dispatched from within the adapter) is constrained exactly as for sync handlers (temporary retain; reacquire-by-index).

## 6. Fail-before / pass-after evidence

**Fail-before** (at baseline `086da81`; pin green as part of 1365/0): `async_handler_stays_e0801_documented_limitation` asserted that `emit_server_result("async_handler", …)` (an `on_click` rule-H async handler) returns `Err` containing `E0801`. Under impl-2 it failed once — with `expect_err` receiving the **generated C** instead of an error. Captured output (pre-flip pin, workspace run log):

```
thread 'async_handler_stays_e0801_documented_limitation' panicked at compiler/nexa-codegen-c/tests/async_e2e.rs:715:55:
async handler is out of scope: "/* Generated by nexa-codegen-c (Backend 0, strict ISO C11). */ …
… nx_ui_handler_new_erased_async(_nx_handler_spawn_async_1, NULL, (const void *)&(_a7), sizeof(nx_cl_1)); …
… static void _nx_handler_spawn_async_1(void *env, void *event_ptr, size_t event_size, uint64_t instance_ctx) { … nx_ui_spawn(instance_ctx, _fut.poll, _fut.drop, _fut.frame, _fut.size); nx_free(_fut.frame); } …"
```

i.e., the vehicle no longer reaches the `UnsupportedProfile` gate; emission proceeds. The pin was inverted to `async_handler_e0801_lifted_by_impl2`, which asserts the async registration call site is emitted (`= nx_ui_handler_new_erased_async(_nx_handler_spawn_async_`). **nxr-core keeps E0801 verbatim**: `core_profile_still_rejects_async_handler_with_e0801` compiles the same source with `RuntimeProfile::Core` and expects E0801 (green). All other E0801 gates verified retained: suite green, `Suspend` gate unchanged, `UnsupportedProfile` intact for non-vehicle async blocks (`async_block_outside_vehicle_rejected_e0801`: an async block inside a named `async fn` body stays E0801 — named async fns' return locals are output-typed, not `Future(_)`, so the vehicle gate does not leak into them), and `async_closure_outside_vehicles_rejected`.

**Pass-after** (11 new tests in `handler_async_e2e.rs`, all additive):

- `e2e_click_async_handler_sets_state` — click → handler suspends 50 ms → `remote.set(Ready)`; `first_ready >= 1` framing (Loading frames before the click, Ready at the end); asserts async registration + `nx_ui_spawn(` are emitted; final frame shows `Ready`; DRIVER_OK.
- `async_handler_dispatch_spawns_on_instance_scope` — generated C contains the per-closure adapter `_nx_handler_spawn_async_`, the `= nx_ui_handler_new_erased_async(_nx_handler_spawn_async_…` registration site, and **no** `(void *)&(`-form generated inline call of the async handler through `nx_ui_handler_call[_with_drop]`.
- `async_handler_capture_state_ok` — positive !Send pin: the handler captures `State<Remote>` and dispatches on the UI executor (ADR-0057 extension); compiles, runs, reaches `Ready`.
- `second_event_while_pending_spawns_second_task` — double-click before the parking `sleep(0)` suspensions respawn: both invocations run (Final view `Two`); single click control advances exactly one step (`One`, never `Two`) — PD-33 second-task rule.
- `unmount_cancels_pending_handler_frame_once` — click `go` (handler parked on `sleep(5000ms)`), then `hide` unmounts the card mid-flight; ASan+LSan clean (`detect_leaks=1`, `exitcode=23` on LSan), no detached `Ready` render; frame dropped exactly once — PD-33 cancellation rule.
- `spawn_async_block_argument_vehicle_compiles_and_runs` — PD-34 vehicle 2: `ui::spawn(async move { … })` under `on mount` frames and completes (`Ready`).
- `async_block_outside_vehicle_rejected_e0801` — named-`async fn` nested async block remains E0801.
- `async_closure_outside_vehicles_rejected` — a Future-returning closure in non-vehicle position is not constructible at the source level today (rejected at HIR lowering, E0901; the bare-`let` form is E0202; `Future` is unnameable so no annotation can name it) — rejected, never lowered. The MIR `rule_h` gate is defense in depth for the same boundary.
- `core_profile_still_rejects_async_handler_with_e0801` — `provides_ui()` scoping of the lift.
- `sync_handler_program_has_no_async_spawn_glue` — sync control: no async entry registration or adapter emitted (byte-identical sync codegen path).
- `async_handler_compact_and_pro_traces_are_equivalent` — `STATE_MODEL §12` twin: Pro twin of the click scenario produces a frame-for-frame identical observable trace (`frames()` equality).

**A note on the `rule_h` hardening (PD-34 boundary):** the first cut used only `is_future_ret` (function return local is `Future(_)`) to identify the rule-H vehicle. That is *type-sufficient* for the handler path but *position-insufficient*: a Future-returning closure constructed anywhere would have been framed, which is wider than PD-34 (vehicle = the `Handler::new_async` argument). Fixed before landing: the Closure-expression lowering now records a `rule_h` bit on `PendingFn::Closure`, set only while the `rule_h_depth` counter is elevated (wrapped around `new_async` argument lowering); the drain sets the same bit on the `FnBuilder`. The async-block gate is `(is_future_ret && rule_h) || spawn_arg_depth > 0`. Both vehicle leak tests above are green. No sema/HIR/parser change was needed or made — the leak was closable entirely inside MIR.

**Async-executor interactions (PD-33 ordering):** handler tasks run on the ordinary instance task scope; `nx_ui_task_poll_turn` and event-dispatch ordering are unchanged. Sync events dispatch inline during dispatch; async handler state writes become visible at the next re-render.

## 7. Per-suite reconciliation

| Suite | Result after impl-2 | Delta |
|---|---|---|
| `nexa-codegen-c` (incl. `handler_async_e2e`, `async_e2e`, `timer_e2e`, twins) | **ok** (11 new; 1 inverted pin) | additive only |
| `nexa-mir` (all), `nexa-hir`, `nexa-sema`, `nexa` (CLI), `nexa-preview` (exhaustive-match arm) | ok | exhaustive match extended in preview; no behavior change |
| `nexa-ui` (incl. timer/spawn C-ABI smokes) | ok | runtime slot struct grew one field; no contract change |
| workspace total | **1376 / 0** | +11 additive tests |
| `unsafe_inventory.py --check` | **97 / 37** | Δ0 |
| feature suites (re-verified 2026-12-29 with the impl-2 code) | reactor **84/0**, ws **134/0**, tls **89/0**, tls+ws+reactor **158/0** | unchanged; `nexa-http` depends on `nexa-runtime-core`/`nexa-async`/`nexa-net`/`nexa-tls`/`nexa-reactor` only — none touched by impl-2 |

Doctest targets were re-run under 1.100.1 with `RUSTDOCFLAGS` set; the full workspace run (`WS-EXIT=0`) is the 1376/0 figure above.

**CI at `ac85459`: NOT yet run** — this report's commit is followed by a push; the `feature-enabled-13b`, MSRV floor (1.97.0), OQ-1 (1.100.1), Sanitizers and Reproducibility jobs run on the PR branch push. No CI claim is made for this head; impl-1's green observations do not carry over.

## 8. Gates and preservation

- Frozen parser/sema/HIR: **untouched** (zero diff outside the listed files; `git diff --name-only` shows MIR/codegen/runtime/preview/tests only). Frozen allowlist remains **NONE** (PD-32/PD-35). No HIR capture-escape discovery was needed — the design §11.1 risk was retired by test (`unmount_cancels_pending_handler_frame_once`, ASan+LSan), not by code in frozen stages; no new ADR was required.
- E0603 unchanged; `E0101` (Future unnameable) unchanged; `Suspend` gate unchanged; `E0801` retained under `nxr-core` and for every non-vehicle construct; `native_tests.rs` L663-class untouched (suite green).
- `Handler::new` (sync) codegen byte-identical (pinned); `ui::spawn` semantics unchanged (its lowering path is reused, not modified — the adapter mirrors its `nx_ui_spawn` + `nx_free` ownership rule); `nxr-core` link surface unchanged apart from impl-1's `<time.h>`; no new always-on code.
- PD-3 (exactly-once ownership) — pinned by the ASan+LSan twin; PD-14, PD-16/24 (TLS/reactor untouched), PD-19 (blocking default), PD-25, PD-2, PD-11 (narrow lift only) — all preserved. PD-7: no dependency added. PD-18 ceiling: **97/37 intact** (verified 2026-12-29, after all edits).
- Tag `v0.1.0-rc.1` (`9d9814b`) **not moved**; PR #49 **not merged** (owner-only); no force-push; no release/marketing/comparative claims; 13H deferred; Phase 13 **not** closed; closure is a separate commission.
- OQs: OQ-UI-20 stays **DEFERRED** (STATE_MODEL §19; KNOWN_LIMITATIONS line unchanged this slice); OQ-UI-21 untouched; X-29 stays **OPEN/BLOCKED** (ADR-0057 unchanged). PD-31: impl-3 (reactor I/O futures) remains **DEFERRED**; impl-4 (Send codification) remains docs-only and unstarted.
- KNOWN_LIMITATIONS / BLOCKED docs: updated only as already recorded at PD-32 ("Handler::new_async support is `provides_ui()`-scoped" semantics); no further doc edits beyond this report's bookkeeping.

## 9. Commits

| Commit | Content |
|---|---|
| `e617697` | PD-32..PD-35 records (docs-only) |
| `086da81` | ADR-0056 → **Accepted — impl-2 scope only**; PD bookkeeping; design-doc sync (docs-only) |
| `ac85459` | impl-2: MIR `UiHandlerNewAsync` + async-block vehicle lowering (`is_future_ret` + `rule_h` + `spawn_arg_depth`), codegen-C spawn-adapter glue, `nxr_ui.c/h` async slot/entry/dispatch routing, preview `Unsupported` arm, `handler_async_e2e.rs` (11 tests) + `async_e2e.rs` pin inversion |
| (this report) | `reports/PHASE_13_13C_PENDING_FUTURE_IMPL_2_REPORT.md` (docs-only) |

**CI at `ac85459`: pending push** (not claimed); local verification as in §1/§7.

## 10. Handoff / not started

- **impl-3 (reactor I/O readiness futures): DEFERRED** (PD-31). **impl-4 (Send codification, X-29 CONFIRMING edit): NOT STARTED** (docs-only, separate commission).
- **13C closure audit: NOT STARTED** — separate commission; it will re-audit fail-before pins (including this report's), both baselines, register updates, and the closure matrix entry.
- **STOP.** No impl-3/impl-4/closure work is authorized by this report. PR #49 remains open and owner-only.
