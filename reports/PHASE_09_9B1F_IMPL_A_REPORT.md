# Nexa Phase 09 9B.1f-impl-a Report — Clone Fn Generation Capability

## 1. Executive Summary

This session added the **clone glue capability** only: for every monomorphized
MIR type that owns a resource and that this session can clone soundly, the C
backend now emits a static `nx_clone_<MirTyId>(void *src, void *dst)` that
deep-clones a value into write-only destination storage. Supported types are
`String`, `Vec<U>`, `[U; N]`, tuples, and structs whose children are supported.
Plain (bytewise-copyable) types get no fn; enums with owned payloads, `Box`,
`Shared`, `Mutex`, `LockGuard`, and closures are excluded.

Step 0 found that the tree has **no deep-clone path today**: ordinary `.clone()`
on `String`/`Vec`/structs and `State::get_clone` both fail with E0801 (the
unsupported-profile diagnostic). The sema Clone trait exists, but sema does not
bound-check `State::get_clone`'s `T`. Neither gap blocks this capability, and
neither was changed (sema and MIR lowering are out of scope).

Nothing calls the generated functions. `get_clone` remains unwired (impl-b).
Verification: baseline **670/0** → final **686/0** (16 new tests). Two
deliberate mutations of the emitter were caught by ASan, which confirms the
C-level harnesses have teeth. The branch diff is purely additive (1,260
insertions, 0 deletions).

Two spec expectations did not match the tree and are recorded in §7:
`get_clone` on a non-Copy payload is rejected with **E0801**, not E0920, and
`State<i32>::get_clone` does **not** work today. Both are tested as they are.

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

Steps 0–3 are complete and committed. The limitations are the open items in
§9 and §10 (user `impl Clone` is not honored by the glue; `get_clone` is still
unwired; `get_clone` on a non-Copy payload is E0801 rather than E0920).

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)` (provisioned via Section 0 from `arena-rust-toolchain[all]==1.97.0`)
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: passed (`Finished dev profile`; one pre-existing `W1002` dead-code warning in `nexa-sema`, untouched).
- `cargo test --workspace --lib --tests` (baseline, before any change): **670 passed / 0 failed**.
- Baseline verified (670/0): **yes**.
- Final `cargo test --workspace --lib --tests`: **686 passed / 0 failed** (`EXIT 0`).
- Formatting: `rustfmt --check` on `emit.rs` reports 5 hunks, all pre-existing (lines ~802, 814, 2368, 2464, 2483). My hunks were formatted; the repo-wide drift was deliberately not rewritten. The new test file is rustfmt-clean.


## 4. Step 0 — Clone Analysis

Performed before any code change. Every claim below is either a file/line
citation or a reproduced probe with the built `nexa` CLI (a server-profile
package with `[runtime] profile = "server"`, since `ui` is gated by the
manifest profile; probe sources are in `/tmp/probes`, not committed).

### 4.1 Does sema have a Clone trait? — **YES**

- `TRAIT_CLONE = DefId(33)`: `compiler/nexa-sema/src/builtins.rs:118`; display
  name `"Clone"` at `builtins.rs:194`; declared as a builtin trait via
  `declare_trait(… TRAIT_CLONE …)` at `builtins.rs:1168`.
- Builtin `Clone` impls for scalars, `String`, `str`: `builtins.rs:1404`
  (trait-impl table entries for `TRAIT_CLONE`).
- `derive(Clone)` is detected at `compiler/nexa-sema/src/resolve.rs:1155` and
  recorded as `DefInfo.derive_clone` (`compiler/nexa-sema/src/model.rs:112`).
- Ordinary `.clone()` type-checking: `compiler/nexa-sema/src/check.rs:3123`
  dispatches built-in `.clone()` when `clone_available(recv_ty)`
  (`check.rs:3160`). That predicate accepts primitives, `String`, `str`,
  tuples/arrays of cloneable elements, `Vec`/`Option`/`Result`/`Box`/`Shared`/
  … with cloneable args, `derive(Clone)`/`derive(Copy)` ADTs, and user
  `impl Clone`. It rejects closures, inference vars, futures, and foreign types.

### 4.2 How is `State::get_clone` bound-checked? — **It is NOT bound-checked in sema.**

- `get_clone` is registered at `builtins.rs:1843–1851` with generics `[T]`,
  receiver `borrow State<T>`, return `T`.
- The `method!` registration macro (`builtins.rs:1417–1436`) hard-codes
  `bounds: Vec::new()`. So sema attaches **no `T: Clone` bound** to `get_clone`.
  The same is true of `get` (no `T: Copy` bound in sema); `get`'s Copy
  requirement is enforced in codegen (`emit.rs:2171–2186`).
- **Reproduced:** `nexa check` on
  `state p: NoClone = …; let x: NoClone = p.get_clone()` (where `NoClone` has
  no `Clone`) **passes** (`check passed: 1 function(s) analyzed`).
- **What actually rejects `get_clone` today:** MIR lowering has no
  `("State","get_clone")` arm (`compiler/nexa-mir/src/lower.rs` `lower_builtin_method`,
  fallback `_ =>` at `lower.rs:4864`) and emits `RuntimeOp::UnsupportedProfile`,
  which codegen reports at `emit.rs:145` as **E0801**.
- **Reproduced (important discrepancy, see §7):** `State<I32>::get_clone` and
  `State<String>::get_clone` both fail with
  `error[E0801] … State::get_clone requires runtime profile nxr-async …`.
  The spec's expectations that (a) `State<i32>::get_clone` "should still work"
  and (b) `get_clone` on non-Copy "still E0920" are **not what the tree does**:
  `get_clone` is unsupported for *every* payload, and the diagnostic is E0801.

### 4.3 How does clone work in ordinary code today?

- **Plain `let b = a` on a non-Copy value is a move, not a clone.**
  `read_place` (`lower.rs:1406`) returns `Operand::Move` for non-`is_copy`
  types. Reproduced: `let a: String = String::from("x"); let b: String = a`
  compiles; `b` is dropped once and `a` is not dropped (move suppresses source
  cleanup).
- **`.clone()` on String / Vec / derive(Clone) struct:** sema accepts it
  (§4.1), but MIR lowers it only for `Shared` (`("Shared","clone")` at
  `lower.rs:4850` → `RuntimeOp::SharedClone` → atomic refcount bump,
  `emit.rs:1978`; this is a *sharing* clone, not a deep clone). Every other
  `.clone()` falls to `lower.rs:4864` → `UnsupportedProfile` → **E0801 at emit**.
  Reproduced: `a.clone()` (String), `v.clone()` (Vec<I32>), `p.clone()`
  (`#[derive(Clone)] struct Pt { name: String, n: I32 }`) all fail with
  `error[E0801] … ::clone requires runtime profile nxr-async`.
