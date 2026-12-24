# Phase 10.5g Report — Ordinary Owned `.clone()` (P2)

**Date:** 2026-12-19
**Status:** Complete within ADR-0039's bounded ordinary-clone contract
**Decision:** [ADR-0039](../docs/decisions/ADR-0039-ordinary-owned-clone.md)
**Branch:** `arena/54a23819-nexa` (existing PR branch)
**Recovery base:** `6a8602e0c99aa67d1b40056df12497b9d6e82ca6` (Phase 10.5f)
**Reconstructed plan alignment:** `e65ba8c`
**Reconstructed ADR-0039 acceptance:** `a08765f`
**Reconstructed implementation/tests:** `48c1806`
**Original implementation/report commit IDs unavailable:** `15877fa` / `0f1da52` (see §6)
**Report/limitations commit:** Separate documentation commit after the implementation/tests

## 1. Summary and exact scope

The generated-C backend now supports the builtin ordinary owned-value
`.clone()` path for the ADR-0039 allowlist:

- `String`;
- `Vec<T>` when the existing structural clone predicates accept `T`;
- fixed arrays and tuples whose children are supported; and
- non-opaque user structs whose fields are supported.

Lowering borrows the source and emits a typed `RuntimeOp::OrdinaryClone { ty }`
whose one source operand is `Copy(&T)` and whose destination is a fresh `T`
temporary. Codegen independently validates the type, shared-reference source,
operand count, and fresh destination. It calls the existing per-type
`nx_clone_<MirTyId>` helper when clone glue is needed, or value-copies a
resource-free supported value. Ordinary MIR ownership/drop cleanup owns the
result afterwards.

Unsupported roots and children remain fail-closed. The existing
`Shared::clone` reference-count path and `Handler::clone` retain path remain
special operations; direct user `impl Clone` method resolution remains
unchanged. No sema, HIR, MIR-verifier, runtime, C ABI, or clone-helper/drop
implementation changes were made. `State::get_clone` and every State API gate
remain separate and unchanged.

During the focused Shared regression, it became clear that sema records the
builtin clone method with an empty owner, so the pre-existing owner-name
`("Shared", "clone")` branch was not reached for that call. The lowerer now
recognizes the concrete Shared receiver before ordinary-clone fallback and
routes it to the existing `SharedClone` operation. The existing Shared and
Handler operations are both asserted in MIR and emitted C.

The MIR enum is also consumed by the preview interpreter's exhaustive match.
Per the dated implementation amendment in ADR-0039, that consumer now routes
`OrdinaryClone` through its existing unsupported-runtime path; this is a
compile-time exhaustiveness update only, not preview clone support.

## 2. Fail-before and pass-after evidence

The fail-before probe was `/tmp/nexa-ordinary-clone-fail-before.nx`:

```nexa
use std::string::String;

fn main() -> I32 {
    let source: String = String::from("ordinary-clone");
    let cloned: String = source.clone();
    std::assert(source.len_bytes() == 14);
    std::assert(cloned.len_bytes() == 14);
    0
}
```

Before implementation, MIR emission succeeded but contained
`UnsupportedProfile { feature: "nxr-async", symbol: "::clone" }`. C
emission failed at compile time with E0801 (source span 5:26): `::clone`
required the unavailable `nxr-async` profile. This was a compile-time feature
gap, not a sanitizer or execution failure.

The first test in `ordinary_clone.rs` now runs this same source-level program
through parse, sema, HIR, MIR, C emission, C compilation, and execution. It
checks the typed `&String` MIR call and existing String clone-glue callsite;
the generated executable exits successfully with empty stdout and stderr, so
both length assertions pass.

## 3. Implementation and focused regressions

`compiler/nexa-codegen-c/tests/ordinary_clone.rs` adds seven tests:

1. `ordinary_clone_lowers_to_typed_shared_borrow_and_emits_clone_glue` — the
   exact fail-before source above, typed MIR, clone-glue callsite, and a
   generated executable run.
2. `codegen_rejects_malformed_ordinary_clone_types_and_operands` — mutates
   result type, source type, and operand count; codegen fails closed with
   E0920.
3. `ordinary_clone_supported_shapes_are_independent_and_drop_exactly_once_at_o0_and_o2`
   — executes String, recursive Vec/struct/tuple/array shapes at O0 and O2;
   asserts independent owners, original-versus-cloned contents, vector lengths,
   exact ordered drops, and sanitizer cleanliness.
