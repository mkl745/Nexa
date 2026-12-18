# Nexa Phase 09 9B.1e-impl-a Report — Drop Fn Generation Capability

## 1. Executive Summary

Session in progress. Step 0 (current drop emission analysis) is complete and
committed before any code change. Step 1 (drop fn generation), Step 2 (tests),
and Step 3 (final report) follow in separate commits on this branch.

## 2. Session Status

INCOMPLETE (Step 0 committed; Steps 1–3 pending in this session)

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- Toolchain provisioning: attempted and completed using the specified PyPI
  wheel download/extraction process (`/tmp/arena-rust-installed/prefix/bin`).
- `cargo build --offline -p nexa`: passed.
- `cargo test --workspace --lib --tests`: **652 passed / 0 failed** (aggregated
  over all test-result summaries; `tail -5` shows only the last harness).
- Baseline verified (652/0): **yes**.

## 4. Step 0 — Current Drop Emission Analysis

This section was written and committed **before any code change**, per the
task's mandatory Step 0 ordering.

### 4.1 How does drop work today for non-Copy types in ordinary code?

Drop is lowered by MIR, not by codegen ad hoc:

- `compiler/nexa-mir/src/lower.rs` (`emit_frame_cleanup`, ~1255–1300) walks each
  lexical scope's owned locals in **reverse declaration order** on scope exit
  (normal fallthrough, `return`, `break`, `continue`). For every local whose
  `ownership.needs_drop` is true it emits `StatementKind::Drop(Place::local(local))`
  and marks the local moved. Locals whose init is conditional use a per-local
  `drop_flags` Boolean temp (`LocalInit::MaybeInit`) so the `Drop` runs only when
  the flag is true. `take` parameters of drop-bearing types get a drop flag set
  to `true` in the prologue and are dropped on exit (`lower_fn_body`, ~1308).
- Scoped temporaries (`alloc_scoped_temp`, ~1107) are allocated with a drop flag
  so early-exit cleanup is conditional.
- At codegen, `compiler/nexa-codegen-c/src/emit.rs:1460–1467`
  (`emit_stmt`, `StatementKind::Drop(place)`) emits a call to the per-type
  helper:

  ```c
  nx_drop_<MirTyId>(&(<place expr>));
  ```

  It re-checks `needs_drop(place_ty)` and skips the call otherwise.

### 4.2 Is drop inline at each site, or is there already a per-type helper?

**A per-MIR-type helper already exists.** `emit.rs:884–893`
(`collect_drop_types`) iterates every interned MIR type (`0..types().len()`),
keeps those where `MirTypeArena::needs_drop(tid)` is true (`compiler/nexa-mir/src/ir.rs:299–335`),
stores them in `self.drop_helpers`, and returns them as a `BTreeSet`-ordered
vector. `emit_program` (`emit.rs:845–866`) then:

1. emits forward declarations `static void nx_drop_<id>(CTy *p);` in the
   `/* === Drop helper forward declarations === */` block;
2. emits definitions `static void nx_drop_<id>(CTy *p) { ... }` in the
   `/* === Drop helper definitions === */` block via `emit_drop_helper`
   (`emit.rs:1278–1405`).

The `id` is the interned **monomorphized** `MirTyId`. Because `MirTypeArena::intern`
(`ir.rs:122–130`) keys on the full `MirTy` value (`Vec<I32>` ≠ `Vec<String>`),
two distinct monomorphizations get distinct type ids and therefore distinct
helper names — no collision and no name-based mangling is needed. The program is
emitted as a single C translation unit and compiled with `-Wno-unused-function`
(`compiler/nexa-codegen/src/linker.rs:248`), so unused static helpers are legal.

What the existing helper emits per type (`emit_drop_helper`):