- **Existing clone emission in codegen:** none. `grep` for `clone` in
  `compiler/nexa-codegen-c/src/emit.rs` finds only `SharedClone` (refcount bump)
  and Rust-side `.clone()` calls on compiler data structures. No `nx_clone`
  identifier exists in the runtime or the compiler.

**Conclusion for Q2:** there is currently **no deep-clone path anywhere** — not
in ordinary code, not in `get_clone`. Clone glue is a new capability.

### 4.4 "Needs clone" type predicate

The drop predicate is `MirTypeArena::needs_drop` (`compiler/nexa-mir/src/ir.rs:299`)
and the Copy predicate is `is_copy` (`ir.rs:247`). Neither is the right clone
predicate: `is_copy` is nominal (an ADT with no `derive(Copy)` is non-Copy even
if all fields are scalar), and `needs_drop` includes types (Box/Shared/LockGuard)
that clone does not handle. The clone predicate is therefore **structural**
and split into two questions per monomorphized `MirTyId`:

- **`clone_needs_glue(T)`** — does a bytewise copy of `T` alias an owned
  resource (so a real clone is required)?
- **`clone_supported(T)`** — can this session's glue produce a sound clone of
  `T`? (Unsupported types get no fn; see the closure property below.)

Per-type breakdown:

| MIR type | `clone_needs_glue` | `clone_supported` (this session) | Clone work |
| --- | --- | --- | --- |
| Primitives, `bool`, `char`, `f32/f64`, `()`, `str`, `&T`, raw ptrs, fn ptrs | no | yes (memcpy) | none |
| `String` | **yes** | **yes** | allocate `len` bytes, memcpy, `cap = len` |
| `Vec<U>` | **yes** (buffer always owned) | iff `U` supported | allocate `len*sizeof(U)`, clone each element |
| `[U; N]` | iff `U` needs glue | iff `U` supported | clone each `data[i]` (or memcpy when `U` is plain) |
| Tuple | iff any element needs glue | iff all supported | field-wise |
| Struct ADT (non-enum, non-UI-handle) | iff any field needs glue, or has `drop_fn` (conservative) | iff all fields supported | field-wise, `f{i}` |
| Copy-only struct (all plain fields, no `drop_fn`) | no | yes (memcpy) | none |
| `Enum` ADT with an owned payload | yes | **no** (gated by 9B.1d E0920 boundary; Core enum defect) | none |
| `Box<U>`, `Shared<U>`, `Mutex<U>`, `LockGuard<U>` | yes (owned resource) | **no** (Box/Shared/Mutex/LockGuard out of this session's scope; Shared clone is a refcount bump, not deep) | none |
| Closure with owned env field | yes | **no** (sema `clone_available` already rejects closures) | none |
| UI handle ADTs (`State`, `Node`, `Key`, `Context`, `Handler`) | no (opaque `uint64_t` handle) | yes (memcpy handle) | see OPEN-CLONE-2 |

**Closure property (needed for soundness):** a clone fn is emitted for `T`
iff `clone_needs_glue(T) && clone_supported(T)`. Because `clone_supported`
recurses into every child that needs glue, every *emitted* clone fn only
calls *emitted* clone fns (or memcpy). Unsupported types never get a fn, and
no emitted fn ever references them. Cycles (e.g. `struct S { v: Vec<S> }`) are
resolved co-inductively in `clone_supported` with a visiting set.

### 4.5 Clone fn signature shape

- **Chosen:** `static void nx_clone_<MirTyId>(void *src, void *dst)` — exactly
  the Step 1 specification. `src` is the live source; `dst` is **write-only
  uninitialized storage** that the fn fully initializes as an independent owned
  clone. The fn does **not** drop the prior contents of `dst` (there is no old
  value by contract). Casts are internal: `T *s = (T *)src; T *d = (T *)dst;`.
- **Naming note:** the drop adapter is `nx_drop_<id>_void` because it is the
  *erased sibling* of a typed `nx_drop_<id>(T *)`. Clone has no typed sibling;
  its single function is already `void *`-erased, so the `_void` suffix would
  falsely suggest one. I therefore use `nx_clone_<id>` (the literal name in
  Step 1). This is a documented choice, not an oversight (see §7).
- **Why `dst` is uninitialized, not drop-then-write:** `get_clone` (impl-b)
  produces a *new* owned value, not a replacement; dropping an uninitialized
  `dst` would be a double-free. Slot replacement is already covered by the
  drop callback in `set`.

### 4.6 Does `get_clone` need a runtime ABI change, or can codegen handle it?

**Codegen can handle it; no ABI change is required.** The existing read ABI is
a size-checked memcpy, `nx_ui_state_read(state, dst, size)`. Impl-b can:

1. `nx_ui_state_read(st, &tmp, sizeof(T))` — a **bitwise alias** of the slot's
   current value into a temporary (must **not** be dropped), then
2. `nx_clone_<id>(&tmp, &dst)` — produce the owned clone.

This avoids any runtime change. (Cloning directly from the slot pointer would
need a new ABI, which is not required.)

### 4.7 Is there a BLOCKER?

**No.**

- The Clone trait exists in sema (§4.1), so this is not a "trait missing" block.
- The missing `T: Clone` bound on `get_clone` (§4.2) is a sema gap, but it is
  **not required** for clone-fn generation, and impl-b can enforce it in
  codegen with a type predicate, exactly as the Copy guard enforces `get`
  (`emit.rs:2171–2186`). That needs no frozen-stage change.
- No parser/sema/HIR change is needed for this session.

### 4.8 Open items found in Step 0 (carried to impl-b)

- **OPEN-CLONE-1 (user `impl Clone`):** `AdtDef` (`compiler/nexa-mir/src/ir.rs:462`)
  has **no derive/impl metadata**. Codegen cannot distinguish a `derive(Clone)`
  struct from one with a user `impl Clone` whose semantics differ. Field-wise
  glue matches `derive(Clone)` only. Impl-b must either reject ADTs with a
  user `Clone` impl or carry that metadata (a MIR change, not made here).
- **OPEN-CLONE-2 (UI handles):** `State`/`Handler`/`Node`/`Key`/`Context` are
  opaque `uint64_t` handles (`emit.rs:425` predicate `is_ui_handle_adt`;
  `emit.rs:1048` maps them to `uint64_t`). Glue treats them as
  bitwise (no clone fn). Harmless for `State` (a non-owning handle); `Handler`
  is `derive(Clone)` in sema, so a bitwise handle copy may not be its intended
  clone. Impl-b must not rely on this for `Handler`.
- **OPEN-CLONE-3 (partial-move):** the 9B.1e-impl-a Core partial-move defect
  (`PHASE_09_9B1E_IMPL_A_REPORT.md` §4.6) applies to clone sources too. Clone
  glue reads fields only; it does not move. Not affected by this session.

## 5. Step 1 — Clone Fn Generation

- **Files changed:**
  - `compiler/nexa-codegen-c/src/emit.rs` — new methods on `CEmitter` placed before `c_ty`: `clone_needs_glue`, `clone_supported`, `collect_clone_types`, `clone_fn_name`, `emit_clone_child`, `emit_clone_fn`; `emit_program` gained a `Clone helper forward declarations` loop (next to the drop forward declarations) and a `Clone helper definitions` loop (after the drop helper definitions). Diff is 191 insertions, 0 deletions.
  - `docs/compiler/LOWERING.md` — one row in the name-mangling table for `nx_clone_<id>`.
- **Clone fn name convention:** `nx_clone_<MirTyId>` (Step 1's literal name). No `_void` suffix: the drop adapter has `_void` because it is the erased sibling of a typed helper; clone has no typed sibling, so its one function is already `void *`-erased. Example from the probe: `nx_clone_9` (String), `nx_clone_12` (Vec<String>), `nx_clone_16` (struct with a String field).
- **Signature:** `static void nx_clone_<id>(void *src, void *dst)`. `dst` is **write-only** storage: the fn fully initializes it and never reads or drops its prior contents. The tests poison `dst` with `0xAB` before cloning to enforce this.
- **"Needs clone" predicate:** two structural predicates, not `is_copy` or `needs_drop` (§4.4):
  - `clone_needs_glue(T)`: true for `String`, `Vec`, `Box`, `Shared`, `Mutex`, `LockGuard`; `Array` (len > 0), `Tuple`, closure, or struct/enum recurse into children; any ADT with a `drop_fn` is conservatively true; UI handle ADTs are false.
  - `clone_supported(T)`: true when no glue is needed; `String` is supported; `Vec`/`Array` need supported elements; tuples and structs need all fields supported; enums, `Box`, `Shared`, `Mutex`, `LockGuard`, closures, and UI handles are not. Recursion uses a visiting set, and cycles are resolved co-inductively.
  - An fn is emitted for `T` iff `clone_needs_glue(T) && clone_supported(T)`. Every emitted fn calls only emitted fns or bytewise copies, so no emitted call can reference a missing symbol.
- **Per-TU deduplication:** `collect_clone_types` iterates the arena by `MirTyId` once, so each type gets exactly one forward declaration and one definition per translation unit (verified by `assert_clone_emitted_once`).
- **Emission, by type** (as generated):
  - `String`: `d->ptr = (uint8_t *)nx_alloc(s->len); if (s->len != 0) { memcpy(d->ptr, s->ptr, s->len); } d->len = s->len; d->cap = s->len;`. `nx_alloc(0)` returns NULL, so an empty String clones to `NULL/0/0`.
  - `Vec<U>`: `d->ptr = (U *)nx_alloc(s->len * sizeof(U)); d->len = s->len; d->cap = s->len; for (i < s->len) <clone or assign child>`. A `Vec<I32>` element is assigned (`d->ptr[i] = s->ptr[i];`); a `Vec<String>` element calls `nx_clone_<String>(&(s->ptr[i]), &(d->ptr[i]));`.
  - `Array`: loop over `s->data[i]` (only when len > 0).
  - Tuple/struct: per field `f{i}`, either `nx_clone_<child>(&(s->fI), &(d->fI));` or `d->fI = s->fI;`.
  - Every body begins with `(void)s; (void)d;` so the empty-body case stays warning-free.
- **Recursive handling:** `Vec<String>` and struct-with-`Vec<String>` (`Nested`) resolve by monomorphization: each helper calls the helper of its element or field `MirTyId`. Verified by the nested-struct C harness.
- **Header sections:** the two section-comment headers are emitted only when the list is non-empty, so programs with no clone types keep their prior output shape. (By inspection; the change adds no other output for such programs.)
- **Commit hash:** `e4b58c3` (`feat(codegen): per-type clone fn generation (clone glue capability)`).

## 6. Step 2 — Tests

New test file: `compiler/nexa-codegen-c/tests/clone_fn_generation.rs` (**16 tests, all pass**).

- **A. Clone fn emission (8 tests):**
  - `state_string_payload_emits_clone_fn`: `nx_clone_<String>` emitted once; body allocates `len` bytes and copies them.
  - `state_vec_i32_payload_emits_clone_fn`: `Vec<I32>` emitted; Copy element assigned, not cloned; no I32 fn.
  - `state_struct_payload_emits_clone_fn`: `Payload{String,I32}` emitted; String field delegates; I32 field assigned.
  - `copy_i32_payload_emits_no_clone_fn`: a Copy-only program emits zero `nx_clone_` fns.
  - `duplicate_state_string_emits_clone_fn_once`: two components using `State<String>` → one decl, one def.
  - `every_monomorphization_matches_clone_glue_predicate`: sweeps every interned MIR type. Owned types get exactly one fn (3: `String`, `Vec<I32>`, `Vec<String>`, plus `Payload`); Copy types, enums, and plain types get none.
  - `owned_enum_payload_is_gated_before_clone_emission`: see §7 — the existing E0920 enum gate rejects it before emission.
  - `clone_fn_is_emitted_but_not_wired_into_any_call_site`: `nx_clone_<String>(` occurs exactly twice (decl + def): no call site exists.
- **B. Clone fn correctness (3 tests, ASan/UBSan + LSan, leak detection ON):**
  - `clone_string_is_deep_independent_and_leak_free`: `dst.ptr != src.ptr`; content equal; writing dst does not change src; dropping dst leaves src intact; empty String → NULL/0/0.
  - `clone_vec_i32_and_vec_string_are_deep_and_leak_free`: deep Vec<I32> and Vec<String> (element pointers differ); src intact after dst write/drop; empty Vec<String> → NULL/0/0.
  - `clone_struct_with_string_and_nested_vec_are_deep_and_leak_free`: `Payload` and `Nested{Vec<String>,I32}` deep-cloned into poisoned dst; src dropped first, clone still readable.
  - **Mutation check (teeth):** temporarily making the String clone alias the source (`d->ptr = s->ptr`) fails `clone_string_is_deep_independent_and_leak_free` with an ASan double-free; temporarily copying Vec<String> elements shallowly fails `clone_vec_i32_and_vec_string_are_deep_and_leak_free` with an ASan double-free. Both emitter changes were reverted with `git checkout`.
- **C. Copy passthrough (2 tests):**
  - `copy_i32_state_ops_keep_raw_abi_and_get_read_unchanged`: Copy `set`/`replace`/`get` still use the raw write and read ABI (call-site indentation checked, since the runtime header declares the same names); no drop-aware write, no clone glue.
  - `get_clone_on_copy_payload_still_unsupported`: `State<I32>::get_clone` is rejected with E0801 naming `State::get_clone`. (The spec assumed this works; it does not — see §7.)
- **D. Name collision (2 tests):**
  - `distinct_vec_monomorphizations_get_distinct_clone_fns`: `Vec<I32>` vs `Vec<String>` → distinct ids and names, each defined once; the `Vec<String>` body calls the String clone and the `Vec<I32>` body does not.
  - `distinct_struct_monomorphizations_with_same_field_names_get_distinct_clone_fns`: `A{v: Vec<I32>}` vs `B{v: Vec<String>}` → distinct ids; each delegates to its own Vec clone fn; neither references the other's.
- **E. Regression (1 test + suite):**
  - `get_clone_on_non_copy_payload_still_unsupported`: `State<String>::get_clone` keeps E0801 (not E0920).
  - Full workspace: **686 passed / 0 failed**, including `v01_toggle_end_to_end_dumps_tree`, `v01_toggle_compact`, the 9B.1a–e suites (`state_noncopy_runtime`, `drop_fn_generation`, `state_enum_gate`, and the Copy State tests), and all 670 pre-existing tests.
- **Regression: all 670 pre-existing tests pass: yes.**
- **V-01 unchanged: yes** (`v01_toggle_end_to_end_dumps_tree`, `v01_toggle_compact` pass; no V-01 files touched).
- **`get_clone` non-Copy still unwired/rejected: yes** — E0801 (see §7 for why it is E0801, not E0920).
- **Total new tests:** 16.
- **Total workspace (before → after):** 670 → 686 passed, 0 failed.
- **Commit hash:** `b902519` (`test(codegen): clone fn emission and correctness tests`).

## 7. Spec Corrections Made

Each entry records a spec expectation that did not match the tree. None of them changes normative language; each was tested against the actual behavior.

1. **`get_clone` on a non-Copy payload is E0801, not E0920.** The spec says it "still E0920". The code path is `State::get_clone` → no MIR arm (`lower.rs:4864`) → `RuntimeOp::UnsupportedProfile` → `E0801` (`emit.rs:145`). E0920 belongs to the non-Copy enum gate and the Copy `get` guard. Tested as E0801.
2. **`State<i32>::get_clone` does not work today.** The spec says it "should still work". `get_clone` is unsupported for every payload, Copy included (reproduced). Tested as unchanged-unsupported.
3. **Clone fn name.** The spec's Step 1 says `nx_clone_<MirTyId>`, and the closing instructions suggest `_void` "or similar". I used `nx_clone_<id>` (§5) because there is no typed sibling for an erased `_void` to wrap.
4. **Clone-fn `dst` contract.** The spec left open whether `dst` is initialized. I chose write-only (no prior-value drop) and enforced it in tests by poisoning `dst`.
5. **Sema `get_clone` bound.** The spec asks whether sema bound-checks `get_clone`. It does not (`bounds: Vec::new()` at `builtins.rs:1417–1436`; `nexa check` accepts `get_clone` on a non-Clone `T`). Not changed here: sema is frozen, and the gap is not needed for clone-fn generation. Impl-b can enforce the bound in codegen, as the Copy guard does for `get`.
6. **`UiStateGetClone` does not exist.** The spec refers to "UiStateGetClone emission". No such `RuntimeOp` exists (`compiler/nexa-mir/src/ir.rs` has only `UiStateGet`). Impl-b will need to add the op; this is a MIR change and is recorded in §10.
7. **Documentation addition.** One row added to `docs/compiler/LOWERING.md` naming `nx_clone_<id>` (same kind of addition 9B.1e-impl-a made for the drop adapter).

## 8. Commits Created

- `0347097` — `docs(report): 9B.1f-impl-a Step 0 clone analysis` — `reports/PHASE_09_9B1F_IMPL_A_REPORT.md` (§4 analysis, committed before any code change).
- `e4b58c3` — `feat(codegen): per-type clone fn generation (clone glue capability)` — `compiler/nexa-codegen-c/src/emit.rs` (+191), `docs/compiler/LOWERING.md` (+1).
- `b902519` — `test(codegen): clone fn emission and correctness tests` — `compiler/nexa-codegen-c/tests/clone_fn_generation.rs` (+882, new file).
- Final commit — `docs(report): finalize 9B.1f-impl-a report` — this report (§1–§12). Its own hash is in Git history, since a report cannot contain its own hash.

## 9. What Was NOT Done

- **`get_clone` wiring (9B.1f-impl-b).** No MIR lowering arm for `State::get_clone`, no `RuntimeOp`, no codegen call to `nx_clone_<id>`. Intentional: out of scope.
- **Ordinary `.clone()` on String/Vec/struct.** Still E0801 at emit (§4.3). Wiring it would be a MIR lowering change and is not in this session's scope.
- **User `impl Clone` (OPEN-CLONE-1).** `AdtDef` carries no derive/impl metadata, so the glue behaves like `derive(Clone)` for every struct. A struct with a custom `impl Clone` gets field-wise clone instead. Not fixed here (would need a MIR metadata change). Nothing user-visible depends on it today because no path calls the glue.
- **Box / Shared / Mutex / LockGuard / closures / owned enums.** Excluded by `clone_supported` (§4.4). `Shared::clone` is a refcount bump, not a deep clone, and is already handled by `SharedClone`.
- **Zero-size element `Vec<()>`.** Not exercised; `sizeof(nx_unit)` is handled only by the existing drop path.
- **OOM during clone.** `nx_alloc` panics on OOM (`NX_NORETURN`); the abort path was not separately exercised.
- **Repo-wide rustfmt drift.** Five pre-existing hunks in `emit.rs` left as they were.
- **OQ-UI-18, OQ-UI-16, core enum bug, core partial-move bug, update non-Copy (9B.1g), get non-Copy, slot teardown (9B.4), parser/sema/HIR changes.** None touched.

## 10. Remaining Open Items for 9B.1f-impl-b

- **Clone fn capability ready and tested: yes** for `String`, `Vec<U>`, `[U; N]`, tuples, and structs of supported types (16 tests).
- **Exact fn name to call:** `nx_clone_<MirTyId>` where `MirTyId` is the State payload type `T`. Impl-b must call it only when `clone_needs_glue(T) && clone_supported(T)`. Otherwise the call would reference a symbol that does not exist. For an unsupported `T`, impl-b must emit a diagnostic (E0920-style) instead of calling it.
- **Required for impl-b:**
  - Add a `RuntimeOp` for `State::get_clone` (none exists; `UiStateGetClone` is not in the tree). This is a MIR change.
  - Add a `get_clone` lowering arm in `lower.rs` (currently falls to `UnsupportedProfile` at `lower.rs:4864`).
  - Read the slot into a **bitwise temporary** with `nx_ui_state_read` (it must **not** be dropped), then call `nx_clone_<id>(&tmp, &dst)`. No runtime ABI change is needed.
  - Enforce the `T: Clone`-equivalent predicate in codegen (sema does not).
- **Limitations impl-b must know:**
  - OPEN-CLONE-1: user `impl Clone` is not honored. Impl-b should **reject** ADTs with a user Clone impl, or the MIR must carry that metadata, before exposing `get_clone` to users.
  - OPEN-CLONE-2: UI handles (`Handler` in particular) are treated as bitwise; `Handler` is `derive(Clone)` in sema, so its intended clone may differ.
  - `dst` is write-only; the caller must not expect the glue to drop prior contents.
  - Clone-fn bodies never move; the 9B.1e partial-move defect (report §4.6) remains a source-side concern for `get_clone` callers.
- **UNBLOCKED or BLOCKED:** **UNBLOCKED**, with one required precondition: impl-b must reject user-`impl Clone` ADTs (OPEN-CLONE-1) unless the metadata is added first.

## 11. Next Session Handoff (9B.1f-impl-b)

- **Recommended first task:** add the `State::get_clone` MIR op and lowering arm, then the codegen arm that does `nx_ui_state_read` into a temporary, calls `nx_clone_<id>` on it, and rejects unsupported payloads with a clear diagnostic. Verify that Copy `get_clone` still works and that non-Copy `get_clone` returns an independent owned value (ASan: no double-free, no leak once the value is dropped).
- **Reminders:**
  - Re-provision Rust 1.97.0 if the environment is fresh (Section 0; `/tmp` does not persist across sessions).
  - Verify state by file content, not by this report alone: `emit.rs` clone predicates are at the `clone_needs_glue` / `clone_supported` / `collect_clone_types` / `emit_clone_fn` definitions.
  - Starting baseline for impl-b is **686/0**.
  - Probe packages need `[runtime] profile = "server"` in `nexa.toml`; `ui` is gated by the manifest profile.
  - Do not start 9B.1g; keep `get` Copy-only and keep the E0920 enum and Mutex gates.

## 12. Final Honest Assessment

This session delivers what it set out to: deep-clone glue for the supported owned types, emitted once per type, with C-level tests under ASan/LSan that would fail on a shallow or aliasing implementation (demonstrated by mutation). It is a capability only. Nothing calls it yet, so no user-visible behavior changes, and `get_clone` remains unsupported.

Two things were weaker than the spec assumed, and I am reporting them plainly rather than working around them. First, `get_clone` does not work for any payload today, and it fails with E0801, not E0920; the spec's premise that `State<i32>::get_clone` already works was wrong. Second, the glue is only as correct as the `derive(Clone)` assumption: a struct with a custom `impl Clone` gets field-wise clone instead, because the MIR does not record that impl. That is documented as OPEN-CLONE-1 and must be closed, or the case rejected, before impl-b exposes `get_clone`.

Status: **PASSED_WITH_DOCUMENTED_LIMITATIONS.** Baseline 670/0 → 686/0. Three commits for the three steps, plus this report. Stopped before 9B.1f-impl-b, as instructed.
