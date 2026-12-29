# ADR-0056: `Handler::new_async` enablement for handler-shaped async closures (Phase 13C-pending-future, impl-2)

- **Status:** **Proposed** (not accepted; do not implement)
- **Date:** 2026-12-29 (UTC)
- **Related:** PHASE_13_13C_PENDING_FUTURE_DESIGN.md (§4, §5, §8); ADR-0022 (async fn lowering; 9B.5b subset; rule H); ADR-0020 (erased closures); ADR-0057 (Send scope, this milestone); ADR-0055 (timer suspension; independent gate); ADR-0053 (13B); STATE_MODEL §7.1, §7.4, §9, §18; UI_LANGUAGE §7.3–§7.4
- **Resolves (proposed, on acceptance):** `Handler::new_async` under the `nxr-async`/`nxr-ui` profile — the E0801 rejection for handler-shaped async closures and async blocks used as their bodies
- **Does not resolve:** async blocks generally (see §6); `nxr-core` profile (E0801 kept verbatim); X-29 (ADR-0057; unchanged); OQ-UI-20 (deferred); any new source syntax; worker handoff of handler frames; `ui::run` (OQ-UI-21)

## Context (verified on disk)

- Sema **already declares** `Handler::new_async`: assoc fn `new_async`, param mode `Take`, closure `(E) -> Future<()>`, returns `Handler<E>` (`compiler/nexa-sema/src/builtins.rs:1980`). E0101 is not implicated at the signature site.
- Sema/HIR **already route** `|E| -> Future<()>` closures to `new_async` ("rule H"; `compiler/nexa-hir/src/lower.rs:1504`, `lower_ui_handler_value`; `semantic_callable_returns_future` selects on closure return type).
- MIR/codegen **is the gate**: `HirExprKind::AsyncBlock` → `RuntimeOp::UnsupportedProfile { feature: "nxr-async", symbol: "async block" }` (`compiler/nexa-mir/src/lower.rs:3126`); codegen reports E0801 for `UnsupportedProfile` (`compiler/nexa-codegen-c/src/emit.rs:197`); closure functions are created with `is_async: false` (`lower.rs:1527`), so an `await` inside a handler body reaches a frame-less function and is rejected (`emit.rs:3122`, `await outside an async fn`).
- Cancellation: `nx_ui_spawn` ABI and the frame protocol (poll/drop/env) already exist and are ASan-verified (ADR-0022 §3); the handler dispatcher (`nx_ui_hook_set_erased` pattern, sync erased `call` ABI) is the only site needing a sibling async entry.
- Unmount cancels pending instance scopes (UI_LANGUAGE §7.4.2); handler frames spawned on the instance scope inherit this exactly.

## Decision (Proposed)

1. MIR constructs `async_frame` for **closure expr functions whose return type is `Ty::Future(_)`** (the handler/async-block shape produced by rule H), using the existing capture set computed at HIR (`HirExprKind::AsyncBlock.captures` / closure captures). Frame layout, `drop_flags`, cancelled-poll-returns-READY, exactly-once child drop: identical to named async fns (ADR-0022 §2). No new MIR invariants; no new `TerminatorKind`.
2. HIR: **no change required** (captures already computed; `AsyncBlock` already carries them into MIR). Parser, sema: **no change**; sema's E0101 and E0801 machinery untouched.
3. Codegen-C: closure-with-future closure frames emit via the existing `emit_async_fn` path. The erased handler C ABI gains an async entry shape `{ poll, drop, env, env_size }` stored alongside today's sync entry (additive; sync handlers unchanged, byte-identical codegen for them).
4. Dispatch: on event fire, an async-labeled erased handler **spawns** its frame on the owning instance's task scope (next task turn) instead of calling it inline. Re-entrant events while pending spawn a **second** task (no superseding; STATE_MODEL §9 author-side idiom; confirmed semantics owner-ratified). Handler frames are confined to the UI executor (ADR-0057).
5. **Gate removals (impl-2 only; PD-11 narrow lift):** E0801 removed for the selected async-handler path under `provides_ui()` profiles. E0801 **retained**: `nxr-core` everywhere; async blocks reached outside the rule-H path (they stay E0801/Suspend-outside-frame — no standalone async-block support is claimed); named async fns unaffected; every other symbol; every non-async unsupported construct. `native_tests.rs` L663-class pins remain green untargeted.
6. **Frozen allowlist: NONE.** If impl-2 finds a HIR gap (e.g. capture completeness violation across the closure→async-block boundary) it escalates as a new narrow ADR — it does not edit HIR/sema/parser under this ADR.
7. **PD-11 narrow lift scope (proposed):** only §5. Under `nxr-core` and under the default pre-acceptance build, behavior is unchanged except nothing — the gate removal is the only delta, exactly scoped to handler frames.

## Test strategy (fail-before / pass-after; pinned in impl reports)

Fail-before (captured on 13B head): `async_handler_rejected_e0801` (nxr-core), `async_handler_await_errors` (frame-less await rejection). Pass-after: dispatch spawns on instance scope (counter observable); `State`-capture async handler dispatches OK (positive !Send pin); second-event-while-pending spawns second task; unmount cancels pending handler frame exactly once (ASan+LSan counter); e2e click→async-handler→`status.set(Ready)`; Compact/Pro twins with identical traces; `nxr-core` regression E0801 retained; sync-handler codegen byte-identical control (`Handler::new` untouched). Baselines green both toolchains; unexpected delta → STOP.

## PD bookkeeping

- **PD-11**: narrow lift §5 only; no blanket freeze-lift. **PD-2**: no Core ownership/drop change in generated C beyond the existing frame path (reused, audited there). **PD-14**: zero parser files; no interaction. **PD-19**: dispatch is UI-executor-local; no transport involved. **PD-7**: no dependency. **UNSAFE_INVENTORY**: zero new sites required — no Rust unsafe added; C runtime surface is the audited `nexa-ui` area.
- **PD-3**: handler frames remain owned exactly once (frame ownership moves to scope at dispatch); exactly-once drop pinned by test; UI-executor confinement is the soundness anchor (ADR-0057) — no thread can race a handler frame or its captured !Send values.

## Open questions for the owner

1. Ratify the §5 PD-11 narrow lift — proposed as PD-30.
2. Ratify the scope bound: async blocks enabled **only via the handler path**; general async-block values remain unsupported (no claim, no diagnostics change elsewhere).
3. Ratify handler re-entrancy semantics (§4/§4.2 of the design: no superseding dispatch).
4. Confirm Compact/Pro twin-trace equivalence is an impl-2 gate (mirrors 9B.5b/9B.6b practice).

## Consequences

- `Handler::new_async` becomes a real, tested, profile-scoped feature; UI_LANGUAGE §7.4.1's described model ("Rule H selects `Handler::new_async` for the `|E| -> Future<()>` shape") is finally backed by code.
- The documented limitation (KNOWN_LIMITATIONS, "Handler::new_async stays gated") is retired **only after** acceptance+impl, then rewritten in-place.
- X-29 and worker offload remain untouched (ADR-0057); 13H stays deferred; PR #49/tag unchanged.

## Non-goals

No async blocks as general values; no worker/offload path for handler frames; no `Send` checking; no cancellation of one handler task by another; no change to `ui::spawn` (works today and is unchanged); no iOS claim; no `nxr-core` behavior change; no frozen-stage edit.
