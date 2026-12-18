# AST → HIR → MIR Lowering (Phase 05)

This document explains how Nexa lowers analyzed source modules through
`nexa-sema`, `nexa-hir`, and `nexa-mir`. See [IR_SPEC.md](IR_SPEC.md) for the
IR definitions and [CODEGEN.md](CODEGEN.md) for native emission.

## 1. Semantic handoff (`nexa-sema::analyze_full`)

Phase 04 exposed `analyze(...) -> (SemanticModel, Diagnostics)`. Phase 05 adds
`analyze_full(...) -> (AnalysisOutput, Diagnostics)` without breaking `analyze`
or any existing semantic test. `AnalysisOutput` retains the parsed `SourceUnit`
ASTs (including external `mod foo;` files automatically loaded by the resolver)
plus side-table resolution maps indexed by AST span/node ID:

- expression types (resolved through `TypeCtx`),
- call targets (free function, builtin, `extern "C"`, trait method with
  selected impl, inherent method, closure/fn-ptr, struct/enum constructor),
- path/local/field/variant resolutions and generic argument lists,
- `Builtins::fn_paths` (`print`, `write`, `panic`, `assert`, `split_at_mut`,
  `read_to_string`, `channel`, `sleep`),
- `std::console::write` (added alongside `print` for newline-free output),
- `From` conversion resolution recorded on postfix `?` expressions when the
  error types of the scrutinee and enclosing function differ.

Three Phase 04 semantic bugs discovered while compiling real programs were
also fixed in `nexa-sema`:

1. **`ownership.rs::is_copy`**: unresolved integer and float inference
   variables (`Ty::Infer` of `Int`/`Float` kind) now report `is_copy = true`,
   preventing false `E0401` use-after-move errors on numeric literals/bindings.
2. **`check.rs::check_struct_literal`**: generic arguments on struct literals
   (e.g., `Pair::<B, A> { first, second }` inside a generic function) are now
   resolved with `self.resolve_type_in` using the enclosing generic scope rather
   than `GenericScope::default()`.
3. **`check.rs::check_trait_method`**: once `Self` is substituted during trait
   method checking, substituted parameter IDs are stripped from `sig.generics`
   (`sig.generics.retain(|g| !self_map.contains_key(g))`), preventing dangling
   inference variables (`E0901`) during HIR lowering.

---

## 2. AST → HIR lowering (`compiler/nexa-hir/src/lower.rs`)

### Desugaring & normalization

- **Compact ↔ Pro canonicalization**:
  - Omitted parameter modes become explicit `ParamMode::Borrow`.
  - Expression bodies `fn f(x: I32) = expr` and block bodies ending with a tail
    expression or redundant trailing `return expr;` normalize to the same HIR
    body shape.
  - Struct-literal shorthand `{ x, y }` expands to positional field indices
    `{ 0: x, 1: y }` ordered by declaration order.
  - Compound assignments (`+=`, `-=`, …) expand to explicit read-op-write or
    method forms while evaluating the target place once.
- **Postfix `?` desugaring** ([ADR-0005](../decisions/ADR-0005-error-handling-model.md)):
  - On `Result<T, E>`: lowers to `match scrutinee { Ok(v) => v, Err(e) =>
    return Err(From::from(e)) }` (omitting `From::from` when `E == E_ret`).
  - On `Option<T>`: lowers to `match scrutinee { Some(v) => v, None => return
    None }`.
- **String and char literals**: escape sequences (`\n`, `\r`, `\t`, `\\`,
  `\"`, `\'`, `\0`, `\xNN`, `\u{...}`) are decoded once into validated UTF-8
  strings / Unicode scalars.
- **Closure capture discovery**: traverses each closure body to collect free
  outer `HirLocalId`s in deterministic order and marks whether each capture is
  mutated (`Mut`), consumed (`Move`, or forced by `move |...|`), or read-only
  (`Borrow`).
- **Constants**: local and module `const` initializers are captured so MIR can
  evaluate constant integers/bools/strings without runtime initialization.

---

## 3. HIR → MIR lowering (`compiler/nexa-mir/src/lower.rs`)

### Worklist monomorphization

Lowering uses a deterministic FIFO worklist (`VecDeque<PendingFn>`) rooted at:
- `main` (if present),
- all `extern "C"` exported functions, and
- reachable non-generic `pub` functions when emitting object/library artifacts.

Each instantiated `(SymbolId, Vec<MirTyId>)` maps to a unique `MirFnId` and
each `(DefId, Vec<MirTyId>)` to a unique `AdtId`. `MAX_MONO_DEPTH = 64` caps
recursive generic instantiation; exceeding it emits `E0915` (`Stage::Mir`) and
skips enqueueing the overflowing instantiation (and installs a placeholder
`AdtDef` on overflowing ADTs) so lowering terminates cleanly without stack
overflow.

### Name mangling

