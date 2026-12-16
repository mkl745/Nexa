# Nexa Concurrency and Async Model

**Authority:** ADR-0011 and ADR-0004 v2. Async-2027 is specified here; runtime support begins in Phase 8 and is not implied by Core/MVP 1.

## 1. Core and async boundary

Core functions execute synchronously. Calling a synchronous function never creates a thread or schedules work. `async fn f(...) -> T` constructs a lazy `Future<T>`; its body starts when polled. `await` polls/parks through the active executor, propagates cancellation, and is only legal in async context. Async syntax is parsed in every mode but feature-gated unless package/runtime profile includes `async`.

Future is the generic trait `Future<T> { fn poll(mut self, cx: mut Context) -> Poll<T>; }` (no associated `Output` type); `Poll<T>` is `Pending | Ready(T)`. `Pending` must arrange a wake when progress is possible. A future may be polled repeatedly after Pending; after Ready it must not be polled again (runtime violation aborts). The core language specifies no executor or thread count. `nxr-async` supplies executor, timers and I/O drivers per profile.

## 2. Task scopes, spawning and cancellation

Spawn is available only inside a `TaskScope`. A scope owns child handles and hierarchical cancellation token. On normal scope exit, children are joined; on early exit/drop, cancellation is requested for all descendants, then children are drained before parent returns. Cancellation is cooperative: awaits and library operations observe token; synchronous CPU loops must call/check cancellation explicitly. Cancellation is distinct from `Result` failure and panic; library task join returns `Result<T, JoinError>` including cancelled/panicked/failed outcomes where panic isolation is explicitly provided by runtime worker process. Language panic itself aborts process by default; no catch.

Detached tasks are not in v0.1. Runtime shutdown cancels root scopes and drains them within configured deadline; forced process termination is permitted only at host policy boundary and is not language-level cleanup guarantee.

## 3. Threads, Send/Sync, data races

OS threads are explicit library APIs. A value transferred to another thread must satisfy `Send`; shared across threads must satisfy `Sync`, and mutable access must use Mutex/Atomic or ownership transfer. Traits are compiler marker traits; automatic derivation follows all contained fields. `LocalShared`, `RefCell`, and thread-affine values are `!Send`/`!Sync`. No implicit `Send` coercion. Safe code cannot create data races. Atomics use specified `Relaxed`, `Acquire`, `Release`, `AcqRel`, `SeqCst` orderings; invalid combinations are rejected, not silently strengthened (library API contracts define operation-specific allowed set).

## 4. Channels, locks, blocking

`nxr-async` first release defines bounded MPSC channels with explicit capacity, `send`/`recv` async operations, close semantics (drain buffered messages, then return closed error), and cancellation. SPSC and broadcast are later expansion. Mutex lock is async only when using async mutex; std mutex is blocking and MUST NOT be held across `.await`. Blocking filesystem/DNS/CPU APIs must be clearly named or documented and may be offloaded with `spawn_blocking`; blocking on single-thread executor is forbidden unless runtime explicitly allows and documents deadlock behavior. No automatic blocking detection is claimed in v0.1.

## 5. Borrowing over await and pinning

Relocatable futures cannot retain raw local borrows over await (`E0420`), per ADR-0004. Owned captures are default for spawned tasks. Scoped non-spawned future may borrow inputs if lifetime stays within scope and no borrow is held across suspension. `PinFuture` opt-in is immovable after first poll; cancellation still drops it in place before scope exit. Platform event callbacks that are thread-affine must use a declared executor/dispatcher and cannot be invoked from arbitrary worker threads.

## 6. Executor interaction and platform/FFI callbacks

Executor is runtime-decoupled from language. A future is driven by whichever executor polls it; futures must not assume thread affinity unless type/API contract says so. Android UI main-thread APIs are `!Send` and require UI dispatcher; network, DB, filesystem and heavy JNI work must not block UI thread. FFI callbacks are synchronous unless a NIDL interface explicitly represents future/stream. Callback must not retain borrowed pointer past call; callback cannot unwind/panic across ABI; async callback adapters own/copy inputs and marshal onto designated executor. Cancellation crossing FFI is explicit token/handle, never implicit thread abort.

## 7. Determinism and safety

Evaluation order inside each task is specified left-to-right; inter-task scheduling order is nondeterministic unless synchronization establishes order. Data-race freedom does not imply deterministic interleavings. Shared mutation must be synchronized. Deadlocks/starvation/resource exhaustion are runtime/program failures, not UB; runtime reports diagnostics where possible. Clock, random and I/O are nondeterministic effects and injected mocks are required for deterministic tests.

## 8. Validity examples

Valid Async-2027:
```nx
async fn read_count(path: borrow Path) -> Result<I32, IoError> {
    let data = fs::read_to_string(path).await?
    parse_i32(data.as_str())
}
async fn run(scope: borrow TaskScope) -> Result<(), JoinError> {
    let task = scope.spawn(async { 7 })
    assert(task.await? == 7)
    Ok(())
}
```
Invalid: `await` in sync function (E0601); spawn outside scope (E0602); send `LocalShared<T>` between threads (E0603); hold non-pinned local borrow across await (E0420); move polled pinned future (E0421); block on UI executor API (profile diagnostic).

## 9. First release and expansion

Phase 8 first release: stackless async/await, structured scopes/cancellation, executor contract, bounded MPSC, timer, async mutex and blocking pool; no detached task or green-thread stack. Later: select/join combinators, SPSC/broadcast, work-stealing executor tuning, IOCP/kqueue parity, atomics beyond guaranteed target baseline. Every runtime profile declares actual support; compiler must not silently substitute synchronous behavior.
