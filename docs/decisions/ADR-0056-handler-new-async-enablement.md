# ADR-0056: `Handler::new_async` enablement for handler-shaped async closures (Phase 13C-pending-future, impl-2)

- **Status:** **Accepted — impl-2 scope only** (2026-12-29, owner ratification; PD-30 applied, PD-32 recorded). This acceptance covers exactly the impl-2 mechanics named below (rule-H handler frames + the `ui::spawn(async-block-argument)` lowering vehicle, PD-34); it does not authorize any other gate removal, any frozen-stage edit, or any claim beyond impl-2
- **Date:** 2026-12-29 (UTC)
- **Related:** PHASE_13_13C_PENDING_FUTURE_DESIGN.md (§4, §5, §8); ADR-0022 (async fn lowering; 9B.5b subset; rule H); ADR-0020 (erased closures); ADR-0057 (Send scope, this milestone); ADR-0055 (timer suspension; independent gate); ADR-0053 (13B); STATE_MODEL §7.1, §7.4, §9, §18; UI_LANGUAGE §7.3–§7.4
- **Resolves:** `Handler::new_async` under the `nxr-async`/`nxr-ui` profile — the E0801 rejection for handler-shaped async closures and the async blocks used as their bodies; and the direct `ui::spawn(async-block-argument)` vehicle (PD-34)
- **Does not resolve:** async blocks generally (see §6); `nxr-core` profile (E0801 kept verbatim); X-29 (ADR-0057; unchanged); OQ-UI-20 (deferred); any new source syntax; worker handoff of handler frames; `ui::run` (OQ-UI-21)

## Context (verified on disk)

- Sema **already declares** `Handler::new_async`: assoc fn `new_async`, param mode `Take`, closure `(E) -> Future<()>`, returns `Handler<E>` (`compiler/nexa-sema/src/builtins.rs:1980`). E0101 is not implicated at the signature site.
- Sema/HIR **already route** `|E| -> Future<()>` closures to `new_async` ("rule H"; `compiler/nexa-hir/src/lower.rs:1504`, `lower_ui_handler_value`; `semantic_callable_returns_future` selects on closure return type).
- MIR/codegen **is the gate**: `HirExprKind::AsyncBlock` → `RuntimeOp::UnsupportedProfile { feature: "nxr-async", symbol: "async block" }` (`compiler/nexa-mir/src/lower.rs:3126`); codegen reports E0801 for `UnsupportedProfile` (`compiler/nexa-codegen-c/src/emit.rs:197`); closure functions are created with `is_async: false` (`lower.rs:1527`), so an `await` inside a handler body reaches a frame-less function and is rejected (`emit.rs:3122`, `await outside an async fn`).
- Cancellation: `nx_ui_spawn` ABI and the frame protocol (poll/drop/env) already exist and are ASan-verified (ADR-0022 §3); the handler dispatcher (`nx_ui_hook_set_erased` pattern, sync erased `call` ABI) is the only site needing a sibling async entry.
- Unmount cancels pending instance scopes (UI_LANGUAGE §7.4.2); handler frames spawned on the instance scope inherit this exactly.

## Decision (Accepted — impl-2 scope only)

1. MIR constructs `async_frame` for **closure expr functions whose return type is `Ty::Future(_)`** (the handler/async-block shape produced by rule H), using the existing capture set computed at HIR (`HirExprKind::AsyncBlock.captures` / closure captures). Frame layout, `drop_flags`, cancelled-poll-returns-READY, exactly-once child drop: identical to named async fns (ADR-0022 §2). No new MIR invariants; no new `TerminatorKind`.
2. HIR: **no change required** (captures already computed; `AsyncBlock` already carries them into MIR). Parser, sema: **no change**; sema's E0101 and E0801 machinery untouched.
3. Codegen-C: the handler's future frames emit via the existing `emit_async_fn` path (the async-block expr function built by MIR; the rule-H closure itself stays a synchronous constructor). The erased handler C ABI gains an **async sibling entry**: a per-closure generated spawn adapter
   `void(*)(void *env, void *event_ptr, size_t event_size, uint64_t instance_ctx)`
   stored alongside today's sync `call` entry in the handler slot. At event time the adapter (i) invokes the rule-H closure with the event **by value** to construct the frame, and (ii) hands the resulting `Future<()>` descriptor (`poll`, `drop`, `frame`, `size`) to `nx_ui_spawn(instance_ctx, …)`, freeing the copied frame pointer exactly as the `ui::spawn` lowering does. The literal `{ poll, drop, env, env_size }` shape (a prebuilt Future descriptor at registration) was considered and rejected: the event does not exist at registration time and the poll ABI carries no event channel; the spawn-adapter composition constructs the fresh frame at event time with a single, exactly-once ownership transfer into the instance task scope — identical mechanics to the already-shipped `ui::spawn` path. A new runtime entry `nx_ui_handler_new_erased_async` registers the async slot and a new runtime entry `nx_ui_handler_spawn` invokes it (stale-handle panic posture, `event_drop` honored before the panic on stale handles, temporary retain across the adapter call; the frame owns the moved event value and drops it exactly once). Both entries are additive; sync handlers are unchanged and byte-identical.
