# Core-2027 Conformance Suite

This suite is normative for expected acceptance/rejection and identifies the canonical diagnostic category. Fixtures are duplicated as source examples under `examples/language/`. A compiler conforms only if every positive fixture typechecks/compiles and each negative fixture is rejected with the expected stable code/category (exact prose may differ). Async/FFI examples require stated profile/feature.

## Valid cases (50)

Each numbered entry names the fixture construct and expected result. `examples/language/valid_core.nx` and `valid_advanced.nx` contain the source snippets; each section is an independent compilation unit unless stated.

| # | Feature | Expected |
|---:|---|---|
| 01 | `fn main() { print("hello") }` | accepts; prints hello |
| 02 | Compact inferred `let answer = 42` with expected I32 context | accepts |
| 03 | Pro explicit `let x: I64 = 3i64;` | accepts |
| 04 | immutable binding reads | accepts |
| 05 | mutable binding assigned once | accepts |
| 06 | inner block shadows outer binding | accepts; inner value local |
| 07 | `const LIMIT: I32 = 8 * 2` | accepts; compile-time value 16 |
| 08 | private struct + constructor inside module | accepts |
| 09 | public struct with explicit fields | accepts |
| 10 | generic `Pair<T>` | accepts |
| 11 | enum with unit and payload variants | accepts |
| 12 | exhaustive enum `match` | accepts |
| 13 | tuple destructuring | accepts |
| 14 | struct pattern with named fields | accepts |
| 15 | if/else expression returns same type | accepts |
| 16 | while loop increments mutable counter | accepts |
| 17 | loop with `break value` | accepts |
| 18 | integer range for loop | accepts |
| 19 | early `return` | accepts |
| 20 | recursive function with explicit return type | accepts |
| 21 | private nonrecursive Compact inferred result | accepts |
| 22 | non-capturing closure coerces to matching `fn` | accepts |
| 23 | scoped closure borrows immutable local | accepts |
| 24 | `move` closure takes owned String | accepts |
| 25 | `Copy` generic function | accepts |
| 26 | generic trait bound unique impl | accepts |
| 27 | trait method static dispatch | accepts |
| 28 | type alias resolves to same type | accepts |
| 29 | Option Some/None with explicit context | accepts |
| 30 | Result Ok/Err typed | accepts |
| 31 | Result `?` into compatible Result return | accepts |
| 32 | Option `?` into Option return | accepts |
| 33 | immutable borrow for call duration | accepts |
| 34 | exclusive mutable borrow | accepts |
| 35 | move String then use destination | accepts |
| 36 | Copy integer reused after call | accepts |
| 37 | `defer` runs LIFO before scope drop | accepts |
| 38 | Box unique ownership | accepts with alloc profile |
| 39 | Shared plus Mutex explicit interior mutation | accepts |
| 40 | scoped `split_at_mut` disjoint views | accepts |
| 41 | module `use` alias to public function | accepts |
| 42 | explicit `pub use` re-export | accepts |
| 43 | Compact and Pro add functions from equivalence file | same canonical HIR |
| 44 | UTF-8 string with multibyte Char | accepts |
| 45 | byte string literal into byte array | accepts |
| 46 | tuple and fixed-size array types | accepts |
| 47 | checked `TryFrom` conversion match | accepts |
| 48 | C `repr(C)` struct declaration | accepts Interop-2027 |
| 49 | unsafe raw pointer deref inside unsafe block | accepts, audited unsafe obligations |
| 50 | async function awaited inside async function | accepts only Async-2027 |
| 51 | task spawn in TaskScope | accepts only Async-2027 |
| 52 | bounded channel send/receive | accepts only Async-2027 |

At least 50 distinct valid cases are required; suite defines 52.

## Invalid cases (30)

| # | Invalid source/condition | Expected category |
|---:|---|---|
| 01 | invalid UTF-8 byte sequence | E0001 lexical |
| 02 | unterminated string literal | E0002 syntax |
| 03 | missing closing brace | E0002 parse |
| 04 | undeclared identifier | E0101 name |
| 05 | duplicate binding in same scope | E0102 duplicate |
| 06 | both `mod x;` path candidates exist | E0103 module ambiguity |
| 07 | import private item | E0112 privacy |
| 08 | public function leaks private type | E0115 privacy |
| 09 | package dependency cycle | E0120 package graph |
| 10 | assign String to I32 | E0201 type mismatch |
| 11 | unsuffixed integer exceeds all candidates | E0202/literal overflow |
| 12 | `let x = None` without expected type | E0202 inference |
| 13 | `Vec::new()` without element type/context | E0202 inference |
| 14 | call function with wrong arity | E0201 call type |
| 15 | no trait implementation for bound | E0210 trait |
| 16 | overlapping trait impls | E0211 coherence |
| 17 | match misses enum variant | E0220 exhaustiveness |
| 18 | const expression attempts filesystem read | E0230 const restriction |
| 19 | use non-Copy String after move | E0401 move |
| 20 | simultaneous live shared and mutable borrow | E0402 borrow |
| 21 | return borrow to local variable | E0410 lifetime |
| 22 | return borrow ambiguous across two inputs | E0411 lifetime |
| 23 | scoped view escapes owner | E0412 lifetime |
| 24 | use moved/uninitialized field | E0401 move |
| 25 | dereference raw pointer outside unsafe | E0501 unsafe |
| 26 | pass String directly through extern C | E0502 ABI |
| 27 | FFI ownership qualifier missing in NIDL | E0503 FFI |
| 28 | await in synchronous function | E0601 async context |
| 29 | spawn detached outside TaskScope | E0602 structured concurrency |
| 30 | send LocalCell across thread boundary | E0603 Send/Sync |
| 31 | retain local borrow over await | E0420 async borrow |
| 32 | move pinned future after first poll | E0421 pinning |
| 33 | unknown attribute in compiler namespace | E0701 attribute |
| 34 | async call without async runtime feature | E0801 profile |

Suite defines 34 invalid cases; minimum is 30.

## Execution and reporting

A test runner reports fixture ID, edition, surface, required profile, outcome, diagnostic code/category, span, and output/exit status where applicable. Golden tests compare canonical typed HIR, not incidental DefId numbering or diagnostic prose. Runtime tests compare stdout/stderr/exit code and may separately assert Drop order. Tests must run on `-O0` and release optimization; optimized behavior must match. Negative source remains in separate files or compile-fail blocks so it does not poison positive compilation. FFI fixtures are syntax/semantic specification tests only until platform toolchain and audited wrapper exist; label `NOT_EXECUTABLE_YET` in fixture header.
