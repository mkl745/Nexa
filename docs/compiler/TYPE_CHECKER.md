# Type Checker (Phase 04)

Type representation, inference, and body checking per
`docs/specification/TYPE_SYSTEM.md`, `LANGUAGE_SPEC.md`, and ADR-0004.
Semantic/module concerns are in [SEMANTIC_ANALYSIS.md](SEMANTIC_ANALYSIS.md);
ownership rules in [OWNERSHIP_IMPLEMENTATION.md](OWNERSHIP_IMPLEMENTATION.md).

## Type representation (`types.rs`)

`Ty` covers the Phase-2 surface:

* **Primitives** — `Bool`, `I8…I128`, `Isize`, `U8…U128`, `Usize`,
  `F32`/`F64`, `Char`, `Str` (non-owning view), `String` (owned), `Unit`,
  `Never`.
* **Composites** — `Struct(DefId, args)`, `Enum(DefId, args)`,
  `Tuple`, `Array`/`Slice`.
* **Functions** — `Function(params, ret)`, `Closure(id, params, ret)`.
* **Generics/variables** — `Param(ParamId)` (rigid), `Infer(InferId)`
  (union-find with parent links plus integer/float/byte candidate
  constraints).
* **References/ownership** — `Reference(RefMode, T)` with
  `RefMode::{Borrow, Mut}`; `Pointer(RefMode, T)` for raw pointers.
* **Async/foreign** — `Future(T)`, `Foreign(DefId)`.

**Canonicalization.** `TypeInterner` interns structurally identical types to
one `TyId`; `intern` is idempotent (unit-tested). Interning normalizes:

* `borrow str` → `str`
* `borrow borrow T` → `borrow T`
* `borrow mut T` → `borrow T`
* `mut mut T` → `mut T`

Display for builtin names uses the canonical spelling (`borrow [I32]`,
`Result<I32, IoError>`); user nominal types print as `type#N` when the
interner has no name table (cosmetic only).

## Ownership modes on parameters

Per ADR-0004, a parameter's mode produces the type an argument must
satisfy:

| Declaration | Parameter type | Argument rule |
| --- | --- | --- |
| `borrow` or omitted | `borrow T` (normalized) | value auto-borrows; view passes through |
| `mut` | `mut T` | value auto-borrows mutably; mutation allowed through the binding |
| `take` | `T` (owned) | argument must be an owned place; moves unless `Copy` |

Modes are applied during signature resolution (`resolve_fn_ast_signature`)
and, defensively, at call sites (builtin signatures store a raw type plus a
mode; user signatures already carry the applied view — normalization makes
the second application a no-op).

## Inference and unification

* Expression checking is bidirectional: every `check_expr(expr, expected)`
  finishes with `finish()`, which tries, in order:
  1. `unify_quiet(expected, actual)`;
  2. **auto-borrow** — a place expression passes where a view is expected
     (`expected = borrow/mut T`, actual = `T`), recording a borrow;
  3. **auto-deref copy** — a borrowed `Copy` value (or a generic parameter
     bounded by `Copy`) passes where the owned value is expected;
  4. otherwise emit `E0201` with both types (deduplicated by span).
* Integer literals create integer-constrained inferences; constraints are
  intersected across a function and defaulted (`I32`, `F64`) in the final
  pass. An unconstrained binding emits `E0202`.
* `fn f() = expr` (expression body) infers its return from the body; a
  block body with an omitted return type is `()`; an omitted `->` on a
  signature without `=` is a parse error (`E0002`) where the surface
  requires it.
* Operators, indices, assignment values, `match` scrutinees, and range
  bounds auto-deref through reference layers before unifying. Method
  lookup walks the full deref chain (references **and** ownership
  containers such as `Box`, `Shared`, `LockGuard`, `Weak`).

## Dispatch

* **Free/module functions** — resolved `Res::Function` → stored `FnSig`.
* **Associated functions** — `Type::assoc` paths resolve to builtin
  tables (`owner_key`) or user `impl` items; generic arguments are bound
  with fresh inferences at each call.
* **Methods** — `receiver.method(args)` dispatches in order:
  1. builtin method tables keyed by owner over the receiver's deref chain;
  2. inherent user `impl` methods (`unify_quiet` on the self type);
  3. trait methods from bounds on a generic receiver (the receiver may be
     a *view* of the parameter — candidates are searched for `Param`);
  4. trait-impl methods; otherwise `E0212`.
* Receiver coercion unifies the declared receiver (mode-applied) against
  the actual receiver over the candidate chain, recording borrows/moves.
* Async functions and async builtin methods return `Future<T>` to
  callers; `.await` unwraps `Future<T>` (and `Task<T>` →
  `Result<T, JoinError>`).

## Generics, bounds, and traits

* `GenericScope` maps AST generic names to `ParamId`s; calls substitute
  fresh inferences for every declared generic.
* Bounds (`T: Bound`, `where`) are stored on the signature as
  `Bound { subject, trait_def, args }`. At a call site with a concrete
  subject, `trait_satisfied` validates: `Sized`/`Send`/`Sync`/`Drop` are
  implicit, `Copy` consults `derive_copy` and builtin copy types, builtin
  `(trait, subject)` pairs come from `builtins.trait_impls`, and user
  `impl Trait for Type` blocks match by deep-resolved self type.
  Failure emits `E0210`.
* Trait methods called through a generic receiver substitute the trait's
  `Self` parameter with the bound subject before checking the call.

## Patterns and exhaustiveness

* Patterns bind with the expected type: tuple patterns require a tuple
  type (fresh element inferences only when the expectation is itself an
  inference), struct/enum patterns resolve through the expected nominal
  type, or-patterns union their bindings.
* `match` on an enum without a wildcard/irrefutable arm reports `E0220`;
  variant coverage is computed from `resolve_variant_offline` (index only —
  irrefutability is decided from the *pattern payload* versus the variant
  arity). Literal/`_` arms are tracked for reachability; `let` patterns
  must be irrefutable.

## Defined boundaries (MVP)

* Const evaluation is limited to literal folding for array lengths and
  `const` values (`E0230` reserved for the full evaluator).
* No full HIR/MIR: results are keyed `(FileId, NodeId)` on the model.
* Out of MVP (documented, not claimed): `E0405` overlapping projections,
  `E0421` pinning, `E0602`/`E0603` async-send analysis, full `E0412`
  view-escape rules beyond the local-escape case, `E0801` language-server
  contracts.

## Tests

`compiler/nexa-sema/tests/semantic.rs` (inference, mismatch, generics,
traits, exhaustiveness, async, determinism) plus unit tests in `types.rs`
(canonical interning, literal parsing, constraint determinism) and `lib.rs`
(core pipeline, `E0101`/`E0201` basics).
