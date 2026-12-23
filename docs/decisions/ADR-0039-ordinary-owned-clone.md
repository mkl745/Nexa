# ADR-0039: Ordinary `.clone()` for Supported Owned Types (P2)

- **Status:** Accepted for Phase 10.5g / ordinary `.clone()` only.
- **Status transition:** Proposed → Accepted (2026-12-19), by the explicit Phase 10.5g task authorization.
- **Date:** 2026-12-19
- **Decision owners:** Compiler Core maintainers
- **Related:** `docs/compiler/CORE_DEBT_PLAN.md` §1 item 6, §2, §§4–5; `reports/PHASE_09_9B1F_IMPL_A_REPORT.md` §§4, 9–10; `reports/PHASE_09_9B1F_IMPL_B_REPORT.md` §§4, 6, 11; `docs/release/KNOWN_LIMITATIONS.md`; `docs/specification/MEMORY_MODEL.md` §§1, 4.

## Context

The Core-debt plan places two independent feature gaps at P2: ordinary
source-level `.clone()` and the remaining State API constraints. The Phase 10.5g
sequencing correction committed before this ADR selects ordinary `.clone()`
first and defers the State API item to the next session.

Sema already recognizes builtin `.clone()` for `String`, `Vec`, arrays, tuples,
and `Clone`/`Copy` structs, but `compiler/nexa-mir/src/lower.rs` lowers the
builtin method only for the existing `Shared` and UI `Handler` special cases.
Other builtin calls fall through to `RuntimeOp::UnsupportedProfile`, which
codegen reports as E0801. A source-level `String.clone()` probe is therefore
accepted by sema but rejected before generated C can execute.

The C backend already emits `nx_clone_<MirTyId>(void *src, void *dst)` helpers
for a bounded set of monomorphized types. These helpers initialize write-only
destination storage by deep-cloning `String`, `Vec<T>`, arrays, tuples, and
struct fields when their child types have supported glue. Plain fields are
copied directly. `State::get_clone` separately calls this glue for documented
payload shapes; it is not ordinary `.clone()` and does not authorize changes
to State operations.

## Decision

Wire the builtin ordinary `.clone()` path to the existing per-type clone glue
for the following bounded owned shapes:

- `String`;
- `Vec<T>` where the existing structural clone predicates accept `T`;
- fixed arrays and tuples whose children are supported; and
- user structs whose fields are supported by the existing structural glue.

A clone borrows its source, creates an independent result owner, and leaves
the source initialized and usable. For a type that needs generated clone glue,
codegen calls its existing `nx_clone_<MirTyId>` helper with the source address
and write-only result storage. A supported type that needs no clone glue uses a
value copy. The emitted result then follows ordinary MIR ownership and cleanup.

Only the builtin ordinary `.clone()` path is changed. Preserve the existing
`Shared::clone` reference-count path and `Handler::clone` retain path. Existing
user `impl Clone` method resolution is unchanged; this ADR adds no custom-Clone
metadata or dispatch. In particular, preserve the documented OPEN-CLONE-1
limitation for `State::get_clone`: do not change its existing field-wise
behavior or claim that it invokes custom `impl Clone` methods.

This ADR does not authorize ordinary clone support for non-Copy enums
(including owned `Option`/`Result` payloads), `Box`, `Mutex`, `LockGuard`,
closures, or any type whose child is rejected by the existing clone-support
predicate. Those remain fail-closed. Do not broaden sema's Clone bounds or
method resolution. Do not change `State::get_clone`, `State::get`, `State::update`,
non-Copy `State::update`/9B.1g, non-Copy `get`, State enum/interior-mutability
policies, partial-move or reassignment behavior, or any existing E0920/E0801
gate outside the ordinary builtin `.clone()` cases authorized above. Panic and
abort cleanup remains exempt under `MEMORY_MODEL.md` §4; no unwinding cleanup
is added or claimed.

No runtime source, C ABI, allocation contract, clone-helper implementation,
HIR schema, or sema behavior changes. `nx_clone_<MirTyId>` continues to receive
write-only destination storage and must not inspect or drop it before
initialization.

## Frozen-stage file allowlist

This is the complete frozen-stage allowlist for Phase 10.5g:

| Frozen-stage file | Exact authorized change |
|---|---|
| `compiler/nexa-mir/src/ir.rs` | Add one typed runtime operation for an ordinary supported owned clone. Its type identifies the monomorphized source/result type; its call contract is one shared-reference source operand and a fresh result of that same type. It adds no general call, trait-dispatch, ownership, or ABI mechanism. |
| `compiler/nexa-mir/src/lower.rs` | For builtin ordinary `.clone()` only, lower the allowlisted `String`/`Vec`/array/tuple/user-struct shapes to the typed clone operation, borrowing rather than moving the receiver. Keep `Shared` and `Handler` special cases byte-for-byte in behavior; retain the current E0801 unsupported-profile path for all other builtin clone shapes. Do not change user-method resolution or any State operation. |

