# Nexa Core Language Specification

**Status:** Phase 02 normative specification, draft language release `0.1.0` (2026-12-16).  **Applies to:** Core edition `2027`, Compact and Pro surfaces.  **Keywords:** MUST/MUST NOT/SHOULD are normative.

## 1. Authority, decisions, and conflict resolution

This document and the companion grammar/type/memory/concurrency/module/error documents are the Phase 02 authority. Phase 01 establishes a native AOT, statically typed, GC-free language; two surfaces lower to one canonical AST/HIR; braces are mandatory; evaluation order is deterministic; `Result`/`Option` are explicit; panic aborts; async is stackless and structured; FFI uses explicit C ABI/NIDL; package dependencies form a DAG. ADR-0002, ADR-0004 v2, ADR-0005 and ADR-0011 were checked against these choices.

**Resolved specification gaps (not silent redesigns):** (1) Phase 01 calls out default arguments and trailing-closure/builder syntax in architecture/HIR sketches but gives no contract; neither is Core v0.1 syntax. UI architecture examples are illustrative and must be rewritten using ordinary function calls. (2) ADR-0004 says parameters default to `borrow`, while architecture sketches use Rust-like references and older examples sometimes say `&`; this spec chooses explicit `borrow` on declarations, with omitted mode meaning `borrow`, and no `&T` syntax in safe code. (3) Compact inferred bindings cannot infer from an untyped `None`/empty collection or overloaded operators: contextual expected type is required. (4) Phase 01 describes async as Phase 8+ while specifying its semantic model; async syntax is reserved and specified here but not required in MVP 1. (5) generic/trait syntax and coherence, integer overflow, numeric literal typing, nullability, formatting and task cancellation lacked precise rules; this spec defines them below. (6) ADR-0004's `view(owner)` denotes an ownership-analysis category, not a source expression; views are produced by library methods and cannot be named/stored beyond their inferred scope. These resolutions preserve the Phase 01 architecture and constrain the v0.1 surface.

The ownership design is **specified, not implemented or proven**: ADR-0004's finite Python model is not a compiler soundness proof. The C backend must preserve the normative move/borrow/RAII behavior; Phase 04 remains responsible for CFG dataflow, adversarial tests, and soundness evidence.

## 2. Language identity and conformance

Nexa is a compiled, statically typed, expression-oriented systems/application language. Source is parsed, resolved, typechecked, checked for ownership, lowered to shared HIR/MIR, then compiled AOT. The language defines target-independent results for well-defined programs; target-specific APIs, integer widths, FFI layout and scheduling are explicit profile/target interfaces. Safe programs contain no undefined behavior. A compiler MAY reject resource exhaustion, unsupported target features, or implementations exceeding documented limits.

### 2.1 Versions, editions, modes

Language release is SemVer (`0.1.0` here). `edition = "2027"` is a package-level syntax/semantic compatibility selector, not a compiler version. Pre-1.0 changes require ADR, migration note and updates to tests/examples. Post-1.0 breaking changes require a new edition; old editions remain supported by newer compilers. Sources end in `.nx`; interfaces use `.nidl`; manifests are `nexa.toml`; UTF-8 without BOM is required (invalid UTF-8 is a lexical error). Newlines may be LF or CRLF and are normalized only for tokenization, never for byte spans.

