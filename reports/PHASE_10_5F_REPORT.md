# Phase 10.5f Report — Owned Reassignment (P1.2)

**Date:** 2026-12-19
**Status:** Complete within ADR-0038's bounded normal-execution contract
**Decision:** [ADR-0038](../docs/decisions/ADR-0038-owned-reassignment-drop-before-write.md)
**Branch:** `arena/54a23819-nexa` (existing PR branch)
**P1.1 reconstruction base:** `db09e09`
**P1.2 implementation/tests:** `1284f82`

## 1. Summary and exact scope

For the accepted P1.2 shapes, MIR now evaluates the RHS once, emits a `Drop`
of the initialized old target immediately before the write, then installs the
new value. The supported drop-bearing targets are limited to:

1. The whole pointee of exactly one safe `MutRef<T>` dereference, optionally
   followed by statically named `Field` projections; or
2. A static `Field` path rooted in an initialized, mutable, owned struct/tuple
   local.

Every strict struct/tuple container on a field path must lack user-defined
`Drop`; the final target may use existing drop glue. Whole-local reassignment
is unchanged. The C emitter restores only the P1.1 leaf-ownership flags under
the assigned static field path after the write.

The verifier accepts only the exact adjacent `Drop(place)` / `Assign(place, …)`
pair for a supported initialized target. It keeps rejecting moved or
uninitialized projected targets and unsupported drop-bearing projected writes.
Dynamic indices, enum payloads, nested/owning-pointer dereferences, raw/shared
references, and interior-mutability projections remain outside the contract.
This is not a universal assignment or reassignment proof, and no State
operation was broadened. Panic/abort cleanup remains exempt under
`MEMORY_MODEL.md` §4; no abort or unwinding cleanup was added.

Only ADR-0038's paths were used: `lower.rs`, `verify.rs`, `emit.rs`, the new
`owned_reassignment.rs` regression, `KNOWN_LIMITATIONS.md`, and this report.
No HIR/sema, MIR-IR/dump, runtime, ABI, or unrelated State gate was changed.

## 2. Required content-level audit against remote 10.5d

The audit used remote 10.5d commit `0ff428f` as the reference and reviewed the
full target-file history from the branch base, including P0.1 (`f60e864`) and
P0.3 (`4b3be20`), plus the 10.5d report. It was completed before the remaining MIR/codegen
implementation changes in this continuation.

| File | Audit result |
|---|---|
| `compiler/nexa-codegen-c/src/emit.rs` | P0.3 closure-environment ownership bits, complete-capture move handling, and one-shot State initializer/`with`/`update` cleanup remain present. The retained State-operation fences remain intact. The P1.2 emitter diff only adds field-path flag restoration after assignment and routes assignment initialization through that helper. |
| `compiler/nexa-codegen-c/tests/state_enum_gate.rs` | The State enum, interior-mutability, and Copy-only `get`/`update` checks remain. The two P1.1 static-field `set`/`replace` cases are positive transfer tests as recorded by 10.5e; the test target remains 23 cases. P1.2 did not edit this file. |
| `compiler/nexa-mir/src/verify.rs` | P0.1 discriminant-source, active-variant, moved-path, overlap, and branch-refinement checks remain. P1.1 remainder cleanup remains. P1.2 adds pending adjacent-drop authorization and its shape/initialization checks; it does not remove the older match proof. |
| `docs/release/KNOWN_LIMITATIONS.md` | The P0.2/P0.3 boundaries and the State enum/interior-mutability/`State::update` fences remain. Only the P1.2 reassignment limitation was updated after its validation gates passed. |

The observed post-10.5d differences in `state_enum_gate.rs`, `verify.rs`, and
`KNOWN_LIMITATIONS.md` are the documented P1.1 changes in
`PHASE_10_5E_REPORT.md` (not missing 10.5d hunks). No missing hunk was found,
so no separate hunk-repair commit was necessary. The earlier plan-label-only
alignment remains the already-committed `966693e`; it was not repeated.

## 3. Implementation and fail-closed behavior

- **MIR lowering (`lower.rs`):** RHS lowering/coercion happens before the
  conditional old-value `Drop`; the `Drop` is emitted directly before the
  `Assign`. Existing whole-local behavior is retained. A bounded target-shape
  check covers the allowed `MutRef`/static-`Field` forms.
