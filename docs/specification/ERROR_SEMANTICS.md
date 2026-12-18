# Nexa Errors, Panics and Diagnostics

## 1. Failure classes

1. **Compile-time error:** lexing, parse, resolution, type, trait, ownership, const evaluation, unsupported profile or FFI validation failure. No production artifact is emitted. Preview may use Phase 01 `PartialPreview` only; it must never be mislabeled successful build.
2. **Recoverable runtime error:** explicit `Result<T,E>` or absence `Option<T>`; caller must handle, propagate with `?`, or explicitly convert. `Result`/`Option` are ordinary exhaustive sum types; no hidden exception flow.
3. **Panic:** unrecoverable violated precondition/runtime check (bounds, checked overflow/divide, invalid dynamic borrow, explicit panic). `panic(message)` prints structured fatal diagnostic then aborts process; hosted target uses abort, wasm traps. No unwinding and no guaranteed Drop after panic.
4. **Process/OS failure:** host termination, signal, OOM, power failure may prevent cleanup; APIs expose relevant failures as Result when controllable.

`?` on `Result<T,E>` yields `T`; on `Err(e)`, returns `Err(From::from(e))` from enclosing compatible `Result`. `?` on `Option<T>` yields `T` or returns `None` from enclosing Option. It cannot mix Option/Result without explicit conversion. Ignoring must-use Result emits W0201 warning; compiler lint settings may deny warnings. No `catch`, exception, implicit unwrap or panic recovery in language v0.1.

## 2. Error constraints and conversion

`Result<T,E>` requires owned/value types unless borrowing explicitly stays within caller lifetime. `?` error conversion must be a unique statically resolved `From<E,F>` implementation; ambiguity is compile-time error. `From` conversion must not panic as a trait contract. FFI wrapper maps errors to explicit status/result tags. Panics never cross C, NIDL, JNI, WASI component, or callbacks; wrapper boundary catches no unwind because unwind is absent, and abort remains process abort unless wrapper converts an explicitly returned Result.

## 3. Diagnostic structure and spans

Compiler diagnostics use JSON schema v1 from Phase 01 agent architecture: `schema_version`, stable `code`, `severity`, `stage`, `message`, primary UTF-8 byte span, secondary labels, notes, fixes. Span is half-open `[start_byte,end_byte)` in original UTF-8 bytes; line/column are 1-based; column counts Unicode scalar values for human display, byte offsets authoritative. Line endings preserve source offsets. Every diagnostic has a nonempty valid span except package/build-level diagnostics, whose span may be absent and include manifest path. Fix includes repair tier and explicit behavior impact; only T1 mechanically exact edits are opt-in auto-apply; T2 requires review; T3 is blocked (Agent architecture).

Diagnostic code families are stable within schema major: E0001–0099 lexical/syntax; E0100–0199 module/name/visibility; E0200–0399 type/trait/const; E0400–0499 ownership/borrow; E0500–0599 unsafe/FFI; E0600–0699 async/concurrency/profile; E0700–0799 attributes/feature; E0800–0899 package/build. W0001–0999 warnings; I0001–0999 informational. Codes are never reused for unrelated errors. Message wording may improve without code/schema change; tools consume code, severity, spans and structured fields, not localized prose.

## 4. Stable core diagnostic categories

| Code | Category | Example |
|---|---|---|
| E0001 | invalid UTF-8/character/escape | malformed `\x` escape |
| E0002 | token/grammar error | missing brace |
| E0101 | unresolved name | unknown identifier |
| E0103 | ambiguous module source | both module layouts exist |
| E0112 | privacy violation | private item imported |
| E0115 | private type leaked in public API | public signature |
| E0120 | package dependency cycle | cycle path |
| E0201 | type mismatch | String expected I32 |
| E0202 | inference underconstrained | `None` without context |
| E0210 | trait missing/ambiguous | no unique impl |
| E0220 | non-exhaustive match | missing enum variant |
| E0230 | constant eval failure/limit | division by zero in const |
| E0401 | use after move/uninitialized | moved value used |
| E0402 | conflicting borrow | immutable + mutable overlap |
| E0405 | invalid overlapping projections | unsound split |
| E0410 | returning borrow of local | escape |
| E0411 | ambiguous return borrow source | multiple input borrows |
| E0412 | view/closure borrow escapes | stored scoped view |
| E0420 | borrow held across await | relocatable future |
| E0421 | moved pinned future | after first poll |
| E0501 | unsafe operation outside unsafe | raw ptr deref |
| E0502 | invalid FFI ABI type/layout | String at C ABI |
| E0503 | FFI safety contract absent | ownership unspecified |
| E0601 | await outside async | sync function |
| E0602 | spawn outside structured scope | detached task |
| E0603 | Send/Sync/thread-affinity violation | LocalCell on worker |
| E0701 | unknown/invalid attribute | schema mismatch |
| E0801 | unsupported target/profile feature | unavailable API |
| E1010 | missing required property at element site | omitted `on_click` |
| E1011 | unknown property at element site | misspelled `colour` |
| E1012 | duplicate property at element site | `text` given twice |
| E1013 | invalid property declaration | `mut` mode on component property |
| E1014 | element head does not resolve to a component | function used as element |
| E1015 | component used outside a view | component called as function |
| E1016 | invalid component member or view construct | duplicate `on mount` hook |
| E1017 | event handler is not repeatable | consumes a capture |
| E1018 | state slot type must be owned | view/reference type in state |
| W0201 | ignored must-use Result | discarded error |
| W0420 | potential Shared cycle | strong back edge |
| W1001 | unkeyed `for` instantiates a stateful component | missing `key` |
| W1002 | direct state write in a render expression | `set` inside view |

Backend 0 also uses **E0920** for its general code-generation/contract
failures. The temporary Phase 09 enum-payload workaround is one such contract
failure: it reports a retained user enum with a non-Copy variant payload once
at that enum's declaration span, before C emission. It does not assign a new
ownership meaning to E0920 or change the existing `State<T>` guards. Its MIR
retention/builtin boundaries and expiration condition are recorded in
[`docs/release/KNOWN_LIMITATIONS.md`](../release/KNOWN_LIMITATIONS.md#temporary-core-enum-payload-workaround-phase-09-9b1d-workaround).

## 5. Parser recovery and diagnostic stability

Lexer/parser must be total over any byte input, preserve lossless CST, use poison nodes/types, and recover at declaration/statement boundaries (`;`, `}`, item starters) without cascaded fabricated errors. Recovered parse is preview/editor-only; typechecking may continue for independent items, but production emit is blocked when any error exists. Error codes and span conventions are compatibility surface; schema breaking changes require schema major version as COMPATIBILITY_STRATEGY specifies. Suggested fixes are not part of semantic contract and may be omitted.

## 6. Examples

Valid:
```nx
fn load(path: borrow Path) -> Result<String, IoError> {
    let raw = fs::read_to_string(path)?
    Ok(raw)
}
```
Invalid: `let x = might_fail();` if it discards must-use Result (W0201); `let y = operation()?` in function returning `I32` when operation returns Result (type/error propagation mismatch); `panic` is valid syntax but terminates process if reached.