No other frozen-stage file is authorized. In particular, do not edit sema,
HIR, `compiler/nexa-mir/src/verify.rs`, MIR verification rules, parser/AST,
runtime, or ABI files. If implementation proves that an additional frozen-stage
path is necessary, stop and amend ADR-0039 before editing it; do not inherit
allowlist entries or approval from ADR-0034 through ADR-0038.

## Non-frozen implementation, test, and documentation allowlist

**Implementation amendment (2026-12-19):** Adding the typed MIR operation requires
an exhaustive match arm in the preview interpreter. Authorize only routing this
operation through its existing unsupported-runtime path; preview execution
semantics remain out of scope.

These exact follow-through paths are authorized:

| Path | Exact authorized change |
|---|---|
| `compiler/nexa-codegen-c/src/emit.rs` | Validate the clone operation's source/result type and operand count. For supported types, initialize the result with existing `nx_clone_<MirTyId>` glue, or a value copy when no glue is required. Preserve the existing structural support boundary; unsupported root/child shapes remain E0801-gated and must not emit a missing helper call. Do not alter State-operation gates or the existing clone-helper generation/drop behavior. |
| `tools/nexa-preview/src/interp.rs` | Add only an exhaustive dispatch arm for `RuntimeOp::OrdinaryClone` to the existing unsupported-runtime-operation group. The preview interpreter remains fail-closed for this MIR operation; this amendment does not add preview clone semantics or broaden the feature to another backend. This narrow consumer update is required for workspace compilation after adding the MIR operation. |
| `compiler/nexa-codegen-c/tests/ordinary_clone.rs` | Add the existing String `.clone()` E0801 repro; verify typed MIR and generated clone call sites; add generated-C ASan/UBSan/LSan coverage at O0 and O2 with exact stdout/drop-count assertions for String and recursive Vec/struct/tuple/array shapes. Add focused unsupported-shape checks as needed. Retain every existing test and assertion; do not weaken/delete tests. |
| `docs/release/KNOWN_LIMITATIONS.md` | Only after all verification gates pass, remove or precisely narrow the ordinary `.clone()` E0801 limitation to the supported shapes above and state the retained boundaries. Preserve OPEN-CLONE-1 and every State API, State enum/interior-mutability, partial-move, reassignment, and unrelated E0920/E0801 limitation. |
| `reports/PHASE_10_5G_REPORT.md` | Create the final report with exact scope/allowlist, fail-before/pass-after evidence, toolchain and baseline reconciliation, sanitizer commands/results, gates changed and retained, unrelated worktree note, and handoff to the remaining State API P2 item. |

The required `CORE_DEBT_PLAN.md` sequencing correction is a separate docs-only
commit made before this ADR. It is not an ongoing implementation allowance;
do not edit the plan again for Phase 10.5g. No other source, test, or
documentation path is authorized. Amend this ADR before touching an additional
path.

## Verification and stop gate

Phase 10.5g may be reported complete only when all of the following are
recorded:

1. Confirm the Phase 10.5f baselines on this branch: Rust 1.97.0 workspace
   `--lib --tests` **1,048**, and doctest-capable Rust 1.100.1 full workspace
   **1,116**, including **68 doctest cases across 30 targets**. Keep the two
   toolchain scopes distinct and capture the per-suite counts.
2. Before the MIR/codegen change, run the ordinary `String.clone()` regression
   through sema/MIR/C emission and record the existing E0801 diagnostic. This
   is the feature-gap fail-before result; it must not be misreported as an
   ASan/LSan failure. The same source-level regression must then compile,
   execute, and pass after the implementation.
3. After the implementation, compile and run generated C at O0 and O2 with
   ASan, UBSan, and LSan enabled (`detect_leaks=1`). Assert source/result
   independence, exact observable drop counts, and no sanitizer report for
   String and the supported recursive Vec/struct/tuple/array shapes.
4. Verify unsupported clone shapes remain fail-closed, and rerun the existing
   State-operation enum, interior-mutability, non-Copy `State::update`/9B.1g,
   and other unrelated gates unchanged. Do not remove or weaken a State gate.
5. Run the targeted MIR and codegen-C suites and both full workspace scopes
   locked/offline. Explain the exact per-suite test-count deltas against 10.5f;
   any unexplained mismatch is a stop condition. Include the exact PyPI
   provisioning and linker commands.
6. Only after the regression matrix, retained-gate checks, and aggregate suites
   pass may the ordinary `.clone()` known limitation be narrowed. Commit the
   implementation/tests separately from the final report and stop after
   `reports/PHASE_10_5G_REPORT.md`.

No State API expansion, renderer work, Phase 11 work, OQ resolution, or later
Core-debt item is authorized by this ADR.