4. `supported_resource_free_aggregate_uses_a_value_copy_without_clone_glue`
   — confirms a plain struct uses the value-copy path without clone glue.
5. `unsupported_root_and_child_clone_shapes_remain_e0801_gated` — Option,
   Box, and Vec<Box<...>> remain on the existing E0801 path.
6. `shared_and_handler_clone_keep_their_existing_special_mir_operations` —
   confirms `SharedClone` and `UiHandlerClone` remain distinct and that the C
   output retains the refcount increment and Handler retain.
7. `user_impl_clone_method_resolution_is_not_replaced_by_ordinary_glue` —
   confirms a direct user `impl Clone` call remains a direct method call, not
   ordinary clone glue.

The sanitizer fixture compiles generated C with ASan and UBSan, and enables
LeakSanitizer through `ASAN_OPTIONS=detect_leaks=1`. The exact C compile flags
are:

```text
-std=c11 -Wall -Wextra -Werror
-Wno-unused-function -Wno-unused-label -Wno-unused-but-set-variable
-Wno-unused-variable -Wno-unused-parameter -fno-fast-math
-fvisibility=hidden -fsanitize=address,undefined
-fno-omit-frame-pointer -g -O0   # repeated with -O2
```

The test runs with:

```text
ASAN_OPTIONS=detect_leaks=1:halt_on_error=1
LSAN_OPTIONS=exitcode=23
UBSAN_OPTIONS=halt_on_error=1:print_stacktrace=1
```

At both O0 and O2, stdout is asserted byte-for-byte as 29 ordered drop
records followed by `CLONE_OK`:

```text
DROP|string-source
DROP|string
DROP|vec-a-source
DROP|vec-b
DROP|vec-extra
DROP|vec-a
DROP|vec-b
DROP|tuple-name-source
DROP|tuple-a-source
DROP|tuple-extra
DROP|tuple-name
DROP|tuple-a
DROP|array-a-source
DROP|array-b-source
DROP|array-a
DROP|array-b
DROP|nested-label-source
DROP|nested-item-source
DROP|nested-extra
DROP|nested-pair-a-source
DROP|nested-pair-b
DROP|nested-tag-a-source
DROP|nested-tag-b-source
DROP|nested-label
DROP|nested-item
DROP|nested-pair-a
DROP|nested-pair-b
DROP|nested-tag-a
DROP|nested-tag-b
CLONE_OK
```

Every run exited successfully with no stderr; no ASan, UBSan, or LSan report
occurred. The fixture also checks source/result pointer independence for
String buffers, Vec buffers and elements, tuple fields, array elements, and
nested struct fields, then verifies the cloned values remain unchanged after
source mutation.

## 4. Verification and test-count reconciliation

All Cargo gates used `--offline --locked`.

| Validation | 10.5f baseline | Phase 10.5g result | Delta / outcome |
|---|---:|---:|---|
| `nexa-mir --lib` | 22 | 22 | No test-count change; all passed. |
| `nexa-codegen-c --tests` | 176 | 183 | +7, exactly the seven new ordinary-clone tests; all passed. |
| Rust 1.97.0 workspace `--lib --tests` | 1,048 | 1,055 | +7, exactly the new codegen-C tests; all passed. |
| Rust 1.100.1 full workspace | 1,116 | 1,123 | +7, exactly the new codegen-C tests; all passed. |
| Rust 1.100.1 doctests | 68 / 30 targets | 68 / 30 targets | Unchanged; all passed. |

The focused `ordinary_clone` target passed 7/7. The two workspace runs added
one result target each, and the +7 test-case delta is explained entirely by
that new integration test file. There are no unexplained test-count changes.
The retained gates passed unchanged: `state_update_non_copy_rejected` (1),
`state_enum_gate` (23), `state_interior_gate` (8), and
`state_noncopy_runtime` (11). The full codegen-C suite also reran the
`get_clone_wiring` (18) and `clone_fn_generation` (16) regressions.

Commands:

```text
cargo test --offline --locked -p nexa-mir --lib --no-fail-fast
cargo test --offline --locked -p nexa-codegen-c --test ordinary_clone --no-fail-fast -- --nocapture
cargo test --offline --locked -p nexa-codegen-c --tests --no-fail-fast
cargo test --offline --locked --workspace --lib --tests --no-fail-fast
cargo test --offline --locked --workspace --no-fail-fast
```

