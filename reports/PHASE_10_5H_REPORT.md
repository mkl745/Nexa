# Phase 10.5h Report — Bounded Non-Copy `State::update` (9B.1g)

- **Date:** 2026-12-19
- **Status:** Complete within ADR-0040's generated-C and normal-execution boundary
- **ADR:** [ADR-0040](../docs/decisions/ADR-0040-noncopy-state-update.md) — accepted before implementation
- **Branch:** `arena/54a23819-nexa` (existing open-PR branch)
- **Implementation commit:** `a9f1b98`
- **Plan alignment:** `249cfbc`
- **ADR acceptance/amendment:** `7f57e34`, `821bc1c`
- **Verified remote base before Phase 10.5h:** `360c752`

## 1. Decision and exact scope

Phase 10.5h implements only non-Copy `State::update` / 9B.1g, relying on the
committed Phase 10.5f / ADR-0038 bounded Core/MIR Drop-before-write behavior.
The accepted decision contains an explicit frozen-stage allowlist of **no
files**. No parser, sema, HIR, MIR IR, MIR lowering, MIR verifier, runtime C,
C ABI, or Rust runtime-mirror file was changed.

The C emitter now runs the existing recursive State enum check for both
`with` and `update`, then removes only the `update && !is_copy(slot_ty)` E0920
gate. The existing State interior-mutability check remains ahead of adapter
emission. The update adapter still passes the existing slot pointer to the
closure synchronously and in place; it does not clone, transfer, or memcpy the
payload. No new runtime ABI or ownership mechanism was added.

The tests and docs preserve the other constraints:

- Non-Copy Option/Result/user-enum State updates remain rejected with the
  recursive enum-specific E0920 diagnostic.
- Interior-mutability payloads remain rejected by the existing State E0920
  check.
- `State::get` remains permanently Copy-only.
- `set`, `replace`, `with`, and `get_clone` retain their independent
  boundaries; Copy `State::update` and the reentrancy rules remain intact.
- Reassignment support relies only on 10.5f's supported safe `MutRef<T>` whole
  pointee and static `Field` paths. Unsupported, moved, or uninitialized
  targets remain fail-closed. Panic/abort cleanup remains exempt per
  `MEMORY_MODEL.md` §4.

A first final-workspace run identified one stale combined assertion in
`get_clone_wiring.rs` that still expected the superseded Copy-only update gate.
Before editing that test, ADR-0040 was amended in `821bc1c` to authorize exactly
that test correction: retain its Copy-only `get` assertion and remove only the
obsolete `update` assertion. The separate enum-gate test now proves that
non-Copy enum update still fails for the enum reason. No other test-file scope
was added.

## 2. Fail-before evidence

### 2.1 Existing current-tree gate

Before the implementation edit, the existing
`native_tests::state_update_non_copy_rejected` regression passed on Rust 1.97.0
and confirmed the current C emitter rejected non-Copy `State<String>::update`
with E0920. The new positive sanitizer fixture, run against that same
pre-implementation source, stopped in codegen with the Copy diagnostic for
both `State<String>` and `State<Holder>`. This is compile-time rejection, not a
sanitizer failure.

### 2.2 Historical pre-10.5f sanitizer failure

To demonstrate the underlying ownership defect separately from the current
compile-time fence, the exact new generated-C fixture was copied into an
isolated temporary worktree at pre-P1.2 commit `94f7d62`. In that temporary
worktree only, the Copy-only update guard was bypassed; no source in the active
branch was changed by this experiment. The command was:

```text
cargo test --offline --locked -p nexa-codegen-c --test state_update_noncopy -- --exact noncopy_state_update_reassignment_drops_exactly_once_at_o0_and_o2 --nocapture
```

At both O0 and O2, the fixture rendered the replacements and `nx_ui_run`
returned normally, but the RHS/drop trace lacked `DROP|whole-old` and
`DROP|field-old`. LeakSanitizer then failed each run with `LSAN_OPTIONS` exit
status 23 and reported **two direct leaks, 18 bytes total** (9 bytes for each
lost old `String` allocation). The final replacement strings and retained
sibling still dropped during shutdown. This isolates the defect to destruction
of the overwritten old values and demonstrates why the old reassignment
behavior could not be enabled before Phase 10.5f.

## 3. Pass-after sanitizer evidence

`compiler/nexa-codegen-c/tests/state_update_noncopy.rs` runs the real generated
adapter through `nx_ui_run`, triggers a post-mount render, and shuts down the
root so the runtime destroys both State slots. It covers whole
`State<String>` pointee replacement and a static-field replacement in
`State<Holder { active: String, retained: String }>`.

The C harness uses `-fsanitize=address,undefined`,
`-fno-omit-frame-pointer`, `ASAN_OPTIONS=detect_leaks=1:halt_on_error=1`,
`LSAN_OPTIONS=exitcode=23`, and
`UBSAN_OPTIONS=halt_on_error=1:print_stacktrace=1`. It asserts this exact trace
at both O0 and O2:

```text
RHS|whole
DROP|whole-old
RHS|field
DROP|field-old
DROP|field-new
DROP|retained-old
DROP|whole-new
```

Each RHS occurs once and before its old-value drop. Both overwritten values
are destroyed exactly once, the static-field sibling remains usable and is
later destroyed exactly once, and both final replacement values are usable in
the subsequent rendered view. Root shutdown drops the final slot values. Both
runs completed with no ASan, UBSan, or LSan report. The C toolchain was
`cc`/GCC 12.2.0.

