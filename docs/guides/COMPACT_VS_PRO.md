# Compact vs Pro: which surface should you write?

> **Status (2026-12-26):** Compact and Pro are **one language**, not two
> dialects — see `docs/specification/COMPACT_PRO_EQUIVALENCE.md` (the
> normative contract). Everything on this page describes the in-tree state
> at the Phase 12H head. The two runnable programs cited below were
> executed 2026-12-26 and both print `Nexa`.

## The one-paragraph version

Both surfaces share the lexer keywords, operator precedence, evaluation
order, typechecker, ownership checker, HIR/MIR and runtime. After parsing
and surface normalization they must produce byte-identical typed HIR modulo
source spans (the "Equivalence Contract", enforced by the conformance
corpus in `examples/language/`). You cannot write something in Pro that is
"more correct" than Compact, or vice versa — the ownership and type rules
are identical.

## What actually differs

| Aspect | Compact | Pro |
|---|---|---|
| Local binding types | inferred (`let x = 42`) | explicit at item boundaries (`let x: I32 = 42`) |
| Return types | inferred only for private, non-generic, non-recursive functions; parameter types stay explicit | always explicit |
| Statements | semicolons optional at clear newline boundaries | semicolons required |
| Function bodies | `= expr` single-expression allowed | block body required |
| Borrows | `fn greet(name: str)` | `fn greet(borrow name: str)` |
| Tail expression | implicit return | explicit `return` unless tail-typed |

## The same program both ways

`examples/language/hello_compact.nx`:

```nx
fn greet(name: str) -> Result<(), IoError> = print(name)
```

`examples/language/hello_pro.nx`:

```nx
fn greet(borrow name: str) -> Result<(), IoError> {
    print(name)
}
```

Both verified by execution (2026-12-26). The `= expr` body and elided
borrow are the entire difference for this function.

## Guidance

- **Compact** — rapid prototyping, agent-generated code, exploratory
  scripts; the low-token surface designed for generation.
- **Pro** — libraries, public APIs, large codebases where the reader must
  see the types without inference.
- **Mixed** — both may appear in one package (`nexa fmt --surface mixed`
  exists); there is no "Compact packages vs Pro packages" distinction in
  the build system.
- When in doubt, write Pro for `pub` items and Compact for locals — the
  compiler treats them identically after normalization.

## Verification you can do yourself

```sh
nexa run examples/language/hello_compact.nx
nexa run examples/language/hello_pro.nx
```

`examples/language/equivalence.nx` is the machine-checked statement of the
invariant (it contains paired Compact/Pro sections used by the conformance
suite; it has no `main` and is not a runnable program).

**Not claimed:** any claim that one surface is faster, safer, or more
verifiable than the other. They are two notations; the safety story is the
shared ownership system (`docs/specification/MEMORY_MODEL.md`).