| Entity | Rule |
| --- | --- |
| Program entry `main` | `nx_u_main` (`Linkage::Internal`; C wrapper `int main(void)` invokes it) |
| Root-module non-generic fn | `nx_u_<ident>` |
| Non-root or monomorphized fn | `nx_u_<mod>__<ident>_<id>` |
| `#[repr(C)]` non-generic ADT | `<name>` (prefixed `nx_t_<name>_<id>` if it collides with a C keyword) |
| All other ADTs | `nx_t_<name>_<id>` |
| `extern "C"` fn | Unmangled C identifier (`Linkage::External` or `Linkage::Exported`) |
| Closure / synthetic helper | `nx_cl_<id>` / `nx_drop_<id>` / `nx_fn_<id>` |
| Erased per-type drop adapter | `nx_drop_<id>_void(void *)` — wraps `nx_drop_<id>` for `void *` callbacks (Phase 09 9B.1e) |
| Per-type clone fn | `nx_clone_<id>(void *src, void *dst)` — deep-clones a supported monomorphized type into write-only `dst`; emitted only for types that need and support clone glue (Phase 09 9B.1f-impl-a), and called by `State::get_clone` for supported owned non-Copy payloads (9B.1f-impl-b) |

### Ownership, drop flags, and `defer`

Per [ADR-0004](../decisions/ADR-0004-memory-and-ownership-model.md) and
[MEMORY_MODEL.md](../specification/MEMORY_MODEL.md):

- **Lexical scopes** maintain an ordered list of owned locals (including
  scoped temporaries allocated via `alloc_scoped_temp`) and a LIFO stack of
  `defer` expressions.
- On scope exit (normal fallthrough, `return`, `break`, or `continue`):
  1. `defer` expressions registered in the exiting scope run first, in **LIFO**
     order (before local drops in that scope).
  2. Scoped locals that `needs_drop` are dropped in **reverse declaration
     order**, guarded by a `Bool` drop flag whenever initialization state is
     `MaybeInit` (e.g., conditionally moved inside an `if`/`match` branch).
  3. `StorageDead` is emitted for non-parameter locals exiting scope.
- **Expression-statement temporaries**: `HirStmtKind::Expr` is wrapped in an
  inner `push_scope`/`pop_scope` so statement-scoped `!Copy` temporaries such
  as `Mutex::lock()` `LockGuard`s drop immediately at the end of the statement
  rather than holding the lock until the enclosing block exits.
- **Wildcard bindings**: `let _ = expr` evaluates `expr` into a temporary and
  drops it immediately when `needs_drop` is true (rather than deferring to
  block exit or leaking it).
- **Coercion temporaries**: materializing a value to take a `Ref(T)` or
  `MutRef(T)` (e.g., `String::from("hi").as_str()`) or in `materialize_place`
  uses `alloc_scoped_temp` so the backing allocation is deterministically freed
  at the enclosing statement's scope exit.
- **Drop glue**: synthesized lazily on demand for owning structs/enums/tuples/
  arrays/closures (`Drop::drop` user hook runs first if implemented, then
  struct fields in declaration order, active enum variant payload, or array
  elements in ascending index order; owning primitives call `nx_string_drop`,
  `nx_vec_drop`, `nx_box_drop`, `nx_shared_drop`, `nx_mutex_drop`, or
  `nx_lock_guard_drop`).
- **Branch state tracking**: snapshotting and restoring `init_state` across
  `&&`/`||`, `if`, and `match` branches uses non-shrinking `restore_init` /
  `set_init` helpers so `init_state.len()` never shrinks below `locals.len()`
  after earlier branches allocate fresh temporaries. `rhs_term` / `else_term`
  are captured prior to emitting `Goto(join)` to avoid spurious `Unreachable`
  terminators on join blocks.

### Control flow & ranges

- Short-circuit `&&` / `||` lower to explicit `SwitchInt` CFGs with an entry-
  initialized result local.
- `for x in a..b` and `for x in a..=b` lower to explicit induction loops.
  Inclusive ranges use a `done`/break check *after* comparing `i == b` (before
  incrementing) so `0u8..=255u8` executes all 256 iterations without unsigned
  overflow.
- `match` lowers to decision blocks (`SwitchInt` on integer/bool/char/enum
  discriminant, short-circuit chains for or-patterns, `str` equality runtime
  calls for string patterns, and guarded fallthrough to subsequent arms).
- Closures with captures lower to a generated `ClosureDef` environment struct
  plus a thunk function taking the environment pointer (by ref, mut ref, or
  value depending on capture mode) and declared parameters.

### Builtins & `extern "C"`

- Primitive casts include runtime checks where `TYPE_SYSTEM.md` requires them
  (float-to-int checks `!isnan(x) && x >= min && x < max_exclusive` before
  converting).
- `Integer::try_from` lowers to `RuntimeOp::TryFrom*` helpers returning
  `Result<Dst, TryFromError>`.
- `Vec::{len, is_empty, get}` and slice/vec indexing lower directly to
  `Rvalue::Len`, explicit bounds `Assert`s, and `Projection::Index` (with
  `RuntimeOp::Vec{Len, IsEmpty, Get, IndexPtr}` also implemented in the C11
  emitter for MIR consumers).
- `Result::{ok, err}` automatically dereference borrowed receivers.
- `async fn` bodies lower `Await` to `TerminatorKind::Suspend` and preserve
  `is_async: true` so the MIR dump (`--emit mir`) succeeds for inspection while
  Phase 05 codegen reports `E0801`.