- **MIR verifier (`verify.rs`):** a drop is authorization only for the exact
  same place in the immediately following assignment in the same block. The
  target must still be initialized and satisfy the allowlist. Bounds-safe
  initialization lookup is used. Negative tests cover missing/nonadjacent
  drops, an uninitialized root, a moved field, a dynamic index, an enum
  payload, and a Box dereference.
- **C emitter (`emit.rs`):** after a projected static-field write, only
  drop-bearing P1.1 leaves below the assigned path are marked owned again.
  Existing whole-local initialization bookkeeping is unchanged.
- **Regression:** the generated-C test exercises whole `MutRef<String>`
  replacement, a nested field through a mutable reference, an owned local
  field, a field after a disjoint sibling move, and the pre-existing
  whole-local assignment-after-move behavior.

## 4. Fail-before and pass-after sanitizer evidence

### Fail-before

The focused fixture was run against the P1.1 source baseline (the three P1.2
implementation files were restored from the pre-implementation `HEAD`, while
the same regression fixture was retained). It compiled and executed generated C
at both O0 and O2; it did not fail during parsing, MIR verification, C
compilation, or linking. Both sanitizer runs exited with status 23 from
`LSAN_OPTIONS=exitcode=23` and LeakSanitizer reported **four direct leaks,
39 bytes total**: 11, 10, 9, and 9 bytes. The observed trace lacks the four old
owner drops (`deref-old`, `nested-old`, `local-old`, and `partial-old`). The
replacement values remained readable (`RESULT|53`), isolating the failure to
lost old-value destruction. The complete captured Cargo/test/sanitizer output
is preserved verbatim in Appendix A.

Command:

```text
cargo test --offline --locked -p nexa-codegen-c --test owned_reassignment -- --exact owned_reassignment_cleanup_is_exact_and_sanitizer_clean_at_o0_and_o2 --nocapture
```

### Pass-after

The same test passed at both Rust toolchains. For each C run it enables
`-fsanitize=address,undefined`, `ASAN_OPTIONS=detect_leaks=1:halt_on_error=1`,
`LSAN_OPTIONS=exitcode=23`, and
`UBSAN_OPTIONS=halt_on_error=1:print_stacktrace=1`. The exact asserted output
is identical at O0 and O2:

```text
RHS|deref
DROP|deref-old
RHS|nested
DROP|nested-old
RHS|local
DROP|local-old
DROP|local-first
DROP|local-new
DROP|local-tail
DROP|local-move-old
DROP|local-move-new
RHS|partial
DROP|partial-old
DROP|partial-moved
DROP|partial-new
DROP|partial-tail
DROP|nested-new
DROP|nested-sibling
DROP|nested-tail
DROP|deref-new
RESULT|53
```

Each RHS marker occurs exactly once and precedes its old-value drop. Every
old and replacement String has exactly one drop marker; `partial-moved` is
also dropped exactly once. `RESULT|53` is the sum of the observed replacement
byte lengths (9 + 10 + 9 + 14 + 11), confirming the replacements remain
usable. No ASan, UBSan, or LSan report occurred on the passing runs.

## 5. Validation and test-count reconciliation

All Cargo commands used `--offline --locked`.

| Validation | Rust 1.97.0 | Rust 1.100.1 |
|---|---:|---:|
| Focused `owned_reassignment` sanitizer target | 1 passed; O0/O2 traces exact | 1 passed; O0/O2 traces exact |
| `cargo test -p nexa-mir --lib` | 22 passed | 22 passed |
| `cargo test -p nexa-codegen-c --tests --no-fail-fast` | 176 passed | 176 passed |
| Full workspace | `--lib --tests --no-fail-fast`: 1,048 passed | `--no-fail-fast`: 1,116 passed, including doctests |
| Doctest coverage | `rustdoc` unavailable in this install | 68 cases across 30 targets; all passed |

The retained-gate checks also passed on Rust 1.97.0:
`native_tests::state_update_non_copy_rejected` (1), `state_enum_gate` (23), and
`state_interior_gate` (8). The full codegen-C and workspace suites passed on
both toolchains. Rust 1.100.1 used `RUSTFLAGS` and `RUSTDOCFLAGS`:

```text
-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd
```

The Rust 1.100.1 run emitted deprecation warnings from vendored
`vendor/text-shaper/libm`; they were unrelated to this change and did not fail
tests. Rust 1.97.0 is `rustc 1.97.0 (2d8144b78 2026-07-07)` / Cargo 1.97.0 and
has no `rustdoc`. Rust 1.100.1 is `rustc 1.100.1 (20ddd0171 2026-11-25)` /
Cargo 1.100.1 / rustdoc 1.100.1.

