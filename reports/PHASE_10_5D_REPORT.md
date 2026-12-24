# Phase 10.5d Report — One-shot UI State closure cleanup (P0.3)

**Date:** 2026-12-19
**Status:** P0.3 reconstructed, implemented, and verified within ADR-0036's bounded contract
**Decision:** [ADR-0036](../docs/decisions/ADR-0036-one-shot-ui-state-closure-cleanup.md)
**Branch:** `arena/54a23819-nexa` (PR open)
**Reconstruction base:** `1a92591e4870599eef8b6dc86b139634954cb333` (Phase 10.5c)
**Reconstructed ADR commit:** `a22ccd5`
**Reconstructed implementation/test commit:** `4b3be20`

## 1. Summary

P0.3 closes the generated-C environment leak for closures consumed by
`UiStateSlot`, `State::with`, and `State::update`. Generated closure values now
carry a C-backend ownership bit for each environment field that needs drop
glue. Construction sets those bits. A complete capture move clears its bit
before reading the moved value, and closure drop glue drops only fields whose
ownership bit remains set. A drop-needing projected move from inside a capture
still fails closed with E0920.

The emitter drops the consumed `UiStateSlot` initializer environment after
the freshness branch, including when the initializer was skipped. It drops the
`with`/`update` environment only after the synchronous adapter returns
successfully. This cleanup runs before caller normal or early-return cleanup;
panic/abort cleanup remains exempt under `MEMORY_MODEL.md` §4.

Persistent Handler and hook environments remain runtime-owned and are released
only by their existing runtime drop/clear paths. The P0.3 change does not
modify the runtime or ABI, sema/HIR/MIR schemas, general closure-call ownership,
State enum/interior-mutability gates, the non-Copy `State::update` gate, or
general partial-move behavior.

## 2. Reconstruction and history

The preserved 10.5d worktree reported these commits:

- ADR-0036: `55660a6ce12109fe1c32fa73645376dbd5c80ab7`
- P0.3 implementation/tests: `61835d371f8701e745315566beb3e14cedafa3b7`
- final report: short ref `61b4249`

None of those objects was available in this checkout or from the reachable
remote. Fetching the first two full object IDs returned `upload-pack: not our
ref`; fetching `61b4249` returned `couldn't find remote ref`. The reachable
branch ended at the 10.5c commit `1a92591e4870599eef8b6dc86b139634954cb333`.
No missing ref was fabricated and shared history was not rewritten.

Before recovery operations, the complete saved worktree inventory was copied
to `recovery/nexa-10.5d-recovery-20261221T193700Z/` inside the workspace. The
copy contains 72 files (including the original 65-path untracked archive and
its moved originals), is 1.8 MiB, and was verified byte-for-byte against the
source recovery tree. The original untracked archive SHA-256 remains
`527114d2f4ca608792c2222a5ac0dd36b084b0174ac8bf69141d24d60e03cb4f`. The copy
is locally excluded from Git and was not included in either P0.3 commit.

The branch was fast-forwarded from `7b9faed` to `1a92591`; no rebase or force
push was used. The original tracked changes remain recoverable in
`stash@{0}` (`6f2be9a`) and the stash was not dropped. P0.3 was then reconstructed
as separate commits: ADR-0036 first (`a22ccd5`), followed by its implementation
and tests (`4b3be20`). This report is the final 10.5d artifact.

## 3. Decision and exact implementation scope

ADR-0036 was committed before source changes. Its frozen-stage allowlist is
empty. The implementation/test commit contains exactly these three paths:

| Path | P0.3 change |
|---|---|
| `compiler/nexa-codegen-c/src/emit.rs` | Add per-drop-bearing-capture ownership bits; initialize them, clear on complete capture move, and honor them in closure drop glue; clean up consumed State initializer/`with`/`update` closure environments; preserve E0920 for drop-needing partial capture moves. |
| `compiler/nexa-codegen-c/tests/state_one_shot_cleanup.rs` | Add four generated-C tests for one-shot cleanup, persistent Hook/Handler release, and the nested partial-move diagnostic. Runtime cases compile and execute at O0 and O2 with ASan/UBSan and LSan enabled. |
| `docs/release/KNOWN_LIMITATIONS.md` | Add the P0.3 completion/boundary note and remove only obsolete wording that implied P0.3 was still unverified. Existing State API gates remain documented. |