## 4. Retained-gate and focused test results

The focused compiler suites were run with `--offline --locked` under both
Rust toolchains:

| Suite | Result | Retained behavior checked |
|---|---:|---|
| `nexa-mir --lib` | 22 passed | Existing 10.5f supported paths and fail-closed verifier cases unchanged. |
| `nexa-codegen-c --tests` | 184 passed across 18 integration targets | Includes the new sanitizer target; no test failure. |
| `state_update_noncopy` | 1 passed under both toolchains; each test executes O0 and O2 | Exact old/final drops, RHS-once order, replacement usability, and leak-free shutdown. |
| `state_enum_gate` | 23 passed | `State<Option<String>>::get` remains Copy-rejected; non-Copy enum `update` remains rejected by the recursive enum E0920 gate. |
| `state_interior_gate` | 8 passed, unchanged | Existing slot/operation rejection matrix, including `update`, remains intact. |
| `state_noncopy_runtime` | 11 passed, unchanged | Existing State runtime cases remain intact. |
| `get_clone_wiring` | 18 passed | Copy-only `get` rejection remains; all `get_clone` and active-update/drop reentrancy cases pass. |
| `native_tests` | 37 passed | Positive non-Copy String update, Copy update, and Copy-only String `get` rejection pass. |

The full codegen-C suite also retains the State one-shot cleanup tests (4/4);
those remain distinct from payload reassignment and were not weakened.

## 5. Full workspace verification and test-delta reconciliation

All final workspace commands used `--offline --locked` and passed with zero
failures:

| Toolchain | Command | Result |
|---|---|---:|
| Rust 1.97.0 / Cargo 1.97.0 | `cargo test --offline --locked --workspace --lib --tests --no-fail-fast` | **1,056 passed** |
| Rust 1.100.1 / Cargo 1.100.1 / rustdoc 1.100.1 | `cargo test --offline --locked --workspace --no-fail-fast` | **1,124 passed**, including **68 doctests across 30 targets** |

Versions: Rust 1.97.0 is `rustc 1.97.0 (2d8144b78 2026-07-07)`; Rust 1.100.1
is `rustc 1.100.1 (20ddd0171 2026-11-25)`. The 1.97.0 package omits
`rustdoc`, so that run uses the same `--lib --tests` scope recorded for the
10.5g baseline; the 1.100.1 run covers doctests. The 1.100.1 run used the
provisioned binary with these linker flags in both `RUSTFLAGS` and
`RUSTDOCFLAGS`:

```text
-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd
```

The 10.5g baseline recorded in `reports/PHASE_10_5G_REPORT.md` was Rust 1.97.0
workspace **1,055**, Rust 1.100.1 workspace **1,123** (including the same 68
doctests across 30 targets), `nexa-mir --lib` **22**, and codegen-C integration
suite **183**. The Phase 10.5h reconciliation is:

| Scope | 10.5g baseline | 10.5h final | Delta |
|---|---:|---:|---:|
| `nexa-mir --lib` | 22 | 22 | 0 |
| `nexa-codegen-c --tests` | 183 | 184 | +1 |
| Rust 1.97.0 workspace (`--lib --tests`) | 1,055 | 1,056 | +1 |
| Rust 1.100.1 full workspace | 1,123 (68 doctests / 30 targets) | 1,124 (68 doctests / 30 targets) | +1 |

The single additional test is the new `state_update_noncopy` integration
regression. Existing `native_tests` remains 37 tests, `get_clone_wiring` 18,
`state_enum_gate` 23, and `state_interior_gate` 8; the old update rejection
assertion was replaced with positive coverage or the retained enum-specific
reason, not silently dropped. The full suites have no unexplained test-count
delta.

## 6. Documentation, commits, and handoff

After sanitizer, retained-gate, focused, and aggregate verification passed:

- `docs/runtime/RUNTIME_API.md` now describes the bounded generated-C support
  and retained State gates.
- `docs/ui/STATE_MODEL.md` has a dated Phase 10.5h implementation-status note;
  normative signatures and ownership rules are unchanged.
- `docs/release/KNOWN_LIMITATIONS.md` replaces only the superseded Copy-only
  update limitation with the exact ADR-0040 boundary.
- The implementation, tests, and those scoped docs are committed separately
  from this report as `a9f1b98`. The plan alignment (`249cfbc`) and ADR-0040
  acceptance (`7f57e34`, amended narrowly in `821bc1c`) precede it.
- `docs/compiler/CORE_DEBT_PLAN.md` now marks 10.5h complete and removes its
  stale “next authorized item” status. This is a status-only update: no later
  State API or Core-debt item is authorized.

Phase 10.5h is complete within this boundary. No other State API, renderer,
Phase 11, OQ, or later P2/P3 work was started. The existing unrelated worktree
changes were preserved and excluded from these commits: modified
`docs/specification/MVP_DEFINITIONS.md` and `docs/specification/ROADMAP.md`,
and untracked `docs/decisions/ADR-0035-native-pixel-renderer-workstream.md`,
`docs/ui/NATIVE_PIXEL_RENDERER.md`, and `reports/PHASE_10_5A_REPORT.md`.

The implementation and report commits are to be pushed non-force to the
existing branch `arena/54a23819-nexa`; no branch switch, reset, cleanup, or
unrelated staging is part of the handoff.