A file/package selects `surface = "compact" | "pro" | "mixed"` in its manifest. File extensions do not select a surface. A mixed package may use surface-specific constructs per item, but one item cannot mix dialects; `nexa fmt --surface` converts supported constructs. Both use identical tokenization, keywords, braces, types, and semantics. No significant indentation. In Compact, NEWLINE is a separator only in source/module item lists and executable block statement lists; inside parentheses/brackets, declaration headers, struct/enum field lists, match-arm lists and expressions it is trivia (the grammar's commas/semicolons still delimit those lists). The parser inserts a statement boundary at a newline in a statement-list context iff the preceding parsed construct is complete and the next token is not a continuation token. Continuation tokens are binary/assignment/range operators, `(`, `[`, `.`, `?`, `as`, `::`, `,`, and `else`; a completed construct followed by any other token ends the statement. An explicit `;` always ends a statement in either surface. This rule is syntax-contextual and does not depend on indentation.

### 2.2 Conformance levels

* **Core-2027:** grammar, types, evaluation order, ownership, errors, constants and synchronous execution defined here.
* **Async-2027:** Core plus `async`, `await`, structured scopes, executor contracts, channels and synchronization; requires `nxr-async`.
* **Interop-2027:** Core plus declared `extern "C"`, `repr(C)`, NIDL and audited unsafe operations.
* **Profile conformance:** a compiler/runtime reports supported target triple, integer widths, panic strategy (only abort conforms), atomic widths, and available library modules. Unsupported APIs are compile-time unavailable, not runtime stubs.

An implementation MUST identify language version, edition, surface and profile in machine-readable compiler metadata. `unsafe` does not make undefined behavior defined; it transfers stated obligations to the author.

### 2.3 Lexical contract

Lexer uses maximal munch for operators/punctuation; keywords match complete normalized identifier tokens only. Multi-character operators are `:: -> => == != <= >= && || << >> += -= *= /= .. ..=`; `..=` is recognized before `..`, and each multi-character token before its prefixes. Whitespace separates tokens; line endings produce NEWLINE trivia/token as needed by Compact statement termination. Line comments start `//` through line end. Block comments `/* ... */` nest; unterminated comments are E0002. Strings use `"..."`; chars use `'x'` and contain exactly one Unicode scalar or escape; byte strings use `b"..."` and each raw source character must encode as one byte or use `\\xNN`. Escapes are `\\n \\r \\t \\\\ \\" \\' \\0 \\u{H...} \\xNN`; Unicode escapes are valid only in text/char literals. Newline in ordinary strings/chars is invalid; multiline raw strings are deferred. Numeric literals support decimal, `0x`, `0o`, `0b`, embedded single underscores between digits, optional suffix `i8/i16/i32/i64/i128/isize/u8/u16/u32/u64/u128/usize/f32/f64`; leading/trailing/consecutive underscores and malformed digits are lexical errors. Decimal floats require a decimal point with digit on both sides or exponent `e/E[+-]?digits`; no implicit exponent-only integer float. `1..4` lexes as INT, `..`, INT (a decimal point belongs to a float only when followed by a digit and not starting `..`).

### 2.4 Source, identifiers, Unicode

Source is UTF-8. Identifiers are Unicode 15.1 XID_Start followed by XID_Continue, with `_` permitted as a first character only for discard/pattern wildcard; identifiers are NFC-normalized for symbol identity, and a non-NFC spelling receives a diagnostic with a normalization fix. Confusable characters are not merged; security lint may warn. Identifiers are case-sensitive. No bidi control characters are allowed in identifiers. `_` alone is wildcard/discard, not a bindable identifier. Backtick identifiers are not supported.

Keywords are globally reserved: `as async await break const continue defer else enum extern false fn for if impl in let loop match mod module move mut pub public ref return ret self Self static struct take trait true type unsafe use where while`. `mod`/`module`, `pub`/`public`, `ret`/`return` are token aliases. `borrow` is a parameter mode/contextual keyword, and `mut` is reserved. Future-reserved keywords: `macro`, `yield`, `dyn`, `union`, `virtual`; these are diagnosed as reserved rather than accepted as names.

### 2.5 Formatting

`nexa fmt` uses four-space indentation, braces on declaration/control-flow lines, one item per line, trailing commas in multiline lists, spaces around binary operators, no spaces around postfix operators or `::`/`.`, and exactly one blank line between top-level items. Formatter does not alter comments or literal contents. It emits canonical surface syntax and final newline. Formatting is semantics-preserving; conversion that cannot represent a construct in the requested surface fails with a source-located diagnostic and changes no file. **Whole-file `nexa fmt` qualifier (Phase 12B / PD-10, 2026-12-25):** whole-file canonical printing is AST-based and cannot preserve comments (`OQ-EDT-01` OPEN); the CLI therefore *refuses* to format any file containing comments (non-zero exit, file untouched) rather than deleting them. The no-alter guarantee above applies to comment-free whole-file formatting and to localized trivia-preserving formatting (LSP/agent, ADR-0042), which preserves comments byte-for-byte.

## 3. Compilation, runtime, target-independent semantics

A hosted binary has exactly one entry `fn main() -> ()` or `fn main() -> Result<(), E>`; parameters are not accepted in Core-2027 (arguments/environment use `nxr-sys`). Normal unit return exits status 0; `Ok(())` exits 0; `Err(e)` is rendered by the runtime to standard error and exits nonzero. Library targets have no `main`. Bare-metal targets define an explicit target entry attribute/API and are outside hosted Core conformance.

Compilation pipeline: UTF-8/tokenization → lossless CST → surface-neutral AST → module/name resolution → type/trait checking → ownership checking → HIR desugaring → MIR CFG/drop insertion/async state machine → target code. No source-to-source preprocessing is permitted. Both surfaces MUST produce equivalent canonical typed HIR after normalization. The implementation may use C11/C23 for MVP bootstrap, but C implementation details do not define language behavior.

Every expression is evaluated exactly once, left-to-right: callee then arguments in written order; receiver then arguments; operands left before right; struct fields in source order; array/tuple elements in source order. Short-circuit `&&` and `||` evaluate the right operand conditionally. Assignment evaluates place components then RHS, RHS before store. No unspecified evaluation order.

Runtime assumptions: native AOT, no language GC, abort-on-panic, deterministic lexical destruction, no implicit OS thread creation, no implicit network/filesystem permissions. `core` profile may have no allocator; allocation APIs require allocator-capable profile. Observable I/O, clocks, entropy, network and filesystem are library/platform effects. Floating point follows IEEE-754 for supported operations except NaN payload/sign propagation is target-dependent; no fast-math unless explicitly requested and marked non-conforming to strict FP.

## 4. Core declarations and semantics

The exact production syntax is in `GRAMMAR_COMPACT.ebnf` and `GRAMMAR_PRO.ebnf`; semantic rules below govern both.

### 4.1 Bindings, scope, functions

A `let` binding is immutable unless declared `mut`. Initializer executes before binding enters scope; a binding is visible from the end of its declaration to end of lexical block. Inner scopes may shadow outer names; same-scope duplicate binding is an error. `const` is immutable, compile-time evaluated, and may only depend on literals, other constants and the restricted arithmetic operations defined in §4.5; const functions are not supported in v0.1. No implicit global mutable state.

Functions are top-level or associated items; local functions and nested declarations are excluded in v0.1. Parameters are immutable places by default and must have explicit types in both surfaces. Parameter mode is `borrow` (shared non-escaping view for call duration), `mut` (exclusive borrow), or `take` (ownership transfer). Omitted mode means `borrow`. Return type is mandatory in Pro and may be inferred in Compact only for non-generic, non-public, non-recursive functions with a body whose type is uniquely known. Public functions and recursive functions require explicit return types. Tail expression returns; `return expr` exits early. Unit return is `()`.

No overloading by return type. Same name may have disjoint generic impl methods only when trait coherence resolves uniquely; free functions cannot overload by parameter types in v0.1. Duplicate signatures are errors. Generic functions use explicit type params/constraints in Pro; Compact may infer call-site type arguments but declarations remain explicit when inference is ambiguous. No implicit numeric conversions.

### 4.2 Data, methods, traits, attributes

Struct fields are private by default; fields are initialized exactly once. Struct literals require all non-default fields (there are no default field values), field shorthand `{name}` is equivalent to `name: name`; update syntax is excluded. Enum variants are nominal, ordered declarations; payload variants construct like `E::V(args)`. Methods are defined in `impl Type` or `impl Trait for Type`; receiver modes are explicit (`borrow self`, `mut self`, `take self`) with omitted mode meaning borrow. Trait impl coherence: at most one impl for a given `(trait, concrete type)` in a package dependency graph, and either the trait or type must be local; blanket impls are permitted only when unifiable overlap is provably absent. Orphan/overlap violations are errors. Associated types are **not** selected for v0.1. Associated constants are supported: a trait may declare `const NAME: T;` and each concrete impl supplies exactly one compile-time value; a constant cannot be overridden by specialization. Type aliases are transparent, do not create identity, and may not be recursive. Only these v0.1 attributes are recognized: `#[derive(Debug, Eq, Clone, Hash, JsonCodec)]` on eligible structs/enums; `#[repr(C)]` on FFI-safe structs/tagged enums; `#[cfg(...)]` on items/modules with target/feature predicates; `#[test]` on test functions; `#[must_use]` on functions/types; `#[unstable(feature = "name")]` on library APIs; `#[pin]` on supported async fields/future types; and `#[serde(unknown = "ignore")]` on JsonCodec-derived records. Each attribute has a schema and placement check; `derive` names are typechecked and eligibility-checked. Arbitrary procedural macros are forbidden. Unknown compiler attributes are errors unless namespaced `tool::`, in which case they are preserved in CST and ignored semantically.

### 4.3 Patterns and control flow

Patterns include wildcard, binding, literals, tuples, struct fields, enum variants, and or-patterns with identical binding sets/modes. `match` is exhaustive and arms are tested in source order; overlapping unreachable arms are warnings or errors if statically certain. Matching an owned scrutinee consumes it unless its type is Copy; matching a borrowed place inspects by borrow, binds non-Copy payloads as scoped borrows, and copies Copy payloads. Explicit binding `mut` means a mutable local binding, not a mutable borrow of the scrutinee. `if` conditions are Bool. `while`, `loop`, `for x in expr`, `break`, `continue` use standard lexical control flow; `for` desugars through `IntoIterator` and consumes the iterator. `break` may carry a value only from `loop`; loop result type is the join of break values. `return`, `break`, `continue`, `?`, and panic are control-flow exits. No implicit fallthrough.

### 4.4 Closures, initialization, destruction

Closures are `|params| expr` or `|params| { ... }`, infer parameter types only from an expected function type or unique call context. Default capture is borrow for non-escaping closures; explicit `move |...|` captures referenced bindings by move/copy. Escaping closures require move captures. Closure call capability is inferred: shared captures permit repeatable call, mutable captures require exclusive mutable call, and consumed captures produce a one-shot call that moves the closure. Closure body follows left-to-right evaluation and lexical scopes. Values initialize in declaration order; on normal exit or `?`/return/break, initialized locals drop in reverse declaration order. `defer expr` registers an action executed LIFO before local drops in that scope; defer captures current locals by borrow, cannot outlive that scope, and may not transfer control. Panic abort skips cleanup. `Drop` is deterministic and cannot fail/return; destructors must not unwind.

### 4.5 Compile-time and constants

Const evaluation is deterministic, bounded (implementation limit exposed in diagnostics), side-effect-free and target-independent; v0.1 const initializers are limited to integer/bool/char/string literals, constant paths, parentheses, and integer `+ - *` expressions (the grammar's `const_expr`). Const functions, aggregate constructors and const generic evaluation are deferred despite the Phase 01 compiler-architecture sketch mentioning simple pure const functions. No I/O, allocation with observable identity, floating-point environment access, or target queries. `static` mutable is not safe Core; immutable `static` requires `Sync` and constant initialization. Conditional compilation uses manifest/build target predicates only; no arbitrary environment reads in source.

## 5. Operators and precedence

From lowest to highest: assignment `= += -= *= /=` (right-associative; assignment is statement/expression of Unit), range `.. ..=` (non-associative; only valid in range/iteration contexts), `||` (left), `&&` (left), comparisons `== != < <= > >=` (non-associative; chaining rejected), bitwise `|`, `^`, `&` (left, each precedence level in that order), shifts `<< >>` (left), additive `+ -` (left), multiplicative `* / %` (left), unary `! - + ~ *` (right; `*` dereferences), cast `as Type` (left-to-right postfix tier), call/index/field/`.await`/`?`/path postfix (left). Range operators are non-associative; custom operators are not supported. `?` applies only to `Result<T,E>` or `Option<T>` and has the enclosing return's compatible type. Assignment targets mutable places only.

## 6. Modules, package and visibility

See `MODULE_SYSTEM.md`. A source file is a module; directory `mod.nx` is the directory module. Module declarations are manifest/file-layout derived; `mod path;` includes child file. Imports are explicit `use path::{Name as Alias}`; no implicit prelude beyond `core` primitive names. Private is default; `pub` exposes item, not its fields/methods automatically. Package graph must be acyclic. Conditional modules are selected by target/cfg at build time.

## 7. Diagnostics and errors

Compile-time failures prevent artifact emission. Diagnostics use codes/spans/schema rules in `ERROR_SEMANTICS.md` and Phase 01 JSON schema v1. Recoverable failures are `Result`; absence is `Option`; panic is abort. No exception handling, implicit unwrap, null, or catch. `?` propagates compatible errors with `From` conversion. Runtime bounds/division/borrow violations panic and abort unless operation is represented as `Result` by its API.

## 8. Required implementing limits and no silent ambiguity

An implementation documents finite limits (parser nesting, generic recursion, const steps, symbol size, array size). Exceeding a limit yields diagnostic/resource failure, never guessed meaning. Unresolved names, ambiguous trait selection/inference, unsuffixed integer overflow, non-exhaustive patterns, unsupported feature/profile, and unrepresentable Compact↔Pro conversion are errors. No implicit unwrap, clone, allocation, conversion, async scheduling, or ownership escape.

## 9. Initial and deferred surface

Core v0.1 includes functions, bindings, structs/enums, generics/traits, matches, loops, modules/imports, `Option`/`Result`, closures, ownership modes, restricted unsafe/FFI syntax and constants. Async syntax and semantics are specified, but availability is Async-2027 (Phase 8 runtime). No macros, default arguments, operator overloading, custom operators, reflection, dynamic dispatch, trait objects, exceptions, GC, implicit conversions, coroutines/yield, or associated types in v0.1.