No sema, HIR, MIR-lowering, MIR-IR, MIR-verifier, runtime, ABI, or unrelated
test file was changed. `docs/compiler/CORE_DEBT_PLAN.md` remains untracked and
was not committed wholesale; its pre-existing P0.3 wording correction was not
expanded into a technical-plan change.

## 4. Fail-before and pass-after evidence

### Fail-before

The focused generated-C sanitizer fixture was run before the emitter fix. The
unfixed one-shot State path observed **5 of 12** expected `DROP` markers, and
LeakSanitizer reported **7 direct leaks totaling 85 bytes**. This was the
isolated one-shot fixture with leak detection enabled, not a claim about
process-lifetime UI arena storage. Persistent Hook/Handler environment checks
passed before the one-shot fix, consistent with their separate runtime-owned
lifetime.

The pre-fix figures are preserved in the recovered report; the original
pre-fix command log was not separately retained. They are reported as the
observed test-run evidence, not as a linked persistent artifact.

### Pass-after

The focused target passes all four tests. Its runtime fixtures compile
Generated C at **O0 and O2** with `-fsanitize=address,undefined`,
`-fno-omit-frame-pointer`, and LSan enabled through
`ASAN_OPTIONS=detect_leaks=1:halt_on_error=1`. UBSan halts on error, and
`LSAN_OPTIONS=exitcode=23` makes leaks fail the test.

The cases verify:

- **One-shot State environments:** exact total of 12 owned-String drop markers
  across a fresh initializer, a skipped initializer on the existing slot,
  `State::with`, `State::update`, complete captures moved into results/locals,
  remaining captures, and caller normal/early exits.
- **Persistent Hook environment:** no drop before `nx_ui_hook_clear`, then
  exactly one drop, at both optimization levels.
- **Persistent Handler environment:** no drop before
  `nx_ui_handler_drop`, then exactly one drop, at both optimization levels.
- **Partial capture move:** a nested projected move from a drop-bearing
  closure-environment capture remains rejected with E0920.

## 5. Validation and test-count reconciliation

Cargo test commands used `--offline --locked`. Toolchains were provisioned from
PyPI using `docs/tooling/SANDBOX_RUST_SETUP.md`:

- Rust/Cargo 1.97.0: `/tmp/arena-rust-installed/prefix`; no `rustdoc`.
- Rust/Cargo/rustdoc 1.100.1: `/tmp/rust100/rust`.
- Rust 1.100.1 used `RUSTFLAGS='-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd'`.
  `RUSTDOCFLAGS` was set to the same linker flags for doctests.

| Command | Toolchain | Final result |
|---|---|---:|
| `cargo test --offline --locked -p nexa-codegen-c --test state_one_shot_cleanup -- --nocapture` | Rust 1.100.1 | 4 passed, 0 failed, 0 ignored |
| `cargo test --offline --locked -p nexa-codegen-c --no-fail-fast` | Rust 1.100.1 | 174 passed, 0 failed, 0 ignored |
| `cargo test --offline --locked --workspace --lib --tests --no-fail-fast` | Rust 1.97.0 | 1,030 passed, 0 failed, 0 ignored; doctests unavailable on this toolchain |
| `cargo test --offline --locked --workspace --no-fail-fast` | Rust 1.100.1 | 1,098 passed, 0 failed, 0 ignored; 111 result lines, 30 doctest targets |
| `rustfmt --edition 2024 --check compiler/nexa-codegen-c/src/emit.rs compiler/nexa-codegen-c/tests/state_one_shot_cleanup.rs` | Rustfmt 1.97.0 | Passed |
| `git diff --check`, `git diff --cached --check`, and `git show --check` for both P0.3 commits | — | Passed |

### Exact suite delta

The Phase 10.5c baseline in `PHASE_10_5C_REPORT.md` was **170** tests in
`nexa-codegen-c` and **1,094** full-workspace tests under Rust 1.100.1. The
recovered 10.5d report records the 1.97.0 baseline as **1,026**. P0.3 adds
exactly one integration-test target with four tests; no pre-existing Rust test
source was changed.

