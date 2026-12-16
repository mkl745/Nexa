# Compact and Pro Equivalence Contract

## 1. Invariant

Compact and Pro are source notations for one language, not separate dialects. The lexer, keyword set, token meanings, braces, operator precedence, evaluation order, typechecker, ownership checker, canonical AST/HIR, MIR and runtime are shared. For a program representable in both surfaces, after parsing and surface normalization, canonical typed HIR must be byte-identical modulo source-span/trivia maps. Any discrepancy is a compiler bug. No surface-specific runtime behavior or implicit ownership rule exists.

## 2. Syntax differences permitted

Compact permits (a) inferred local binding types, (b) inferred return types only for private non-generic non-recursive functions under LANGUAGE_SPEC restrictions (parameter types remain explicit), (c) omitted semicolon at a clear newline statement boundary, (d) expression-bodied function `fn f(...) = expr`, (e) field shorthand in struct literals, and (f) implicit tail return. Pro requires explicit binding/parameter/result types, semicolons for non-tail statements, block-bodied function and explicit `return` when a function's tail is not used. Both accept explicit syntax; `nexa fmt --surface pro|compact` prints canonical form.

No significant indentation, trailing closure, default argument, implicit clone/conversion, or alternate operator spelling. Zero-parameter closures are written `| |` (the spaces ensure two `|` tokens rather than logical-or `||`); the formatter always retains this spelling. `pub/public`, `mod/module`, `ret/return` are lexical aliases and normalize to canonical `pub`, `mod`, `return` in HIR.

## 3. Pair examples

### Function + binding
Compact:
```nx
fn add(a: I32, b: I32) = a + b
fn main() { let total = add(2, 3); print(total) }
```
Pro:
```nx
fn add(borrow a: I32, borrow b: I32) -> I32 { return a + b; }
fn main() -> () { let total: I32 = add(2, 3); print(total); }
```
Equivalent normalized shape: `add(I32,I32)->I32` and main local initialized from call, then print.

### Data + pattern matching
Compact:
```nx
enum Maybe<T> { Empty, Full(T) }
fn value(x: Maybe<I32>) -> I32 = match x { Maybe::Empty => 0, Maybe::Full(n) => n }
```
Pro:
```nx
enum Maybe<T> { Empty, Full(T), }
fn value(borrow x: Maybe<I32>) -> I32 { match x { Maybe::Empty => 0, Maybe::Full(n) => n, } }
```
Both use same enum identity/pattern tree; parameter is shared borrow in both.

### Error propagation
Compact:
```nx
fn count(path: borrow Path) -> Result<I32, IoError> = parse(fs::read_to_string(path)?)
```
Pro:
```nx
fn count(borrow path: Path) -> Result<I32, IoError> { return parse(fs::read_to_string(path)?); }
```
Both lower `?` identically; no catch/unwrap.

### Generic function
Compact:
```nx
fn first<T: Copy>(items: [T]) -> Option<T> = if items.len() == 0 { None } else { Some(items[0]) }
```
Pro:
```nx
fn first<T: Copy>(borrow items: [T]) -> Option<T> { if items.len() == 0 { None } else { Some(items[0]) } }
```

## 4. Conversion algorithm and limitations

`nexa fmt --surface` parses to lossless CST, validates program, lowers to canonical AST, then prints target surface. Compact inference is materialized in Pro using resolved types; Pro annotations may be omitted by Compact only if inferred types meet restrictions. Compact expression-bodied `= expr` becomes block with tail expression; Pro tail expression converts to compact `= expr` only for expression-only body, otherwise braced block. Pro semicolons become Compact newline separators only when newline cannot continue expression; otherwise formatter keeps braces/semicolon. Field shorthand expands to `field: field` if Pro style requests explicitness. Compact cannot omit types when generic or public boundary requires them; conversion fails with a diagnostic instead of inventing annotations. Comments and source spans are preserved where possible; semantic node span maps are regenerated; comments in structurally unrepresentable locations remain attached to nearest syntax node or produce conversion warning. No text substitution/preprocessor.

## 5. Equivalence tests

Each paired test parses both forms and compares normalized AST/HIR serialization after canonicalizing source identifiers, DefIds, inferred type annotations and spans. Tests cover control flow, generics, Result `?`, destructuring, closures, modules and ownership modes. Comparison excludes trivia/source spans only. Runtime differential tests compile both and compare observable output/exit status. Examples are in `examples/language/equivalence.nx` and the conformance matrix.
