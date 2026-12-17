# NIDL 0.1 — Nexa Interface Definition Language

Status: **prototype implemented** in `compiler/nexa-nidl` (parser, validator,
planner, seven generators, compatibility checker) and **specified** here. The
compiler tooling around it is `nexa nidl check|gen|compat` and
`nexa bindgen c-header`.

NIDL is deliberately small. Every construct has exactly one documented C ABI
lowering (see `docs/interop/ABI.md`); anything without one is an error
(`I0003`) or a reported `Unsupported` (`I0004`) — never a silent guess.

## 1. Contract file

```nidl
nidl 0.1;
package mk:mathkit@1.0.0;

link "mathkit" (kind = "static");      // kind = static | dynamic | framework

record Point { x: f32, y: f32 }
enum Status { ok = 0, bad_input = 1 }
resource Session;
callback OnProgress { (done: u32, total: u32) -> (); }

interface math @1.0.0 {
    #[symbol = "mk_add"]
    add(a: i32, b: i32) -> result<i32, Status>;
}
```

Grammar (informal EBNF):

```
contract   ::= "nidl" version ";" package link* item*
package    ::= "package" ident ":" ident "@" semver ";"
link       ::= "link" string "(" "kind" "=" string ")" ";"
item       ::= record | enum | resource | callback | interface
record     ::= "record" ident "{" (ident ":" type ",")* "}"
enum       ::= "enum" ident "{" (ident "=" int ",")* "}"
resource   ::= "resource" ident ";"
callback   ::= "callback" ident "{" "(" typed_list? ")" "->" type ";" "}"
interface  ::= "interface" ident "@" semver "{" function* "}"
function   ::= ("#[symbol =" string "]")? ident "(" typed_list? ")" "->" type
             | ident "(" typed_list? ")" "->" type ";"       // fallible or not
type       ::= ownership? ("i8"|…|"f64"|"bool"|"string"|"bytes"|"()"
             |  "list" "<" type ">" | "option" "<" type ">"
             |  "result" "<" type "," ident ">" | ident )
ownership  ::= "borrow" | "take" | "copy" | "out"
```

Lexing rules: `//` and `///` comments, ASCII identifiers, decimal integers,
double-quoted strings with `\"`/`\\`/`\n`/`\t` escapes. Errors are reported with
`path:line:column` and a stable code.

## 2. Types and lowering

| Type | C | Notes |
|---|---|---|
| `i8..u64`, `isize`, `usize`, `f32`, `f64`, `bool` | exact-width C types | scalars need no ownership qualifier |
| `string`, `bytes` | `const uint8_t *` + `size_t` | always `borrow`; there is no owned string on the C boundary in 0.1 |
| `list<T>` | `const T *` + `size_t` | same |
| `option<T>` | `T *` | NULL means absent |
| `result<T, E>` | status + out (see ABI §4) | `E` must be an enum with a `0` variant |
| record | `struct` by value, or pointer with ownership | field order is ABI order |
| resource | opaque `struct <prefix>_<Name> *` | never constructed by Nexa |
| callback | function pointer + `user_data` | see ABI §5 |

Ownership is **mandatory** on every non-scalar parameter and return:
`borrow`, `take`, `copy`, or `out`. Records cannot contain pointers, borrows, or
resources — a `repr(C)` record is a value type.

## 3. Versioning and compatibility

Contracts carry both a package version and a per-interface version. `nexa nidl
compat --old a.nidl --new b.nidl` classifies every difference:

| Change | Class |
|---|---|
| add a record / enum / resource / function | compatible |
| add an enum variant | breaking (C `enum` users may switch exhaustively) |
| remove or reorder record fields, change field types | breaking |
| change an enum variant value | breaking |
| change a function's parameter list, return, symbol, async, thread, or ownership | breaking |
| change record layout without changing fields (e.g. repr change) | ABI-breaking |
| change the package name or version | reported, not silently accepted |

`I0005` marks source-compatible-but-ABI-breaking changes, `I0006` marks
incompatible ones. The CLI exits `1` when any `I0006` change is found, which is
what a release gate should check.

## 4. Code generation targets

