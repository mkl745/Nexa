# Async model

Status: **implemented** (`runtime/nexa-async`, crate `nexa-async`, 27 lib + 25
integration tests, including one mirroring the crate-level doc example; measured
in `tools/nexa-bench`). This document describes what the executor actually does —
including the parts that are deliberately coarse. Read the scope section below
first: this is **task-level** concurrency, not async I/O.

## Scope of Async Runtime

Nexa's async runtime provides **task-level concurrency**, not I/O-level async.
This is the deliberate boundary of the Phase 08 deliverable, not an omission to
be discovered later.

Provided:

- Tasks, spawn, cancel, join, channels, timers
- Blocking task isolation (blocking I/O runs in dedicated threads)
- Structured shutdown

Not provided (and not claimed):

- Async I/O (epoll, kqueue, readiness, non-blocking sockets)
- Reason: epoll/kqueue require libc/unsafe, restricted to three audited
  crates by policy (see ADR-0018 §1 and ADR-0019)
- Consequence: all I/O is blocking, executed thread-per-connection
- Documented envelope: keep-alive to 32 clients; connection-per-request
  to ~8 clients (see ADR-0018 §2)
- Async I/O is a future milestone requiring a policy change

## Shape

```text
spawn() ──► global FIFO run queue ──► N worker threads (AsyncConfig::workers)
                     ▲                        │
                     │                        ├── poll task; Ready → complete
             timer driver thread ─────────────┘
             (min-heap of deadlines)
```

* **One run queue per runtime**, a `Mutex<VecDeque<TaskRef>>` with a condvar.
  Workers pop from the front, so tasks are roughly FIFO across workers; there is
  no per-worker deque, no work stealing and no priority.
* **A dedicated timer driver thread** owns a min-heap of `(deadline, waker)`.
  It sleeps until the earliest deadline, then wakes the task. `Sleep` futures
  register their waker and never busy-poll.
* **`block_on`** drives a future on the calling thread using the runtime's
  driver for timers. `nexa-http` uses it to run `async` handlers inside a
  blocking worker thread; `nexa-platform` uses the same runtime for everything.
* **Queue bound**: `MAX_QUEUED_TASKS = 1_000_000`. Past that, `spawn` returns
  `ErrorKind::ResourceLimit` instead of growing the heap without limit. This is a
  count bound, not a byte bound.

## Tasks

```rust
let runtime = AsyncRuntime::new(AsyncConfig::default().with_workers(4))?;
let handle = runtime.spawn(async move { 21 })?;       // JoinHandle<i32>
let value = handle.await?;                            // JoinError or T
runtime.spawn_blocking(|| std::fs::read("x"))?;       // blocking pool
runtime.spawn_with_token(&token, fut)?;               // cancelled with the token
runtime.spawn_named("job-7", fut)?;                   // id in diagnostics
```

`JoinHandle` exposes `id()`, `abort()`, `is_aborted()`, `is_finished()`,
`control_id()`, `cancellation()`. A panicking task is caught and delivered to
the joiner as `JoinError` (`PanicPolicy::Isolate` semantics); the panic message
is copied out of the payload, and the payload is dropped with its original type.

`Runtime` internals worth knowing:

* Task table entries hold `Weak` references for parent/child links, so a
  completed task cannot keep its parent alive (this was a real leak fixed during
  Phase 08: `Weak<Task>` registry upgrade, not `Arc` cycles).
* Wakeups are idempotent: a second `wake()` while a task is queued does not
  enqueue it twice. Lost-wakeup orderings (register → check → park) are covered
  by tests, not by hope.

## Cancellation

`CancellationToken` is a tree. `child_token()` creates a descendant;
`cancel()` marks the node and every descendant; `cancelled()` is a future that
resolves immediately when the token is already cancelled (re-checked after
registration, so a cancellation that lands between check and park is never
missed).

* Cancellation is **cooperative**: a task that never awaits, or awaits a
  non-cancellable future, keeps running. `shutdown(grace)` therefore has two
  phases: cancel, then wait up to `grace`, then stop waiting and report.
* `spawn_with_token` links the token to `abort()` — the task is dropped at its
  next await point.
* `TaskScope` groups tasks: `scope.spawn`, `scope.cancel`, `scope.live`,
  `scope.spawned`, `scope.shutdown(grace) -> ScopeReport { spawned, cancelled,
  forced, leaked, elapsed }` with `is_clean()` meaning `leaked == 0`. This is the
  structured-concurrency primitive; it is **not** enforced by the type system,
  and a task spawned directly on the runtime is not in any scope.

## Synchronisation primitives

