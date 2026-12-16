# Intermediate Representations: HIR and MIR (Phase 05)

This document specifies the two compiler intermediate representations introduced
in Phase 05: the typed, surface-independent **HIR** (`compiler/nexa-hir`) and
the monomorphized, explicit-ownership **MIR** (`compiler/nexa-mir`). Lowering
passes are detailed in [LOWERING.md](LOWERING.md), optimization passes in
[OPTIMIZATION.md](OPTIMIZATION.md), and the frozen backend ABI and C11 target
in [CODEGEN.md](CODEGEN.md).

## Pipeline position

```text
Source (.nx)
  -> nexa-lexer / nexa-parser   (AST, surface-aware)
  -> nexa-sema::analyze_full    (AnalysisOutput: SemanticModel + resolution maps)
  -> nexa-hir::lower_to_hir     (HirCrate: canonical, surface-independent, typed)
  -> nexa-hir::verify_hir       (VerifiedHir / E0902)
  -> nexa-mir::lower_to_mir     (MirProgram: monomorphized CFG + explicit drops)
  -> nexa-mir::verify_mir       (VerifiedMir / E0910..E0915)
  -> nexa-mir::optimize_mir     (O0 / O1 / O2 + re-verification)
  -> nexa-codegen::CodegenBackend (Backend 0: nexa-codegen-c -> strict C11 -> ELF)
```

All four new crates (`nexa-hir`, `nexa-mir`, `nexa-codegen`, `nexa-codegen-c`)
enforce `#![forbid(unsafe_code)]`, `#![warn(missing_debug_implementations)]`,
and add **zero** new external crate dependencies.

---

## 1. HIR (`compiler/nexa-hir`)

### Design goals

- **Dual-surface equivalence** ([ADR-0002](../decisions/ADR-0002-dual-surface-syntax-model.md)):
  equivalent Compact and Pro programs lower to byte-identical canonical HIR
  dumps (`dump_crate_canonical` / `dump_fn_canonical`), stripping spans,
  surface markers, parameter-mode defaults, struct-field shorthand, and
  expression-body vs. trailing-`return` block distinctions.
- **Explicit semantics**: every expression carries its resolved `HirTyId` and
  source `Span`; every name, field, variant, method, trait impl, and `const`
  is resolved to a stable numeric ID (`SymbolId`, `HirLocalId`, `DefId`,
  `HirFnId`).
- **Pre-monomorphization**: generics remain parametric (`HirTy::Param`), and
  `async` functions retain `is_async: true` and `HirExprKind::Await` so MIR can
  inspect and cleanly reject unsupported async execution with `E0801`.

### Core structures (`src/ir.rs`)

- **`HirCrate`**: interned `HirTypeArena`, nominal definitions (`defs` map),
  traits and `impl` blocks, module/local constant definitions, `extern "C"`
  declarations, functions (`HirFn`), and deterministic root/entry metadata.
- **`HirTypeArena` / `HirTy`**: canonical interner over primitives (`Unit`,
  `Never`, `Bool`, `Char`, `Byte`, `I8`..`I128`, `U8`..`U128`, `Isize`,
  `Usize`, `F32`, `F64`, `Str`, `String`), views (`Ref`, `MutRef`, `Slice`,
  `MutSlice`), aggregates (`Tuple`, `Array`, `Adt`), `FnPtr`, `RawPtr`,
  `Closure`, `Param`, and `Future`. `is_copy` reflects structural `Copy`
  minus owning containers (`Vec`, `Box`, `Shared`, `Mutex`) and `Drop` impls.
- **`HirFn`**: `symbol`, display `name`, `module_path`, `params` with resolved
  `ParamMode` (`Borrow` | `Mut` | `Take`), `ret_ty`, `generics`, `locals`,
  `body`, `is_async`, `is_pub`, and `span`.
- **`HirExpr` / `HirStmt` / `HirPattern`**: resolved literals, locals, paths,
  unary/binary ops, casts, calls (direct, builtin, extern, indirect, closure,
  trait method), field/index projections, struct/tuple/array/enum aggregates,
  `if`, `match`, `loop`, `while`, `for` (over ranges and iterables), `break`,
  `continue`, `return`, `defer` (expression), `await`, closures (with explicit
  capture list and capture mode), and `assign`. Postfix `?` is completely
  desugared during AST→HIR lowering (see [LOWERING.md](LOWERING.md)).

### Canonical printer & verification (`src/dump.rs`, `src/verify.rs`)

- `dump_crate` emits readable HIR with original names and spans;
  `dump_crate_canonical` normalizes generic parameter indices, local IDs, and
  omits spans/surface metadata for equivalence testing.
- `verify_hir` rejects leaked `Error` or unresolved inference types, out-of-range
  `HirLocalId`s, undefined nominal definitions, invalid pattern bindings, and
  returns diagnostics with stage `Stage::Hir`:
  - **`E0901`** (`E_HIR_LOWER`): AST→HIR lowering error (e.g., unresolved
    substitution or unsupported AST shape).
  - **`E0902`** (`E_HIR_VERIFY`): HIR structural/type invariant violation.

---

## 2. MIR (`compiler/nexa-mir`)

### Design goals

- **Monomorphized, concrete CFG**: no generic type parameters survive into MIR.
  Every function is a flat vector of `BasicBlock`s ending in a single
  `Terminator` (`BasicBlock { statements, terminator }`).
- **Explicit storage & ownership**: every local (`LocalId(0)` = return place,
  `1..=arg_count` = parameters, `> arg_count` = user locals and temporaries)
  has declared `OwnershipMeta { is_copy, needs_drop, is_view, is_temp }`.
  Lifetime boundaries are encoded via `StorageLive`, `StorageDead`, and
  `Drop` / `DropInPlace` statements, plus drop-flag locals for conditionally
  initialized or moved values.
