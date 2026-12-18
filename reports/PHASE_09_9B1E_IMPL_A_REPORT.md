# Nexa Phase 09 9B.1e-impl-a Report — Drop Fn Generation Capability

## 1. Executive Summary

Implemented the drop-function generation capability only: for every
monomorphized MIR type that `MirTypeArena::needs_drop` selects, the C11 emitter
now emits, alongside the existing typed `static void nx_drop_<id>(T *p)` helper,
an erased adapter

```c
static void nx_drop_<id>_void(void *v);
static void nx_drop_<id>_void(void *v) {
    if (v == NULL) return;
    nx_drop_<id>((T *)v);
}
```

with one forward declaration and one definition per monomorphized type per
translation unit (the existing `BTreeSet<MirTyId>` iteration is the
deduplication). No runtime, ABI, `UiStateSet`, `UiStateSlot`, `UiStateReplace`,
`UiStateWith`/`UiStateUpdate`, parser, sema, or HIR/MIR lowering change was made.
Non-Copy `State::set` remains rejected by the existing `E0920` Copy guard.

Step 0 (current drop emission analysis) was completed and committed **before**
any code change. Step 1 committed the emitter change; Step 2 committed 10 new
tests (emission, name collision, Copy exclusion, adapter idempotence across
components, a C-level ASan/UBSan/LSan correctness harness, an E0920 regression,
and a MIR-level incoming-move check). The workspace suite is **662 passed / 0
failed** (652 pre-existing + 10 new).

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

The requested capability (drop fn generation + tests) is complete and
committed. The documented limitation is in the handoff: the pre-existing Core
partial-move drop-flag defect found during the Step 0 probe (see §4.6) means
9B.1e-impl-b must bound `set` support rather than claim it for every incoming
operand shape. That defect is out of scope here (would need frozen-stage MIR
lowering changes) and does not affect drop-fn generation.

Prerequisite-input discrepancy recorded honestly: the session brief named
`reports/PHASE_09_9B1E_IMPL_REPORT.md` and commit `d3a81855` as committed
prerequisites. Neither exists in this repository or its remote (the repository
is a shallow clone at `dd7a2dd`, and `gh api .../commits/d3a81855` returns 422).
`docs/ui/DROP_GLUE_DESIGN.md` **is** present and was used as the authoritative
source for naming/shape; the baseline was verified at 652/0 as instructed. No
resolution from the missing Part A report was assumed beyond what the checked-in
design document states.

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- Toolchain provisioning: attempted and completed using the specified PyPI
  wheel download/extraction process (`arena-rust-toolchain[all]==1.97.0`,
  extracted to `/tmp/arena-rust-installed/prefix/bin`).
- `cargo build --offline -p nexa`: passed.
- `cargo test --workspace --lib --tests`: baseline **652 passed / 0 failed**
  before any change; **662 passed / 0 failed** after (61 test-result summaries).