Test totals reconcile exactly against `PHASE_10_5E_REPORT.md`:

| Suite | 10.5e baseline | 10.5f final | Delta | Explanation |
|---|---:|---:|---:|---|
| `nexa-mir --lib` | 14 | 22 | +8 | Eight P1.2 verifier regressions: supported immediate replacement and fail-closed cases, including an uninitialized projected root. |
| `nexa-codegen-c --tests` | 175 | 176 | +1 | One new `owned_reassignment` integration test; it executes both O0 and O2 in that test. |
| Rust 1.97.0 workspace `--lib --tests` | 1,039 | 1,048 | +9 | The same eight MIR tests plus the one C regression test. |
| Rust 1.100.1 full workspace | 1,107 | 1,116 | +9 | The same nine non-doctest tests; the existing 68 doctest cases and 30 doctest targets are unchanged. |

The one new integration target increases the regular Rust 1.97.0 and
Rust 1.100.1 test-target counts by one. The `state_enum_gate` target remains
23 tests, and no State-gate test was removed or relaxed. There are no
unexplained test-count differences.

`rustfmt --edition 2024 --check` passed for `lower.rs`, `verify.rs`, `emit.rs`,
and `owned_reassignment.rs`. Scoped `git diff --check` passed for all P1.2
implementation, test, and limitation paths.

## 6. Retained limits and handoff

- Non-Copy `State::update` remains Copy-only and E0920-gated.
- State enum, interior-mutability, closure-capture, and unrelated E0920/E0801
gates remain unchanged.
- Moved/uninitialized projected targets remain rejected; unsupported projections
  fail closed. The ordinary whole-local behavior is not generalized by P1.2.
- Panic/abort cleanup remains exempt per `MEMORY_MODEL.md` §4; no unwind or
  abort cleanup is claimed.
- No renderer work, open-question resolution, next 10.5 item, or Phase 11 work
  was started. Stop after this report.

## 7. Commit and worktree preservation

The P1.2 implementation/test commit is `1284f82`, separate from ADR-0038
(`94f7d62`) and its acceptance-date correction (`fe1fcaa`). The P1.1
reconstruction remains separately committed as `db09e09`. The plan-label
alignment remains `966693e`; it was not included or repeated here. This report
is committed separately from the implementation/tests.

Unrelated dirty work was left untouched and excluded from P1.2 commits:

- Modified: `docs/specification/MVP_DEFINITIONS.md`,
  `docs/specification/ROADMAP.md`.
- Untracked: `docs/decisions/ADR-0035-native-pixel-renderer-workstream.md`,
  `docs/ui/NATIVE_PIXEL_RENDERER.md`, and `reports/PHASE_10_5A_REPORT.md`.

## Appendix A — Full fail-before output

Captured at `/tmp/nexa-10.5f-fail-before-final.log`; the full output is retained
below so the fail-before evidence does not depend on the temporary log file.

