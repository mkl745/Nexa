# PR #45 CI Stabilization Report

## Result at a glance

- **PR #45:** open; the current code head `e3dc43d22000d6b77e894470c0e4aec9ea025035` is **stable** on the observed push and pull-request CI runs. GitHub reports merge state `CLEAN` and all required checks passing.
- **Original blockers:** both scoped Rust fmt checks and the Nexa→C leg of the interop matrix failed on the previous head `dec92ecd2a238edbbbd4355883ec1e9226e7cdb6`.
- **Fixes:** formatted only the two reported first-party test diffs; corrected NIDL-to-Nexa value-record `Copy` generation and synchronized the committed example binding; cleared three additional Clippy findings that became visible once CI progressed beyond fmt.
- **No gate was weakened.** Vendor and frozen parser/sema/HIR files remain excluded under the existing F-03 policy and were not changed. The NIDL contract and open OQs were not changed.
- **10.5j is not started.** This report hands off the stable PR head and records the exact boundaries below.

## Checkout, branch, and accepted history

- Worked on `arena/54a23819-nexa` / [PR #45](https://github.com/mkl745/Nexa/pull/45) only.
- At task start, local and remote PR head were `dec92ecd2a238edbbbd4355883ec1e9226e7cdb6`; the PR was open and `UNSTABLE`. The local checkout was reconciled to that remote head after saving the pre-alignment snapshot at `/tmp/nexa-prci-stabilize-backup-20261224T062221Z`. No force-push, rebase, branch switch, or branch deletion occurred.
- The required 10.5h commits `a9f1b98` and `9e74b7f`, and the 10.5i commits `cbe2d13`, `86b606a`, `c3cc442`, `625d60a`, and `dec92ec`, were present in PR history.
- Android acceptance immediately before this work was already green: push run [51494872964](https://github.com/mkl745/Nexa/actions/runs/51494872964) and PR run [51494880990](https://github.com/mkl745/Nexa/actions/runs/51494880990) passed all four API jobs at `dec92ec`.
- Unrelated worktree content was preserved and excluded from all task commits: modified `docs/specification/MVP_DEFINITIONS.md` and `docs/specification/ROADMAP.md`; untracked `reports/PHASE_10_5A_REPORT.md` and `reports/PHASE_10_5I_CI_REPORT.md`.

## Aggregate baseline and toolchains

The latest report, `reports/PHASE_10_5I_CI_REPORT.md`, records these verified local baselines:

| Toolchain | 10.5i baseline | Scope |
|---|---:|---|
| Rust 1.100.1 | 1,131 passed, 0 failed, 0 ignored; 115 test-result targets | Full workspace, including doctests |
| Rust 1.97.0 | 1,063 passed, 0 failed, 0 ignored; 85 test-result targets | Workspace `--lib --tests`; no doctests |

The 10.5i report also records that **no Rust `.rs` file changed during 10.5i**. Rust source did change in this stabilization: the NIDL generator and its regression test, the enum ownership test formatting, and small Clippy-only cleanups are listed under “Commits.” No parser, sema, HIR, vendor, workflow, or NIDL contract files changed.

Toolchains were provisioned through the documented PyPI-wheel procedure in `docs/tooling/SANDBOX_RUST_SETUP.md`:

- `arena-rust-toolchain[all]==1.97.0` supplied rustc, Cargo, rustfmt, and Clippy.
- `rustc-bin==1.100.1` plus its driver and LLVM wheels supplied rustc, Cargo, and rustdoc. The local wheel does not include rustfmt or Clippy; local formatting and Clippy reproductions therefore used 1.97.0. For 1.100.1 local builds/tests, `RUSTFLAGS` and `RUSTDOCFLAGS` used `-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd`.

After adding one NIDL generator regression test, local aggregate verification was:

| Toolchain | Stabilization result | Scope |
|---|---:|---|
| Rust 1.100.1 | 1,132 passed, 0 failed, 0 ignored; 115 targets | Full workspace, including 68 doctests across 30 targets |
| Rust 1.97.0 | 1,064 passed, 0 failed, 0 ignored; 85 targets | Workspace `--lib --tests`; doctests are unavailable in this wheel |

The +1 is the new `nexa-nidl` generator test. The scoped fmt gate passed on 1.97.0; workspace Clippy with `--all-targets -- -D warnings` passed on 1.97.0. The 1.100.1 full-workspace build, full test command, and explicit `--workspace --doc` command also passed locally.

## Exact failures observed on the original PR head

GitHub run [51494881017](https://github.com/mkl745/Nexa/actions/runs/51494881017) was the observed **PR-event** failure at `dec92ec`. `gh run view ... --log-failed` could not fetch the Actions log archive (`EOF`); GitHub check-run annotations were available and supplied these excerpts:

| Job | Step | Observed failure |
|---|---|---|
| `159139314002` — **OQ-1 Rust Toolchain Provisioning Gate (1.100.1)** | `fmt scoped gate (1.100.1)` | rustfmt diffs in `compiler/nexa-codegen-c/tests/enum_match_ownership.rs`, lines 299 and 323; later Clippy/tests/doc-tests/CLI steps were skipped. |
| `159139314247` — **MSRV floor (1.97.0) - fmt, clippy -D warnings, unit+integration tests** | `MSRV fmt scoped gate (1.97.0)` | The same two diffs; later Clippy and tests were skipped. |
| `159139314170` — **Interop example (C, Python, Node)** | `Interop matrix (generation, C, Nexa->C, C->Nexa, Python, Node)` | Binding generation and C library compilation passed; Nexa→C then failed with `error[E0913] 75:23: cannot move non-Copy value \`Point\` out of borrowed place \`_1.*\``. Python and Node were not reached. |

The interop output also said callback-registering `session_watch` was omitted from the Nexa target. That is the existing, tested NIDL limitation—Nexa 0.1 cannot construct a C function pointer—not the cause of `E0913`. The demo does not call `session_watch`; the C/Python callback legs remain supported.

The docs/links job passed on the original run. The 10.5i report also records the matching push Nexa CI failure [51494872937](https://github.com/mkl745/Nexa/actions/runs/51494872937).

## Local reproduction and diagnosis

### Formatting

Before the formatting fix, the exact workflow-derived scoped fmt command on Rust 1.97.0 exited 1 and reproduced only the two CI hunks, at lines 299 and 323 of `enum_match_ownership.rs`. The file was introduced with the P0.1 ownership regressions after the F-03 cleanup; it is a non-frozen first-party test. Only those two assertions were formatted. The existing metadata-derived package selection and fmt gate were left unchanged.

### Interop

Before the fix, `./examples/interop/mathkit/run.sh --check` reproduced the CI error after successful generation and C compilation. The failing `75:23` span is the call `mk_scale(p, factor)` in `examples/interop/mathkit/src/mk_mathkit.nx`.

Diagnosis: the NIDL contract says `scale(p: copy Point, ...)` and defines `copy` as keeping the caller's value while passing an independent C value. The Nexa generator emitted a by-value `repr(C)` record without deriving `Copy`; the generated wrapper's default borrowed parameter then could not be passed to the extern call without moving a non-Copy value out of a borrow. The example keeps both the generated module under `generated/` and the module actually compiled by its manifest under `src/`; both copies needed to stay synchronized.

The fix derives Nexa `Copy` only for records whose transitive C field types are scalar, array, or already-copyable record values. Pointer, opaque, callback, and resource-containing shapes are not made Copy. A generator regression test covers the NIDL `Point` and `Stats` records; the generated and compiled example bindings were updated, and `nexa.lock` was refreshed for the changed source digest. `mathkit.nidl` itself was not changed.

After the fix, `./examples/interop/mathkit/run.sh --check` exited 0: deterministic generation, C build, Nexa→C, C→Nexa, Python→C, Node→C, and compatibility check all passed. The expected `session_watch` unsupported note remains.

### Newly unmasked Clippy gate

Once fmt passed, local Rust 1.97.0 Clippy exposed additional `-D warnings` failures that the original CI run could not reach:

- two collapsible-if lints and one needless `Option::as_deref_mut` in `compiler/nexa-mir/src/verify.rs`;
- one `match_like_matches_macro` lint in `compiler/nexa-codegen-c/tests/ordinary_clone.rs`;
- dead-code warnings for Android renderer accessors used only by that file's unit tests.

The first two are behavior-preserving rewrites; the test-only accessors now compile only under `cfg(test)`. No Android rendering behavior changed. The final workspace Clippy command passed locally, and both GitHub Clippy gates passed on the pushed head.

## Changes and commits

All three code commits were pushed normally to `origin/arena/54a23819-nexa`; no unrelated user files were staged:

| Commit | Change |
|---|---|
| `f00782d` | Fix NIDL Nexa generation so structurally trivial value records derive `Copy`; add generator regression; update both committed mathkit binding copies and lock digest. |
| `6edb102` | Format only the two reported rustfmt diffs in `enum_match_ownership.rs`. |
| `e3dc43d` | Clear the newly exposed Clippy warnings with behavior-preserving changes; make two Android renderer inspection accessors test-only. |

The F-03 scope remains unchanged: vendored code and frozen `nexa-parser`, `nexa-sema`, and `nexa-hir` were not formatted or otherwise changed. No fmt gate was weakened, no new NIDL contract surface was added, and no OQ was resolved.

## Rerun evidence and remaining failures

At code head `e3dc43d22000d6b77e894470c0e4aec9ea025035`, both push and PR-event Nexa CI runs passed:

| Run | Event | Result |
|---|---|---|
| [51528474388](https://github.com/mkl745/Nexa/actions/runs/51528474388) | push | Success: MSRV 1.97 fmt, Clippy, tests; interop matrix; 1.100.1 build, fmt, Clippy, tests/doctests, and CLI smoke; docs/links. |
| [51528483356](https://github.com/mkl745/Nexa/actions/runs/51528483356) | pull_request | Success: same Nexa CI jobs. |
| [51528474405](https://github.com/mkl745/Nexa/actions/runs/51528474405) | push | Success: APK build, Android ABI check, and all four API emulator jobs. |
| [51528483358](https://github.com/mkl745/Nexa/actions/runs/51528483358) | pull_request | Success: same Android build and four API jobs. |

The formerly failing scoped fmt steps, Nexa→C interop step, both Clippy gates, and Rust unit/integration/doctest steps all passed in these observed GitHub runs. `gh pr checks 45` showed every required check passing; GitHub reported PR #45 `OPEN`, merge state `CLEAN`. The manual/opt-in OQ-3 job was skipped as designed. There are **no known required CI failures remaining** at the tested code head.

## Stability verdict and 10.5j handoff

**Verdict: STABLE at tested code head `e3dc43d`.** PR #45 remains open and was not merged. A final report-only commit follows this code head; it changes no source, contract, workflow, or test behavior.

10.5j handoff: start only from the current PR head after checking its status again. Preserve the F-03 fmt exclusions and existing NIDL ownership semantics. Do not infer that the expected `session_watch` omission is fixed, and do not expand contracts or resolve open OQs. This stabilization did not start 10.5j benchmarks, renderer feature work, 10.5 closure, or Phase 11.
