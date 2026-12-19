# Nexa Phase 09 9B.4 Report — `ui::run`, Event Dispatch, and Lifecycle Invocation

## 1. Executive Summary

**Session status: BLOCKED — no implementation started.**

The mandatory normative-read gate (Rule 1) failed before any code could be
written: `docs/ui/STATE_MODEL.md` §13.2 `ui::run` is still explicitly marked
**[OPEN]**, and the session scope states verbatim that the `ui::run` host
contract is normative per §13 and that *"if §13 is still marked PARTIAL/OPEN,
STOP → BLOCKED with the exact question"*. Rule 1 repeats the trigger
explicitly: *"If any is marked OPEN/PARTIAL on a needed point (e.g., ui::run
signature or root multiplicity still unresolved — OQ-UI-21 was opened in
9B.0), STOP → BLOCKED with the exact question. Do NOT invent semantics."*

That example matches the current repository state exactly: the `ui::run`
signature, blocking/handle behavior, root multiplicity, and shutdown contract
are all unresolved and tracked by **OQ-UI-21**, which §19 says must be resolved
by "9B.6 with 9G and Phase 10 host contract; no guessed signature". Rule 3
forbids resolving any OQ in this session (OQ-UI-19–23 stay OPEN).

Per the STOP directive, the entire 9B.4 scope (host runner, element event
routing, lifecycle invocation, frame loop, hook unmount path, end-to-end
reactive sample) was **not** implemented. The baseline was provisioned and
verified and is unchanged (755 passed / 0 failed / 67 suites, exact match with
`reports/PHASE_09_9B3C2_REPORT.md`).

The exact blocking question is recorded in §8 below and must be resolved by
9B.6 + 9G / Phase 10 host contract (or by an explicit scope revision that
authorizes a documented provisional runner contract) before 9B.4 can proceed.

## 2. Session Status

**BLOCKED**

Exact blocking condition: `docs/ui/STATE_MODEL.md` §13.2 is titled
`### 13.2 ui::run — [OPEN]` and states: *"its exact type and effects cannot be
fixed before host integration. Unresolved: does it block until root
unmount/shutdown or return a handle; whether there is one root or multiple; who
owns the application task scope; how initial render, host frame/event loop,
root unmount, program exit, and shutdown are represented; whether the return
type is `()` or a runtime handle; and how preview uses the same contract. …
OQ-UI-21 tracks resolution by 9B.6 + 9G/Phase 10 host contract; no invented
callable signature is given."*

Corroborating normative/prior-session statements:

- `docs/ui/STATE_MODEL.md` §5.3 (loop and termination): *"The loop ends on root
  unmount, explicit runtime shutdown, or host/program termination. The exact
  `ui::run` blocking/shutdown contract is OPEN in §13."*
- `docs/ui/STATE_MODEL.md` §19, OQ-UI-21: *"What is the exact `ui::run` type,
  blocking/handle behavior, root multiplicity, and shutdown contract? … 9B.6
  with 9G and Phase 10 host contract; no guessed signature."*
- `docs/ui/UI_LANGUAGE.md` (appendix): *"`ui::run(App)` remains provisional in
  §9.3.9; exact signature, blocking behavior, root multiplicity and shutdown
  are OPEN in `STATE_MODEL.md` §13 / OQ-UI-21. This appendix does not settle
  them."*
- `reports/PHASE_09_9B0_REPORT.md` §13 row: *"PARTIAL / OPEN RUNNER … exact
  `run` signature, roots, block/shutdown remains OQ-UI-21."*

The 9B.4 scope requires the `ui::run` host contract's **signature, init, loop,
and shutdown**, and a frame loop with "termination per §13". Every one of these
is on the OPEN list. Implementing them from §5/§8 alone would require inventing
the blocking/handle behavior, root multiplicity, task-scope ownership, and
shutdown representation — which Rule 1 forbids ("Do NOT invent semantics").