| Primitive | Notes |
| --- | --- |
| `Mutex` | async mutex with `lock()`/`try_lock()`; owner task id is tracked and a wait-for graph is maintained |
| `Semaphore` | async permits: `acquire()` future, `try_acquire()`, `available_permits()`, `add_permits(n)`, `close()` |
| `Notify` | one-to-many wakeup: `notify_one()`, `notify_waiters()`, `notified()` |
| `channel(capacity)` | bounded MPMC; `send()` awaits when full, `try_send`, `send_blocking(timeout)` |
| `unbounded()` | unbounded MPMC (still count-bounded by the task budget in practice) |
| `oneshot()` | single value, single consumer |

**Deadlock detection.** Async locks and channel waits record wait-for edges over
`TaskId` in a process-wide graph (`nexa_async::TaskId`, `current_task()`). When a
new edge would close a cycle, the waiter does not park: it fails with
`DeadlockReport { what, path }` (`task#1 -> task#2 -> task#1`) and the event is
counted in `AsyncStats::deadlocks_detected`. In other words the cycle is *broken*
with an error rather than debugged after the fact.

Two honest caveats: the graph only sees waits that go through `nexa-async`
primitives, so a wait inside a blocking-pool job (`std::sync::Mutex`) is
invisible; and a three-party cycle that would form through a *different* graph
instance is only detected when the participating waits use the same registry.

## Blocking work

`BlockingPool` with `BlockingConfig { max_threads (default 8), max_queued,
idle_timeout }`; idle threads exit after `idle_timeout` and the pool regrows.
`AsyncConfig::with_submit_timeout(d)` bounds how long a submission may wait for
queue space before returning `ErrorKind::ResourceLimit`. Use it for
filesystem/SQLite work; `nexa-platform` and `nexa-http` do exactly that for
database calls (the HTTP worker thread itself is already a blocking thread, so
the current server calls the pool's `with(..)`/`acquire()` path directly).

## Shutdown

```rust
let report = runtime.shutdown(Duration::from_secs(5));
report.tasks_completed; report.tasks_cancelled; report.stayed_alive; report.elapsed;
```

1. Refuse new spawns (`ErrorKind::Lifecycle`).
2. Cancel the root token (all children).
3. Drain the run queue until either every task finished or the grace window
   expires.
4. Stop the timer driver and join workers; remaining tasks are counted in
   `stayed_alive` and their futures are dropped.

`AsyncShutdownReport::is_clean()` is true only when nothing stayed alive. A
task that is blocked inside a non-async call (e.g. a synchronous `read` on a
socket without a deadline) can outlive the window — the runtime reports that
instead of pretending otherwise.

## Determinism and observability

* `stats() -> AsyncStats`, rendered as one line by `AsyncStats::render()`:
  `spawned`, `completed`, `cancelled`, `panicked`, `forced`, `polls`, `live`,
  `queued`, `queue_peak`, `timers_pending`, `deadlocks_detected` and the nested
  blocking-pool counters.
* `task_ids()` lists live tasks for leak hunts.
* `uptime()`, `live_tasks()`, `is_running()`, `root_token()`, `scope()`,
  `semaphore(n)`.

## Measured behaviour (this machine, 2 vCPU, release build)

`./target/release/nexa-bench async`:

| Scenario | Result |
| --- | --- |
| spawn + complete, 20 000 trivial tasks | 65 ms → ~307 k tasks/s |
| 5 000 tasks each awaiting a 2 ms sleep | 45 ms → ~112 k wakeups/s |
| shutdown afterwards | completed=25 000, cancelled=0, 1 ms |

The timer column is the interesting one: 5 000 concurrent 2 ms timers finishing
in 45 ms means the driver is batching deadlines rather than sleeping per timer.

## Limits (explicit)

* **No work stealing, no priority, no fairness guarantee.** A tight loop of
  cheap tasks can starve a long-polling task on the same worker.
* **No preemption.** Cancellation only lands at await points; a `block_on` future
  that never yields blocks its thread until it returns (`nexa-http`'s
  `TimeoutLayer` documents this and refuses requests that already exceeded the
  budget rather than pretending to interrupt them).
* **No `io_uring`/`epoll` reactor.** Socket readiness is not integrated: network
  I/O is blocking with deadlines (`nexa-net`), driven from pooled threads. See
  [Scope of Async Runtime](#scope-of-async-runtime) and ADR-0019.
* **Timers have millisecond granularity** and the driver sleeps to the nearest
  deadline; sub-millisecond precision is not promised.
* **No async trait objects for user code** beyond boxed futures (`BoxedTask`).
* **Stack size and per-task memory are not configurable.**