Retained-gate commands were:

```text
cargo test --offline --locked -p nexa-codegen-c --test native_tests state_update_non_copy_rejected -- --exact
cargo test --offline --locked -p nexa-codegen-c --test state_enum_gate --no-fail-fast
cargo test --offline --locked -p nexa-codegen-c --test state_interior_gate --no-fail-fast
cargo test --offline --locked -p nexa-codegen-c --test state_noncopy_runtime --no-fail-fast
```

### Toolchains, PyPI wheel inputs, and linker flags

The PyPI wheel inputs were `arena-rust-toolchain[all]==1.97.0`
(`arena_rust_toolchain` plus `arena_rust_toolchain_data1`, `data2`, and
`data3`) and `rustc-bin==1.100.1` (which resolves `rustc-bin-driver` and
`rustc-bin-llvm`). A fresh wheel fetch can use:

```sh
python3 -m pip download --index-url https://pypi.org/simple --only-binary=:all: --dest /tmp/rust-dl \
  'arena-rust-toolchain[all]==1.97.0' 'rustc-bin==1.100.1'
```

The exact local wheel replay commands run for the provisioning check were:

```sh
python3 -m pip install --no-index --find-links=/tmp/rust-dl --target=/tmp/nexa-10.5g-py197 \
  'arena-rust-toolchain[all]==1.97.0'
python3 -m pip install --target=/tmp/nexa-10.5g-zstd-py zstandard
python3 -m pip install --no-index --find-links=/tmp/rust-dl --target=/tmp/nexa-10.5g-rust100 \
  'rustc-bin==1.100.1'
```

The 1.97 bundle includes three data wheels; its helper's package list also
mentions a nonexistent fourth part, so the extraction replay selected the
present data1–3 modules in memory. A temporary `zstd -d -c` shim backed by the
PyPI `zstandard` wheel supplied streaming decompression. The replay extracted
to `/tmp/nexa-10.5g-rust197` and verified rustc/Cargo 1.97.0. The 1.100.1
wheels were re-staged from `/tmp/rust-dl` into `/tmp/nexa-10.5g-rust100` and
verified. All extraction/shim artifacts stayed under `/tmp` and are not repo
dependencies. The test runs used the already-installed equivalent toolchain
paths below:

```text
Rust 1.97.0:
  PATH=/tmp/arena-rust-installed/prefix/bin:$PATH
  CARGO_HOME=/tmp/cargo-home
  rustc 1.97.0 (2d8144b78 2026-07-07)
  cargo 1.97.0 (c980f4866 2026-06-30)

Rust 1.100.1:
  PATH=/tmp/rust100/bin:$PATH
  PYTHONPATH=/tmp/rust100
  CARGO_HOME=/tmp/cargo-home100
  rustc 1.100.1 (20ddd0171 2026-11-25)
  cargo 1.100.1 (3acc79c0c 2026-11-05)
  rustdoc 1.100.1 (20ddd0171 2026-11-25)
```

Rust 1.97.0's `--lib --tests` run did not include doctests; that bundled
package does not provide rustdoc. The Rust 1.100.1 full-workspace run used
these exact linker settings for both Cargo and rustdoc:

```sh
export RUSTFLAGS='-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd'
export RUSTDOCFLAGS='-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd'
```

The 1.100.1 run emitted existing deprecation/lifetime warnings from vendored
`vendor/text-shaper`; they did not fail compilation or tests.

`rustfmt --edition 2024 --check` passed for all five changed Rust paths, and
`git diff --check` passed. An additional `cargo fmt --all -- --check` attempt
was not clean due to existing formatting differences in vendored
`vendor/text-shaper/bytemuck` and `compiler/nexa-sema`, plus the missing
`vendor/text-shaper/smallvec/tests/debugger_visualizer.rs`. No unrelated files
were formatted or modified. This workspace-wide check is not an ADR-0039
verification gate; the changed Rust files pass their direct rustfmt check.

## 5. Retained limitations and handoff

`KNOWN_LIMITATIONS.md` now narrows the ordinary `.clone()` limitation to the
supported generated-C shapes and explicitly retains these boundaries:

