# Nexa Memory and Resource Model

**Normative basis:** ADR-0004 v2. Nexa is GC-free with move semantics, lexical RAII and scoped borrow checking. These are language guarantees; Phase 04 must implement/validate them with control-flow analysis.

## 1. Values, places, copy and move

A place is a named binding, field, index, or dereference. `Copy` is compiler-known/derived only for values with no ownership-bearing resources and trivial bitwise duplication (unit, Bool, Char, fixed-width numbers, raw pointers inside unsafe, tuples/arrays of Copy types, explicitly derived eligible records). `String`, `Vec`, files, handles, and user types with non-Copy fields are non-Copy. Reading a Copy place copies; consuming a non-Copy place moves it and marks it uninitialized on that control-flow path. Use after move or partial move fails; moving out of a type with custom Drop is prohibited unless through explicit `take` API. Branch joins require each use to be initialized on every incoming edge; loops are analyzed to fixed point.

Function arguments: `borrow` (default) creates shared, call-scoped view; `mut` creates exclusive view; `take` transfers owner. Return values are owned by default. Return-borrow elision accepts a borrow derived from exactly one input borrow; with multiple candidate inputs, caller must return owned value (explicit region parameters are deferred). Borrow of a local cannot escape. `view(owner)` iterator/slice handles are second-class, non-Copy, non-Send/Sync and cannot be stored in owned general structs or outlive owner.

### 1.1 Enum pattern matches: verified P0.1 boundary (ADR-0034)

For the tested enum-match cases, a borrowed scrutinee keeps its origin and
mode through nested enum, tuple, and struct payload patterns. Non-Copy
bindings become scoped shared/mutable views; Copy payloads are copied. An
explicit conversion of a borrowed payload into an owned binding or return is
rejected with E0201. For an owned, drop-needing scrutinee, guards observe
borrowed bindings first and owned bindings are committed only on a successful
guard edge. A selected arm transfers bound paths and drops wildcard, omitted,
and partial-pattern remainders exactly once.

MIR's P0.1 proof is limited to statically selected enum payload paths guarded
by a matching discriminant proof. It rejects borrowed enum payload moves,
projected enum access without that proof, branch-inconsistent path moves, and
unsupported dynamic-index enum payload moves. No HIR/MIR schema change was
made. This is not a general partial-move/reinitialization proof: non-enum
partial moves, general dynamic-index/dereference overlap, reassignment through
projections, and user-`Drop` partial moves remain outside the verified P0.1
contract. State-operation enum/partial-move E0920 gates remain in place; see
`docs/release/KNOWN_LIMITATIONS.md` and ADR-0034. Phase 13A (ADR-0047,
2026-12-27) widened the differential-test coverage of this contract to nested
enum-in-enum remainder shapes (binding arm, inner/outer wildcard, guarded
nesting) without changing this contract, the path proof, any gate, or this
section's normative content; see
`reports/PHASE_13_13A_IMPL_1_REPORT.md`.
Phase 13A-impl-2 (ADR-0048, 2026-12-27) additionally verified static
projected reinitialization: a write that covers a consumed static path (an
identical field path, or a whole-local root overwrite) reinitializes it
instead of being rejected, the still-owned remainder is dropped before the
store, and the path may be used and dropped normally afterwards. Partial
overlaps, dynamic-index/dereference/`VariantField` shapes, user-`Drop`
aggregate containers and read-after-move remain rejected; branch joins keep
the conservative union rule. This widens only the write-overlap rule; no
normative text above or §4 was changed; see
`reports/PHASE_13_13A_IMPL_2_REPORT.md`.

## 2. Borrowing and exclusivity

At any point a place has either any number of immutable borrows OR one mutable borrow, never both. Overlapping projections conflict; proven-disjoint fields may be borrowed independently. Index projections are conservatively overlapping except compiler-proven constants or audited `split_at_mut` producing paired views that lock the parent until both end. Reborrow shortens scope; `mut T` may reborrow as `borrow T`. No shared mutable alias in safe code without an interior-mutability cell.

