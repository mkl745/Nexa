# Nexa Phase 09 Part 5 Cleanup Report — Pre-9A.1.5

**Status: investigation and in-scope changes complete; X-27 remains unimplemented and out of scope. 9A.1.5 is NOT ready.** No 9A.1.5 work was started.

## 1. Executive Summary

1. **§9.3 / V-13:** The implicit root `Fragment` ordinal rule is committed in §9.3.4. The HIR lowerer now uses it: `Fragment` gets context ordinal 0, does not consume an element occurrence, and the first child element keeps ordinal 0 at depth 1. V-13's Compact and Pro spellings now lower, verify, and produce byte-identical canonical HIR.
2. **E0801 / X-27:** E0801 exists and its current async/runtime-feature rejection is covered by passing CLI and native-codegen tests. That does **not** implement X-27: the manifest's runtime profile is not consumed by the compile pipeline, and a core-profile package containing a UI component successfully emits and builds. Correct profile-gated emission needs profile plumbing and codegen/emission changes, which are outside this cleanup's no-codegen/runtime/layout boundary. The implementation gap is recorded rather than changed.
3. **Async timer test:** Repeated runs confirmed a test-only race in `sleep_completes_after_the_deadline`: its own polling can observe the deadline before the driver has incremented its diagnostic `fired` counter. The test now waits for the registered timer waker before asserting the counter. No timer runtime logic was changed.

## 2. Scope and Status

- **Item 1 — completed:** §9.3.4 rule committed as `fb20e23`; V-13 lowering and regression coverage committed as `bc98742`.
- **Item 2 — verification completed, implementation blocked:** current async E0801 is present and tested; X-27 is absent. The exact missing profile/emission plumbing and a reproducer are in §5. No parser/sema or codegen/runtime/layout implementation edits were made for this item.
- **Item 3 — completed in scope:** the timer unit test alone changed, in `33bf204`; repeated isolated, parallel-package, and workspace runs passed after the mitigation.
- **9A.1.5:** not started and not approved to start; see §9.

## 3. Baseline and Toolchain

- Toolchain used: Rust/Cargo 1.97.0; `CARGO_HOME=/tmp/cargo-home`.
- Before the cleanup changes, `cargo build --offline -p nexa` passed and `cargo test --workspace --lib --tests` passed **576 tests / 0 failures across 55 test binaries**.
- The prior Part 5 hash `d157ab1` was absent from this checkout. The existing Part 5 worktree was first committed locally as `e02c61b` (`feat(hir): lower UI components to canonical HIR`) before cleanup work.
- The unchanged `W1002` dead-code warning remains. Doctests were not part of the verification commands below; the earlier Part 5 report records that `rustdoc` was unavailable in its provisioned toolchain.

## 4. Item 1 — `σ_root` and V-13 HIR Lowering

### Spec decision

§9.3.4 now states:

> A view whose only element entry is the component root assigns that element `σ_root = 0` (as in the worked lowering in §9.3.8). When the view requires an implicit root `Fragment`, the Fragment's context frame also uses `σ_root = 0`; the synthetic Fragment does not consume an element-occurrence ordinal, so the first element in `__kids` has ordinal 0 in the Fragment context at depth 1. Subsequent element occurrences continue the pre-order, source-order sequence of §9.3.3. The full nested context path distinguishes equal numeric ordinals at different depths (e.g. the root/child path `(0, 0)`).

This resolves the ambiguity without treating the synthetic Fragment as an element occurrence.

### HIR implementation

`compiler/nexa-hir/src/lower.rs` now lowers every non-single-element component root through the specified implicit `ui::Fragment` path. It constructs the root context with `Context::child(0, Key::none())`, leaves `next_ui_slot` at zero for the Fragment's element children, lowers the view entries in source order into `__kids`, and returns the builtin `ui::Fragment` call. The existing direct-element and trailing-view-let paths remain in place.

The V-13 Compact/Pro test now asserts successful lowering and verification, byte-identical canonical HIR, presence of the Fragment call, and two ordinal-zero context frames (the synthetic root and the first element child). The lowerer also canonicalizes final unit-valued expressions in blocks so Pro terminators and equivalent Compact tails do not diverge in canonical HIR.

### Verification

- `cargo test --offline -p nexa-hir --lib --tests` — **13 passed / 0 failed** (5 HIR tests and 8 UI lowering tests).
- `cargo fmt -p nexa-hir` — passed.
- Item 1 commits: `fb20e23` (spec) and `bc98742` (HIR implementation and regression test).

## 5. Item 2 — E0801 / X-27 Verification

### What is implemented and tested

- `compiler/nexa-codegen/src/lib.rs` defines `E_UNSUPPORTED_PROFILE` as E0801.
- `compiler/nexa-codegen-c/src/emit.rs` emits E0801 for async functions, suspension, and MIR runtime operations marked as requiring an unsupported runtime feature.
- The existing async-feature tests passed:
  - `cargo test --offline -p nexa --test cli_tests cli_json_diagnostics_on_error_and_e0801 -- --exact --nocapture` — **1 passed**.
  - `cargo test --offline -p nexa-codegen-c --test native_tests async_example_rejected_with_e0801 -- --exact --nocapture` — **1 passed**.

These verify the existing async/core E0801 path, not X-27's UI-module availability diagnostic.

