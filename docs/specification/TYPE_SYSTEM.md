# Nexa Core-2027 Type System

Normative companion to `LANGUAGE_SPEC.md`; `borrow` and `mut` in type positions denote references with lexical/inferred regions, not first-class owning values.

## 1. Types, identity, compatibility

Types are nominal except aliases and structural tuples/function types. Two nominal types are identical iff their defining `DefId` is identical (same package version and module declaration); same spelling/layout is insufficient. A type alias is transparent and equal to its target. Assignment/call requires identical types or one listed coercion. No structural coercion, implicit unwrap, null, implicit clone, or implicit numeric conversion. Generic substitutions must satisfy all declared bounds. `Never` (`!`) coerces to any type because it has no value.

Primitive types: `Bool`; signed `I8 I16 I32 I64 I128 Isize`; unsigned `U8 U16 U32 U64 U128 Usize`; `F32 F64`; `Char` (Unicode scalar, not byte); `()` unit. Signed integers use two's-complement; fixed-width values have exactly the named width and alignment follows target ABI unless `repr(C)` governs an aggregate. `Isize/Usize` width is target pointer width. `String` is owned valid UTF-8; `str` is borrowed UTF-8 view. `[U8]` is a byte slice; `Bytes`/`b"..."` is owned/constant byte sequence as library type. `CStr`/`CBytes` are FFI-specific library types, not aliases to UTF-8.

## 2. Literals and conversions

