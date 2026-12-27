# Nexa Language Tutorial

> **Status (2026-12-26):** the program fragments below are taken from the
> committed examples (`examples/language/`) or the specification
> (`docs/specification/LANGUAGE_SPEC.md`). Where a fragment was executed to
> verify behavior it says so; fragments that only illustrate a rule are
> labelled **illustrative**. Nexa is pre-release — nothing here is a
> stability promise; see `docs/release/KNOWN_LIMITATIONS.md`.

## 0. The one idea to hold onto

Nexa has exactly one ownership rule and it applies everywhere: **every value
has exactly one owner**. When ownership moves, the old binding is dead.
Borrowing lends read (or, exclusively, write) access without moving.
There are no exceptions and no implicit
`null`; failure is a value (`Result<T, E>`) and propagation is `?`.

## 1. A first program

Compact (`examples/language/hello_compact.nx` — executed, prints `Nexa`):

```nx
use std::console::{print, IoError};

fn greet(name: str) -> Result<(), IoError> = print(name)

fn main() -> Result<(), IoError> {
    let name = "Nexa"
    greet(name)?
    Ok(())
}
```

The same program in Pro (`examples/language/hello_pro.nx` — executed,
prints `Nexa`):

```nx
use std::console::{print, IoError};

fn greet(borrow name: str) -> Result<(), IoError> {
    print(name)
}

fn main() -> Result<(), IoError> {
    let name: borrow str = "Nexa";
    greet(name)?;
    Ok(())
}
```

Differences that matter:

- Compact elides lifetimes/borrow annotations and uses
  `= expr` for single-expression bodies; Pro writes `borrow name: str` and
  `borrow str` explicitly.
- Compact allows inference from usage; Pro requires more explicit types at
  item boundaries. Both compile to the same semantic model — see
  `docs/guides/COMPACT_VS_PRO.md` and
  `docs/specification/COMPACT_PRO_EQUIVALENCE.md`.

## 2. Functions, `let`, mutability, shadowing

- `let x = 42` immutable; `let mut x: I32 = 0` mutable; no `var`.
- Shadowing in a nested scope is allowed and is how you re-bind with a new
  type: `{ let x: I32 = 2; x }` shadows an outer `x: I32 = 1`.
- `const LIMIT: I32 = 8 * 2;` — compile-time constants.

(From `examples/language/valid_core.nx`, the conformance-positive corpus.)

**Integers:** `I32`/`I64` (width-explicit); literals like `3i64` annotate
width in Pro.

## 3. Data: structs, enums, match

```nx
struct Point { x: I32, y: I32 }

pub enum Maybe<T> { Empty, Full(T) }

fn example_12(value: Maybe<I32>) -> I32 {
    match value { Maybe::Empty => 0, Maybe::Full(n) => n }
}
```

(From `valid_core.nx`.) `match` is **exhaustive** — there is no fall-through
and no silent wildcard for ownership-relevant cases. Exhaustiveness is what
lets the ownership system prove that every owned path is accounted for.

## 4. Ownership move vs borrow

```nx
fn inspect(value: borrow String) -> Usize { value.len_bytes() }
fn append(mut value: String) -> () { value.push_str("!"); }
fn consume(take value: String) -> String { value }

fn move_and_reuse() -> Usize {
    let first = String::from("owned")
    let second = consume(first)     // `first` is moved; using it would be an error
    inspect(second)                 // borrows `second`; it stays valid
}
```

(From `examples/language/ownership.nx`, a semantics fixture — **no `main`**,
so `nexa run` reports `E0920 … no main entry function found`; that is the
expected outcome for this file.)

- `borrow name` / `borrow value` — shared, read-only borrow.
- `mut value` — exclusive, mutable borrow (Called "`mut`" receiver).
- `take value` — ownership transfer (move).
- After a move the source binding is unusable; after a borrow it is usable
  again once the borrow ends.

## 5. Errors are values: `Result<T, E>` and `?`

```nx
// Core-2027 typed error handling; no exceptions or implicit unwrap.
enum InputError { Empty, InvalidNumber }

fn parse_input(text: borrow str) -> Result<I32, InputError> {
    if text.is_empty() { return Err(InputError::Empty); }
    Ok(7)
}

fn process(text: borrow str) -> Result<I32, InputError> {
    let value = parse_input(text)?
    Ok(value + 1)
}
```

(From `examples/language/errors.nx` — executed with `nexa run`, exits 0.)

`?` unwraps `Ok` or returns the `Err` from the enclosing function. There is
no exception mechanism anywhere in the language; a panic is a defect, not
control flow (see `docs/specification/ERROR_SEMANTICS.md`).

## 6. Deterministic cleanup

`defer cleanup()` runs its argument when the scope exits, on every path —
the Nexa answer to `finally`, but scoped and explicit (see
`docs/specification/MEMORY_MODEL.md`).

## 7. Concurrency in one line

`Shared::new(Mutex::new(x))` gives a shared, mutex-protected cell
(`std::sync::Mutex`, `std::memory::Shared`); locking yields a guard whose
`get_mut()` lends exclusive access. Async supervision lives in
`docs/runtime/ASYNC_MODEL.md` — note that Nexa-level pending futures are
not implemented yet (every `await` completes on first poll; see
`KNOWN_LIMITATIONS.md`).

## 8. Modules

`mod arithmetic { pub fn sum(a: I32, b: I32) -> I32 { a + b } }` followed by
`use arithmetic::sum as add;` — namespaces are explicit, imports are named,
there is no glob-import-everything mode in Compact core examples. Module
system reference: `docs/specification/MODULE_SYSTEM.md`.

## 9. What is intentionally absent (today)

- No garbage collector, no reference cycles, no global mutable state.
- No exceptions, no `null`, no implicit `Option` unwrapping.
- Fail-closed boundaries: WASI execution (`E0846`), heap/UI profilers
  (`E0847`), whole-file formatting of commented files (`nexa fmt` refusal,
  `OQ-EDT-01`) — see `docs/release/KNOWN_LIMITATIONS.md`.
- Deeply nested expressions can abort the compiler (`F-12D-04`, ~600 levels)
  — loud failure, not silent corruption.

## 10. Read next

| Topic | Document |
|---|---|
| Formal grammar | `docs/specification/GRAMMAR_COMPACT.ebnf`, `GRAMMAR_PRO.ebnf` |
| Full language reference | `docs/specification/LANGUAGE_SPEC.md` |
| Type system | `docs/specification/TYPE_SYSTEM.md` |
| Memory model | `docs/specification/MEMORY_MODEL.md` |
| Errors | `docs/specification/ERROR_SEMANTICS.md` |
| Compact ⇔ Pro | `docs/specification/COMPACT_PRO_EQUIVALENCE.md` |
| Conformance corpus (positive/negative) | `docs/specification/CONFORMANCE_TESTS.md`, `examples/language/` |