- Baseline verified (652/0): **yes**.
- **Pre-existing flaky test observed (unrelated):** during repeated post-change
  full-suite runs, `runtime/nexa-http/tests/server.rs::concurrent_clients_are_all_served`
  failed once in four runs (`left: 79 / right: 80`, "every connection must be
  accounted for") and passed on the other three (662/0). `nexa-http` has no
  dependency on `nexa-codegen-c` and this session did not touch `runtime/` or
  `nexa-http`; it is a timing-sensitive concurrency test that is flaky
  independently of this change.
- `cargo clippy -p nexa-codegen-c --all-targets`: no new warnings from the added
  emitter code or the new test file (existing warnings unchanged).
- `rustfmt --check` on the new test file: clean. (`cargo fmt --all -- --check`
  reports pre-existing drift in `native_tests.rs` and older `emit.rs` regions;
  none of it is in code added by this session.)

## 4. Step 0 — Current Drop Emission Analysis

Written and committed before any code change (`eab75e9`).

### 4.1 How does drop work today for non-Copy types in ordinary code?

Drop is lowered by MIR, not ad hoc by codegen:

- `compiler/nexa-mir/src/lower.rs` (`emit_frame_cleanup`, ~1255–1300) walks each
  lexical scope's owned locals in **reverse declaration order** on scope exit.
  For each local with `ownership.needs_drop` it emits
  `StatementKind::Drop(Place::local(local))` and marks the local moved.
  Conditionally initialized locals use a per-local `drop_flags` Boolean temp;
  `take` parameters of drop-bearing types get a drop flag set to `true` in the
  prologue and are dropped on exit (`lower_fn_body`, ~1308).
- Scoped temporaries (`alloc_scoped_temp`, ~1107) carry a drop flag for
  conditional early-exit cleanup.
- At codegen, `compiler/nexa-codegen-c/src/emit.rs:1460–1467` (`emit_stmt`,
  `StatementKind::Drop(place)`) emits a call to the per-type helper:
  `nx_drop_<MirTyId>(&(<place expr>));`, re-checking `needs_drop(place_ty)`.

### 4.2 Is drop inline at each site, or is there already a per-type helper?

**A per-MIR-type helper already exists.** `emit.rs:884–893`
(`collect_drop_types`) iterates every interned MIR type, keeps those where
`MirTypeArena::needs_drop(tid)` is true (`compiler/nexa-mir/src/ir.rs:299–335`),
and returns them in `BTreeSet` order. `emit_program` (`emit.rs:845–866`) emits
forward declarations `static void nx_drop_<id>(T *p);` and definitions
`static void nx_drop_<id>(T *p) { ... }` via `emit_drop_helper`
(`emit.rs:1278–1405`).

The `id` is the interned **monomorphized** `MirTyId`. `MirTypeArena::intern`
(`ir.rs:122–130`) keys on the full `MirTy` (`Vec<I32>` ≠ `Vec<String>`), so
distinct monomorphizations get distinct ids and helper names with no collision.
The whole program is one C translation unit compiled with `-Wno-unused-function`
(`compiler/nexa-codegen/src/linker.rs:248`), so unused static helpers are legal.

Current per-type work (`emit_drop_helper`):

| MIR type | Emitted drop work |
| --- | --- |
| `String` | `nx_string_drop(p)` (frees `ptr`, zeroes `ptr/len/cap`). |
| `Vec<U>` | If `needs_drop(U)`: `for (i < p->len) nx_drop_U(&p->ptr[i]);`; then always `nx_free(p->ptr)` and zero `ptr/len/cap`. |
| `Box<U>` | If non-NULL: drop `*p` when `needs_drop(U)`, `nx_free(*p)`, `*p = NULL`. |
| `Shared<U>` | atomic refcount decrement; if last: drop inner `U` when `needs_drop(U)`, free header, `hdr = NULL`. |
| `Mutex<U>` | drop inner `U` when `needs_drop(U)`, free header, `hdr = NULL`. |
| `LockGuard<U>` | unlock header, `hdr = NULL`. |
| `[U; N]` | If `needs_drop(U) && N > 0`: drop each `data[i]`. |
| Tuple / Closure env | Drop each field with `needs_drop`. |
| Struct ADT | Call user `Drop` fn `(void)<mangled>(p)` when `drop_fn` is set; then drop each field with `needs_drop` in declaration order. |
| Enum ADT | `switch (p->tag)` over variants with drop-bearing fields. |

`needs_drop` (`ir.rs:299–335`) is structural: `String`, `Vec`, `Box`, `Shared`,
`LockGuard` true; `Mutex(inner)` recurses into `inner`; `Array`/`Tuple`/`Closure`
recurse; an `Adt` is true if it has a `drop_fn` or any field/variant field needs
drop; otherwise false. `is_copy` (`ir.rs:247–297`) is a separate predicate used
by the current `set` guard, not the drop predicate (`DROP_GLUE_DESIGN.md` Q1).

### 4.3 What `_drop_T` needs to do per type

- **String** → free the owned buffer via `nx_string_drop`.
- **Vec<U>** → drop each live element when `needs_drop(U)`, then always free the
  array buffer and zero `ptr/len/cap` (buffer free is needed even when `U` is
  Copy).
- **Struct with non-Copy field** → run a user `Drop` impl when present, then drop
  each drop-bearing field in declaration order.
- **Recursive cases** (`Vec<String>`, `Vec<MyStructWithString>`, nested structs,
  …) → already resolved by monomorphization: each helper calls the helper of its
  element/field's `MirTyId`.

### 4.4 Which types are in 9B.1e scope?

Per `DROP_GLUE_DESIGN.md` Q1 and the 9B.1d gate, the state-payload boundary is
`String`, `Vec<U>`, and owned structs with non-Copy fields (non-Copy enums
remain rejected by E0920). The implementation generates the adapter for **all
monomorphized MIR types where `needs_drop(T)` is true** (the exact set already
collected by `collect_drop_types`), not only for types reachable as a `State<T>`
payload. Rationale: the emitter already iterates this set; `DROP_GLUE_DESIGN.md`
Q1 specifies the predicate as MIR `needs_drop(T)` rather than payload
reachability; Q8 expects the helpers to be reused by teardown/clone glue later;
and the set is already deduplicated by `MirTyId`. Enum adapters are therefore
also emitted for `needs_drop` enum types, mirroring the typed enum helper; this
does **not** relax the E0920 non-Copy enum State gate (unchanged).

### 4.5 Implication for the capability implementation

Drop is already per-type at C level via `static void nx_drop_<id>(T *p)`. The
missing capability is the `void *`-erased callback entry point fixed by
`DROP_GLUE_DESIGN.md` Q4 (`void (*)(void *)`), produced as an adapter around the
existing typed helper without changing its ABI. For each type in
`collect_drop_types()`, emit `nx_drop_<id>_void(void *v)` with a forward
declaration and a definition alongside the typed helper. No codegen call site
changes in this session.

### 4.6 Step 0 probe of the incoming-move question (design Q5)

`lower_ui_operand` (`lower.rs:3950–3955`) lowers each UI call argument into a
fresh temporary and `read_place`s it back. `read_place` (`lower.rs:1406–1415`)
returns `Operand::Move` for a non-Copy type and calls `mark_moved` on the
source. Probes with the built CLI (server-profile component fixtures):

- `title.set(local_incoming)` (`local_incoming: String`):
  `_12 = move _9; _13 = rt::UiStateSet(copy _11, move _12)` and **no** source
  `drop` at exit — works.
- `title.set(String::from("bb"))` (temporary argument): `_10 = move _9; ...`
  with no source `drop` — works.
- `title.set(holder.name)` (move out of a field of a drop-bearing
  `Holder { name: String }`): `_13 = move _10.0; _14 = rt::UiStateSet(copy _12,
  move _13)` **and** `_11 = const true; ... drop(_10)` at exit. The container's
  drop flag is not cleared by the partial move, so the field is double-freed.
  Reproduced today on the existing `replace` path under ASan (double-free in
  `nx_string_drop` via `nx_drop_9` / `nx_drop_12`). This is a **pre-existing
  Core/MIR partial-move drop-flag defect**, independent of State; no frozen-stage
  change is permitted here.

Q5's "pointer to temp" default is **confirmed for plain owned locals and
temporaries**. A partial move out of a drop-bearing aggregate field is a
separate pre-existing defect that impl-b must bound (must not claim `set`
support for that operand shape). It does not block drop-fn generation because no
codegen site calls an adapter in this session and `set` stays Copy-only.

## 5. Step 1 — Drop Fn Generation

- **Files changed:**
  - `compiler/nexa-codegen-c/src/emit.rs` — added `drop_fn_name` and
    `emit_drop_fn` near `collect_drop_types` / `emit_drop_helper`; extended the
    drop-helper forward-declaration loop and the definitions loop in
    `emit_program` to also emit the erased adapter for each type in
    `collect_drop_types()`.
  - `docs/compiler/LOWERING.md` — one row in the name-mangling table documenting
    the new adapter naming.
- **Drop fn name convention (per `DROP_GLUE_DESIGN.md`):** the design fixes the
  callback type `typedef void (*nx_ui_drop_fn)(void *value)` (Q4) and says to
  "generate a `void *` adapter … rather than changing the existing typed
  `nx_drop_<id>` helper ABI" (Q2). The design does not prescribe a literal
  function-name string; the adapter follows the existing `nx_drop_<id>` scheme
  and is named `nx_drop_<MirTyId>_void`, e.g. `nx_drop_9_void` for `String`,
  `nx_drop_13_void` for `Vec<I32>`. Signature:
  `static void nx_drop_<id>_void(void *v)` — takes `void *`, returns early on
  NULL (matching the typed helper's `if (p == NULL) return;`), casts internally
  with `(T *)v`, and delegates to the typed helper.
- **"needs drop" predicate:** `MirTypeArena::needs_drop(tid)` via the existing
  `collect_drop_types()` — structural and monomorphization-specific, per
  `DROP_GLUE_DESIGN.md` Q1 (not `!is_copy`). Primitives and all-Copy structs get
  no adapter; `String`, `Vec<U>`, structs with non-Copy fields, custom-`Drop`
  types and `needs_drop` enums do.
- **Per-TU deduplication:** `collect_drop_types()` returns a deduplicated
  `BTreeSet<MirTyId>`-derived vector; each type is visited once per translation
  unit, so exactly one forward declaration and one definition are emitted per
  type regardless of how many `set`/`replace`/drop sites reference it.
- **Where emitted:** adapter forward declarations in
  `/* === Drop helper forward declarations === */` next to each typed helper's
  forward declaration; adapter definitions in
  `/* === Drop helper definitions === */` immediately after each typed helper's
  definition, before the specialized runtime helpers.
- **Incoming-move decision resolution:** Step 0 confirmed Q5's "pointer to
  temp" default works for plain owned locals and temporaries (MIR-level test
  `non_copy_set_operand_moves_local_and_suppresses_source_drop`). A partial-move
  operand out of a drop-bearing field is a pre-existing Core defect documented in
  §4.6 for impl-b to bound; it is not a blocker for drop-fn generation.
- **Commit hash:** `9adc5e433abb1b53748e5cf0dba659929b9b5def`
  (`feat(codegen): per-type drop fn generation (drop glue capability)`).

## 6. Step 2 — Tests

New test file: `compiler/nexa-codegen-c/tests/drop_fn_generation.rs` (10 tests).

- **Drop fn emission tests (String, Vec, struct, i32 no-drop, duplicate use): 5
  tests, all pass.**
  - `state_string_payload_emits_drop_adapter` — `State<String>` emits
    `nx_drop_<id>_void` once (declaration + definition) delegating to
    `nx_drop_<id>((nx_string *)v)`.
  - `state_vec_i32_payload_emits_drop_adapter` — `State<Vec<I32>>` emits the
    `Vec<I32>` adapter; the Copy `I32` element gets no adapter.
  - `state_struct_payload_emits_drop_adapter` — `State<Payload>` emits the struct
    adapter and its owned `String` field adapter; the struct helper calls
    `nx_drop_<String>(&p->f0)`.
  - `copy_i32_payload_emits_no_drop_adapter` — `State<I32>` (Copy) emits zero
    adapters.
  - `duplicate_state_string_uses_emit_adapter_once` — two components both using
    `State<String>` produce exactly one adapter declaration and one definition.
  - (Also `every_needs_drop_monomorphization_gets_exactly_one_adapter` — sweeps
    every interned MIR type across a mixed program: every `needs_drop` type has
    exactly one adapter, every non-drop type has none, and the definition count
    equals the `needs_drop` type count.)
- **Drop fn correctness (C-level, ASan/UBSan + LSan): 1 test, passes.**
  - `drop_adapters_free_string_vec_struct_and_are_leak_free` builds the emitted
    C plus a C harness that (a) drops a heap-allocated `String` via
    `nx_drop_<String>_void`, (b) drops a `Vec<I32>` with 2 elements, (c) drops a
    `Vec<String>` with 2 heap strings, (d) drops a `Payload { name: String, count:
    I32 }` struct, and (e) calls every adapter with `NULL`. Compiled with
    `-fsanitize=address,undefined` and run with
    `ASAN_OPTIONS=detect_leaks=1:halt_on_error=1` (leak checking ON — the harness
    never touches the UI arena). Asserts exit 0 and exact output showing
    each helper zeroed its owned pointers. A leak or double-free fails this test.
- **Regression: all 652 pre-existing tests pass: yes.** Full workspace `cargo
  test --workspace --lib --tests` after Step 2: **662 passed / 0 failed** across
  61 summaries.
- **V-01 unchanged: yes.** `v01_toggle_end_to_end_dumps_tree` and
  `v01_toggle_compact` pass.
- **9B.1a/b/c/d unchanged: yes.** `state_i32_get_set_replace_copy_payload_works`,
  `option_string_get_set_update_keep_existing_copy_guards`,
  `string_replace_and_with_emit_after_copy_guard_restriction`,
  `vec_i32_replace_and_with_emit_after_copy_guard_restriction`,
  `struct_string_replace_and_with_emit_after_copy_guard_restriction`,
  `string_replace_and_with_are_sanitized`,
  `vec_i32_replace_and_with_are_sanitized`,
  `struct_replace_and_with_are_sanitized` all pass.
- **`set` non-Copy still E0920: yes.** Pre-existing
  `state_string_set_non_copy_payload_rejected_at_codegen` and
  `state_vec_i32_set_non_copy_payload_rejected_at_codegen` pass, plus new
  `non_copy_set_remains_rejected_after_drop_fn_generation` asserting the exact
  E0920 Codegen diagnostic `State<T>::set requires a Copy payload; T = String is
  not Copy`.
- **Drop fn name collision test: passes.**
  `distinct_vec_monomorphizations_get_distinct_adapter_names` — `Vec<I32>` and
  `Vec<String>` in one program get distinct type ids and distinct adapter names
  (`nx_drop_<vi>_void` ≠ `nx_drop_<vs>_void`), both emitted once; the
  `Vec<String>` helper drops elements while `Vec<I32>` does not.
- **MIR incoming-move check: passes.**
  `non_copy_set_operand_moves_local_and_suppresses_source_drop` inspects the MIR
  directly (stopping before the rejecting codegen pass): the `UiStateSet` value
  operand is `Operand::Move`, and the moved source local `incoming` has no
  `StatementKind::Drop` at lexical exit.
- **Total new tests:** 10.
- **Total workspace (before → after):** 652 → 662.
- **Commit hash:** `b2323fa8e1e5775525c2eddd5f5b96be7fa4e469`
  (`test(codegen): drop fn emission and correctness tests`).

## 7. Spec Corrections Made

- `docs/compiler/LOWERING.md` — added one row to the **Name mangling** table for
  the erased per-type drop adapter `nx_drop_<id>_void(void *)`. This is an
  addition documenting the implemented name, not a correction of an existing
  rule. No normative language/State spec was changed.

## 8. Commits Created

1. `eab75e9707c3f8cbbba87109f162086402ae13b0` —
   `docs(report): 9B.1e-impl-a Step 0 current drop emission analysis` —
   `reports/PHASE_09_9B1E_IMPL_A_REPORT.md` (Step 0 only).
2. `9adc5e433abb1b53748e5cf0dba659929b9b5def` —
   `feat(codegen): per-type drop fn generation (drop glue capability)` —
   `compiler/nexa-codegen-c/src/emit.rs`, `docs/compiler/LOWERING.md`.
3. `b2323fa8e1e5775525c2eddd5f5b96be7fa4e469` —
   `test(codegen): drop fn emission and correctness tests` —
   `compiler/nexa-codegen-c/tests/drop_fn_generation.rs`.
4. Report-finalization commit (this file) — SHA reported in the final handoff,
   since a commit cannot embed its own stable hash.

No runtime, ABI, MIR, sema, HIR, or parser file was touched.

## 9. What Was NOT Done

- No slot ABI change (no `drop_fn` field, no `nx_ui_state_slot_with_drop`, no
  `nx_ui_state_write_drop`, no `initialized` bit) — belongs to 9B.1e-impl-b.
- `UiStateSlot` / `UiStateSet` / `UiStateReplace` / `UiStateWith` /
  `UiStateUpdate` emission unchanged; `set` remains Copy-only (E0920).
- No runtime change (`runtime/nexa-ui/nxr_ui.{h,c}` untouched).
- Non-Copy `set` codegen, non-Copy `set` tests, and runtime ABI docs — impl-b.
- No `update`/`get_clone` non-Copy work (9B.1g / 9B.1f).
- Did not resolve OQ-UI-18 or OQ-UI-16.
- Did not fix the pre-existing Core partial-move drop-flag double-free (§4.6) —
  it requires frozen MIR lowering changes.
- Did not add an adapter for a type whose `needs_drop` is false (deliberate, per
  Q1).

## 10. Remaining Open Items for 9B.1e-impl-b

- **Is drop fn generation ready and tested?** **Yes.** For every monomorphized
  MIR type `T` with `needs_drop(T)`, the generated C contains
  `static void nx_drop_<MirTyId>_void(void *v)` (declaration and definition).
- **Exact fn name(s) to pass to the slot ABI:** `nx_drop_<MirTyId>_void`, e.g.
  `nx_drop_9_void` for `String`, `nx_drop_13_void` for `Vec<I32>`,
  `nx_drop_19_void` for a struct `Payload`. The `<MirTyId>` is the interned
  payload `MirTyId` recovered at `UiStateSlot` from the init closure's return
  type (`cl.ret_ty`) — the same type codegen already uses for `sizeof(<retc>)`
  in `RuntimeOp::UiStateSlot` (`emit.rs:2000–2033`). It matches the
  `nx_ui_drop_fn` `void (*)(void *)` shape from `DROP_GLUE_DESIGN.md` Q4 and is
  unique per monomorphized type (required by Q6 concern 3).
- **Limitations impl-b must know:**
  1. The adapter is emitted only for `needs_drop(T)`; for a Copy/no-drop payload
     there is no adapter — impl-b must keep those on the legacy raw-write path.
  2. The `Mutex<T>` `needs_drop`/allocated-header discrepancy from the design
     (Q1) is unchanged; do not rely on the adapter for `Mutex` payloads.
  3. The pre-existing Core partial-move drop-flag double-free (§4.6): moving a
     field out of a drop-bearing aggregate into `set` double-frees via the
     container's drop flag. impl-b must not claim support for that operand shape
     and should keep tests to plain owned locals/temporaries until Core is fixed.
  4. No adapter is referenced yet, so `nx_drop_<id>_void` is an unused static
     function in every current TU (covered by `-Wno-unused-function`).
  5. Old/new drop ordering, State teardown, drop-time reentrancy, and the Rust
     runtime mirror remain the design's open questions; this session did not
     resolve them.
- **Is 9B.1e-impl-b UNBLOCKED or BLOCKED?** The **drop-fn-generation
  prerequisite is UNBLOCKED** (capability ready and tested). Wiring it into
  `set` is **BLOCKED** on the design's open decisions (drop ordering, State
  teardown, drop-time reentrancy, `Mutex<T>` classification) and on bounding the
  partial-move operand defect, per `DROP_GLUE_DESIGN.md` "Open questions that
  gate implementation." impl-b can proceed with slot ABI/registration and
  `initialize`-guarded drop-aware write for the confirmed plain-local/temporary
  operands, but must keep the normative-ordering/teardown/reentrancy and
  partial-move boundaries explicit.

