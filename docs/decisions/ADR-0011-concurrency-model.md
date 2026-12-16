# ADR-0011: Stackless Async/Await & Structured Concurrency

- **Status:** Accepted
- **Date:** 2026-12-16

## Context

`nxr-server`, `nxr-mobile`, and WASI 0.3 plugins all require concurrent I/O and clean cancellation without forcing GC-managed heap frames or spawning one OS thread per connection.

## Decision

1. **Stackless `async fn` / `.await`** lowered in **MIR** to explicit state-machine structs (zero fiber-stack reservation, zero GC, maps directly to **WASI 0.3** `future<T>`/`stream<T>`/`async func`).
2. **Structured Concurrency (`TaskScope`)**: Every spawned child task belongs to a lexical scope with hierarchical `CancellationToken`; exiting/dropping the scope cancels and drains children (prevents silent task leaks).
3. **Static Data-Race Safety:** Enforce `Send` / `Sync` (Share) marker constraints across thread boundaries (inspired by Rust & Swift 6 region-based isolation).
4. **Runtime-Decoupled Executor:** Language core defines only the `Future` polling protocol; OS schedulers (`epoll` in MVP 3, `kqueue`/`IOCP` later) + blocking offload pool live in `nxr-async`.
5. **Cross-`.await` Borrow Safety *(Added per Exp 2B / [ADR-0004](ADR-0004-memory-and-ownership-model.md) v2)*:** Default relocatable futures forbid storing raw local borrows across `.await` (`E0420`, safe across C-backend struct copies — re-borrow or use indices after `.await`). Self-referential futures opt into **`PinFuture` (`~Move` after first poll, `E0421`)**.

## Alternatives Considered

- **Stackful goroutines/fibers (Go-style):** Rejected — needs runtime stack growth/splitting, GC integration, and complicates C ABI / embedded / Android library embedding.
- **Unstructured detached promises only:** Rejected — frequent leaks, unhandled rejections, broken shutdown drains.
- **Sync OS-thread-per-request only:** Rejected — higher RSS/context-switch cost for high-concurrency backend servers.

## Consequences

- **Positive:** Predictable memory per task; safe cooperative cancellation; zero-cost integration with WASI 0.3 and C-ABI callbacks.
- **Negative:** "Function coloring" (`async` vs sync) exists — mitigated by clear blocking-pool helpers and keeping pure core libraries synchronous.
