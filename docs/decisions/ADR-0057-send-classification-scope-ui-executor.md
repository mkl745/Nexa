# ADR-0057: `Send` classification scope — single-threaded UI task scope for this milestone; X-29 remains OPEN (Phase 13C-pending-future)

- **Status:** **Accepted — docs-only ratification** (2026-12-29, owner commission; see PHASE_13_DECISIONS.md PD-31). Scope decision only; authorizes no code. impl-1 applies no Send classification (X-29 remains OPEN; Option A confinement).
- **Date:** 2026-12-29 (UTC)
- **Related:** PHASE_13_13C_PENDING_FUTURE_DESIGN.md (§5); STATE_MODEL §18 (X-29/E0603), §19 (OQ rows); UI_LANGUAGE §7.4.3; CONCURRENCY_MODEL §2; ADR-0020 (erased closures); ADR-0056 (handler frames); ADR-0053 (13B); owner decision #4 (13C-pending-future commission)
- **Resolves (proposed):** the scope question — *whether 13C-pending-future adds `Send` checking at UI-executor boundaries* — answer: no; it codifies confinement instead
- **Does not resolve:** X-29 as the Core worker-boundary question (stays OPEN/BLOCKED); any future worker-handoff builtin's capture predicate (Option C); Core `Send` trait existence; E0603 meaning/enforcement; E0801/E0101 behavior

## Context

The commission asked for a "minimal viable Send classification for async
handlers" and offered three options: (A) single-threaded task scope,
(B) structural Core Send trait, (C) narrow `Send` check at closure-to-spawn
handoff. Nexa source today contains **no** worker-handoff builtin (verified:
no `spawn_blocking` entry in `compiler/nexa-sema/src/builtins.rs`); the only
Core worker boundary referenced in docs is hypothetical at the Nexa surface
and enforced in Core/compiler diagnostics (E0603) for paths that exist.

## Decision (Proposed)

1. **Scope decision (Option A, extended):** all futures and closures created
   or polled by this milestone — `ui::spawn` tasks, `Handler::new_async`
   frames (ADR-0056), timer frames (ADR-0055) — are confined to the
   instance task scope on the UI executor thread. **No `Send` bound is
   checked, added, implied or documented-away** at these boundaries.
   `!Send` captures (`State<T>`, `Handler<E>`, `ui::Context`,
   `LocalShared<T>`) are legal exactly as in sync handlers (STATE_MODEL
   §7.4.3/§18; UI_LANGUAGE §7.4.3).
2. **E0603 is unchanged** — same meaning, same code, same enforcement
   location, same wording. It is enforced (existing path) for Core worker
   captures; this milestone adds no new enforcement site because no new
   crossing is created.
3. **Option C (narrow `Send` at closure-to-spawn handoff) is designed,
   not scheduled.** When (and only if) a Nexa-source worker-handoff builtin
   is commissioned, this ADR is superseded by a successor ADR that lands
   the predicate **before or with** the builtin; the predicate is
   reject-by-default (Copy/scalars and owned Send values pass; any `State`/
   `Handler`/`Context`/`LocalShared`/raw-reference capture fails E0603);
   silent admission is impossible by construction.
4. **Option B (Core structural Send) is explicitly post-13C** and requires
   its own design; nothing in 13C-pending-future pre-commits to it.
5. **X-29 remains OPEN.** impl-4 applies a CONFIRMING (dated, scoping)
   edit to STATE_MODEL §18 / the X-29 register wording only — never a
   resolution,
   never a narrowing of the question's scope claims — and this ADR's
   acceptance records the milestone-specific soundness position: the UI
   executor path needs no Send; the Core question is untouched and stays
   with its Phase 5/6 history and its future owner commission.
6. **PD-3 disposition:** soundness of confinement — (i) poll sites are the
   UI executor only; (ii) wake sources are the UI pump and (impl-3) the
   reactor ready-list drained by the UI pump; (iii) no worker thread ever
   polls, runs, or drops a frame or its captured environment; (iv) unmount
   drains and drops on the UI executor; (v) therefore no `!Send` value can
   cross threads via this milestone, without any check being added anywhere.
   Worker-boundary claims would need Option C to land first — that is
   recorded as a hard precondition.
7. **Frozen allowlist: NONE.** No parser/sema/HIR edit; no diagnostic code
   allocated; no MIR change (codification + docs + tests in impl-4 only).

## Test strategy

impl-4 negatives pin that the offload gap is still correctly rejected at
the source level (no handoff builtin resolves; E0101/E0602-style pins as
in place today) plus positives (async handler with `State` capture
dispatched on the UI executor — ADR-0056's companion test); the full §18
conformance matrix is **not** claimed and is EE (entry-exit) for the
post-13C Option-C/B work. No fail-before/pass-after applies beyond docs
because no code path changes.

## PD bookkeeping

- **PD-11**: not used (no freeze, no gate). **PD-2**: no Core change.
  **PD-3**: disposition above. **PD-14**: untouched. **PD-7**: none.
  **E0603/X-29 registers**: annotation only at impl time; OPEN standing kept.

## Open questions for the owner

1. Ratify §1–§6 — proposed as PD-31.
2. Ratify that Option C stays unscheduled (no attachment site exists) until
   a worker-handoff commission lands; or direct its implementation inside
   13C-pending-future-impl-4 (would require commissioning a handoff
   Nexa builtin first — i.e., a different, larger milestone).
3. Confirm the X-29 register annotation in impl-4 is a dated scope note,
   not a resolution (any other wording needs your written direction).

## Consequences

- Async handlers/tasks (impl-2/impl-1) are sound without touching the type
  system; milestone scope stays achievable; the X-29 blocker is neither
  papered over nor silently removed.
- The known-limitation "async worker offload blocked on Core Send" becomes
  precisely "UI executor async (this milestone) unblocked; worker offload
  still blocked on Core Send or Option-C+builtin (post-13C)".

## Non-goals

No new diagnostic; no `Send` trait; no bounds inference; no channel rules
review; no change to `LocalShared` rules; no edit to any frozen crate; no
claim that async handlers offload; no claim of "complete async support"
for Phase 13 — X-29 stays exactly where it is.
