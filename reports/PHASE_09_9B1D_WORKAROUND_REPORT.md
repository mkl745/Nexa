# Nexa Phase 09 9B.1d-workaround Report — Temporary Enum Payload Guard

## 1. Executive Summary

**PARTIALLY IMPLEMENTED WITH DOCUMENTED LIMITATIONS.** A reversible Backend 0
codegen guard is implemented and committed for retained **user** enum
declarations with non-Copy variant payloads. It emits the existing general
codegen/contract diagnostic **E0920** once at the complete source declaration
span, before C emission. The requested `String`, mixed-variant, `Vec<I32>`,
generic, and transitively owning struct cases are covered by focused tests.
Copy-only enum construction, matching, return, and struct storage remain
working, including an ASan/UBSan runtime test.

This is a temporary rejection boundary, **not a fix for the Core enum ownership
bug**. Demand-driven MIR does not retain an entirely unused enum declaration,
and builtin/opaque ADTs do not provide a user declaration span. Those cases are
explicitly outside this codegen-only gate; no source-wide or builtin coverage
is claimed. The guard must be removed only when the separately tracked Core
sema/HIR/MIR enum fix lands and its lifecycle regressions pass.

The final workspace result is **628 passed / 0 failed / 0 ignored across 58
test binaries**: the original **620** tests plus **8** new focused tests. The
protected state filter passed **23/23**, and all three focused V-01 checks
passed independently.

## 2. Session Status

- Starting point: `48ecfb8` on `arena/cc28f5c6-nexa`, with a clean tree and the
  completed cleanup investigation in
  `reports/PHASE_09_9B1D_CLEANUP_REPORT.md`.
- Implementation and documentation commit: **`60afa19`**
  (`fix(codegen): add temporary non-Copy enum payload guard`).
- This report is the following report-only commit.
- Final build and test status: **green for the implemented scope**.
- Full requested source-wide/builtin declaration coverage: **not implemented;
  bounded by MIR retention, available spans, and the frozen-stage constraint**.
- Actual 9B.1d state work was **not started**.

## 3. Toolchain

- `rustc 1.97.0 (2d8144b78 2026-07-07)`.
- `cargo 1.97.0 (c980f4866 2026-06-30)`.
- Toolchain binaries: `/tmp/arena-rust-installed/prefix/bin`; Cargo home:
  `/tmp/cargo-home`.
- `cargo build --offline -p nexa`: **passed** before the workaround and again
  after the final edits. Final log: `/tmp/nexa-workaround-final-build.log`.
- Baseline `cargo test --workspace --lib --tests`: **620 passed / 0 failed / 0
  ignored across 57 binaries**. Log:
  `/tmp/nexa-workaround-baseline-tests.log`.
- The build continues to emit the pre-existing `W1002` dead-code warning in
  `nexa-sema`; it was not suppressed or changed.
- `git diff --check`: **passed**. Repository-wide `cargo fmt --all -- --check`
  reports existing rustfmt drift in unchanged files; the same check on the
  HEAD emitter also failed before these edits. Only the new test file was
  formatted, and no unrelated reformatting was applied.

## 4. Step 0 — Reproduction and Baseline

The preceding cleanup report remains the authoritative reproduction and root
cause record. Its standalone Core repro (`enum E { A(String), B(I32) }`)
produced ASan double-frees in borrowed observation/binding cases and LSan leaks
in owned wildcard/partial cases. Those artifacts remain under
`/tmp/nexa-enum-cleanup/`; no compiler ownership code was changed here.

For this workaround, the prescribed baseline was re-verified before editing:
offline build passed and the workspace suite reported 620/0/0 across 57
binaries. Disposable probes were then written under
`/tmp/nexa-workaround-probes/` and run through `target/debug/nexa`.

Observed final CLI behavior included:

| Probe | Observed result |
| --- | --- |
| `string.nx` (`enum E { A(String) }`) | Exit 1, E0920 at line 1, column 1; JSON span bytes 0–20, exactly the declaration |
| `mixed.nx` (`A(I32), B(String)`) | Exit 1, one E0920 at the enum declaration |
| `vec.nx` (`A(Vec<I32>)`) | Exit 1, one E0920 at the enum declaration |
| `nested.nx` (`A(Inner)`, `Inner` contains `String`) | Exit 1, one E0920 at the enum declaration |
| `generic_multi.nx` (owning `Maybe<String>` and `Maybe<Vec<I32>>`) | Exit 1, one E0920 shared by both monomorphizations |
| `generic_i32.nx` (`Maybe<I32>`) | C emission succeeded |
| `unused.nx` (unused `enum E { A(String) }`) | C emission succeeded because no ADT reached MIR; this is a documented boundary, not a rejection claim |
| `option_string.nx` | Existing builtin path retained; outside the new user-declaration gate |
| `copy_runtime.nx` | Ran successfully with output `42`, `7`, `0` |