### X-27 is not implemented

X-27 (§11.2) requires a component in a package with `[runtime] profile = "core"` to pass check/type analysis but fail emission with E0801 because `ui` is unavailable in `core`. Source inspection found:

- `Manifest.runtime` is parsed into the manifest, but no build-pipeline consumer reads it; references are limited to parsing and manifest tests.
- `CodegenOptions` has no runtime-profile field.
- `compiler/nexa-codegen-c/src/lib.rs` hardcodes artifact metadata `runtime_profile` to `"nxr-core"`.
- Neither existing E0801 test exercises a UI component or manifest profile.

A temporary package with `profile = "core"`, a valid component using builtin `Text`, and `main` was built as a direct reproduction. Both `nexa build --emit c` and `nexa build --no-cache` exited successfully; the former emitted C and the latter produced an artifact. This is contrary to X-27 and demonstrates the missing check, rather than merely a missing test.

### Scope decision

No X-27 code was added. Correct behavior requires connecting manifest profile/capabilities to the emission path and runtime metadata; backend/emission changes are explicitly outside this cleanup's scope. Item 2's verification is complete, but the X-27 implementation remains an open pre-9A.1.5 gap. No parser, sema, codegen, runtime, or layout files were changed for this item.

## 6. Item 3 — Async Timer Test Flake

### Reproduction before mitigation

The existing test polled `Sleep` every 2 ms until `Poll::Ready`, then immediately asserted `timer.fired() >= 1`. `Sleep::poll` is allowed to return `Ready` as soon as `Instant::now() >= deadline`; the driver thread increments `fired` only when it dequeues the deadline. Thus a poll after the deadline could complete the future before the timer driver ran, even though the deadline behavior was correct.

Repeated pre-change results:

- Exact test, ten isolated runs: **6 passed / 4 failed**; every failure was the `timer.fired() >= 1` assertion.
- `cargo test --offline -p nexa-async --lib` (27 tests, default parallel test threads), ten runs: **9 passed / 1 failed** at the same assertion.
- Two earlier serialized workspace attempts also stopped at this assertion; one earlier isolated run passed.

### In-scope mitigation and verification

The unit test now polls once to register the sleep, waits for the timer driver's waker, then checks the deadline, `fired` count, and readiness. It uses a bounded timeout. This tests the driver's wake path without racing the future's independent deadline fast path. Only the test in `runtime/nexa-async/src/timer.rs` changed; timer runtime code was not modified.

After the change:

- Exact test, ten isolated runs: **10 passed / 0 failed**.
- `cargo test --offline -p nexa-async --lib` with default parallel test threads, ten runs: **10 passed / 0 failed**.
- `cargo test --quiet --offline --workspace --lib --tests` — **576 passed / 0 failed across 55 test binaries**.
- `cargo test --quiet --offline --workspace --lib --tests -- --test-threads=1` — **576 passed / 0 failed across 55 test binaries**.
- `cargo fmt -p nexa-async -- --check` and `git diff --check` — passed.
- Item 3 commit: `33bf204` (`test(async): synchronize deadline test with timer wake`).

## 7. Cleanup Commits

| Commit | Change |
|---|---|
| `e02c61b` | `feat(hir): lower UI components to canonical HIR` — establishes the pre-existing Part 5 worktree as a local commit. |
| `fb20e23` | `docs(ui): define σ_root ordinal for implicit root Fragment (§9.3)` — specifies the root frame rule. |
| `bc98742` | `fix(hir): lower UI implicit Fragment roots` — enables V-13, preserves ordinal sequencing, and adds Compact/Pro regression assertions. |
| `33bf204` | `test(async): synchronize deadline test with timer wake` — test-only timer flake mitigation. |

The final report is committed separately from the implementation/test commits.

## 8. Work Explicitly Not Done

- X-27's `core`-profile UI emission rejection and runtime-profile metadata plumbing remain unimplemented; no codegen work was permitted in this cleanup.
- No parser/sema, runtime logic, codegen backend, layout, or OQ changes were made. The timer change is confined to a unit test.
- No 9A.1.5 work was started.
- The Part 5 report in this checkout has §§1–6, not the previously referenced §§10–12. Its applicable limitation/handoff details are in §§4 and 6.

## 9. Remaining Gate and Readiness

**9A.1.5 is NOT ready.** The §9.3 root ordinal blocker is resolved and V-13 lowers, and the async timer test is stable under the repeated runs above. However, X-27 remains demonstrably absent: a `core`-profile UI package currently emits and builds instead of receiving E0801. That profile/emission gap must be handled in an appropriately scoped step before this cleanup can claim the 9A.1.5 preconditions are all satisfied. Stop here; no 9A.1.5 implementation was begun.

## 10. Final Assessment

The three cleanup items were handled in order. Item 1 is complete and committed. Item 2's existing E0801 implementation/tests were verified, and the X-27 non-implementation was reproduced and precisely bounded; implementation was deferred to avoid violating the no-codegen/runtime/layout constraint. Item 3 received a test-only mitigation justified by repeated pre- and post-change evidence. Workspace verification is green at **576/0 across 55 suites**, both parallel-default and serialized. The final readiness decision remains **NO for 9A.1.5** because X-27 still needs the profile-to-emission connection.
