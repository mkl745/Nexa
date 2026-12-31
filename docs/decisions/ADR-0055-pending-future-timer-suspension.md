# ADR-0055: Nexa-level pending future via timer-backed suspension (Phase 13C-pending-future, impl-1)

- **Status:** **Accepted — for impl-1 scope only** (2026-12-29, owner commission; see PHASE_13_DECISIONS.md PD-29). Impl-1 is authorized for exactly the timer suspension scope below; anything beyond it needs a new ADR + PD.
- **Date:** 2026-12-29 (UTC)
- **Related:** PHASE_13_13C_PENDING_FUTURE_DESIGN.md (§3, §4, §8); STATE_MODEL §7.1, §9, §12, §13; UI_LANGUAGE §7.4.1–§7.4.5; ADR-0022 (async fn lowering); ADR-0011 (structured concurrency); ADR-0004 (E0420); ADR-0053 (13B reactor; opt-in only)
- **Resolves:** the 9B.6b gap — "every Nexa-source `await` completes on first poll" — for timer/I/O-bound futures, by making `nxr_async::sleep(Duration).await` a suspending primitive
- **Does not resolve:** OQ-UI-20 (deferred — see design §6); X-29 (unchanged); `Future<T>` nameable source type (E0101 kept); I/O readiness futures (impl-3 only if commissioned); any worker-offload semantics; E0801 for any symbol other than `nxr_async::sleep`

## Context

As verified on disk (design §2):

- The suspend protocol exists end-to-end: MIR `TerminatorKind::Suspend`, C `static int F__poll(void *env, bool cancelled)`, per-local drop flags, await slots, ASan-verified suspended-cancel path.
- The sema builtin `nxr_async::sleep(duration: Duration) -> ()` with `is_async: true` is already declared (`compiler/nexa-sema/src/builtins.rs:1088`).
- MIR lowers `nxr_async::…` paths to `RuntimeOp::UnsupportedProfile { feature: "nxr-async", symbol: path }` (`compiler/nexa-mir/src/lower.rs:4589`), which codegen rejects with **E0801**.
- The C runtime has no timer-future frame; the task pump walks ready tasks per input tick.

So the missing piece is a **leaf suspending child**, not a new executor, not a new ABI, and not a new surface.

## Decision (Proposed)

1. MIR gains `RuntimeOp::Timer { duration }` (name provisional; bikeshed at impl) covering **exactly** the `nxr_async::sleep` call path. All other `nxr_async::*` paths keep `UnsupportedProfile`.
2. MIR `TerminatorKind::Suspend` is unchanged; the timer future is stored in the await slot like any async-fn child.
3. Codegen-C emits a timer future frame `{ deadline_ms: u64, state: u32 }` (`nx_fut_timer_*`): allocates from monotonic ms at poll-armed time, returns READY at/after deadline, else PENDING. Exactly-once child discipline preserved; `cancelled` polls return READY without arming/advancing.
4. Runtime (`runtime/nexa-ui` C): `nx_ui_timers_poll(scope)` runs at the head of each task turn (before the existing task-queue walk); elapsed timers transition ARMED→FIRED; tasks are re-polled in the same turn. `CLOCK_MONOTONIC`. Unmount scope-cancellation drains/drops timers with the scope; no timer outlives its slots.
5. **Gate removals (impl-1 only, owner ratification required — PD-11 narrow lift):** E0801 removed **solely** for `nxr_async::sleep` under profiles where `provides_ui()` (i.e. `nxr-async`/`nxr-ui`) and the existing CI feature suites. E0801 retained everywhere else verbatim, including `nxr-core` (codegen profile check untouched), all other `nxr_async::*` symbols (channels etc.), async blocks, handler frames (those are impl-2/ADR-0056), and Suspend-outside-frame cases.
6. **Frozen allowlist: NONE.** Parser/sema/HIR are not edited. `nxr_async::sleep`'s declared sema signature and symbol path are consumed as-is. If impl-1 finds it cannot be, **STOP** and propose a new ADR; do not edit sema.
7. **PD-11 narrow lift scope (proposed, smallest possible):** default-build behavior otherwise unchanged — `nxr-core` still rejects the call; the default (`cargo test --workspace`) profile's observable outcomes change only (i) the `sleep` call now lowers to a timer instead of erroring under the UI profile, and (ii) the new timer path is additive for same-turn `sleep(0)`. No blanket freeze-lift; PD-2/PD-14/PD-19 wording preserved verbatim.

## Test strategy (fail-before / pass-after)

Pinned in design §7.2; exact names land in the impl-1 report: fail-before E0801 pin at `nxr_async::sleep`; post-acceptance deterministic scripted-pump tests (≥2 polls; READY never before deadline; `sleep(0)` same-turn READY); ASan+LSan exactly-once drop for timer frames under cancel; unmount-with-pending-timer e2e; `ui::spawn` after scope death = no-op/no-leak; exit-gate e2e `spawn timer → await → state` as Compact/Pro twins. Baselines: both green; unexplained delta → STOP.

## PD bookkeeping

- **PD-11**: narrow lift for the single gate in §5 only. Everything else frozen/default as recorded.
- **PD-2/PD-14**: no parser/sema/HIR edit ⇒ no F-12D-04 interaction; no new unsafe ⇒ inventory stays 97/37 (additions forbidden by this ADR without amendment).
- **PD-19**: untouched — the timer pump works under both transport kinds; the reactor is not referenced by this ADR. PD-17 untouched. PD-25 untouched. **PD-7**: no dependency (clock = libc already in the C runtime's vocabulary; no new crate).
- **PD-3**: no new findings; new C timer paths are audited as part of the existing `runtime/nexa-ui` surface (no unsafe Rust is added).

## Open questions for the owner (PD suggestions)

1. Ratify the PD-11 narrow lift (§5) — proposed as PD-29.
2. Ratify pump-turn deadline advancement + ≥next-turn firing rule (no sub-tick precision) — proposed as PD-30 (or fold into PD-29).
3. Confirm timer futures stay **pump-driven** (no reactor use) in impl-1; reactor-bridged I/O is impl-3 only and separately commissioned.

## Consequences

- The first Nexa-source construct that can genuinely return PENDING exists; downstream (impl-2 handlers, impl-3 I/O, UI state machines) can suspend instead of completing on first poll.
- Cancellation is cooperative and exactly-once; no new error channel; no `Future<T>` nameability; no new diagnostic; no X-29 movement.
- ADR-0022 remains accurate for named async fns; the subset note "E0801 remains for `nxr_async::sleep`" in 9B.6b/KNOWN_LIMITATIONS is superseded only after acceptance and only in scope.

## Non-goals

No I/O, no network, no reactor reference, no new surface type, no `Duration` semantics changes, no timer cancellation API beyond scope drain, no changes to `nxr-core`, no edits anywhere in `compiler/nexa-parser|sema|hir|nexa-mir`'s frozen set — MIR is not frozen; only parser/sema/HIR are; this ADR touches none of them.