An initial nominal-`is_copy` predicate rejected the pre-existing
`examples/native/03_structs_enums_generics.nx` `Shape::Box(Rect)` case. That
probe failure was investigated rather than hidden or “fixed” by changing the
existing test. The final predicate distinguishes owning/non-Copy payloads from
drop-free scalar aggregates, preserving that baseline behavior.

## 5. Step 1 — Root Cause and MIR Classification

The cleanup investigation localized the defect to Core match/bind ownership
lowering: borrowed payloads can be moved into owning temporaries and dropped
more than once, while owned wildcard/partial matches can lose remainder
owners. The proper repair requires frozen sema/HIR/MIR work and is deliberately
out of scope here.

The workaround design used the following observed MIR facts:

1. `MirTypeArena::adts` contains demand-driven, monomorphized `AdtDef` values.
   `mono_adt` creates entries when types are needed; an entirely unused source
   enum produces no entry.
2. `AdtDef` provides `kind`, `role`, `variants[].fields`, `drop_fn`, `is_copy`,
   and `span`. The declaration span is suitable for user enums and is shared
   by their monomorphizations.
3. MIR `is_copy` is nominal for user aggregates. In particular, the existing
   `Rect`/`Shape` example has scalar, drop-free fields but `copy=false` in its
   MIR dump. Using `!adt.is_copy` as the payload test would therefore reject a
   required pre-existing program.
4. Builtin `Option`/`Result` and opaque ADTs can have default/empty spans.
   Emitting a purported declaration-span diagnostic for them would fabricate a
   source location and could displace existing state diagnostics. They remain
   on their existing paths.
5. `E0920` is already the general Backend 0 lowering/emission/contract code;
   `E0921` is link failure. Reusing E0920 fits this temporary codegen contract
   restriction and avoids introducing an unrelated diagnostic family.

## 6. Step 2 — Fix

### Implementation

`compiler/nexa-codegen-c/src/emit.rs` now calls `check_enum_payloads` after the
existing `check_supported` early return and before `emit_program`. Thus existing
profile/async/support diagnostics retain precedence, and a rejected enum never
reaches C generation.

The guard:

- visits retained `AdtKind::Enum` values with `AdtRole::User`;
- examines variant fields, including nested tuple/array/range/ADT payloads;
- rejects owned values, custom-`Drop` payloads, opaque payloads, unsupported
  non-Copy types, and recursive cases that cannot be proven safe;
- accepts MIR-Copy values and drop-free aggregates whose nested fields are all
  copy-safe, preserving the existing `Shape`/`Rect` behavior;
- deduplicates diagnostics by `(file, start_byte, end_byte)`, so multiple uses
  or monomorphizations produce one diagnostic per source declaration; and
- uses `Stage::Codegen`, `E_CODEGEN` (`E0920`), and the declaration's full span.

The exact message is:

```text
enum with non-Copy payload is not yet supported in codegen (Core enum bug; see PHASE_09_9B1D_CLEANUP_REPORT.md); use Copy payloads for now
```

No parser, sema, HIR-lowering, MIR, runtime, or state-operation source file was
changed. In particular, the existing `State<String>` `replace`/`with` guards
and all other E0920 state guards remain intact.

### Reversibility and expiration

The change is isolated to `check_enum_payloads`, `enum_payload_is_copy`, and
their call in `emit_c11`. Remove those three pieces only when the separately
tracked Core sema/HIR/MIR enum ownership fix lands and the cleanup report's
lifecycle matrix passes without the guard. The limitation and removal condition
are recorded in `docs/release/KNOWN_LIMITATIONS.md`.

## 7. Step 3 — Tests

Added `compiler/nexa-codegen-c/tests/enum_payload_workaround.rs` with eight
tests; no existing test was deleted, ignored, weakened, or rewritten.

| New test | Coverage |
| --- | --- |
| `string_payload_is_rejected_at_enum_declaration` | String payload, E0920/stage/message/full span |
| `mixed_copy_and_non_copy_variants_are_rejected_once` | Mixed variants and exactly one diagnostic |
| `vec_payload_is_rejected_at_enum_declaration` | `Vec<I32>` payload |
| `transitively_owning_struct_payload_is_rejected` | Struct containing String |
| `generic_enum_is_reported_once_per_declaration` | Two owning generic monomorphizations deduplicated by declaration span |
| `drop_free_struct_payload_remains_emittable` | Existing scalar-aggregate compatibility case |
| `unused_enum_is_not_retained_by_mir` | Explicit demand-driven MIR boundary; not a claim of unused rejection |
| `copy_enum_construction_match_return_and_struct_storage_run` | Copy enum construction/match/return/struct storage, linked and run with ASan/UBSan; output `42\n7\n0\n` |