4. Dispatch: on event fire, an async-labeled erased handler entry **spawns** its frame on the owning instance's task scope (next task turn) instead of calling it inline. The instance context is the event target node's `owner_ctx` (the render-owning component — identical to the hidden `__ctx` bound at build). Re-entrant events while pending spawn a **second** task (no superseding; STATE_MODEL §9 author-side idiom; confirmed semantics owner-ratified, PD-33). Handler frames are confined to the UI executor (ADR-0057).
5. **Gate removals (impl-2 only; PD-11 narrow lift):** E0801 removed for the selected async-handler path under `provides_ui()` profiles. E0801 **retained**: `nxr-core` everywhere; async blocks reached outside the rule-H path (they stay E0801/Suspend-outside-frame — no standalone async-block support is claimed); named async fns unaffected; every other symbol; every non-async unsupported construct. `native_tests.rs` L663-class pins remain green untargeted.
6. **Frozen allowlist: NONE.** If impl-2 finds a HIR gap (e.g. capture completeness violation across the closure→async-block boundary) it escalates as a new narrow ADR — it does not edit HIR/sema/parser under this ADR.
7. **PD-11 narrow lift scope (proposed):** only §5. Under `nxr-core` and under the default pre-acceptance build, behavior is unchanged except nothing — the gate removal is the only delta, exactly scoped to handler frames.

## Test strategy (fail-before / pass-after; pinned in impl reports)

Fail-before (captured on 13B head): `async_handler_rejected_e0801` (nxr-core), `async_handler_await_errors` (frame-less await rejection). Pass-after: dispatch spawns on instance scope (counter observable); `State`-capture async handler dispatches OK (positive !Send pin); second-event-while-pending spawns second task; unmount cancels pending handler frame exactly once (ASan+LSan counter); e2e click→async-handler→`status.set(Ready)`; Compact/Pro twins with identical traces; `nxr-core` regression E0801 retained; sync-handler codegen byte-identical control (`Handler::new` untouched). Baselines green both toolchains; unexpected delta → STOP.

## PD bookkeeping

- **PD-11**: narrow lift §5 only (applied at impl-2 as PD-30/PD-32); no blanket freeze-lift. **PD-2**: no Core ownership/drop change in generated C beyond the existing frame path (reused, audited there). **PD-14**: zero parser files; no interaction; zero sema/HIR files. **PD-19**: dispatch is UI-executor-local; no transport involved. **PD-7**: no dependency. **UNSAFE_INVENTORY**: zero new sites required — no Rust unsafe added; C runtime surface is the audited `nexa-ui` area (97 sites / 37 crates preserved).
- **PD-3**: handler frames remain owned exactly once (frame ownership moves to the instance scope at dispatch); exactly-once drop pinned by test; UI-executor confinement is the soundness anchor (ADR-0057) — no thread can race a handler frame or its captured !Send values.
- **PD-33**: re-entrancy/ordering/cancellation semantics ratified as written (second task per event, no superseding, next-turn spawn, unmount cancellation with exactly-once frame drop).
- **PD-34**: async-block vehicle boundary (handler path + direct `ui::spawn(async-block-argument)` only; general async blocks remain E0801).
- **PD-35**: verification posture; baselines re-verified (1365/0; reactor 84/0, ws 134/0, tls 89/0, tls+ws+reactor 158/0; unsafe 97/37).
- The MIR `DISPATCH_SITE_REGISTRY` gains `("Handler", "new_async", 0)` under this ADR's authority (ADR-0035/ADR-0050 pattern): the async handler's by-value event parameter is transferred in by the registered dispatch site and needs callee cleanup, exactly as for `Handler::new`.

## Open questions for the owner (all four ratified 2026-12-29, impl-2 scope)

1. §5 PD-11 narrow lift ratified — recorded as **PD-30** (applied at impl-2, see PD-32).
2. Scope bound ratified — async blocks enabled **only** as the handler-path vehicle and the direct `ui::spawn(async-block-argument)` vehicle (PD-34); general async-block values remain unsupported (no claim, no diagnostics change elsewhere).
3. Handler re-entrancy ratified — second event spawns a second task; no superseding, no cancellation of an earlier invocation by a later one; author-side generation-counter idiom (PD-33; STATE_MODEL §7.4.2/§9).
4. Compact/Pro twin-trace equivalence is an impl-2 gate (mirrors 9B.5b/9B.6b practice).

## Consequences

- `Handler::new_async` becomes a real, tested, profile-scoped feature; UI_LANGUAGE §7.4.1's described model ("Rule H selects `Handler::new_async` for the `|E| -> Future<()>` shape") is finally backed by code.
- The documented limitation (KNOWN_LIMITATIONS, "Handler::new_async stays gated") is retired **only after** acceptance+impl, then rewritten in-place.
- X-29 and worker offload remain untouched (ADR-0057); 13H stays deferred; PR #49/tag unchanged.

## Non-goals

No async blocks as general values; no worker/offload path for handler frames; no `Send` checking; no cancellation of one handler task by another; no change to `ui::spawn` (works today and is unchanged); no iOS claim; no `nxr-core` behavior change; no frozen-stage edit.