- Non-Copy enums, including owned Option/Result payloads; Box, Mutex,
  LockGuard, closures, and unsupported children remain unavailable/fail-closed.
  Sema method-resolution behavior is unchanged; recognized unsupported shapes
  retain E0801.
- Direct Shared/Handler clones still use their dedicated MIR/C paths.
- The preview interpreter still treats `OrdinaryClone` as unsupported.
- `State::get_clone` retains its independent field-wise behavior and
  OPEN-CLONE-1 limitation; no State API gate was broadened.
- State enum/interior-mutability and non-Copy `State::update`/9B.1g gates,
  partial-move/reassignment restrictions, and unrelated E0920/E0801 boundaries
  are unchanged. Panic/abort cleanup remains exempt under
  `MEMORY_MODEL.md` §4.

The remaining P2 **State API constraints** are deferred to the next session,
per `CORE_DEBT_PLAN.md` §1 item 6. This work does not bundle or resolve the
State item, reopen sema/HIR freezes, or change any State operation.

## 6. Commit reconstruction, recovery, and worktree preservation

### Recovery and commit lineage

At recovery start, local `HEAD` was the grafted base
`7b9faedde13dd510b7a80ec8bfaea07a61bb2ad2`. The fetched current-branch remote
tip was `6a8602e0c99aa67d1b40056df12497b9d6e82ca6` (the Phase 10.5f report
commit). The original 10.5g plan/ADR/implementation/report objects (`1a37d08`,
`183cb24`, `15877fa`, and `0f1da52`) were not in the local object database;
`git cat-file` also confirmed that `15877fa` and `0f1da52` were unavailable.
The fetched branch ended at 10.5f and its tree did not contain ADR-0039 or this
report. The 10.5g source, ADR, plan, report, and limitations edits survived in
the worktree.

Before aligning the branch, the complete non-generated worktree was archived
at `/tmp/nexa-10.5h-pre-recovery/worktree.tar` (SHA-256
`b83b44889916f47c12846d708ec6e8875a317b9d8a328d1f4e640ea67273e5c6`). The
original `HEAD`, branch name, status inventory, and binary worktree/index diffs
were also saved alongside it. The index was clean. After verifying the archive
checksum, the local branch pointer and index were advanced to the fetched remote
tip with a mixed reset; this preserved the worktree contents, and no hard
reset, clean, or force push was used.

The preserved content was reconstructed as separate commits on the existing
branch, staging only the paths authorized by the Phase 10.5g plan/ADR:

| Reconstructed commit | Commit | Contents |
|---|---|---|
| Plan sequencing alignment | `e65ba8c` | Docs-only change selecting ordinary `.clone()` for 10.5g and deferring State API constraints. |
| ADR-0039 acceptance | `a08765f` | Docs-only bounded clone decision committed before implementation. |
| Implementation and tests | `48c1806` | Typed MIR operation, bounded lowering/codegen, preview's fail-closed exhaustive arm (the ADR amendment is included in this commit), and the seven-test `ordinary_clone` target. |
| Report and limitations | Separate final docs-only commit | This recovery report and the scoped `KNOWN_LIMITATIONS.md` update, committed after implementation/tests. |

The original hashes above are historical references only; the reconstructed
commit IDs are the ones to use on this branch. The report's verification
sections preserve the original 10.5g test results. No test suite was rerun as
part of object-database recovery. The restored staged paths matched the
Phase 10.5g plan/ADR allowlists, the focused file still contains exactly seven
tests, and scoped `git diff --check` passed. Accordingly, the counts and
sanitizer outcomes in §§2–5 are the recorded 10.5g execution evidence, not a
new post-recovery run.

### Worktree preservation and stop point

Unrelated dirty work was left untouched and excluded from the reconstructed
commits:

- Modified: `docs/specification/MVP_DEFINITIONS.md` and
  `docs/specification/ROADMAP.md`.
- Untracked: `docs/decisions/ADR-0035-native-pixel-renderer-workstream.md`,
  `docs/ui/NATIVE_PIXEL_RENDERER.md`, and `reports/PHASE_10_5A_REPORT.md`.

The only plan change was the sequencing correction in `e65ba8c`; no further
plan edit or State API expansion was made. No renderer, Phase 11, OQ, or later
Core-debt work was started. The report/limitations commit is pushed separately
after the implementation/tests commit. This is the Phase 10.5g recovery stop
point; Phase 10.5h remains blocked pending authorization of one unambiguous
State API item.