## 11. Next Session Handoff (9B.1e-impl-b)

- **Recommended first task:** re-verify baseline (652/0 in the pre-9B.1e tree,
  662/0 with this session), then add the additive slot drop metadata and
  drop-aware write in `runtime/nexa-ui/nxr_ui.{h,c}` (per `DROP_GLUE_DESIGN.md`
  Q4/Q5) — `nx_ui_state_slot_with_drop` storing
  `drop_fn = nx_drop_<id>_void` from `UiStateSlot`, an `initialized` bit distinct
  from `fresh`, and `nx_ui_state_write_drop` that drops the old value only when
  initialized and only for `needs_drop(T)`, keeping `nx_ui_state_write` raw and
  `UiStateReplace` on the no-drop transfer path. Then relax the `UiStateSet`
  Copy guard only for the confirmed operand shapes.
- **Reminders:** re-provision Rust 1.97.0 if absent; verify the baseline count by
  running the commands; confirm by file content that the adapter name is
  `nx_drop_<MirTyId>_void` in `emit.rs`; do not remove the E0920 non-Copy enum
  gate; do not change `nx_ui_state_write`'s signature; do not touch
  parser/sema/HIR/MIR lowering; do not resolve OQ-UI-18/OQ-UI-16; do not start
  9B.1f/9B.1g.