Note: the 9B.3c-2 handoff (§8) sketches possible 9B.4 work ("Drive frame ticks
with `nx_ui_schedule_execute()`…", "Optionally add a `nx_ui_tree_shutdown()`
helper…"), but it is a handoff, not normative semantics; it cannot substitute
for the §13 contract and it explicitly defers `ui::run` shutdown decisions.

## 3. Baseline Verification

- Toolchain provisioned via `arena-rust-toolchain[all]==1.97.0` as instructed.
- rustc: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: **PASS**.
- `cargo test --offline --workspace --lib --tests`:
  **755 passed / 0 failed across 67 suites** — **exact match** with the final
  count in `reports/PHASE_09_9B3C2_REPORT.md` (§5: `passed=755 failed=0
  suites=67`). No baseline mismatch; the block is solely the §13/OQ-UI-21 gate.
- Documents read before this report: `docs/ui/STATE_MODEL.md` §13 (13.1, 13.2),
  §8, §5, §6, §7, §14/§14.1, §19; `reports/PHASE_09_9B3C2_REPORT.md` (full);
  `reports/PHASE_09_9B2_IMPL_A_REPORT.md` / `_B_HOOKFIX_` (handler/hook
  erased-env ABI names confirmed present in `runtime/nexa-ui/`).
- Baseline verified (755/0/67): **yes**.

## 4. Step Breakdown

### Step 0 — Normative Execution Semantics Check (§13 / §8 / §5 / §6 / §7)

- **§13.2 `ui::run`: [OPEN]** — blocking trigger hit (see §2/§8). The provisional
  shape (`fn main() -> () { ui::run(App) }`, root component with no required
  properties) is explicitly *not* a fixed contract: "Invalid to claim from this
  specification: `ui::run` is already implemented, necessarily blocks, or
  necessarily supports exactly one root."
- **§13.1 `ui::spawn`: settled** (existing UI_LANGUAGE §7.4.1 shape); not a
  blocker, and not needed for 9B.4's core deliverable.
- **§8 lifecycle hooks invocation: normative and complete** for mount/update/
  unmount timing and ordering (mount after first commit of component *and*
  whole subtree, children first; update after each later commit, after children
  hooks; unmount parent-before-children, task cancel first, storage drop after
  drain). Not a blocker by itself; but its wiring into the host runner runs
  through the blocked `ui::run` loop.
- **§5.3 loop and termination:** the conceptual loop is specified, but "The
  exact `ui::run` blocking/shutdown contract is OPEN in §13" — the 9B.4 scope's
  "termination per §13" is therefore blocked.
- **§7.1 event dispatch contract: complete** (dispatch index is (committed
  element identity, event kind) → `Handler<E>`, resolved from the last
  committed tree; runtime owns the event payload; `_call_with_drop` for
  drop-needing payloads; stale/detached targets discarded). Routing semantics
  themselves are not marked OPEN.
- **§14.1 handler ABI:** settled by ADR-0020 (9B.2-impl); exact fn names
  (`nx_ui_handler_new` / `_retain` / `_call` / `_call_with_drop` / `_replace` /
  `_drop`) confirmed in `runtime/nexa-ui/nxr_ui.h` and mirrored in
  `runtime/nexa-ui/src/lib.rs`.
- **Conclusion:** the STOP → BLOCKED condition is met. No semantics were
  invented and no implementation choices were made.

### Steps 1–N — Implementation (host runner, event routing, lifecycle, frame loop, sample)

**Not reached.** Per the STOP directive, zero runtime/codegen/test code was
written or modified. See §7 for the full deferred scope.

## 5. Tests Before → After

| Stage | Passed | Failed | Suites |
| --- | ---: | ---: | ---: |
| Baseline (9B.3c-2 final, per its report) | 755 | 0 | 67 |
| This session, end (no code changed) | **755** | **0** | **67** |

Required minimum test coverage for 9B.4 (full reactive loop, handler-driven
state write → dirty → schedule → re-render → update hook, unmount
hooks/handles cleanup, multi-event sequence, empty-dirty no-op, shutdown
termination per §13, baseline + V-01 regression): **none added** — all depend
on the blocked `ui::run` host contract or on wiring that would embed invented
loop/termination semantics. Regression baseline (755/0/67) verified intact.

## 6. Commits

1. *(this commit)* — `docs(reports): 9B.4 BLOCKED — ui::run host contract OPEN in STATE_MODEL §13 / OQ-UI-21`

No implementation commits (session blocked at the normative-read gate; "zero
implementation commits = BLOCKED" per the HARD GATE, which is the correct
outcome here).

## 7. What Was NOT Done (and why)

Entire 9B.4 scope deferred due to the §13.2 / OQ-UI-21 gate:

- **`ui::run` host contract (signature, init, loop, shutdown)** — blocked:
  §13.2 [OPEN]. All of blocking-vs-handle return, root multiplicity,
  application task-scope ownership, frame/event-loop representation, shutdown
  representation, and preview contract are explicitly unresolved. Inventing any
  of these violates Rule 1.
- **Frame loop (dispatch → execute schedule → repeat; termination per §13)**
  — blocked: §5.3 defers the termination/blocking contract to §13.
- **Element event routing (`on_*` handle → `nx_ui_handler_call` /
  `_call_with_drop` with typed payload)** — the *routing semantics* (§7.1) and
  ABI are settled, but the dispatch site is the host runner's event loop
  ("an input source identifies the target element and event, the runtime
  resolves the handler from the last committed tree") whose representation is
  part of the OPEN host contract. Not started, because the STOP directive is
  session-level and the end-to-end deliverable ("a component with state,
  handler, and hooks runs reactively end-to-end") runs through the blocked
  runner.
- **Lifecycle invocation (mount/update/unmount via `nx_ui_hook_invoke`, §8
  timing/ordering)** — timing is normative and the post-commit hook firing
  already exists in `nx_ui_schedule_execute` (9B.3c-2); wiring it into the
  blocked host runner was not started.
- **Hook unmount path (`nx_ui_hook_clear` on detach)** — teardown already runs
  on detach during schedule execution (9B.3c-2); a runner-driven detach path
  was not started.
- **End-to-end reactive sample** — not started (depends on the runner).
- **Explicitly out of scope and untouched, as instructed:** 9B.5 async state /
  error states; 9B.1g; the 5 Core debts (including the 5th, owned-event
  temporary leak on `Handler::call` — not hit because no tests were written);
  parser / sema / HIR lowering (frozen); MIR; all OQ resolution
  (OQ-UI-19–23 remain OPEN, including OQ-UI-21 itself).

## 8. Exact Blocking Question

For OQ-UI-21 (STATE_MODEL §13.2 / §19), to be resolved by 9B.6 with 9G and the
Phase 10 host contract:

> **What is the exact `ui::run` type, blocking/handle behavior, root
> multiplicity, and shutdown contract?**
>
> Specifically (the §13.2 unresolved list):
> 1. Does `ui::run` block until root unmount/shutdown, or return a handle?
> 2. Is there one root component or multiple?
> 3. Who owns the application task scope?
> 4. How are initial render, the host frame/event loop, root unmount, program
>    exit, and shutdown represented?
> 5. Is the return type `()` or a runtime handle?
> 6. How does preview use the same contract?

Until this is answered (or the session scope is explicitly revised to
authorize a *documented provisional* runner contract without resolving
OQ-UI-21), 9B.4 cannot implement `ui::run`, the frame loop termination, or the
end-to-end reactive loop without inventing semantics.

## 9. Handoff to 9B.5

9B.5 (async state / error states) is out of scope for this session and was not
started. Status for its planning: the reactive synchronous loop deliverable of
9B.4 is **not** in place; a future 9B.4 retry (post-OQ-UI-21 resolution or
scope revision) must complete the host runner + event routing + lifecycle
wiring first, since 9B.5's async/error semantics layer on the same dispatch and
lifecycle timing (§8/§9). The verified baseline to carry forward is
**755 passed / 0 failed / 67 suites** at the current HEAD.

## 10. Honest Assessment

- **What is solid:** The pre-condition toolchain provisioning and baseline
  verification are complete and reproducible; the workspace builds and all
  755/0/67 tests pass unchanged. The normative read is done and the blocking
  condition is documented with exact quotes, so the next session can act the
  moment OQ-UI-21 is answered. The 9B.2/9B.3c runtime substrate the session
  would have built on (handler ABI with `_call_with_drop`, hook teardown,
  `nx_ui_schedule_execute` with §8 post-order hooks) is verified present and
  green.
- **What is not done:** Everything in the 9B.4 scope. This is not partial
  progress; it is a correct STOP at a mandatory gate. The temptation to
  "just pick a reasonable `ui::run` shape for the test harness" was explicitly
  foreclosed by Rules 1 and 3 (no invented semantics, no OQ resolution).
- **Risk if the gate had been ignored:** any invented blocking/shutdown/root
  shape would silently become the de-facto contract, contradicting §13.2's
  "no invented callable signature is given" and colliding with the 9G/Phase 10
  host contract later.
- **Effort spent:** toolchain provisioning + baseline verification (~minutes),
  normative read of §5/§6/§7/§8/§13/§19 and the 9B.0/9B.2/9B.3c-2 reports.
  No code churn, no test churn, no doc churn beyond the two minimal
  KNOWN_LIMITATIONS/RUNTIME_API annotations pointing at this report.