```text
   Compiling nexa-mir v0.1.0 (/home/user/Nexa/compiler/nexa-mir)
   Compiling nexa-codegen v0.1.0 (/home/user/Nexa/compiler/nexa-codegen)
   Compiling nexa-codegen-c v0.1.0 (/home/user/Nexa/compiler/nexa-codegen-c)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 3.26s
     Running tests/owned_reassignment.rs (target/debug/deps/owned_reassignment-55e410f408ac0b85)

running 1 test

thread 'owned_reassignment_cleanup_is_exact_and_sanitizer_clean_at_o0_and_o2' (60585) panicked at compiler/nexa-codegen-c/tests/owned_reassignment.rs:344:5:
owned-reassignment sanitizer matrix failed:
sanitized owned-reassignment fixture failed at o0 (exit status: 23):
expected output: ["RHS|deref", "DROP|deref-old", "RHS|nested", "DROP|nested-old", "RHS|local", "DROP|local-old", "DROP|local-first", "DROP|local-new", "DROP|local-tail", "DROP|local-move-old", "DROP|local-move-new", "RHS|partial", "DROP|partial-old", "DROP|partial-moved", "DROP|partial-new", "DROP|partial-tail", "DROP|nested-new", "DROP|nested-sibling", "DROP|nested-tail", "DROP|deref-new", "RESULT|53"]
actual output: ["RHS|deref", "RHS|nested", "RHS|local", "DROP|local-first", "DROP|local-new", "DROP|local-tail", "DROP|local-move-old", "DROP|local-move-new", "RHS|partial", "DROP|partial-moved", "DROP|partial-new", "DROP|partial-tail", "DROP|nested-new", "DROP|nested-sibling", "DROP|nested-tail", "DROP|deref-new", "RESULT|53"]
stdout:
RHS|deref
RHS|nested
RHS|local
DROP|local-first
DROP|local-new
DROP|local-tail
DROP|local-move-old
DROP|local-move-new
RHS|partial
DROP|partial-moved
DROP|partial-new
DROP|partial-tail
DROP|nested-new
DROP|nested-sibling
DROP|nested-tail
DROP|deref-new
RESULT|53

stderr:

=================================================================
==60592==ERROR: LeakSanitizer: detected memory leaks

Direct leak of 11 byte(s) in 1 object(s) allocated from:
    #0 0x7f2da20b89cf in __interceptor_malloc ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:69
    #1 0x55d379cd0e5f in nx_alloc /tmp/nexa_owned_reassignment_o0_60584_0/fixture.c:301
    #2 0x55d379cd1163 in nx_string_from_str /tmp/nexa_owned_reassignment_o0_60584_0/fixture.c:333
    #3 0x55d379cf5332 in nx_u_reassign_field_after_sibling_move /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:45
    #4 0x55d379cf62b8 in nx_u_run_all /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:67
    #5 0x55d379cf648e in main /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:63
    #6 0x7f2da1645249  (/lib/x86_64-linux-gnu/libc.so.6+0x27249)

Direct leak of 10 byte(s) in 1 object(s) allocated from:
    #0 0x7f2da20b89cf in __interceptor_malloc ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:69
    #1 0x55d379cd0e5f in nx_alloc /tmp/nexa_owned_reassignment_o0_60584_0/fixture.c:301
    #2 0x55d379cd1163 in nx_string_from_str /tmp/nexa_owned_reassignment_o0_60584_0/fixture.c:333
    #3 0x55d379cf5f5c in nx_u_run_all /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:60
    #4 0x55d379cf648e in main /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:63
    #5 0x7f2da1645249  (/lib/x86_64-linux-gnu/libc.so.6+0x27249)

Direct leak of 9 byte(s) in 1 object(s) allocated from:
    #0 0x7f2da20b89cf in __interceptor_malloc ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:69
    #1 0x55d379cd0e5f in nx_alloc /tmp/nexa_owned_reassignment_o0_60584_0/fixture.c:301
    #2 0x55d379cd1163 in nx_string_from_str /tmp/nexa_owned_reassignment_o0_60584_0/fixture.c:333
    #3 0x55d379cf43d2 in nx_u_reassign_local_field /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:25
    #4 0x55d379cf6282 in nx_u_run_all /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:65
    #5 0x55d379cf648e in main /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:63
    #6 0x7f2da1645249  (/lib/x86_64-linux-gnu/libc.so.6+0x27249)

Direct leak of 9 byte(s) in 1 object(s) allocated from:
    #0 0x7f2da20b89cf in __interceptor_malloc ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:69
    #1 0x55d379cd0e5f in nx_alloc /tmp/nexa_owned_reassignment_o0_60584_0/fixture.c:301
    #2 0x55d379cd1163 in nx_string_from_str /tmp/nexa_owned_reassignment_o0_60584_0/fixture.c:333
    #3 0x55d379cf5e49 in nx_u_run_all /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:56
    #4 0x55d379cf648e in main /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:63
    #5 0x7f2da1645249  (/lib/x86_64-linux-gnu/libc.so.6+0x27249)

SUMMARY: AddressSanitizer: 39 byte(s) leaked in 4 allocation(s).

---
sanitized owned-reassignment fixture failed at o2 (exit status: 23):
expected output: ["RHS|deref", "DROP|deref-old", "RHS|nested", "DROP|nested-old", "RHS|local", "DROP|local-old", "DROP|local-first", "DROP|local-new", "DROP|local-tail", "DROP|local-move-old", "DROP|local-move-new", "RHS|partial", "DROP|partial-old", "DROP|partial-moved", "DROP|partial-new", "DROP|partial-tail", "DROP|nested-new", "DROP|nested-sibling", "DROP|nested-tail", "DROP|deref-new", "RESULT|53"]
actual output: ["RHS|deref", "RHS|nested", "RHS|local", "DROP|local-first", "DROP|local-new", "DROP|local-tail", "DROP|local-move-old", "DROP|local-move-new", "RHS|partial", "DROP|partial-moved", "DROP|partial-new", "DROP|partial-tail", "DROP|nested-new", "DROP|nested-sibling", "DROP|nested-tail", "DROP|deref-new", "RESULT|53"]
stdout:
RHS|deref
RHS|nested
RHS|local
DROP|local-first
DROP|local-new
DROP|local-tail
DROP|local-move-old
DROP|local-move-new
RHS|partial
DROP|partial-moved
DROP|partial-new
DROP|partial-tail
DROP|nested-new
DROP|nested-sibling
DROP|nested-tail
DROP|deref-new
RESULT|53

stderr:

=================================================================
==60600==ERROR: LeakSanitizer: detected memory leaks

Direct leak of 11 byte(s) in 1 object(s) allocated from:
    #0 0x7f97fe0b89cf in __interceptor_malloc ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:69
    #1 0x55adff4f5074 in nx_alloc /tmp/nexa_owned_reassignment_o2_60584_1/fixture.c:301
    #2 0x55adff4f5074 in nx_string_from_str /tmp/nexa_owned_reassignment_o2_60584_1/fixture.c:333
    #3 0x55adff4f5074 in nx_u_reassign_field_after_sibling_move /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:45
    #4 0x55adff4f5d28 in nx_u_run_all /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:67
    #5 0x55adff4ce3ad in main /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:61
    #6 0x7f97fd645249  (/lib/x86_64-linux-gnu/libc.so.6+0x27249)

Direct leak of 10 byte(s) in 1 object(s) allocated from:
    #0 0x7f97fe0b89cf in __interceptor_malloc ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:69
    #1 0x55adff4f5ab1 in nx_alloc /tmp/nexa_owned_reassignment_o2_60584_1/fixture.c:301
    #2 0x55adff4f5ab1 in nx_string_from_str /tmp/nexa_owned_reassignment_o2_60584_1/fixture.c:333
    #3 0x55adff4f5ab1 in nx_u_run_all /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:60
    #4 0x55adff4ce3ad in main /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:61
    #5 0x7f97fd645249  (/lib/x86_64-linux-gnu/libc.so.6+0x27249)

Direct leak of 9 byte(s) in 1 object(s) allocated from:
    #0 0x7f97fe0b89cf in __interceptor_malloc ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:69
    #1 0x55adff4f425a in nx_alloc /tmp/nexa_owned_reassignment_o2_60584_1/fixture.c:301
    #2 0x55adff4f425a in nx_string_from_str /tmp/nexa_owned_reassignment_o2_60584_1/fixture.c:333
    #3 0x55adff4f425a in nx_u_reassign_local_field /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:25
    #4 0x55adff4f5d18 in nx_u_run_all /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:65
    #5 0x55adff4ce3ad in main /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:61
    #6 0x7f97fd645249  (/lib/x86_64-linux-gnu/libc.so.6+0x27249)

Direct leak of 9 byte(s) in 1 object(s) allocated from:
    #0 0x7f97fe0b89cf in __interceptor_malloc ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:69
    #1 0x55adff4f595b in nx_alloc /tmp/nexa_owned_reassignment_o2_60584_1/fixture.c:301
    #2 0x55adff4f595b in nx_string_from_str /tmp/nexa_owned_reassignment_o2_60584_1/fixture.c:333
    #3 0x55adff4f595b in nx_u_run_all /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:56
    #4 0x55adff4ce3ad in main /home/user/Nexa/compiler/nexa-codegen-c/owned_reassignment.nx:61
    #5 0x7f97fd645249  (/lib/x86_64-linux-gnu/libc.so.6+0x27249)

SUMMARY: AddressSanitizer: 39 byte(s) leaked in 4 allocation(s).

note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test owned_reassignment_cleanup_is_exact_and_sanitizer_clean_at_o0_and_o2 ... FAILED

failures:

failures:
    owned_reassignment_cleanup_is_exact_and_sanitizer_clean_at_o0_and_o2

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 4.26s

error: test failed, to rerun pass `-p nexa-codegen-c --test owned_reassignment`
```
