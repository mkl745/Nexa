# Phase 10.5B Report — Core enum-match ownership (P0.1)

**Date:** 2026-12-19
**Status:** P0.1 implementation and verification complete for the bounded contract below
**Decision:** [ADR-0034](../docs/decisions/ADR-0034-core-ownership-debt-before-semantic-editing.md)
**Branch:** `arena/54a23819-nexa`
**P0.1 implementation commit:** `f60e864f823cdc068e2e070a5f20acb2f42bffb9` (reconciled task-branch checkout)

## 1. Summary

P0.1 closes the reproduced non-Copy enum-match borrowed-payload double-free
and owned wildcard/partial-pattern remainder leaks for the tested Core
ownership paths. Sema and HIR preserve borrowed versus owned pattern binding
modes; MIR lowers guard-safe ownership transfer and cleanup; MIR verification
tracks supported enum payload paths and their active variants. The temporary
C-emitter rejection for non-Copy user-enum declarations was removed after the
regression matrix passed.

The acceptance target was **not** a universal aggregate move/drop-flag fix.
The proven boundary is statically selected enum payload paths with a matching
variant proof. State-operation gates and unrelated Core debt remain in place.
No HIR/MIR schema was changed, and no source outside the ADR-0034 allowlist and
authorized codegen regression/doc follow-through was needed.

## 2. Implementation

### Sema and HIR

- Match analysis retains the scrutinee's pre-auto-dereference ownership and
  borrow mode while recursively typing tuple, struct, and enum payload
  bindings. Non-Copy fields of borrowed matches are scoped views; Copy fields
  remain copied, and owned matches remain consuming.
- Owned-value transfer or return from a borrowed payload is rejected with
  E0201. Match/guard analysis preserves move state across alternatives.
- HIR carries the sema-approved binding mode in existing `HirLocal.ty` values;
  no HIR representation/schema change was introduced.

### MIR lowering and verification

- Borrowed pattern payloads lower as references; Copy payloads are copied and
  owned bindings move only after pattern and guard acceptance. Guard-visible
  payloads are borrowed while the guard is evaluated, so a failed guard leaves
  the scrutinee available to later arms.
- For a selected owned arm, moved bindings transfer their paths and unmatched,
  wildcard, unbound, and partial-pattern remainders are dropped exactly once.
  Cleanup avoids dropping the owning root again after its projected paths have
  been transferred or destroyed. Drop-needing types are handled recursively;
  unsupported partial moves out of user-`Drop` values fail closed.
- MIR verification records supported enum-variant and projected-path facts,
  refines them at discriminant branches, and checks uses, moves, drops, and
  branch joins. It rejects moves from shared or mutable borrowed payloads,
  variant projections without a discriminant proof, dynamic-index payload
  moves, inconsistent path moves at joins, and parent drops after a projected
  move.

### Codegen and retained fences

- Removed the temporary `CEmitter::check_enum_payloads` user-declaration gate,
  its helper, and its early-return call. The old blanket non-Copy user-enum
  declaration rejection is no longer applied to ordinary enum matches.
- Reworked `enum_payload_workaround.rs` into positive runtime ownership
  coverage. The stale clone-generation rejection expectation now verifies
  successful owned-enum emission without synthesizing unused enum clone glue.
  The State enum gate regression now asserts the retained gate's current
  diagnostic; the separate State-operation gate was not removed.

## 3. Scope and remaining limitations

P0.1 is limited to ordinary match ownership for the covered Option, Result, and
user-enum cases. This report does not claim a general partial-move or
reinitialization proof. Non-enum projected partial moves, general
dynamic-index/dereference overlap, and reinitialization through projections
remain outside the verified path model. Partial moves from user-`Drop` values
are diagnosed rather than conditionally dropping remaining fields.

The following remain fenced or deferred:

- State `set`/`replace`/`with`/`get_clone`/`update` retain their existing
  payload-eligibility fences for the applicable non-Copy enum,
  interior-mutability, and partial-move cases (including their existing E0920
  diagnostics). P0.1 does not expand State operations.
- General non-Copy `.clone()` support and broader State Clone support remain
  separate work.
- P0.2 owned-event transfer/leak, P0.3 one-shot State-closure cleanup, P1
  general partial-move/reassignment, and P2 feature expansion remain open and
  unauthorized by this P0.1 scope.