| MIR type | Emitted drop work |
| --- | --- |
| `String` | `nx_string_drop(p)` (`nxr_core.c` frees `ptr`, zeroes `ptr/len/cap`). |
| `Vec<U>` | If `needs_drop(U)`: `for (i < p->len) nx_drop_U(&p->ptr[i]);`; then always `nx_free(p->ptr)` and zero `ptr/len/cap`. |
| `Box<U>` | If `*p != NULL`: drop `*p` when `needs_drop(U)`, then `nx_free(*p)`, `*p = NULL`. |
| `Shared<U>` | atomic refcount decrement; if last: drop inner `U` when `needs_drop(U)`, free header, `hdr = NULL`. |
| `Mutex<U>` | drop inner `U` when `needs_drop(U)`, free header, `hdr = NULL`. |
| `LockGuard<U>` | unlock header, `hdr = NULL`. |
| `[U; N]` | If `needs_drop(U) && N > 0`: drop each `data[i]`. |
| Tuple | Drop each field with `needs_drop`. |
| Closure env | Drop each captured env field with `needs_drop`. |
| Struct ADT | If `adt.drop_fn` is set, call the user `Drop` fn `(void)<mangled>(p)`; then drop each field with `needs_drop` **in declaration order**. |
| Enum ADT | `switch (p->tag)` over variants that have drop-bearing fields; drop that variant's fields. |

`needs_drop` (`ir.rs:299–335`) is the structural predicate: `String`, `Vec`,
`Box`, `Shared`, `LockGuard` are true; `Mutex(inner)` recurses into `inner`;
`Array`/`Tuple`/`Closure` recurse through members; an `Adt` is true if it has a
`drop_fn` or any field/variant field needs drop; everything else false.
`is_copy` (`ir.rs:247–297`) is a separate predicate used by the current `set`
guard and is *not* the drop predicate (per `DROP_GLUE_DESIGN.md` Q1).

### 4.3 What `_drop_T` needs to do per type

From the existing helper generation and `DROP_GLUE_DESIGN.md` Q1:

- **String** → free the owned buffer via `nx_string_drop`. (Current helper does
  exactly this.)
- **Vec<U>** → if `needs_drop(U)`, drop each live element in order, then always
  free the array buffer and zero `ptr/len/cap` (array free is needed even when
  `U` is Copy).
- **Struct with non-Copy field** → run a user `Drop` impl when present, then drop
  each drop-bearing field in declaration order.
- **Recursive cases** (`Vec<String>`, `Vec<MyStructWithString>`, nested structs,
  etc.) → handled automatically because each per-type helper calls the helper of
  its element/field's `MirTyId`; the MIR type arena is monomorphized so the
  whole recursion is already resolved.

### 4.4 Which types are in 9B.1e scope?

Per `DROP_GLUE_DESIGN.md` Q1 and the 9B.1d gate: the state-payload boundary is
`String`, `Vec<U>`, and owned structs with non-Copy fields (no non-Copy enums;
`Option`/`Result` and user enums remain rejected by the E0920 gate).

The implementation choice for this session is to generate the drop fn for **all
monomorphized MIR types where `needs_drop(T)` is true** (the exact set already
collected by `collect_drop_types`), not only for types currently reachable as a
`State<T>` payload. Rationale:

- `emit.rs` already iterates exactly this set to emit the typed helpers; adding
  the erased `void *` adapter next to each typed helper is a single loop, no new
  traversal, and no dependence on which types happen to reach a state payload.
- `DROP_GLUE_DESIGN.md` Q1 specifies the predicate as MIR `needs_drop(T)`, not
  payload-reachability; Q8 notes the same helpers will be reused by teardown and
  clone glue later. Generating them once per TU keeps that reuse free.
- The set is deduplicated by `MirTyId`, so the extra adapters cost only static
  unused functions when a type is not used as a payload (`-Wno-unused-function`
  is already in the C compile flags).

Enum adapters are therefore also emitted for `needs_drop` enum types, mirroring
the existing typed enum helper; this does **not** relax the E0920 non-Copy enum
State gate (unchanged in this session).

