# Async model — specification and implementation status

The accepted model is ADR-0011: compiler-lowered stackless future state machines,
lexical task scopes, hierarchical cooperative cancellation, and executor-decoupled
polling. Futures must not retain relocatable local borrows across suspension;
blocking FFI/syscalls belong on a dedicated blocking pool.

This is a specification, not an implemented runtime API. Inspection of the MIR,
codegen and runtime confirms there is currently no `Future`/`Poll` ABI, await
lowering, executor, timer wheel, cancellation token, channel, worker pool, or
blocking isolation. Consequently no claims are made for cancellation, deadlock
detection, fairness, or structured shutdown. Language behavior is unchanged.