The user-facing boundary is documented in
[`KNOWN_LIMITATIONS.md`](../docs/release/KNOWN_LIMITATIONS.md) and the
[`MEMORY_MODEL.md`](../docs/specification/MEMORY_MODEL.md) enum-match section.

## 4. Regression and sanitizer evidence

### New ownership matrix

| Fixture | Coverage | Result |
|---|---|---|
| `compiler/nexa-codegen-c/tests/enum_match_ownership.rs` | Borrowed and owned `Option<String>` / `Result<String, I32>`, Copy payloads, nested Option, tuple/struct remainders, successful and failed guards, wildcard cleanup, and `Probe::drop`; includes E0201 negatives for owned materialization and return from a borrow | 3/3 passed |
| `compiler/nexa-codegen-c/tests/enum_payload_workaround.rs` | Non-Copy user enums, generic enum and nested struct payloads, `String`, `Vec`, Copy fields, borrowed observation, guard success/failure, and wildcard/partial cleanup; retains Copy-enum behavior | 4/4 passed |
| `compiler/nexa-mir/src/verify.rs` | Six negative ownership-path cases: shared and mutable borrowed moves, dynamic-index enum payload moves, projection without discriminant proof, parent drop after projected move, and branch-inconsistent path moves | MIR library tests 6/6 passed |

Both runtime matrices compile and run generated C at **O0 and O2** with Address
and Undefined Behavior sanitizers enabled and leak detection set to
`ASAN_OPTIONS=detect_leaks=1:halt_on_error=1`. Both assert exact stdout
`DDDDDD`: each of the six initialized custom-`Drop` probes is destroyed once
in each optimization mode. The guard-failure cases are followed by fallback
arms, verifying that the owned scrutinee remains available and is eventually
cleaned up. Sanitizer runs completed without ASan, UBSan, or LSan findings.

### Test-count reconciliation against Phase 10

The Phase 10 closure report records **1020 passed / 0 failed / 0 ignored**
across 79 non-doc `test result` lines. Its 30 doctest targets were not counted
because that environment had no `rustdoc`. The current Rust 1.100.1 toolchain
runs those targets: they contribute **68 passed / 0 failed** across 30 doctest
result lines (1 `nexa_async`, 1 `nexa_runtime_core`, 63 `tinyvec`, 2
`unicode_ident`, and 1 `unicode_normalization`). Thus 1020 + 68 = **1088**,
the pre-edit full-workspace baseline recorded above this change.

P0.1 changes the non-doc test total by **net +5**, giving 1088 + 5 = **1093**.
The exact test-function accounting is:

| Suite/file | Change in Rust test functions | Detail |
|---|---:|---|
| `compiler/nexa-mir/src/verify.rs` | +6 | Six new negative path-verifier tests: shared/mutable borrowed moves, dynamic-index payload move, missing discriminant proof, parent drop after projected move, and branch-inconsistent path move. |
| `compiler/nexa-codegen-c/tests/enum_match_ownership.rs` | +3 | One positive built-in Option/Result runtime matrix plus two E0201 borrowed-payload escape negatives. |
| `compiler/nexa-codegen-c/tests/enum_payload_workaround.rs` | −4 net | Five old declaration-gate rejection tests were removed; one positive user-enum runtime matrix was added; three existing compatibility tests were retained (8 before, 4 after). |
| `clone_fn_generation.rs` | 0 | Replaced the expected codegen-gate failure with successful emission/no-unused-clone-glue assertions. |
| `state_enum_gate.rs` | 0 | Renamed the retained-gate regression and updated its diagnostic assertion. |
| **P0.1 net** | **+5** | `+6 +3 −4 = +5`; no other P0.1 test-count change. |

The two sanitizer matrices are **not** expanded into one Cargo test per shape or
optimization level. The built-in fixture contains 20 top-level match scenarios
and the user-enum fixture contains 9; each combined fixture is compiled and run
once at O0 and once at O2. That is 40 and 18 scenario executions respectively,
but still one Rust test function per matrix. The six-drop lifecycle proof is
also inside each combined fixture: six distinct `Probe` ownership paths per
fixture, each checked at O0 and O2 (12 exact drop checks per fixture; 24 total
across both fixtures). Every execution asserts `DDDDDD`.

No separate lifecycle suite was added by P0.1. The existing
`nexa_runtime_core` lifecycle integration suite remains 15 tests and is
unchanged from the Phase 10 baseline. Guard failure, wildcard/remainder
cleanup, borrowed observation, and moved-payload destruction are exercised in
the two ownership matrices above, not counted as separate per-shape tests.

