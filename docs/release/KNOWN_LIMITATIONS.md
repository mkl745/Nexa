# Known Limitations

## State non-Copy set/replace/with (Phase 09 9B.1e-impl-b)

The generated-C backend supports non-Copy `set`, `replace`, and `with` for the
tested non-enum shapes `String`, `Vec<I32>`, and owned structs containing
fields such as `String` and `I32`. For drop-bearing `set`, the runtime destroys
the previous initialized slot value before copying the incoming moved owner.
`replace` transfers the old payload to its result; `with` lends a synchronous
shared borrow. `get` remains permanently Copy-only, `update` remains Copy-only
pending 9B.1g, and `get_clone` has no MIR/C codegen operation.

Current boundaries:

- **Not a universal ownership proof.** Other ownership-bearing types, custom
  Drop, Box/Shared, and interior mutability are not certified by the String/Vec/
  struct tests. Mutex payloads are rejected by a separate recursive State-payload
  E0920 check (the enum gate is unchanged); OQ-UI-18 remains open.
- **Arena lifetime and teardown.** UI state storage remains process-lifetime
  byte storage without slot teardown. Displaced values are dropped by `set`, but
  the current slot value has no final teardown drop. Sanitizer tests disable
  leak checking for arena-retained allocations; this must not be described as
  leak-free.
- **Partial moves are rejected.** Codegen detects projected field/index move
  origins and emits E0920 for partial moves into both `set` and `replace`,
  working around a pre-existing Core drop-flag defect without changing Core.
  Whole owned locals and temporaries remain accepted.
- **Enums remain gated.** A recursive State-operation gate rejects nominally
  non-Copy Option/Result/user enums and owned nested occurrences with E0920
  before set/replace/with emission. Copy enums remain eligible. The separate
  Core enum ownership bug is not fixed, and ordinary non-state non-Copy enum
  paths retain their existing limitations.
- **Rust mirror unchanged.** `runtime/nexa-ui/src/lib.rs` has separate bounds
  and does not gain these non-Copy State operations from this C-backend change.
- **Hooks are not dispatched.** The component test compiles and runs component
  bodies and emits `nx_ui_hook` registration, but `nx_ui_hook` stores thunks
  without invoking them. OQ-UI-16 and escaping-handler dispatch remain
  unresolved.

See [Runtime API](../runtime/RUNTIME_API.md) for the operation contract and
`reports/PHASE_09_9B1E_IMPL_B_REPORT.md` for test evidence and limitations.

## Temporary Core enum-payload workaround (Phase 09 9B.1d-workaround)

**Status: temporary and partially scoped; this is not a Core enum fix.**

Backend 0 (`compiler/nexa-codegen-c`) now rejects a retained user enum when any
variant payload is not safe to copy before it emits C. The diagnostic is
`E0920` at `Stage::Codegen`, attached to the complete source enum declaration:

```text
enum with non-Copy payload is not yet supported in codegen (Core enum bug; see PHASE_09_9B1D_CLEANUP_REPORT.md); use Copy payloads for now
```

The check covers every variant field, including mixed Copy/non-Copy variants,
`String`, `Vec<T>`, generic instantiations, and structs or other aggregates
that transitively contain an owning or otherwise non-Copy value. Multiple
monomorphizations of one source declaration are deduplicated by that
declaration's file and byte span, so the diagnostic is emitted once per
declaration rather than once per use. No C artifact is returned after a
rejection.

Copy-only enums remain available for construction, matching, return, and
struct storage. To preserve the existing native `Shape::Box(Rect)` example,
the payload predicate also accepts a drop-free aggregate whose nested fields
are all copy-safe even when MIR's nominal `is_copy` flag is false. This is a
memory-safety compatibility rule, not a claim that every such aggregate
implements the language's nominal `Copy` trait. Owned values, custom-`Drop`
payloads, opaque payloads, and unsupported non-Copy types fail closed.

### Boundaries of this workaround

- **Unused declarations:** MIR construction is demand-driven. An enum that is
  never instantiated or otherwise retained has no MIR `AdtDef`, so a
  C-emitter-only check cannot reject it. The focused test
  `unused_enum_is_not_retained_by_mir` records this boundary explicitly. No
  parser, sema, HIR-lowering, or MIR change was made to manufacture such a
  declaration record.
- **Builtin and opaque ADTs — confirmed gap for Option/Result:** the
  declaration gate applies to `AdtRole::User` enums. Builtin
  `Option`/`Result`/`IoError`/`TryFromError` and opaque ADTs do not have a user
  source declaration span in MIR and keep their existing ordinary paths. The
  follow-up ASan probe in `reports/PHASE_09_9B1D_OPTION_RESULT_PROBE.md`
  confirms that `Option<String>` and `Result<String, I32>` double-free in
  borrowed observation/consumption, owned return, and struct storage, and leak
  in owned wildcard matches. This exclusion is therefore a **known soundness
  gap**, not a safe exemption; other builtin/opaque cases remain unprobed.
  The additive 9B.1d State gate now rejects non-Copy builtin and structurally
  nested enums specifically before `replace`/`with` C emission; get/set/update
  retain their older Copy guards. This closes the State replace/with gap but
  does not repair ordinary non-state paths. Rejected enum State cases have no
  runtime ASan claim and must not be added to the passing runtime matrix.
- **Not a general enum-safety proof:** the check is a temporary rejection
  boundary for the retained user-enum cases above. It does not repair match
  binding, ownership transfer, drop lowering, or any frontend stage.

### Expiration and removal condition

Remove `CEmitter::check_enum_payloads`, its helper, and its call from
`emit_c11` **only when the separately tracked Core sema/HIR/MIR enum ownership
fix lands** and the enum lifecycle regression tests from
`reports/PHASE_09_9B1D_CLEANUP_REPORT.md` pass without the gate. The additive
State structural enum gate has the same removal condition; enabling non-enum
non-Copy replace/with is not a reason to remove either guard. At that point
re-enable the supported non-Copy enum cases and remove these limitations.

See `reports/PHASE_09_9B1D_WORKAROUND_REPORT.md` for the original declaration
guard, `reports/PHASE_09_9B1D_CLEANUP_REPORT.md` for the reproduced Core defect,
and `reports/PHASE_09_9B1D_REPORT.md` for the current State-specific gate and
supported non-enum replace/with boundary.
