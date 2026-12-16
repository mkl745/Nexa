# Semantic Analysis (Phase 04)

This document describes Nexa's semantic analysis pass: symbol infrastructure,
module/import resolution, semantic validation, and the stable diagnostic
surface. Type representation and checking are covered in
[TYPE_CHECKER.md](TYPE_CHECKER.md); the MVP ownership/resource checker is
covered in [OWNERSHIP_IMPLEMENTATION.md](OWNERSHIP_IMPLEMENTATION.md).

## Entry point and pass order

```rust
pub fn analyze(
    units: Vec<SourceUnit>,   // file, module path, parsed program
    sources: &mut SourceMap,
    surface: Surface,
) -> (SemanticModel, Diagnostics)
```

Pipeline (deterministic; same input → same diagnostics):

1. **External module loading** — `mod x;` items load `x.nx` or `x/mod.nx`
   next to the declaring file. Two layouts for one module → `E0103`.
2. **Item collection** — structs, enums, traits, impls, functions, consts,
   type aliases, inline modules, `use` declarations; duplicate definitions
   in one scope → `E0102`.
3. **Import resolution** — `use path::to::item`, groups
   (`use a::{b, c}`), and aliases (`use a::b as c`, including whole-module
   aliases such as `use std::filesystem as fs`). Unresolved module prefixes
   → `E0105`; unresolved items inside a real module → `E0104`; private items
   → `E0112` at the use site and at each reference.
4. **Dependency ordering** — modules are ordered by a Kahn topological sort
   with lexicographic tie-breaking; cycles fall back to creation order and
   are reported as warnings (`W0420` cycle family is reserved; cycles do not
   block analysis).
5. **Signature resolution** — parameter/result types, generic parameters and
   bounds (`T: Bound` and `where` clauses), impl blocks (self type, trait
   ref, coherence `E0211`), constants, type aliases (`E0214` cycles),
   recursive-type size check (`E0215`), FFI signatures (`E0502`).
6. **Body checking** — see TYPE_CHECKER.md and OWNERSHIP_IMPLEMENTATION.md.

## Symbol infrastructure

* `SymbolTable` owns stable `SymbolId`s, module tree (`add_module`,
  `add_child`), scopes (`new_scope`, `lookup_scope`), and per-module item
  tables.
* **Lookup precedence** inside a function: local scope chain (innermost
  first, shadowing allowed) → module item chain (own module, then parents,
  visibility-checked) → prelude (`Ok`, `Some`, `print`, primitive type
  names, builtin traits). A `use` binding lives in its module's item table
  and resolves to either a symbol or a child module.
* **Visibility** — items default to private; `pub` exports to parent
  modules. `is_visible(symbol, from)` gates every cross-module reference;
  violations are `E0112`. Public signatures leaking private types would be
  `E0115` (checked during signature resolution).
* **Shadowing** — inner-scope redeclaration is allowed; same-scope
  duplicates are `E0102` (import collisions deliberately bind through the
  precedence chain rather than erroring).
* **Cross-module references** — `a::b::c` value paths resolve prefix
  segments as modules or types, then the final segment as an item, a
  variant, or an associated item (`Type::assoc`).

## Semantic validation

| Concern | Code |
| --- | --- |
| Unknown name / type / associated item | `E0101` |
| Ambiguous module source (two layouts) | `E0103` |
| Unresolved import item | `E0104` |
| Unresolved module prefix in `use` | `E0105` |
| Duplicate definition | `E0102` |
| Private item used across modules | `E0112` |
| Private type in public signature | `E0115` |
| Unknown attribute (whitelist: `repr`, `cfg`, `test`, `pin`, `must_use`, `unstable`) | `E0701` |
| Raw deref / foreign call outside `unsafe` | `E0501` |
| Non-FFI-safe type or unsupported ABI at `extern` boundary | `E0502` |
| `.await` outside `async` context | `E0601` |
| `break`/`continue` misuse (outside loops, value breaks) | `E0216` |

Control-flow validation (unreachable statements after `return`/`break`,
divergence through `if`/`match`/`loop` arms) is performed during body
checking; unreachable code is reported with the `W`/`E` families recorded in
`ERROR_SEMANTICS.md` §4.

## Diagnostics contract

* All diagnostics are [`nexa_diag::Diagnostic`] values with
  `Stage::{Resolve, Type, Borrow}` for semantic findings, a primary span,
  labels, and actionable notes.
* Codes are centralized in `compiler/nexa-sema/src/diag_codes.rs`.
  Phase-04 additions beyond `ERROR_SEMANTICS.md` §4:
  * **`E0403`** — assignment to an immutable binding/place (complements the
    `E0402` borrow-conflict family).
  * **`E0216`** — `break`/`continue` used outside a loop or with a value
    from a non-value loop.
* Rendering and JSON output are unchanged from `nexa-diag` (schema v1).

## CLI

```
nexa check [--surface compact|pro|mixed] <file.nx>
```

Parses, runs semantic analysis, renders all diagnostics, and exits `1` if
any error was reported (parse or semantic); exits `0` with
`check passed: N function(s) analyzed` otherwise.

## Known standalone limitation

`examples/language/valid_core.nx` intentionally contains
`use math::sum as add;` whose module file lives in
`examples/language/modules/` (the Phase-05 module fixture). Analyzed
standalone, the file therefore yields exactly one `E0105` for that import;
the semantic regression test pins this behavior.

## Tests

`compiler/nexa-sema/tests/semantic.rs` — 36 tests across inference,
mismatch, generics, traits, module resolution, ownership, exhaustiveness,
async, negative cases, fixture regressions, and determinism. Unit tests in
`symbols`, `types`, `ownership`, and `lib` cover interning canonicality,
lookup precedence, shadowing, and the core pipeline.