- **Explicit checked arithmetic & safety traps**: signed/unsigned `+`, `-`,
  `*` lower to checked binary ops (producing `(value, overflow_bool)`) guarded
  by `TerminatorKind::Assert` unless `OverflowMode::Wrap` is configured.
  Division/remainder by zero, `MIN / -1`, shifts outside `[0, bit_width)`,
  out-of-bounds indexing, and out-of-range/`NaN` float-to-int casts are
  explicitly checked before execution.
- **Proof-carrying handoff**: `verify_mir` returns `Result<VerifiedMir,
  Diagnostics>`. `VerifiedMir` wraps `MirProgram` with a private constructor;
  `nexa-codegen` backends accept **only** `&VerifiedMir`, guaranteeing no
  unverified or post-optimization-corrupted MIR reaches codegen.

### Core structures (`src/ir.rs`)

- **`MirProgram`**: `types: MirTypeArena`, `functions: Vec<MirFn>`,
  `externs: Vec<ExternFn>`, `closures: Vec<ClosureDef>`, `statics`/`consts`,
  `entry: Option<MirFnId>`, and `overflow: OverflowMode`.
- **`MirTypeArena` / `MirTy`**: concrete primitives, `Adt(AdtId)` (with
  `AdtKind::{Struct, Enum}`, `AdtRole`, `repr_c`, `is_copy`, `drop_fn`,
  `c_name`), `Tuple`, `Array`, `Slice`, `MutSlice`, `Ref`, `MutRef`,
  `RawPtr`, `FnPtr`, `Closure(ClosureId)`, `Vec`, `Box`, `Shared`, `Mutex`,
  `LockGuard`, `Range`, `Future`, and `Never`.
- **`Linkage`**: `Internal` (default hidden visibility, including `nx_u_main`),
  `Exported` (`extern "C"` definitions or exported symbols), and `External`
  (`extern "C"` imports).
- **`Place` & `Projection`**: `Place { local, projections }` with `Deref`,
  `Field(usize)`, `Downcast(usize)`, and `Index(LocalId)`.
- **`Operand` & `Rvalue`**: `Copy(Place)`, `Move(Place)`, `Constant(MirConst)`;
  `Use`, `Ref { mutable, place }`, `AddressOf`, `Len`, `UnaryOp`, `BinaryOp`,
  `CheckedBinaryOp`, `Cast { kind, operand, ty }`, `Discriminant`,
  `Aggregate(AggregateKind, Vec<Operand>)`, `Repeat`.
- **`StatementKind`**: `Assign(Place, Rvalue)`, `SetDiscriminant`,
  `StorageLive(LocalId)`, `StorageDead(LocalId)`, `Drop(Place)`, `Nop`.
- **`TerminatorKind`**: `Goto(BlockId)`, `SwitchInt { discr, targets,
  otherwise }`, `Return`, `Unreachable`, `Assert { cond, expected, msg,
  target }`, `Abort { msg }`, `Call { func, args, destination, target }`, and
  `Suspend { value, state, destination, target }` (preserved only for `async`
  functions; rejected with `E0801` by the Phase 05 backend).
- **`Callee`**: `Direct(MirFnId)`, `Extern(ExternId)`, `Indirect(Operand)`,
  `ClosureCall(ClosureId, Operand)`, and `Runtime(RuntimeOp)` (explicit ABI
  for `nxr-core` operations: `Print*`, `Write*`, `String*`, `Str*`, `Vec*`,
  `BoxNew`, `SharedNew`, `MutexNew`, `MutexLock`, `LockGuardGet*`, `TryFrom*`,
  `ToString*`, `SplitAtMut`, `Panic`, `FsReadToString`, `Channel`, `Sleep`,
  etc.).

### MIR verifier (`src/verify.rs`)

`verify_mir` runs deterministic structural checks plus a forward fixed-point
dataflow pass over `(StorageState, InitState, RefOrigin)` and reports
diagnostics with stage `Stage::Mir`:

| Code | Constant | Invariant checked |
| --- | --- | --- |
| `E0910` | `E_MIR_CFG` | Non-empty body (when not `extern`), every block terminated, valid successor `BlockId`s, valid switch discriminants. |
| `E0911` | `E_MIR_TYPE` | Local/callee/ADT bounds, operand & rvalue type agreement, assignment/call/return type compatibility, `SwitchInt` integer/bool discriminant. |
| `E0912` | `E_MIR_UNDEF` | No read of uninitialized or definitely-moved local; return place `_0` definitely initialized on `Return`. |
| `E0913` | `E_MIR_OWNERSHIP` | No `Copy` of `!Copy` types, no use-after-move, no duplicate/unbalanced `StorageLive`/`StorageDead`, no `StorageDead` on parameters, no double-`Drop` of a non-reinitialized local. |
| `E0914` | `E_MIR_REF` | No reference to dead storage, no `&mut` to an immutable place, no write through an immutable reference, no returning a reference originating from a function-local stack slot. |
| `E0915` | `E_MIR_UNSUPPORTED` | Leaked `Error`/unsized slice types, `Suspend` inside non-`async` function, non-C-ABI `extern`, or monomorphization depth exceeding `MAX_MONO_DEPTH = 64`. |

Note: the dataflow pass tracks initialization and drops at whole-local
granularity (partial field moves inside a `match` destructuring remain a
documented Phase 05 boundary; see `reports/PHASE_05_REPORT.md`).