| Target | Files | What it is |
|---|---|---|
| `c-header` | `<prefix>.h`, `<prefix>_callback_shim.c` | authoritative C ABI + `_Static_assert` layout checks |
| `nexa` | `<prefix>.nx` | `repr(C)` records, extern block with `#[link]`, safe wrappers returning `Result` |
| `python` | `<prefix>.py` | `ctypes` module, lazy `CDLL`, `IntEnum` statuses, typed exceptions |
| `typescript` | `<prefix>.d.ts` | typed surface for an N-API addon; **TS does not run natively** |
| `wit` | `<prefix>.wit` | WASI 0.3 component model, ownership as comments |
| `jni` | `<prefix>_jni.c`, `<Prefix>.java` | JNI glue skeleton; requires a JDK/NDK, not compiled here |
| `json` | `<prefix>.contract.json` | `AbiDescriptor` + serialization rules + per-service encodings |

All generation is deterministic: same contract, same bytes (checked by
`run.sh` and by the golden tests in `compiler/nexa-nidl/tests/`).

Unsupported constructs are listed per target with `I0004`, and the CLI prints
them to stderr. `nexa nidl gen` exits 0 with diagnostics rather than silently
producing a partial binding.

## 5. `nexa bindgen c-header`

`nexa bindgen c-header <header.h> --package ns:name@ver [--out file.nidl]`
reconstructs a contract from a C header and then validates it with the *real*
NIDL front end. Supported:

* `typedef enum { … } name;`
* `typedef struct tag name;` (opaque → `resource`), `typedef struct { … } name;`
  and `struct tag { … };` (→ `record`)
* `typedef ret (*name)(params);` (→ `callback`)
* function prototypes, including `int32_t *out` (`result` payload) and
  `int32_t *status` after a pointer return (`status_out`)

Reported as skipped (with the offending declaration):

* pointer fields inside records, unions, bitfields, anonymous structs,
  variadic prototypes, `static`/`inline` declarations, macros;
* pointer returns that are not resources;
* anything whose type NIDL 0.1 cannot name.

Inference limits, documented because they are not semantics-preserving:

* the error enum is inferred as the first enum with an `ok = 0` variant (or the
  first enum in the header);
* NIDL names are reconstructed from C names, so `mk_add` stays `mk_add` while
  `mk_mathkit_status` becomes `status` — symbols are preserved, names are not;
* non-const pointer parameters become `out` (write-only), the closest NIDL 0.1
  construct; read-write aliasing has no representation.

The round-trip test (`compiler/nexa-cbind/tests/roundtrip.rs`) takes
`mathkit.nidl` → header → contract and asserts that every symbol, C parameter
list, C return type, status/`status_out` shape, record layout, and enum value
survives.

## 6. What NIDL 0.1 deliberately does not have

| Missing | Consequence |
|---|---|
| generics beyond `list`/`option`/`result` | no `map<K,V>`; pass parallel arrays or JSON |
| type aliases | `bindgen` skips `typedef int foo;` |
| bitfields, unions, packed structs | not expressible; `bindgen` reports them |
| owned strings/buffers in foreign signatures | allocate on one side, `take` on the other, or copy |
| exceptions / panics across the boundary | status codes only |
| async on the bare C ABI | `I0004`; a callback/future bridge must be modelled explicitly |
| default arguments, overloads | one symbol per function |
| multiple interfaces per symbol | symbols are global; the prefix prevents collisions |

## 7. Tooling surface

```
nexa nidl check <contract.nidl>
nexa nidl gen <contract.nidl> --target <c-header|nexa|python|typescript|wit|jni|json|all> --out <dir>
nexa nidl compat --old <a.nidl> --new <b.nidl>
nexa bindgen c-header <header.h> --package <ns:name@ver> [--link lib:static] [--out <f> | --stdout]
nexa adapter validate <manifest.toml>
nexa adapter list <dir> [--verify]
```

## 8. Implementation notes

* `compiler/nexa-nidl/src/parse.rs` is a hand-written recursive-descent parser
  with error recovery that keeps parsing after a bad item.
* `plan.rs` is the single place where NIDL types become C types; generators
  never re-derive layout or ownership.
* `compat.rs` is independent of codegen: it compares contracts, not files.
* Diagnostic codes `I0001`–`I0006` are stable for tooling.
