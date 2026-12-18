# Nexa Phase 09 9B.1f-impl-a Report — Clone Fn Generation Capability

> Status of this file: **Step 0 (analysis) complete; Steps 1–3 in progress.**
> Sections 1, 2, 5–12 are finalized at the end of the session (see the last
> commit). §3 and §4 were written before any code change.

## 1. Executive Summary

*(Finalized at end of session.)*

## 2. Session Status

*(Finalized at end of session.)*

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)` (provisioned via Section 0 from `arena-rust-toolchain[all]==1.97.0`)
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: passed (`Finished dev profile`).
- `cargo test --workspace --lib --tests` (baseline, before any change): **670 passed / 0 failed** (61 test-result summaries, `EXIT 0`).
- Baseline verified (670/0): **yes**.
- Required inputs present: `docs/ui/DROP_GLUE_DESIGN.md`, `reports/PHASE_09_9B1E_IMPL_A_REPORT.md`, `reports/PHASE_09_9B1E_IMPL_B_REPORT.md`: all three exist.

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

*(Steps 1–3 and the remaining report sections are appended in later commits.)*