## 12. Final Honest Assessment

The drop-fn capability is implemented as specified in `DROP_GLUE_DESIGN.md` Q4's
callback shape, is emitted once per monomorphized `needs_drop` type per TU, and
is covered by 10 new tests including a leak-checked ASan/UBSan C harness and an
E0920 regression. No runtime, ABI, or State-operation codegen changed, and
non-Copy `set` is still rejected. The full workspace is green at 662/0.

The honest caveats are: (0) one unrelated pre-existing flaky test
(`nexa-http::concurrent_clients_are_all_served`) failed once in four full-suite
runs; the other runs were 662/0 and `nexa-http` has no dependency on the changed
crate; (1) the prerequisite `PHASE_09_9B1E_IMPL_REPORT.md` and
commit `d3a81855` referenced by the brief are not present in the repository, so
Part A's five resolutions were not read and only `DROP_GLUE_DESIGN.md` was used;
(2) the Step 0 probe surfaced a pre-existing Core partial-move drop-flag
double-free that is outside this session's freeze boundary and must bound
impl-b's `set` claim; and (3) the design's own open questions (drop ordering,
teardown, drop-time reentrancy, `Mutex<T>` classification) are untouched, so
`set` wiring remains gated on them. Drop-fn generation itself is complete and
independently tested.