Unsuffixed integer literals have a fresh constrained integer type; default to `I32` only at a fully resolved expression boundary when representable, otherwise `I64` if representable; otherwise error. A suffix (`42u8`, `3i64`) fixes type. An unsuffixed float defaults to `F64`; suffix `f32`/`f64` explicit. Context can constrain literal type. Bool/char/string never coerce to numbers. `as` supports only explicitly defined casts: integer-to-integer (truncating modulo 2^N for unsigned destination; signed conversion is two's-complement bit reinterpretation only when widths equal; otherwise checked conversion APIs are required), integer-to-float (rounded per IEEE-754), float-to-float (IEEE rounding), char-to-u32, and u32-to-char only via checked `char_from_u32` library API, not `as`. Float-to-integer `as` truncates toward zero and is defined only for finite in-range values; out-of-range/NaN is runtime panic. Prefer `TryFrom` for range checked conversions.

Integer `+ - *` overflow panics in checked builds and wraps modulo 2^N in wrapping release mode only if the package explicitly sets `overflow = "wrap"`; default is checked in all profiles. Division by zero and signed MIN / -1 panic. Shift count outside `[0,width)` panics. Bitwise operators act on integers. Floating comparisons with NaN follow IEEE; `==` is false and `!=` true. No implicit widening.

Valid: `let n: I64 = 12; let x = 1.5f32; let wide = n as I128;`
Invalid: `let s: String = 7;` (type mismatch), `let n: I64 = 7u8;` (conversion required), `let x = 999999999999999999999999;` (literal overflow).

## 3. Strings, arrays, slices, tuples

`String` owns a growable UTF-8 buffer; indexing is not defined because byte offsets are not character indices. `str` is a borrowed view, cannot outlive owner; `.bytes()` yields bytes and `.chars()` iterates Unicode scalar values. Literal string is UTF-8; escape syntax is lexically validated. Byte literal `b"..."` permits byte escapes and yields a byte-array constant (type inferred as `[U8; N]` or borrowed byte slice by context).

`[T; N]` is fixed-size inline array, `N` compile-time `Usize`; `[T]` is an unsized slice that is legal only behind `borrow`/`mut` reference or raw pointer and cannot be stored/passed by value. `Vec<T>` is an owned growable heap collection in `nxr-core` allocator profile. Indexing is bounds checked and panics; `get(i)` returns `Option<borrow T>`. Arrays/tuples preserve declaration order. Tuple arity and types are part of type identity. Zero-length arrays are valid.

Valid: `let p: (I32, Bool) = (3, true); let a: [I32; 2] = [4, 9];`
Invalid: `let a: [I32; 2] = [1];` (array length), `text[0]` for `String` (no indexing).

## 4. Structs, enums, Option and Result

Struct/enum identity is nominal. Struct literal initializes every required field once; private fields are inaccessible outside defining module. Enum constructors are `Type::Variant`. Exhaustive match required. Standard algebraic data types are `Option<T> = None | Some(T)` and `Result<T,E> = Ok(T) | Err(E)`; no null representation. Their semantic representation is a tagged sum; compiler may use niche optimization internally, but layout is not stable or FFI-safe unless an explicit target ABI wrapper defines it. `?` on `Result<T,E>` returns the error early, applying a unique `From<E, F>` conversion where enclosing return is `Result<_,F>`; on `Option<T>` it returns `None` from enclosing `Option<_>`. Mixed Result/Option conversion needs an explicit map/ok_or call. Both are `#[must_use]` where appropriate.

Valid: `let maybe: Option<I32> = Some(2);`
Invalid: `let maybe: I32 = None;` (type mismatch), missing enum arm (non-exhaustive pattern).

## 5. Functions, closures, async

Function type is `fn(A, B) -> R`; parameter ownership is part of callable contract for checking but not an ABI-compatible type conversion. Function item may coerce to matching function pointer type. Closure types are unique anonymous nominal compiler types; non-capturing closures may coerce to `fn`; capturing closure cannot. Async function call returns compiler-generated `Future<T>`; `.await` is available only in async context. Future is not assumed `Send` unless proven and required by spawn.

## 6. Generic constraints, trait resolution, variance

Generic syntax `fn id<T: Copy>(x: T) -> T` or `where T: Copy`. Bounds are conjunctions. Built-in marker traits `Copy`, `Send`, `Sync`, `Sized`, `Drop` follow memory spec. Trait resolution selects one uniquely applicable impl after substitutions; no specialization, negative impls, runtime dispatch, or inferred impl. Coherence: local trait or local type required, overlapping impl rejected across package closure. Trait methods dispatch statically. Associated types and GATs are deferred; associated constants are supported and resolved to compile-time values from the unique concrete impl. Generic functions/types are monomorphized; recursion in monomorphization must terminate under implementation depth limit or error. Constraints cannot be inferred on exported generic declarations.

Variance is not user-declared: owning `T`-containing nominal types are invariant by default. Borrow views are covariant in immutable lifetime only; mutable borrow is invariant in referent and region. Lifetimes are compiler-inferred scoped regions, not exposed as v0.1 generic parameters. This conservative rule prevents subtype/coercion surprises.

Valid:
```nx
trait Show { fn show(borrow self) -> String; }
fn display<T: Show>(x: borrow T) -> String { x.show() }
```
Invalid: two overlapping impls; generic public function with omitted bound; call `display(x)` when no `Show` impl exists.

## 7. Inference and coercions

Inference solves local type variables from explicit annotations, initializer, expected type, and calls. Boundaries requiring explicit types: every Pro binding and parameter; public or recursive function result; generic declaration params/bounds; empty array/collection and `None` without contextual type; overloaded trait/operator resolution with more than one candidate. Compact can omit local binding annotation and private nonrecursive function return type only if unambiguous. Inference never chooses an impl based on declaration order.

Only coercions: never-to-any; reborrow from `mut T` to `borrow T`; shared borrow of place for `borrow` parameter; noncapturing closure to compatible function pointer; array reference to slice view for borrow argument; function item to same-signature pointer. Mutability cannot be added by coercion. Type aliases erase. No auto-deref except explicit field/method receiver adjustment through finite built-in borrow deref; adjustment must be unique.

Valid: `let count: I32 = 1; let same = count;`
Invalid: `let x = None;` absent expected type; `fn get<T>(x: T) -> T { x }` in Pro (generic parameter missing constraint syntax itself is explicit but return type required; valid actual signature has type; error example Pro `fn get(x: T)->T` unresolved T).

## 8. FFI types

Interop-2027 supports `repr(C)` structs and explicitly tagged enums with C-compatible fields; C unions are excluded from the safe surface. FFI-safe types: fixed-width ints, `Usize` only if target ABI specifies `size_t`, `F32/F64`, raw pointers, `repr(C)` aggregates, opaque resource handles. `String`, `Vec`, references, closures, generic/enum default layout, `Option`/`Result` may not cross bare C ABI unless NIDL supplies explicit lowering. Foreign calls are `unsafe`; NIDL-generated wrapper may expose safe ownership-preserving API. `extern "C"` functions do not unwind; panic aborts. No stable Nexa ABI.

## 9. Valid/invalid type examples quick matrix

| Source | Outcome |
|---|---|
| `let b: Bool = 2 < 3;` | valid |
| `let c: Char = 'λ';` | valid |
| `let v: Vec<I32> = Vec::new();` | valid with explicit element type |
| `let v = Vec::new();` | invalid: unconstrained type |
| `let r: Result<I32, String> = Ok(4);` | valid |
| `let r: Result<I32, String> = Ok("x");` | invalid: constructor payload type |
| `let n: I32 = 1.0;` | invalid: no numeric coercion |
| `let p: *const I32 = null;` | invalid: no null literal; use `Option<NonNull<T>>` at FFI |
| `let s: borrow str = text;` | valid only while `text` lives |
| `let f: fn(I32)->I32 = |x: I32| x + 1;` | valid non-capturing closure |
| `let f: fn(I32)->I32 = { let n=1; |x: I32| x+n };` | invalid: capturing closure to fn pointer |

Complete diagnostic mapping is in `ERROR_SEMANTICS.md` and executable fixtures in `CONFORMANCE_TESTS.md`.
