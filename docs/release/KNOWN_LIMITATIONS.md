# Known Limitations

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
  source declaration span in MIR and keep their existing paths. The follow-up
  ASan probe in `reports/PHASE_09_9B1D_OPTION_RESULT_PROBE.md` confirms that
  `Option<String>` and `Result<String, I32>` double-free in borrowed
  observation/consumption, owned return, and struct storage, and leak in owned
  wildcard matches. This exclusion is therefore a **known soundness gap**, not
  a safe exemption; other builtin/opaque cases remain unprobed. The existing
  `State<T>` Copy guards and E0920 diagnostics are unchanged. Attempts to run
  `State<Option<String>>::replace` and `State<Result<String, I32>>::replace`
  stop at that guard before C emission, so no state-path ASan result is
  claimed. Do not add these types to the passing 9B.1d runtime test list.
- **Not a general enum-safety proof:** the check is a temporary rejection
  boundary for the retained user-enum cases above. It does not repair match
  binding, ownership transfer, drop lowering, or any frontend stage.

### Expiration and removal condition

Remove `CEmitter::check_enum_payloads`, its helper, and its call from
`emit_c11` **only when the separately tracked Core sema/HIR/MIR enum ownership
fix lands** and the enum lifecycle regression tests from
`reports/PHASE_09_9B1D_CLEANUP_REPORT.md` pass without the gate. At that point
re-enable the supported non-Copy enum cases and remove this limitation. Do not
remove the gate merely to start 9B.1d: `State<String>` `replace`/`with` and the
other deferred state operations remain in their current E0920-land until their
own separately approved work.

See `reports/PHASE_09_9B1D_WORKAROUND_REPORT.md` for implementation and test
evidence, and `reports/PHASE_09_9B1D_CLEANUP_REPORT.md` for the reproduced
Core defect and required proper fix.