A borrow's region is inferred from lexical/control-flow use and cannot escape its origin. NLL-style last-use shortening is allowed but observable only through acceptance of programs that meet the exclusivity rules; implementations must not accept an escaping borrow. Diagnostics should show origin and conflicting use.

Valid:
```nx
let mut name = String::from("Nexa")
let view = name.as_str()
print(view)
name.push_str("!") // view's last use precedes mutation
```
Invalid: mutate `name` while `view` is live and subsequently used; return a borrow of a local; keep `view(owner)` past owner destruction.

## 3. Heap, stack, shared ownership

Small fixed-size values may be stack-allocated, but allocation placement is not observable except through FFI/repr and documented profile constraints. `Box<T>` uniquely owns heap allocation. `Vec<T>`, `String` own buffers. `Shared<T>` is atomic shared ownership and `LocalShared<T>` is single-threaded non-atomic shared ownership; neither permits mutation of `T` without a cell. `Weak<T>` breaks cycles. `Arena<T>` ties allocations to explicit arena lifetime and invalidates all arena references on arena drop. Strong reference cycles may leak; `W0420` warns when compiler detects a type graph cycle; this lint is not a soundness guarantee.

Interior mutability: `RefCell<T>`/`LocalCell<T>` checks dynamic borrow exclusivity and abort-panics on violation, is `!Sync`; `Mutex<T>` provides synchronized access, poisoning is not used (panic aborts), lock acquisition is Result-based only for timeout/poison-free runtime failure. Atomics expose only operations defined by the library memory-order contract and require target support. `Shared<T>` mutation must go through one of these primitives.

## 4. Drop, RAII, defer, panic

Initialized locals drop at lexical exit in reverse initialization order, including exits through return, `?`, break and continue. Struct fields drop in declaration order (first field first); array elements drop in increasing index order. Implementations must follow this order. `Drop::drop(borrow mut self)` runs once. Destructors are non-failing, non-unwinding; panic abort means no guaranteed cleanup after panic. `defer` runs LIFO before locals drop. Resource APIs must be RAII; explicit `close` may report error and consumes handle, while implicit Drop is best-effort/non-failing. Linked/tree containers must use iterative destruction where recursion can scale with user input (ADR-0004).

## 5. Async and pinning

Default async futures are relocatable; no raw local borrow may remain stored across `.await` (`E0420`). Reborrow after await or store owned values/indices/handles. Self-referential future requires explicit `#[pin]` / `PinFuture` API; after first poll it is `!Move`, and moving it is rejected (`E0421`). Async tasks own captures unless task API explicitly scopes borrowed data; borrowed future may not outlive borrow.

## 6. FFI and unsafe boundary

Raw pointers `*const T`, `*mut T` may be formed/dereferenced only in `unsafe` blocks; raw pointer types are not null-safe references and may be null at boundary. Unsafe obligations: validity/alignment, initialized memory, aliasing/exclusivity, lifetime, provenance, thread-safety, layout and call ABI. Compiler does not prove these obligations. A safe function wrapping unsafe must uphold them for all safe callers. `extern "C"` calls are unsafe absent generated audited wrapper; no panic/unwind may cross boundary. Foreign object ownership must be specified as `borrow`, `take`, or `copy` in NIDL; borrowed foreign objects cannot outlive foreign owner. Dynamic library loading is explicitly unsafe and opt-in. No direct C++ ABI promises.

## 7. Soundness and costs

The selected approach avoids tracing pauses and hidden allocator/runtime requirements and supports native C ABI. Costs include borrow-checker complexity, explicit sharing/cells, possible reference cycles, and additional annotations in difficult APIs. Safe code must be data-race-free and use-after-free-free assuming compiler soundness and correct unsafe/FFI contracts. This document does not claim formal proof: Phase 04 requires MIR-based move/borrow checker tests, differential backend tests, fuzzing and audit of unsafe primitives.
