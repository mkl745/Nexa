# Phase 13C-pending-future Design — Pending future + Send scope + Handler::new_async

**Date:** 2026-12-29 (UTC)
**Status:** **Design document.** As of the 13C-pending-future-impl-1 commission
(2026-12-29): ADR-0055 is **Accepted for impl-1 scope only** (PD-29);
ADR-0057 is **Accepted (docs-only ratification, PD-31)**; ADR-0056 remains
**Proposed** (impl-2; PD-30 recorded now, applied at impl-2). The acceptance
pursues only the exact scopes named in those ADRs — everything else in this
document remains proposed-only until its own acceptance step. Frozen stages
are untouched.
**Branch:** `arena/7debe82d-nexa` @ `82a9086` (HEAD at time of writing).
**Scope authority:** `docs/architecture/PHASE_13_PLAN.md` §5.13C items (1)
and (4) only ("Nexa-level pending future via real async I/O" and "Async UI
handlers — `Handler::new_async`"). This document invents no additional
sub-milestone, feature, or phase boundary. Items (2) TextField (delivered,
OQ-RND-05/ADR-0051) and (3) animated transitions (resolved, OQ-ANI-03/
ADR-0052) are closed and are referenced, not reopened.
**Companion ADRs:** [ADR-0055](../decisions/ADR-0055-pending-future-timer-suspension.md),
[ADR-0056](../decisions/ADR-0056-handler-new-async-enablement.md),
[ADR-0057](../decisions/ADR-0057-send-classification-scope-ui-executor.md).

---

## 1. What §5.13C authorizes (reproduced)

> **Scope (bounded).** (1) **Nexa-level pending future** via real async
> I/O (unblocks `await` on runtime futures; requires 13B's reactor for
> runtime sources; first ship may be timer/I/O-bound futures only). (2)
> **TextField state synchronization per `OQ-RND-05`** (delivered —
> ADR-0051). (3) **Animated transitions per `OQ-ANI-03`** (resolved —
> ADR-0052, additive list_version v2). (4) **Async UI handlers** —
> `Handler::new_async` wired behind the `nxr-async` profile with Core
> `Send` classification per STATE_MODEL §18 (**X-29**, E0603). Fences hold
> until their item closes.
>
> **Dependencies.** 13A (claim and fence state), 13B (runtime async I/O),
> owner confirmation of the DisplayList v2 bump.
> **Exit gates.** Pending-future e2e (spawn timer → `await` → state);
> TextField two-way sync tests incl. semantics snapshot; transition
> golden-frame tests (host CPU frame-pipeline timing); async-handler
> dispatch tests incl. Send-refusal negatives; both baselines; UI docs
> updated (`UI_CAPABILITY_INVENTORY.md`, `STATE_MODEL.md` §18); Android
> emulator leg re-run if touched (A-12G-07 fixed or record unchanged).
> **Non-goals.** No iOS frame-tick claim; no 60fps device claim; no
> `OQ-A11Y-*` closure by implication; X-29 is resolved only when its
> classification tests pass, else recorded still-OPEN.

Everything below is a design for items (1) and (4) exactly. Anything
adjacent — full Core `Send` for threads, arbitrary worker pools, async
blocks beyond what impl-2 enables, `spawn_blocking` as a Nexa builtin,
`Future<T>` as a source-nameable type, first-class async-state grammar —
is **out of scope** (see §11, §14).

---

## 2. As-is map (verified on disk, this session)

| Surface | Today (HEAD `82a9086`) | Role in 13C-pending-future |
|---|---|---|
| Parser `ItemKind::Function` with `is_async` (`compiler/nexa-parser/src/lib.rs:236`); `TokenKind::Async` in expressions parses `Async { is_move, block }` (`:1995`) | Frozen (PD-11) | Parses async fns and async blocks today; **no parser change is needed or authorized** |
| Sema `nxr_async::sleep(duration: Duration) -> ()` with `is_async: true` builtin (`compiler/nexa-sema/src/builtins.rs:1088`) | exists | Timer-pending-future path builds on this **already-declared** builtin — no sema change needed for impl-1 |
| Sema `Handler::new_async` assoc fn: closure `(E) -> Future<()>`, returns `Handler<E>` (`builtins.rs:1980`) | exists | Handler gate is **not** a sema absence; HIR already routes `|E| -> Future<()>` closures to `new_async` (HIR "rule H", `compiler/nexa-hir/src/lower.rs:1504`) |
| `exec`/await lowering: `HirExprKind::AsyncBlock` built with captured set at HIR (`nexa-hir/src/lower.rs:3367`) | exists | Captures are computed at HIR **before** MIR; no HIR change expected |
| MIR `HirExprKind::AsyncBlock` → `RuntimeOp::UnsupportedProfile { feature: "nxr-async", symbol: "async block" }` (`compiler/nexa-mir/src/lower.rs:3126`); cargo-cult twins at `:4589` (`nxr_async::…` paths) and `:4684`; codegen emits E0801 for `TerminatorKind::Suspend`/`UnsupportedProfile` outside `provides_ui()` and `NX_UNREACHABLE()` otherwise (`compiler/nexa-codegen-c/src/emit.rs:189,197,4391`) | rejected | The gate is MIR/codegen, **not** frozen front-end; this is where the fix lives |
| Await machinery: `TerminatorKind::Suspend` (`nexa-mir/src/ir.rs:971`); frame env `nx_afr_K`; `static int F__poll(void *env, bool cancelled)`; per-local drop flags; cancelled poll returns READY dropping children once; `out`/await_J slots | exists, C-verified by `compiler/nexa-codegen-c/tests/async_e2e.rs` under ASan+LSan | The suspend protocol already works end-to-end for **named async fns awaiting async fns**; it needs a **source of PENDING**, not a new protocol |
| UI task executor: `nx_ui_spawn(ctx, poll, drop, env, env_size)` (`runtime/nexa-ui/nxr_ui.h:503`); `NX_UI_TASK_PENDING=0`, `NX_UI_TASK_READY=1` (`nxr_ui.h:533`); task queue walked per input tick (`nxr_ui.c:1657`) | exists | Wake path for suspended timer/I/O futures; impl-1 extends the C runtime deadline check in the tick loop (runtime + codegen, not frozen) |
| "Every Nexa-source `await` completes on first poll" (KNOWN_LIMITATIONS.md §"Async state end-to-end"; 9B.6b report §2) | the gap | impl-1 closes it for timer/I/O futures |
| `runtime/nexa-reactor` (13B, opt-in, level-triggered epoll, default off; PD-19) | exists | I/O futures bridge; **not required for impl-1 (timer)**; fail-closed non-Linux |
| `runtime/nexa-async` (`src/timer.rs` `Clock`; no readiness primitives) | exists | Timer wheel source for impl-1's deadline advancement |
| `Handler::new_async` surface parses; async-block bodies lower with `is_async: false` (MIR `lower.rs:1527`), so `await` inside a handler gets a frame-less fn and codegen errors with E0801/`await outside an async fn` | gated | impl-2/impl-3 give the async closure its frame; see §5 |
| `Future<T>` is not nameable by user source (sema E0101), by design and preserved by this design | kept | No sema change; `Future` stays unnameable |
| `spawn_blocking` is **not** a Nexa builtin (spec/UI_LANGUAGE references it as Core's worker-offload shape) | absent | X-29 minimal scoping has no Nexa-source site to attach to yet; see §6 |

Frozen stages (`compiler/nexa-parser`, `compiler/nexa-sema`,
`compiler/nexa-hir`) are **not to be edited**. As designed, **no frozen
file is required at all**: every fact above shows the front-end path already
produces what the back-end needs. If an impl session discovers otherwise,
that is a **STOP → new narrow ADR** situation, not an authorization to edit
frozen stages under this design.

---

## 3. Pending future design (item (1) — closes the first-poll gap)

### 3.1 What a Nexa-source "pending future" is — and is not

**It is a runtime-produced, unnameable future value consumed by `await`.**
The source shape is unchanged from today's working subset plus one real
builtin path:

```nx
// Component hook — the canonical 13C pattern (Compact surface)
on mount {
    ui::spawn(async move {
        nxr_async::sleep(Duration::from_millis(1500)).await
        status.set(Remote::Ready(42))
    })
}
```

- The builtin symbol stays `nxr_async::sleep(Duration) -> ()` with
  `is_async: true` (as declared in sema today). The honest reading of its
  already-written signature is "async fn that returns `()` after a delay";
  `await` of it suspends until the deadline.
- `Future<T>` is **not** nameable (E0101 retained verbatim; §14 of this
  design; ADR-0022 remains the authority on the async fn surface subset).
- **It is not** a language-level `Future<T>` type the user names.
- **It is not** an `async state` declaration or implicit async initializer
  (OQ-UI-20 deferral, §7).
- **It is not** a general "any future returns PENDING" switch: the only
  pending sources in the first ship are (a) timers (impl-1, no reactor
  dependency), (b) I/O readiness (impl-3-if-commissioned, opt-in reactor).

### 3.2 Suspension protocol (how a poll suspends mid-`await`)

The existing frame protocol (ADR-0022 §2) gains exactly one new leaf case:
**the awaited child is a timer/readiness primitive, not an async fn.**

MIR-side (impl, per ADR-0055):

1. `lower_builtin_fn`: the `nxr_async::` arm — today it falls to
   `RuntimeOp::UnsupportedProfile` (`lower.rs:4589`) — maps
   `nxr_async::sleep` to a new MIR op, proposed as `RuntimeOp::Timer {
   duration }` (no unsupported-profile marker). No other `nxr_async::`
   path changes; the arm remains UnsupportedProfile for the rest.
2. `TerminatorKind::Suspend` handling is **unchanged**: the await slot is
   the timer future. What changes is the *constructor* of that child:
   instead of `nx_fut_N sleep(ms)` being an async-fn frame, it is a
   timer-primitive frame (§3.4).

Codegen-C-side (impl):

3. A timer future lowers to the same `nx_fut_K { poll, drop, frame, out,
   size }` shape with `frame` = `{ uint64_t deadline_ms; uint32_t armed;
   }` and `poll` returning READY once `monotonic_ms() >= deadline_ms`,
   else PENDING. No OpenSSL, no heap cycle beyond what exists.
4. `Poll/Wake`: the UI pump already walks tasks once per input tick; the
   only new behavior is: **before** the task-turn walks the task queue, it
   calls `nx_ui_timers_poll(scope)`, which advances every live timer
   future whose deadline elapsed from ARMED to FIRED (an inline state in
   the frame). Tasks are re-polled in that same turn. This preserves the
   §7.4 task-turn order (event dispatch → task turn → schedule execute)
   documented in STATE_MODEL §13 and UI_LANGUAGE §7.4, with one additive
   step at the head of the task turn, and nothing else reorders.

Observable contract:

- An `await` on `nxr_async::sleep(d)` returns READY at the first pump
  tick whose start time ≥ the armed deadline; **never before**. A
  Deadline(0) sleep returns READY on the current tick (no spurious async).
- Pending is observed, not simulated: poll counters in tests must show
  **≥ 2** polls for a multi-tick wait (e.g. `from_millis(50)` across ≥3
  turns), one PENDING then READY — this is the fail-before pin (§8.2).

### 3.3 Pending vs Ready observation (`await` semantics)

No surface semantics change. `await` remains: poll the child, mirror its
verdict into the parent's frame (`Suspend` + switch on `state`); READY →
continue on the same turn; PENDING → return PENDING. Error-channel policy
is unchanged (there is none; `Future<()>` has no `E` — STATE_MODEL §13.1).

### 3.4 Timer primitive runtime design (C)

`nx_ui_timer_future_arm(scope, deadline_ms) -> handle`, stored in the
instance task scope the same way tasks are; one entry per live timer.
On final release/drain the entry is freed exactly once (same discipline
as task entries — verified by the same ASan+LSan harness as 9B.6b). Wall
clock source: `CLOCK_MONOTONIC` (matches `Clock` in nexa-async; no date
math, no timezone, no leap semantics). Cancellation paths:

1. Task cancelled while suspended in `sleep`: parent poll returns READY
   (existing rule) **and the timer frame is dropped exactly once** by the
   child-drop path; `nx_ui_timers_poll` never observes FIRED for freed
   entries (per-entry ARMED flag cleared under the scope lock).
2. Instance unmounted: scope cancellation requested before `on unmount`
   (existing); timer futures are children of that scope; they drop with
   it; **no timer outlives its slots.** This is the load-bearing rule.
3. `ui::spawn` after scope death → no-op (existing gate `nxr_ui.c`);
   arm-calls on a dead scope → no-op with no allocation leak (verified by
   harness, §8).

### 3.5 Reactor integration (owner decision #6 — opt-in; PD-19 preserved)

- **impl-1 (timer) requires no reactor.** Deadlines are advanced by the
  pump; works under the default blocking transport, under the reactor
  transport, in tests (scripted pump), and on hosts with no sockets at
  all.
- **impl-3 (I/O readiness futures) — only if separately commissioned.**
  Shape: `nxr_net::TcpStream::readable/writable/recv_bytes` futures
  (design space, not a commitment). Bridge: the awaited future holds a
  reactor interest token (fd + interest) created at suspension time;
  level-triggered reactor events (13B semantics, 50 ms batching cap,
  `TransportKind::Reactor` opt-in) post into a ready-list; the UI task
  turn drains the ready-list and wakes the waiting parent. **TLS never
  traverses the reactor** (13B decision unchanged); I/O futures are for
  raw fd readiness only; TLS I/O remains blocking-on-worker (PD-16/24).
- **Blocking default preserved (PD-19).** With the reactor off, I/O
  readiness futures are unavailable by construction (the future constructor
  fails closed — no silent poll-loop). Thread-per-connection stays the
  default transport; reactor stays opt-in; kqueue stays design-only
  unverified (PD-17); no TLS-on-reactor; no data-plane reactor.
- **kqueue:** untouched. PD-17 blocked-resource. Linux closure only.

### 3.6 Cancellation

Cooperative at `.await` points, per CONCURRENCY_MODEL §2, STATE_MODEL §9,
UI_LANGUAGE §7.4.2. Specifics: unmount cancels the instance scope; the
next pump turn polls children with `cancelled = true`; an armed timer is
**not** fired and does not advance state; exactly-once child drop; writes
after detach are accepted at C level and have no visible effect. There is
no early destruction, no timeout-vs-panic, no new error channel. `on
unmount` still does not join tasks; drain remains cross-frame.

### 3.7 What stays unnameable / rejected

`Future<T>` (E0101); `async` blocks outside the enabled set — see ADR-0056;
`Handler::new_async` in `nxr-core` profile (E0801 kept);
`nxr_async::channel`/anything else in the `nxr_async::` namespace (E0801
kept for all but `sleep`); `spawn_blocking` (still not a Nexa builtin);
`State<Future<T>>` (unnameable); `async state` (§7).

---

## 4. Async handler semantics — `Handler::new_async` (item (4))

### 4.1 What was gated, precisely

Per 9B.5b/9B.6b reports and ADR-0022 Consequences:

- Sema: **not** the blocker — `Handler::new_async` is a declared assoc fn
  taking `(E) -> Future<()>` returning `Handler<E>` (`builtins.rs:1980`),
  and HIR lowers `|E| -> Future<()>` closures to it (`lower.rs:1504`,
  "rule H").
- HIR: **not** expected to be the blocker — async blocks already lower
  with captures computed (`lower.rs:3367`).
- MIR/codegen: **the blocker** — `HirExprKind::AsyncBlock` becomes
  `RuntimeOp::UnsupportedProfile { feature: "nxr-async", symbol:
  "async block" }` (`lower.rs:3126`); every async fn awaiting it dies at
  codegen with E0801 (`emit.rs:197`) or `await outside an async fn`
  (`emit.rs:3122`); async *closures* lower with `is_async: false`
  (the closure-fn creation site, `lower.rs:1527`), so an await inside a
  handler closure targets a frame-less function and fails the same path.
- So the gate is code-frame, not type-system: nothing stops HIR from
  producing the async-block value; MIR refuses to frame it.

### 4.2 The fix (what impl-2 does)

One unified change in MIR, mirroring ADR-0022 §2 exactly:

1. `MirFn` gains its `async_frame` from **two** sources: `is_async` fn
   items (existing), and closure/async-block **expr functions** whose
   captures and body contain awaits (new). Closure frame env = the same
   shape (`state`, `_lN`, `_vN`, await slots); capture set = the HIR
   `AsyncBlock.captures` (already computed).
2. `TerminatorKind::Suspend` inside such a frame polls the child exactly
   as named async fns do. Codegen `emit_async_fn` already handles the
   shape; the dispatch site must route handler invocation to
   "spawn frame on instance task scope" instead of "call synchronously".
3. `Handler<E>` C ABI gains a sibling entry for async handlers:
   `{ poll, drop, env, env_size }` triple stored where the sync
   `{ call }` entry is stored today (`nx_ui_hook_set_erased` pattern,
   extended). Dispatch rule (H): if the erased entry is async, the event
   dispatcher **spawns** the frame on the instance task scope (next task
   turn) instead of calling it inline. Handler semantics on the UI thread
   stay run-to-completion per task; re-entrant second events while a
   handler task is pending spawn a second task (STATE_MODEL §9 — no
   serialization; author's generation-counter idiom applies).
4. `nxr-core` profile: E0801 retained verbatim (native_tests.rs L663 and
   the `provides_ui()` gates in `emit.rs:155/189` unchanged).
5. Gate removals proposed (ADR-0056, owner ratification): **E0801
   removed for `Handler::new_async` frames under `nxr-async`/`nxr-ui`
   profiles only.** E0801 remains for: async blocks reached from non-
   handler contexts outside impl-2's target set (out of scope — they are
   valid *instead*, not dropped), async **blocks** as standalone values
   (kept — no source can name their type; they only reach lowering through
   the handler path), everything else in `nxr_async::`, all non-async
   unsupported constructs, `nxr-core` anywhere.

### 4.3 Send interaction

Async handlers run on the **UI executor**; `State<T>`, `Handler<E>`,
`ui::Context` captures remain permitted — exactly as for sync handlers
(STATE_MODEL §7.4.3/§18; ADR-0020; ADR-0057). No `Send` bound is added at
the handler boundary. If a handler offloads work via a Core worker path,
**that handoff** is the X-29 boundary (§6); the UI task itself never
crosses threads. Soundness: the handler never escapes the UI thread; no
worker ever polls or drops its frame; cancellation drops it on the UI
executor under the scope lock.

### 4.4 Failure modes and negatives

- Send-refusal negatives in tests (already the exit gate): a handler that
  *offloads* a `State<T>` capture to a worker (via a future commissioned
  worker builtin) must fail E0603 at the handoff; none exists yet — tests
  pin this via the documented §18 example once a handoff builtin lands;
  until then, negatives pin **capture acceptance** (handler with `State`
  capture dispatches fine on UI executor — that is the *positive* pin) and
  **offload absence** (no worker-handoff builtin resolves; E0101/E0602
  as today).
- Gate regressions: `nxr-core` build of an async handler still E0801
  (fail-before pin).

---

## 5. Send classification design (owner decision #4) — pick: **(A) single-threaded UI task scope, extended**

### 5.1 Options considered

| Option | Shape | Frozen cost | Verdict |
|---|---|---|---|
| **A — single-threaded task scope** (chosen) | UI-executor futures are `!Send`-capable by construction; no `Send` requirement at handler/spawn/await boundaries; worker boundary keeps existing E0603 offload rules with no new machinery | **Zero** (no type-system change) | **Chosen.** Matches every shipped Nexa async surface; STATE_MODEL §18's "boundary is the worker-task boundary"; sound by confinement |
| B — Core `Send` trait (structural, all types) | sema trait + bound propagation through HIR/MIR/monomorphization; unknown capture lattice; likely needs interior-mutability rules, raw pointers, owner approval per crate | **Byte-freeze-lift** of sema + HIR types; weeks; blocked-PD-11 class | Rejected for 13C; remains post-13C Phase-13 work if owner wants |
| C — narrow "`Send` at closure-to-spawn handoff" predicate | structural closed-world check at the single call site class (`spawn_blocking`-like), reusing E0603; reject-by-default; no trait | Zero today (no handoff builtin exists); small when commissioned | **Designed here (ADR-0057), not scheduled** — nothing to attach to; lands with or ahead of any future worker-handoff builtin commission |

### 5.2 Design (A), stated formally

For every closure/future in this design:

1. Instance task scopes are confined to the UI executor thread. `State`,
   `Handler`, `Context`, `LocalShared` captures are legal in async
   handlers and `ui::spawn` exactly as in sync handlers.
2. No `Send` bound is checked, added or implied anywhere in 13C-pending-
   future (sema, HIR, MIR, codegen). E0603 keeps its **existing**
   meaning and enforcement path verbatim (STATE_MODEL §18: Core worker
   captures). No new diagnostic; no new diagnostic code; no
   reclassification.
3. Future offloads (Core workers) remain the author's problem under the
   existing documented pattern (send input in, compute in worker, write
   state in UI task) — unchanged.
4. **X-29 remains BLOCKED/OPEN in full.** 13C-pending-future resolves
   *nothing* of it; the X-29 row in STATE_MODEL §19 stays as-is modulo
   the impl-time CONFIRMING edit (§8 of ADR-0057). Worker-boundary
   completeness (E0603 over *all* capture types on *all* worker paths)
   is explicitly **post-13C** work, requiring its own design/ADRs.

### 5.3 PD-3 disposition (soundness)

Claimed property: *no `!Send` value crosses a thread boundary by any
capability this design enables.* Proof sketch, closed-world:

- the only poll sites are (i) `nx_ui_spawn` scope entries and (ii)
  handler-frame spawns (§4.2); both run on the UI executor;
- the only wake path is the UI tick pump (timer) or reactor-ready-list
  drained by the UI tick (I/O); no worker thread ever polls or drops a
  frame;
- Core worker paths are untouched by this design and remain governed by
  the pre-existing (conservative, E0603) rule;
- **residual risk, recorded:** none added; if a future commission adds a
  worker-handoff builtin without ADR-0057 having landed first, that is a
  freeze/soundness violation caught by review of the new builtin's own
  ADR — recorded as a dependency in §11 and ADR-0057's revisit criteria.

### 5.4 What remains post-13C (explicit)

Full Core `Send` classification; spawn_blocking/any worker-handoff Nexa
builtin + its capture predicate; channel send rules; `!Send` across
`Compact/Pro` divergence; removal of the documented §18 workaround; any
"complete async-handler support" claim. None of these is claimed or
improved here.

---

## 6. OQ-UI-20 — **DEFERRED** (documented limitation; not resolved)

Owner decision #3 default chosen by this design **after analysis**, subject
to owner ratification (recorded as such — not pre-judged):

> **Exact wording (proposed):** First-class async state beyond
> enum-backed `State<T>` plus scoped tasks is **not in v0.1**. `OQ-UI-20`
> remains **OPEN**. The pending-future/async-handler work delivers real
> suspending `await` on runtime futures; it does **not** add an `async
> state` declaration, an implicit async initializer, or a `Future<T>`
> state payload contract, and it does not make `Future<T>` nameable in
> any surface. Enum-backed `State<T>` with a `Loading` / `Ready(T)` /
> `Failed(E)` application enum and `ui::spawn` remains the specified and
> only supported async-state pattern (STATE_MODEL §9). OQ-UI-20 is
> re-opened for resolution only by a future commission with (a) MVP
> sample evidence that the enum pattern fails a real requirement,
> (b) a concrete Compact/Pro semantics + grammar proposal (STATE_MODEL
> §9, UI_LANGUAGE §2/§3 — frozen documents — via their own freeze-lift
> ADRs), and (c) cancellation/error/`ui::run` semantics specified.
> **No implementation in this milestone may add async-state syntax,
> initializer, or payload contract.**

Rationale: (1) the plan's pending-future item is about suspending
`await`, not state grammar; (2) STATE_MODEL §9 authoritatively states a
`Future<T>` is not a state payload contract and an async initializer is
not defined, and that OQ-UI-20 is "not required for ordinary
enum-backed state"; (3) no present evidence demands the special form —
the MVP sample and every test to date run on enum slots; (4) resolving
OQ-UI-20 here would pre-judge the language surface, which is exactly the
kind of decision the owner's commission pattern guards (13A/13B: design →
ratify). **KNOWN_LIMITATIONS.md gains one additive line in impl-1** to
record the deferral; STATE_MODEL §19 keeps the row OPEN with a dated
annotation only in that same impl session; UI_CAPABILITY_INVENTORY gains
its UI-08 row at closure.

---

## 7. Fail-before / pass-after test strategy

### 7.1 Principles

No test weakened or deleted. New tests **fail at 13B baseline and pass
after their slice** (fail-before evidence captured in the slice report).
Existing behavior tests are the control group and must stay green.

### 7.2 Per slice (summary; exact test names pinned in impl reports)

**impl-1 — timer pending future**
- fail-before: `await nxr_async::sleep` compiles to E0801
  (`native_tests.rs` L663-class pin); and after acceptance,
  `long_await_spans_task_turns` shows ≥2 polls and READY no earlier than
  deadline (deterministic scripted pump); `sleep(0)` returns READY on the
  current turn.
- pass-after: `pending_timer_suspend_resume` (ASan+LSan on C),
  `cancel_before_deadline_drops_timer_once` (exactly-once drop counter),
  `unmount_with_pending_timer_no_slot_write` (detached write accepted,
  invisible), `spawn_after_scope_death_no_leak` proves no allocation
  survives.
- e2e (exit gate): `pending_timer_await_then_state_write` — spawn timer
  → `await` → `status.set(Ready)` — Compact and Pro twins, frame-trace
  equivalence (STATE_MODEL §12).

**impl-2 — async handler frames** (`Handler::new_async`)
- fail-before: `async_handler_is_rejected_e0801` (nxr-core builds);
  `new_async_frame_missing` (codegen error today).
- pass-after: `async_handler_dispatch_spawns_on_instance_scope` (frame
  spawn observable), `async_handler_capture_state_ok` (!Send capture
  accepted on UI executor — the positive pin), `second_event_while_pending_spawns_second_task`,
  `unmount_cancels_pending_handler_frame_once`, `e2e_click_async_handler_sets_state`,
  Compact/Pro twins; `nxr-core` regression still E0801.

**impl-3 (only if commissioned) — I/O readiness futures (reactor)**
- pass-after: socket-pair readiness with `reactor` feature; level-trigger
  parity with the blocking path for the same scripted I/O; fail-closed
  when `TransportKind::Blocking` (future constructor errors); blocking
  default suites unchanged (1360/0 stays the control).
- TLS explicitly **not** threaded through the reactor (PD-16/24); ASan
  clean; kqueue untouched.

**impl-4 — Send scope codification + docs** (X-29 CONFIRMING edits)
- pass-after: STATE_MODEL §18 dated CONFIRMING edit (scope decision, not
  resolution); KNOWN_LIMITATIONS: async-handler support line updated
  (UI-side only); X-29 row annotated still-OPEN; negative test: a handler
  closure moved across a hypothetical worker boundary is impossible at
  the Nexa source level today (no handoff builtin → E0101/E0602 pin) —
  honest note, not a Send proof.

**Closure — 13C-pending-future-closure** (separate session): full audit,
unnaffected fences re-verified, both baselines re-run, registers updated,
`UNSAFE_INVENTORY.md` unchanged (no new unsafe expected anywhere in this
design), report + plan §5.13C status pointer.

### 7.3 Baselines & CI

Both baselines green at impl heads: 1.100.1 doctest-capable
(RUSTDOCFLAGS/RUSTFLAGS per the 12B recipe), and 1.97.0 via the CI MSRV
job (local wheel unavailable — owner-accepted posture, unchanged). CI
goes through the existing `feature-enabled-13b` job only if a slice
touches the reactor (impl-3); timer work (impl-1) and handler frames
(impl-2) ride the default suites + doctest gate. 13B jobs are not
widened; no new job required (PD-27 pattern would apply only if a new
feature flag is introduced — impl-3 would add `--features reactor` cases
to the existing job, additive only).

---

## 8. Execution order (13C-pending-future-impl-1..4)

| Slice | Content | Frozen files | ADR | Gate deltas | Depends on |
|---|---|---|---|---|---|
| **impl-1** | `nxr_async::sleep` → `RuntimeOp::Timer`; C timer-future frame; pump deadline advance; e2e timer→await→state; KNOWN_LIMITATIONS additive deferral line; OQ-UI-20 deferral annotation | **none** | ADR-0055 | E0801 removed **for `nxr_async::sleep`** under nxr-async/nxr-ui; everything else kept | 13A closed (a16dc36), 13B closed (82a9086) |
| **impl-2** | `HirExprKind::AsyncBlock` + closure-frames in MIR (`async_frame` from capture set); `Handler<E>` async dispatch → spawn on instance scope; `nxr-ui`/`nxr-async` gate removal; ASan suspend-cancel twin; Pro/Compact twins | **none expected** (any discovery ⇒ STOP → new ADR) | ADR-0056 (+ADR-0057 for §4.3 story) | E0801 removed for async-handler frames; `nxr-core` kept; Suspend-outside-frame error kept | impl-1 |
| **impl-3 (optional, separate commission)** | Reactor-bridged I/O readiness futures; `--features reactor` CI additions (additive) | **none** (runtime + new builtins would need their own ADR — none proposed here) | ADR-0055-scope amendment if builtins added | E0801 removed for the chosen `nxr_net::*` symbols only | impl-1 **and owner commission**; optional |
| **impl-4** | Send scope codification; docs updates (STATE_MODEL §18 confirming edit; KNOWN_LIMITATIONS; UI_CAPABILITY_INVENTORY); X-29 stays OPEN; report | **none** | ADR-0057 | none (docs only) | impl-2 |
| **closure** | closure audit session (13C-pending-future-closure) | — | — | — | impl-2 (+ impl-3 if run) |

Per-slice handoff: each session re-verifies baselines first; each lands
behind its ADR's acceptance; each records exact E0801 fail-before pins in
its report; none widens CI, touches frozen crates, moves tags, or merges
PR #49. Order is 1→2→(3?)→4→closure; 3 is independent in priority but
sequenced after 2 for review bandwidth; owner may descoped impl-3 (first
ship = timer-only, plan-normative).

Estimated unsafe: **zero new sites** in every slice (pure Rust + C runtime
surface already in scope; no `unsafe` Rust). `UNSAFE_INVENTORY` stays
97/37. No new crates.io deps. No new in-tree crypto (none involved).
PD-25 untouched. PD-17 untouched. PD-19 untouched (blocking default
verified per slice). PD-2/PD-14 (E0910/B-1): this design touches no
parser/sema/HIR file, so the F-12D-04 escalation posture is trivially
preserved; PD-14 does not interact; **no PD-14 review point fires.**

---

## 9. Dependencies

- **13A closed** (`a16dc36`) — claim/fence state; no lock-in; required
  only narrative-wise for Phase 13 priority order.
- **13B closed** (`82a9086`; reactor opt-in, PD-19, PD-17) — required
  **without edits** for impl-1 (none needed) and impl-3 (opt-in only).
- **13C-textfield** (item (2); ADR-0051) and **13C-animations** (item
  (3); ADR-0052): closed; boundary with this milestone is **nil** (no
  shared files, no shared diagnostics; animations' DisplayList v2 untouched).
- **13H benchmark: deferred** — this design fires no benchmark, no
  ratio, no comparison; perf language absent by construction.
- **13G (LLVM)**: unrelated; not touched.
- **PR #49 / v0.1.0-rc.1 (9d9814b) / A-12G-07**: untouched; PD-9 in force.
- **`recovery/13c-animations-096042d-drifted`**: untouched (absent from
  clone; recorded in 13B closure).

## 10. Exit-gate reconciliation (plan §5.13C, items (1) and (4))

| Plan gate | Design answer | Where |
|---|---|---|
| Pending-future e2e (spawn timer → await → state) | Designed; impl-1 delivers with Compact/Pro twins | §3, §7.2 |
| …via real async I/O (requires 13B reactor for **runtime sources**) | runtime sources = timer (pump-deadline; no reactor dependency) for impl-1, reactor for I/O impl-3 if commissioned; the §5.13C text permits timer-only first ship | §3.5, §8 |
| async-handler dispatch tests incl. Send-refusal negatives | Designed; UI-executor positives + nxr-core E0801 negatives; explicit Send-refusal at a worker boundary is **impossible in-source today** (no handoff builtin) — recorded honestly; the closure session pins the honest wording | §4.4, §6 |
| UI docs updated (UI_CAPABILITY_INVENTORY, STATE_MODEL §18) | impl-2/impl-4 obligations named | §7.2, §8 |
| Both baselines; CI green with run ids | §7.3 | — |

TextField and transitions gates are already met by their own sessions and
are out of this document's scope.

## 11. Risks and honest unknowns

1. **Capture-set completeness for closure frames** (impl-2): the HIR
   `AsyncBlock.captures` is proven for blocks; async closures built by
   `|e| async move {…}` pass through `lower_closure_expr` with
   `is_async: false` — the frame constructor must instead be built from
   the closure's capture set + the inner async block's captures; if any
   capture escapes the env (e.g. by-value moves of `!Copy` locals across
   the closure/block boundary), impl-2 stops and files the gap. This is
   the single highest technical risk; the ASan suspend-cancel test is the
   tripwire.
2. **Timer granularity**: pump-turn deadlines quantize to frame ticks;
   `from_millis(1500)` fires on the first tick ≥ deadline, never before.
   Tests must not assume sub-tick resolution; documented semantics
   accepted by owner ratification.
3. **E0801 exact wording/sites may drift** — gate removals are keyed to
   `E_UNSUPPORTED_PROFILE` for the exact symbols; audits re-run grep at
   impl heads; no global re-allow.
4. **Suspend inside ordinary non-handler closures** (user writes
   `|_| async move {…await…}` and passes it somewhere else): stays
   E0801/Suspend-outside-frame (rejected) in impl-2 — the frame rule is
   scoped to **handler-shaped** callees (Handler::new_async /
   ui::spawn(async-block-argument)); revisit only with evidence.
5. **iOS unchanged; no iOS claim.** Android emulator leg unaffected
   (no JNI/EditText path moved); A-12G-07 stays recorded-unchanged.
6. **Recovery branch absent from clone** — noted again; any verification
   touching it is impossible here by construction; no impact on this
   design.
7. **Baseline counts** may drift by addition-only; any *unexplained*
   delta at impl heads → STOP.
8. **`nxr-ui` profile naming**: the profile that `provides_ui()` is the
   impl target; the exact profile flag plumbed by `nexa-build` at each
   impl head is verified there (evidence in the impl reports).

## 12. What this design does not claim

1. No code exists yet. No ADR is accepted by this document. No gate is
   removed by this document. No baseline is "passing for 13C".
2. No Core `Send` classification is added; X-29 is not resolved,
   narrowed, or reworded. No worker-offload claim is made.
3. OQ-UI-20 is **deferred, not resolved**; OQ-UI-21 remains open; no
   other OPEN OQ is touched (`OQ-RND-05`/`OQ-ANI-03` closed by their own
   sessions, unrelated).
4. No 13C item (1) or (4) is claimed complete; §8 is a plan, not a
   delivery record.
5. No benchmark, no performance, no comparison to anything; 13H stays
   deferred.
6. No claim about `v0.1.0-rc.1`, PR #49, or the release posture; the RC
   statement is unchanged.
7. No claim that async blocks are generally supported — they are
   enabled only as the handler/`ui::spawn` lowering vehicle via impl-2,
   nothing more.
8. The 13B closure report's PASSED stands on its own evidence; this
   design consumes it as input and changes nothing in it.

## 13. Open questions for the owner (before impl-1)

1. **Ratify ADR-0055 / ADR-0056 / ADR-0057 as Proposed-then-accepted at
   impl**, or amend/reject (each impl session is individually blocked on
   this).
2. **Ratify two PD-11 narrow lifts** (owner decisions, recorded as
   PD-29/PD-30 — or your preferred numbering): ADR-0055 (E0801 for
   `nxr_async::sleep` under nxr-async/nxr-ui), ADR-0056 (E0801 for
   async-handler frames). **No blanket lift**; PD-11 default otherwise
   preserved; E0801 stays for everything not named.
3. **Ratify PD-31 / ADR-0057 scope decision** (single-threaded UI task
   scope; X-29 post-13C; E0603 unchanged) — or direct Option C to be
   implemented now (it *can* be designed-implemented in impl-4 only if
   commissioned with a handoff builtin — otherwise it has no attachment
   site).
4. **OQ-UI-20 deferral** — ratify the §6 wording, or commission a
   resolving commission instead (requires the §6 prerequisites; do not
   fold resolution into impl sessions without one).
5. **impl-3 (I/O readiness futures, reactor-bridged)** — commission,
   descope to timer-only first ship, or exclude from 13C-pending-future
   entirely. Design supports any of the three.
6. **Timer semantics** — ratify pump-turn deadline advancement and the
   ≥ next-turn firing rule (no sub-tick precision), or specify
   otherwise.
7. **Handler re-entrancy semantics** — ratify "same handler fired twice
   spawns two tasks; no superseding/cancellation of the earlier task by
   the later one (author's generation-counter idiom)" (STATE_MODEL §9),
   or request an amendment (would be a new narrow ADR).
8. **Closure session** — confirm that closure is a separate audit session
   after impl-2 (and impl-3 if run), not part of any impl session.

## 14. Registers preserved (this session: untouched)

PD-2 (safe-subset wording), PD-11 (default), PD-14 (F-12D-04 untouched;
no parser/sema/HIR edit), PD-9 (A-12G-07), PD-17 (kqueue blocked),
PD-19 (blocking default), PD-25 (crypto untouched), PD-16 (TLS scope),
PD-24 (mTLS), PD-27 (CI feature job as-is), PD-28 (13B supersession),
E0910 (P1 MIR/lowering limitation, unfixed), B-1 (bounded), F-12D-04
(Medium/Deferred), deny.toml, COMPATIBILITY_MATRIX.md, UNSAFE_INVENTORY
(97/37), SECURITY_REVIEW.md, PR #49, v0.1.0-rc.1 (`9d9814b`),
`recovery/13c-animations-096042d-drifted` (untouched, absent from clone),
all other OPEN OQs (`OQ-UI-21`, `OQ-UI-22`, `OQ-UI-23`, `X-29`,
`OQ-EDT-*`, `OQ-PKG-*`, `OQ-REG-*`, `OQ-PRV-*`, `OQ-A11Y-*`). Unrelated
closures remain closed by their own sessions and are unchanged:
`OQ-RND-05` (ADR-0051) and `OQ-ANI-03` (ADR-0052). They are not OPEN
and are recorded here only to show this design does not touch them.
