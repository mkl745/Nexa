# Phase 10.5c Report — Generated Handler event ownership (P0.2)

**Date:** 2026-12-19
**Status:** P0.2 implementation and verification complete for the bounded contract below
**Decision:** [ADR-0035](../docs/decisions/ADR-0035-core-owned-event-transfer.md)
**Branch:** `arena/54a23819-nexa` (PR open; branch base recorded as `7b9faedde13dd510b7a80ec8bfaea07a61bb2ad2`)
**P0.2 implementation commit:** `99191d14564971d7728133b15725ae195697e560`

## 1. Summary

P0.2 closes the reproduced leak for a drop-needing event successfully
transferred by a generated synchronous `Handler::call` into its callback
closure. HIR closure parameters default to `ParamMode::Borrow`, so the fix is
intentionally contextual: MIR lowering records the concrete closure passed to
`Handler::new` in lowerer-only metadata, then gives only that callback's first
(event) parameter MIR-local `ParamMode::Take` ownership. When the parameter's
type needs drop, the existing drop flag is initialized as owned-at-entry and
the parameter is registered in the closure-body scope. Existing normal scope
cleanup destroys an unmoved parameter; an onward move clears the source
ownership flag so the destination, not the callback source, performs the drop.

The runtime was not changed. A successful call does not gain a second runtime
event drop. Stale/rejected dispatch still uses its existing runtime drop
callback before abort when the adapter is not invoked. Handler-environment
retention/destruction remains separate. No ABI/schema expansion, HIR change,
general closure-parameter ownership rule, P0.3 work, unrelated Core ownership
work, renderer work, or Phase 11 work was performed.

## 2. Decision, history, and exact allowlist

The P0.1 history on this task branch is ADR-0034 `58f0b24`, implementation
`f60e864`, and report follow-up `fe3a0fe`. P0.2 was authorized in ADR-0035
commit `e2cf875`. Inspection confirmed that HIR creates closure parameters in
Borrow mode, so the ADR was amended before implementing the contextual path:

- `d38cbd4` aligned the decision and frozen-stage allowlist with lowerer-only
  `ClosureId` metadata for the concrete `Handler::new` callback.
- `5b69319` added the narrowly scoped authorization to strengthen the existing
  stale-event test from “marker present” to exactly one marker, before panic,
  with no adapter invocation.
- `99191d1` contains the implementation, regression tests, and authorized
  runtime/state/limitation documentation.

Only these P0.2 paths were changed:

| Allowlist | Path | Change |
|---|---|---|
| Frozen | `compiler/nexa-mir/src/lower.rs` | Record a callback `ClosureId` only at `Handler::new` association lowering. In `lower_closure_body`, apply MIR-local `Take` ownership only to the marked callback's first/event parameter; initialize its existing drop flag and add it to scope cleanup only when its type needs drop. |
| Verification | `compiler/nexa-codegen-c/tests/native_tests.rs` | Run the existing 9B.2 owned-`String` reproducer; add ignored, observed, and forwarded custom-Drop event cases at O0 and O2 with exact output assertions and ASan/UBSan plus leak detection. |
| Verification | `runtime/nexa-ui/tests/handler_abi_smoke.rs` | Require exactly one stale-event drop marker before the stale-handle panic and assert that the adapter was not invoked. Runtime sources and ABI are unchanged. |
| Documentation | `docs/runtime/RUNTIME_API.md` | Document live-call transfer and callee cleanup separately from stale/rejected runtime cleanup. |
| Documentation | `docs/ui/STATE_MODEL.md` | Clarify §14.1 ownership on successful and rejected dispatch without changing Handler-environment rules. |
| Documentation | `docs/release/KNOWN_LIMITATIONS.md` | Close only the verified synchronous generated-Handler event leak; preserve P0.3 and broader ownership gates. |
| Final artifact | `reports/PHASE_10_5C_REPORT.md` | Record the decision, implementation, evidence, test-count delta, retained gates, and worktree note. |

No HIR, sema, MIR IR/verifier, C runtime source, generated Handler ABI, or
other file was changed for P0.2. `docs/compiler/CORE_DEBT_PLAN.md` was left
untouched because it is outside the exact ADR follow-through allowlist. The
independent native-renderer ADR draft remains untouched.

## 3. Fail-before / pass-after evidence

### Fail-before

Both regressions were run before the lowerer fix:

| Test | Pre-fix result |
|---|---|
| `erased_handler_adapter_call_and_owned_env_drop_end_to_end` | Failed under leak detection: LeakSanitizer reported one leaked byte allocated through `nx_string_from_str` on the successful generated `Handler::call` path. Log: `/tmp/nexa-p0.2-fail-before-9b2.log`. |
| `generated_owned_event_parameters_drop_exactly_once_at_o0_and_o2` | Failed at O0 as intended: stdout was `E` rather than `EEE`; LeakSanitizer reported two one-byte leaks (ignored and observed events). The test aborted at O0, so pre-fix O2 was not reached. Log: `/tmp/nexa-p0.2-fail-before-exact.log`. |

The baseline failure occurred on the unfixed Borrow-mode closure-parameter path;
it was not a fixture compilation or linking failure.

### Pass-after

The final tests passed with the lowerer fix in place:

