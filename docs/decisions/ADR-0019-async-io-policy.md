# ADR-0019: Async I/O policy — task-level concurrency only, all I/O blocking

- **Status:** **Superseded by [ADR-0053](ADR-0053-async-reactor-tls-websocket.md) (13B; 2026-12-30, recorded via PD-28 / 13B-impl-5).** The policy in this document (task-level concurrency only, all I/O blocking) no longer holds for the Phase 13B scope: ADR-0053 permits an opt-in readiness reactor (Linux epoll; kqueue design-only/unverified per PD-17) alongside a mandatory blocking fallback (default unchanged, PD-19). This document is retained for the record; it is not deleted. All other Phase 08/09/10/12 policies are unaffected by that supersession.
- **Date:** 2026-12-17
- **Related:** ADR-0011 (concurrency model), ADR-0016 §1 (no reactor in Phase 08),
  ADR-0018 §1 (thread-per-connection, measured envelope), ADR-0006 (profiles)
- **Amends:** ADR-0011 — the *language* contract (stackless `async fn`, `Poll`
  ABI) stands; this ADR scopes what the *runtime* provides to it today.

## Context

Phase 08 ships `nexa-async` (a task scheduler) and `nexa-net` (blocking sockets
with deadlines). The Phase 08 report said two things that only look
contradictory until the distinction is explicit:

* "8B Async runtime — COMPLETE, 52 tests";
* "the async path cannot become the default — `nexa-async` has zero readiness
  primitives".

Both are true because **"async runtime" means task-level concurrency, not I/O
level async**. The distinction was previously implicit (one bullet under
"Limits" in `docs/runtime/ASYNC_MODEL.md`), which is not good enough for a
document reader or for the phases that build on it. This ADR makes the policy
explicit, together with the constraint that produces it.

The constraint is not time or taste. `epoll`/`kqueue` are raw syscalls reached
through `libc`, i.e. `unsafe`, and this workspace sets
`[workspace.lints.rust] unsafe_code = "forbid"`, allowing the attribute only in
`nexa-tls`, `nexa-db` and `nexa-platform/src/signals.rs`. A reactor therefore
requires widening a security-relevant allowlist — a policy decision, which is
why it belongs in an ADR and not in a sprint.

## Decision

1. **All I/O in the tree is blocking.** Sockets (`nexa-net`), files and SQLite
   (`nexa-db`) are blocking calls with deadlines/timeouts. There is no readiness
   registration anywhere.
2. **The async runtime is task-level only.** `nexa-async` provides tasks, spawn,
   cancel, join, channels, timers, blocking-task isolation and structured
   shutdown. It does not make any I/O asynchronous, and no document may imply
   that it does.
3. **Server concurrency is thread-per-connection** with a bounded queue and a
   worker pool (ADR-0018 §1), with the measured envelope: acceptable keep-alive
   to 32 concurrent clients per process on ≥ 2 vCPU; connection-per-request only
   to ~8 clients.
4. **The scope is stated explicitly** at three levels, so it cannot be inferred
   wrongly: crate docs (`runtime/nexa-async/src/lib.rs`, "Scope: task-level
   concurrency, not async I/O"), `docs/runtime/ASYNC_MODEL.md` and
   `docs/runtime/RUNTIME_API.md` ("Scope of Async Runtime"), and this ADR.
5. **Async I/O is a future milestone that requires a policy change first**, not
   an incremental refactor.

## Alternatives considered

* **Build a reactor now (`epoll` + `libc` + `unsafe` in a new audited crate).**
  Rejected for Phase 08: it changes the `unsafe` policy, needs its own review
  boundary, and a half-integrated reactor cannot be benchmarked or tested to the
  standard the rest of the phase holds (see ADR-0016 §1). Kept as the explicit
  Phase 09+ option.
* **Adopt an external runtime (`tokio`/`mio`/`async-std`).** Rejected: no
  crates.io access in this environment (std-only, vendored), and adopting one
  would import its whole `unsafe`/`libc` stack and threading model under a
  workspace that forbids `unsafe` — the policy question would still have to be
  answered, only by a third party.
* **Thread-per-connection with no pool (spawn per request).** Rejected: unbounded
  threads under load; the bounded queue and worker pool are what make the
  reliability tests meaningful.
* **Call blocking I/O from executor workers.** Rejected even though it compiles:
  a blocked worker cannot poll other tasks, so a handful of slow sockets would
  stall unrelated timers and channels. That is why blocking work has a separate
  `BlockingPool` with its own bound.

## Rationale

* **Correctness and auditability over throughput.** The property the project can
  defend today is "no `unsafe` outside three audited crates". A reactor trades
  that for concurrency the measured workload does not need (p99 0.33–0.41 ms at
  32 keep-alive clients).
* **Honest scoping.** 8B's acceptance criterion was "async tasks and
  cancellation tested", which is satisfied by a scheduler with 52 tests. It never
  claimed socket readiness; the failure was in the documentation, and this ADR
  plus the new scope sections fix that.
* **Clear upgrade path.** When a reactor arrives it plugs into the same
  `AsyncRuntime` (a readiness driver beside the timer driver), and the blocking
  path stays as the fallback for files, SQLite and DNS.

## Impact on later phases

* **Phase 09 (UI engine, Android, mobile MVP).** The MVP's Workstream 9 includes
  a *network request*. With this policy:
  * the request runs on a blocking thread (`spawn_blocking` or a platform
    thread), and the UI is updated through task-level concurrency;
  * **cancellation does not abort an in-flight socket read** — cancellation lands
    at await points, so a cancelled request keeps running until its timeout. The
    UI must ignore late results (a stale-response/generation check), and this must
    be tested;
  * **HTTPS is not available from `nexa-http`'s client** (`nexa-tls` exists but
    is not wired into the client). A mobile app calling HTTPS must either use the
    Android/Kotlin HTTP bridge or wait for the TLS-integration carry-over;
  * the thread budget on mobile is small; one blocked thread per in-flight
    request means the app should cap concurrent requests explicitly.
* **Phase 10 (preview systems, Studio).** Previews are local, low-concurrency
  tools, so thread-per-connection is sufficient for a web viewer; the preview
  evaluator's execution limits matter more than I/O concurrency. Long preview
  work must run on blocking threads rather than executor workers, or timers and
  channels in the same process will starve.
* **Phase 09 gate:** this ADR removes an ambiguity, it does not create a blocker.

## Revisit criteria

* A workload needs > 32 concurrent connections per process, or the measured p99
  at that point exceeds the SLO (ADR-0018).
* A phase needs I/O cancellation that actually aborts a syscall.
* A reactor crate can be added behind a new audited `unsafe` boundary with its own
  review, tests and benchmarks — the policy change to justify is: *which crate,
  which syscalls, what safety invariant, who reviewed it*.
* `std::net`/`std` gains stable readiness APIs that do not require `unsafe` in
  this workspace.

## Consequences

* `docs/runtime/ASYNC_MODEL.md` and `docs/runtime/RUNTIME_API.md` carry an
  explicit "Scope of Async Runtime" section; the crate docs say the same.
* ADR-0011's language-level async contract is unchanged; what is scoped here is
  the runtime's I/O model, and the two must not be conflated in reports.
* Any future claim that Nexa has "async I/O" must cite this ADR's supersession,
  not a commit message.