| Suite / count | Phase 10.5c | Reconstructed 10.5d | Delta | Explanation |
|---|---:|---:|---:|---|
| Existing `nexa-codegen-c` test targets, combined | 170 | 170 | 0 | All existing target files remain unchanged. |
| `state_one_shot_cleanup` integration target | absent | 4 | +4 | New P0.3 regression target. |
| `nexa-codegen-c` package total | 170 | 174 | +4 | The new target is the only package-suite delta. |
| Rust 1.97.0 workspace `--lib --tests` | 1,026 | 1,030 | +4 | Same four-test target; no doctests on 1.97.0. |
| Rust 1.100.1 full workspace | 1,094 | 1,098 | +4 | Same four-test target; all other suites unchanged. |
| Rust 1.100.1 doctest targets / doctest cases | 30 / 68 | 30 / 68 | 0 / 0 | All 68 doctests pass; target inventory unchanged. |

The Rust 1.100.1 full result has **1,030 non-doctest tests plus 68 doctests**.
The 30 doctest targets remain unchanged. The 10.5c report confirms that the
only prior package change there was its authorized event-ownership test; the
P0.3 delta is confined to the new `state_one_shot_cleanup` target.

### Resolved validation retries

- The first Rust 1.97.0 full-workspace run reported **1,029 passed and 1
  failed** in the unrelated `nexa-async` test
  `many_tasks_run_to_completion_on_all_workers`: it observed
  `stats.completed == 199` immediately after joining 200 tasks. The focused
  `nexa-async --test async_runtime` rerun passed 25/25, and the complete
  workspace rerun passed 1,030/1,030. The failure is explained by the existing
  test's immediate stats assertion: `Task::finish` increments the completion
  counter after the task result can be observed; an adjacent test explicitly
  waits for that counter. No async runtime/test file was changed for P0.3.
- The first Rust 1.100.1 full-workspace run used `RUSTFLAGS` but omitted
  `RUSTDOCFLAGS`. Its 1,030 non-doctest tests passed, while 68 doctest builds
  failed because rustdoc could not find the self-contained linker. Re-running
  with the same linker flags in `RUSTDOCFLAGS` made all 30 doctest targets pass;
  the final full workspace result was 1,098/1,098.

Final logs are sandbox-local: `/tmp/nexa-10.5d-state-one-shot-final.log`,
`/tmp/nexa-10.5d-codegen-c-reconstructed.log`,
`/tmp/nexa-10.5d-workspace-197-rerun.log`, and
`/tmp/nexa-10.5d-workspace-100-final.log`. The initial retry failures are
recorded in `/tmp/nexa-10.5d-workspace-197-reconstructed.log` and
`/tmp/nexa-10.5d-workspace-100-reconstructed.log`.

## 6. Retained limits and handoff

P0.3 is verified only for the one-shot State initializer, `with`, and `update`
paths in ADR-0036. These remain unchanged:

- Partial moves inside a captured aggregate remain E0920-gated; this is not a
  general move-path/drop-flag implementation.
- Panic/abort cleanup is exempt; no unwinding cleanup is claimed.
- Handler and hook environments remain persistent/runtime-owned until their
  established release paths.
- State enum and interior-mutability restrictions, the non-Copy `update`
  restriction, general closure/argument ownership, reassignment after partial
  moves, and P2/Core work remain out of scope.
- UI state arena lifetime/slot teardown limitations are unchanged.

No P1.1/P1.2 implementation was included in the P0.3 commits. The P0.3 report
and exact commits do not authorize a broader ownership claim.

## 7. Dirty-worktree preservation

Only the ADR-0036, implementation/test, and final report paths were staged for
the P0.3 reconstruction commits. Other restored work remains separate:

- Modified tracked docs: `docs/specification/MVP_DEFINITIONS.md` and
  `docs/specification/ROADMAP.md`.
- Untracked work: `docs/compiler/CORE_DEBT_PLAN.md`,
  `docs/decisions/ADR-0035-native-pixel-renderer-workstream.md`,
  `docs/ui/NATIVE_PIXEL_RENDERER.md`, and `reports/PHASE_10_5A_REPORT.md`.
- The independent `PREVIEW_ARCHITECTURE.md` change and its trailing-space line
  are part of the 10.5c fast-forward history; they were not edited or staged by
  this reconstruction. `git diff --check 7b9faed..1a92591` reports that
  historical whitespace, while the current worktree diff check is clean.

The retained stash and local recovery copy remain available. No native-renderer
implementation or Phase 11 work was started as part of Phase 10.5d.