- `erased_handler_adapter_call_and_owned_env_drop_end_to_end` now passes with
  the `Handler::call(String::from("x"))` reproducer executed under
  ASan/UBSan and leak detection. The existing environment-ownership assertions
  remain intact.
- `generated_owned_event_parameters_drop_exactly_once_at_o0_and_o2` passes.
  It separately compiles and runs O0 and O2 generated C with
  `-fsanitize=address,undefined`, `ASAN_OPTIONS=detect_leaks=1:halt_on_error=1`,
  and `UBSAN_OPTIONS=halt_on_error=1:print_stacktrace=1`. Each optimization run
  asserts exact stdout `EEE` for ignored, observed, and forwarded events, with
  no sanitizer report. The forwarded case moves the event into a local owner;
  the exact one-drop assertion plus LSan detects a leak or double drop.
- `handler_abi_stale_handles_panic_and_abort` passes with the tightened
  assertion: exactly one `EVENT_DROPPED` marker appears before the stale-handle
  diagnostic and `ADAPTER_INVOKED` is absent. The adjacent
  `handler_abi_create_call_replace_drop_and_env_ownership` test also passes,
  retaining environment copy/drop, refcount, replacement, and reentrant-call
  coverage.

The updated tests are visible in the final Cargo log at
`/tmp/nexa-p0.2-workspace-final.log`; the targeted UI ABI result is in
`/tmp/nexa-p0.2-handler-abi-exact.log`.

## 4. Verification and test-count reconciliation

All Cargo test commands below used Rust/Cargo/rustdoc 1.100.1, in locked and
offline mode. `rustdoc` was available, so the full result includes all 30
workspace doctest targets. The environment linker settings were:

```sh
export PATH=/tmp/rustc-bin-full-install/rust/bin:$PATH
export LD_LIBRARY_PATH=/tmp/rustc-bin-full-install/rust/lib
export CARGO_HOME=/tmp/cargo-home
export RUSTFLAGS='-C link-self-contained=no -C linker-features=-lld -C linker=/usr/bin/cc'
export RUSTDOCFLAGS='-C link-self-contained=no -C linker-features=-lld -C linker=/usr/bin/cc'
```

| Command | Result |
|---|---:|
| `cargo test --offline --locked -p nexa-mir --lib` | 6 passed, 0 failed |
| `cargo test --offline --locked -p nexa-codegen-c --test native_tests --no-fail-fast` | 37 passed, 0 failed |
| `cargo test --offline --locked -p nexa-ui --test handler_abi_smoke --no-fail-fast` | 2 passed, 0 failed |
| `cargo test --offline --locked -p nexa-codegen-c --no-fail-fast` | 170 passed, 0 failed across the package's test targets |
| `cargo test --offline --locked --workspace --no-fail-fast` | 1094 passed, 0 failed, 0 ignored; 110 result lines, including 30 doctest targets |

The locked/offline post-P0.1 workspace baseline in
`/tmp/nexa-10.5c-post-p0.1.log` was **1093 passed, 0 failed, 0 ignored**.
The final result is **net +1**, entirely explained by the new Rust test
`generated_owned_event_parameters_drop_exactly_once_at_o0_and_o2` in
`compiler/nexa-codegen-c/tests/native_tests.rs` (that target changed from 36
passed to 37). All other suite counts are unchanged; both aggregates contain
110 result lines and 30 doctest targets. The final full-suite log is
`/tmp/nexa-p0.2-workspace-final.log`.

`git diff --check` passed for the P0.2 changes. `cargo fmt --all -- --check`
could not run because the provisioned Cargo installation has no `fmt`
subcommand (`no such command: fmt`); no formatting changes were made to
unrelated files.

## 5. Limitation closure and retained gates

The one P0.2 limitation now closed in `KNOWN_LIMITATIONS.md` is the leak of a
drop-needing event on successful generated synchronous Handler callback
invocation. This does **not** close or imply:

- P0.3 one-shot State closure/environment cleanup;
- ownership cleanup for ordinary (non-Handler) closure parameters;
- general call-argument ownership, partial moves, or reinitialization after
  partial moves;
- general `Clone` or State feature expansion;
- any State enum/interior-mutability/partial-move gate;
- async Handler or Phase 11 semantics.

Runtime stale/rejected-event cleanup and Handler-environment ownership remain
independent and covered. No runtime success-path drop or runtime ABI change was
introduced.

## 6. Dirty-worktree and handoff

The P0.2 implementation commit is `99191d1`; the ADR commits and final report
are separately recorded on the current task branch. The following unrelated
worktree entries were not staged, edited, or included in P0.2 commits:

- modified: `docs/specification/MVP_DEFINITIONS.md`,
  `docs/specification/ROADMAP.md`;
- untracked: `docs/compiler/CORE_DEBT_PLAN.md`,
  `docs/decisions/ADR-0035-native-pixel-renderer-workstream.md`,
  `docs/ui/NATIVE_PIXEL_RENDERER.md`, and `reports/PHASE_10_5A_REPORT.md`.

In particular, the renderer draft was preserved byte-for-byte. P0.2 is
verified complete within ADR-0035's allowlist. Keep P0.3 and every other Core
gate separate; do not begin native-renderer implementation or Phase 11 work
under this decision.