The current aggregate emits **110 result lines**: 80 non-doc lines (1025
passed) plus 30 doctest lines (68 passed). This explains the entire delta from
Phase 10: 68 newly executable doctests plus the P0.1 net +5; no chunk is
unexplained or duplicated by O0/O2 parameterization.

### Targeted and aggregate suites

All commands used the installed Rust 1.100.1 toolchain at
`/tmp/rustc-bin-full-install`, in locked/offline mode, with the local linker
settings needed in this environment:

```sh
export PATH=/tmp/rustc-bin-full-install/rust/bin:$PATH
export LD_LIBRARY_PATH=/tmp/rustc-bin-full-install/rust/lib
export RUSTFLAGS='-C link-self-contained=no -C linker-features=-lld -C linker=/usr/bin/cc'
export RUSTDOCFLAGS='-C link-self-contained=no -C linker-features=-lld -C linker=/usr/bin/cc'
```

| Verification | Result |
|---|---:|
| Pre-edit `cargo test --offline --locked --workspace --no-fail-fast` baseline | 1088 passed, 0 failed |
| Latest `cargo test --offline --locked -p nexa-mir --lib` | 6 passed, 0 failed |
| `enum_match_ownership` | 3 passed, 0 failed |
| `enum_payload_workaround` | 4 passed, 0 failed |
| `clone_fn_generation` | 16 passed, 0 failed |
| `native_tests` | 36 passed, 0 failed |
| `schedule_execution` | 2 passed, 0 failed |
| `state_enum_gate` | 23 passed, 0 failed |
| `state_interior_gate` | 8 passed, 0 failed |
| `sync_reactive_e2e` | 20 passed, 0 failed |
| `cargo test --offline --locked -p nexa-codegen-c --no-fail-fast` | All package targets passed (169 integration tests, plus unit/doc-test targets) |
| Post-commit `cargo test --offline --locked --workspace --no-fail-fast` at `f60e864` | Exit 0; 1093 passed, 0 failed, 0 ignored; 110 result lines (80 non-doc + 30 doctest) |

The aggregate rerun completed after P0.1 commit `f60e864` on Rust 1.100.1;
all 30 doctest targets ran. The P0.1 source paths were committed and unchanged
during that run. Warnings from vendored dependencies and workspace manifests
were non-fatal.

## 5. Formatting and final review notes

`git diff --check` is clean for the P0.1 implementation, regression, and
documentation paths. A repository-wide whitespace check also reports
pre-existing trailing whitespace in `docs/architecture/PREVIEW_ARCHITECTURE.md`;
that unrelated file was left untouched. Formatting could not be checked with
`rustfmt`: neither `rustfmt` nor the `cargo fmt` subcommand is present in the
provisioned toolchain (`cargo fmt --all -- --check` reports that `fmt` is
unavailable).

## 6. Dirty-worktree and commit boundary

The checkout initially pointed at grafted `7b9faed` with a one-commit local
history. The claimed P0.1 objects (`d599560a797c2b3b370b205d8e452d9cf74c3f8f`
and `3d6c55d26a0884b5c82749e5112782c91a437adf`) were unavailable after
fetching `origin/arena/54a23819-nexa`. The remote task branch at `2c39c54`
descended from the same base. To reconcile history safely, the dirty tree was
snapshotted, the local ADR-0034 commit was rebased onto that remote head, and
the worktree was restored. Fifty-three untracked files byte-matched files now
tracked by the remote branch; six other untracked files were restored
byte-for-byte. The separate native-renderer ADR draft was preserved and not
staged. The P0.1 report and implementation were then verified against the
allowlist and this report, and committed using new hashes below rather than
duplicating or reverting the missing commits.

ADR-0034 is committed at **`58f0b24f86df442a384383bd971b1a1848a45f1a`**.
The focused P0.1 implementation commit contains only the sema/HIR/MIR
implementation, C-emitter gate removal, P0.1 regression tests, and the two
approved specification/limitations updates. The P0.1 report is committed as a
separate documentation follow-up.

At the P0.1 boundary, unrelated pending changes in
`docs/specification/MVP_DEFINITIONS.md` and `docs/specification/ROADMAP.md`
were left unstaged, as were the pre-existing P0.2 plan/report and native
renderer draft files. `docs/architecture/PREVIEW_ARCHITECTURE.md` was not
edited or staged. No P0.2 implementation, native-renderer work, or Phase 11
work was started as part of P0.1 reconciliation.