Final commands and observed results:

- `cargo test --offline -p nexa-codegen-c --test enum_payload_workaround`:
  **8 passed / 0 failed / 0 ignored**.
- `cargo test --workspace --lib --tests`: **628 passed / 0 failed / 0 ignored
  across 58 result lines/binaries**. Log: `/tmp/nexa-workaround-final-tests.log`.
- `cargo test --offline -p nexa-codegen-c --test native_tests state_`:
  **23 passed / 0 failed / 0 ignored**. This includes the protected 9B.1a/b/c
  non-Copy rejection tests and 9B.1a-fix Copy tests. Log:
  `/tmp/nexa-workaround-final-state.log`.
- `v01_toggle_end_to_end_dumps_tree` (codegen): **1/0**.
- `compact_examples_v01_through_v06_lower_and_verify` (HIR): **1/0**.
- `v01_toggle_compact` (sema): **1/0**. Logs:
  `/tmp/nexa-workaround-final-v01-*.log`.

The 628 total is 620 preserved pre-existing tests plus 8 new tests; it is not a
claim that the original suite had 628 tests.

## 8. Spec Corrections Made

No language semantics, ownership rules, state model, or diagnostic code number
was changed. Documentation was updated to describe the temporary backend
contract accurately:

- `docs/release/KNOWN_LIMITATIONS.md` — new limitation, exact scope, MIR and
  builtin boundaries, and expiration/removal condition.
- `docs/compiler/CODEGEN.md` — E0920 meaning and enum-emission restriction.
- `docs/specification/ERROR_SEMANTICS.md` — diagnostic stability note explaining
  why this is the existing general codegen/contract code and does not alter
  state guards.

## 9. Commits Created

- Starting cleanup/handoff commit: **`48ecfb8`** (pre-existing).
- Codegen, focused tests, and documentation: **`60afa19`**
  (`fix(codegen): add temporary non-Copy enum payload guard`).
- Final 12-section report: **this commit** (the commit containing this file).

No other branch was created or used, and no push or pull-request operation was
performed.

## 10. What Was NOT Done

- No Core ownership/enum fix, drop suppression, global payload-mode change, or
  MIR-only bind repair was attempted.
- No parser, sema, HIR-lowering, or MIR file was edited.
- No Copy guard was removed; no state operation, state drop/clone glue, or
  non-Copy state test was added or changed.
- The three conflicting 9B.1a-fix-era state tests and all other pre-existing
  tests remain untouched.
- OQ-UI-18/OQ-UI-16 and actual 9B.1d/9B.1e work were not started.
- Unused source declarations and builtin/opaque non-Copy enum payloads are not
  claimed to be rejected or fixed.
- No commit was pushed and no pull request was opened or merged.

## 11. Remaining Open Items for 9B.1d

1. The separately tracked Core sema/HIR/MIR enum ownership fix remains required;
   this guard only prevents the covered retained user-enum cases from reaching
   unsafe C emission.
2. Source-wide rejection of unused enums needs an approved declaration-retention
   or codegen-facing frontend input design. It cannot be obtained from the
   current demand-driven `VerifiedMir` alone.
3. Builtin/opaque non-Copy enum payloads need an explicit design that preserves
   valid source spans and existing state behavior before they can be added to
   this declaration gate.
4. The structural drop-free aggregate compatibility rule should be revisited
   when Core Copy classification is repaired; it is intentionally not a new
   nominal Copy trait rule.
5. Actual 9B.1d remains independently constrained by its previously recorded
   requirements conflict. `State<String>` `replace`/`with` stay in their current
   E0920-land.

## 12. Next Session Handoff (9B.1d) and Final Honest Assessment

1. Start from `60afa19` plus this report commit; re-provision/verify Rust
   1.97.0 and rerun the baseline rather than relying only on these logs.
2. Keep the guard and all existing state guards unchanged until the separate
   Core enum fix and its ASan/LSan lifecycle matrix are green.
3. If source-wide unused or builtin rejection is required, obtain explicit
   approval for the necessary frontend/pipeline design first; do not silently
   broaden this codegen-only patch or fabricate spans.
4. After the Core fix lands, remove the guard and this limitation together,
   restore the supported non-Copy enum tests, and rerun all workspace, V-01,
   and 9B.1a/b/c tests before considering actual 9B.1d.

**Final assessment: the committed retained-user-enum workaround is implemented,
reversible, documented, and green for its stated scope. The complete Core enum
fix and source-wide/builtin declaration coverage are not complete. This report
is not approval to start 9B.1d or remove any existing state protection.**