### 4.5 Implication for the capability implementation

Drop is already per-type at the C level via `static void nx_drop_<id>(T *p)`.
The missing capability is not "extract inline drop"; it is a
`void *`-erased entry point per monomorphized type with the callback signature
`DROP_GLUE_DESIGN.md` Q4 fixes (`typedef void (*nx_ui_drop_fn)(void *value)`,
which the design says should be produced by an adapter around the existing
typed helper rather than by changing the typed helper's ABI). Concretely, for
each `MirTyId` in `collect_drop_types()` the emitter must additionally produce:

```c
static void nx_drop_<id>_void(void *v) {
    if (v == NULL) return;
    nx_drop_<id>((CTy *)v);
}
```

with a forward declaration in the drop-helper forward-declaration block and the
definition alongside the typed helper. One per monomorphized type per TU (the
`BTreeSet<MirTyId>` iteration is already the deduplication). No codegen call
site changes in this session: `UiStateSet` stays Copy-only, `UiStateSlot` /
`UiStateReplace` / `UiStateWith` / `UiStateUpdate` are untouched.

### 4.6 Step 0 probe of the incoming-move question (design Q5)

`lower_ui_operand` (`compiler/nexa-mir/src/lower.rs:3950–3955`) lowers each UI
call argument into a fresh temporary and then `read_place`s it back. Because
`read_place` (`lower.rs:1406–1415`) returns `Operand::Move` for a non-Copy type
and calls `mark_moved` on the source local, ownership is transferred. Probes run
with the built `nexa` CLI on server-profile component fixtures:

- `title.set(local_incoming)` where `local_incoming: String`:
  `_12 = move _9; _13 = rt::UiStateSet(copy _11, move _12)`; at scope exit there
  is **no** `drop(_9)` or `drop(_12)` (only `StorageDead`). Source cleanup is
  suppressed and the operand is a moved local — the Q5 "pointer to temp" form
  works for this case.
- `title.set(String::from("bb"))` (temporary argument):
  `_9 = rt::StringFromStr(...); _10 = move _9; _11 = rt::UiStateSet(copy _8, move _10)`
  with no source `drop` — works.
- `title.set(holder.name)` (move out of a field of a drop-bearing `Holder { name: String }`):
  `_13 = move _10.0; _14 = rt::UiStateSet(copy _12, move _13)` **and**
  `_11 = const true; ... drop(_10)` at scope exit. The container's drop flag is
  not cleared by the partial move, so the moved-old `String` in the container is
  double-freed. Reproduced today on the existing `replace` path under ASan
  (`report`: double-free in `nx_string_drop` from `nx_drop_9` / `nx_drop_12`).
  This is a **pre-existing Core/mir partial-move drop-flag defect**, independent
  of State and out of scope here (no MIR/lowering changes permitted).

Conclusion: Q5's "pointer to temp" default is **confirmed for plain owned locals
and temporaries**; a partial move out of a drop-bearing aggregate field is a
separate pre-existing Core defect that impl-b must bound (must not claim `set`
support for partial-move operands). It does **not** block drop fn generation,
because no codegen site calls an adapter in this session and `set` stays
Copy-only.

## 5. Step 1 — Drop Fn Generation

Pending.

## 6. Step 2 — Tests

Pending.

## 7. Spec Corrections Made

None.

## 8. Commits Created

- Step 0 report commit (this file with §4). Exact SHA reported in the final
  handoff.

## 9. What Was NOT Done

- Step 1 codegen change, Step 2 tests, Step 3 final report (pending in this
  session).

## 10. Remaining Open Items for 9B.1e-impl-b

To be completed in Step 3.

## 11. Next Session Handoff (9B.1e-impl-b)

To be completed in Step 3.

## 12. Final Honest Assessment

Step 0 analysis is complete and grounded in the code and in live probes. Steps
1–3 remain.
