# Nexa Phase 11 Report — Agent Intelligence, Auto-Recovery, Packages, and Ecosystem

11H closure and re-audit report for sub-milestones 11A–11H, using the exact
21-section Part V structure in `docs/NEXA_MASTER_PROMPTS.md`. The original
audit head was `cddf8ddcfef09e1f68c91a85055a8a229219c23f`; the subsequent
authorized re-audit made only the narrow lint fix in
`c34305126c217156320b5514c991344d0867e8aa` on `arena/74fa198f-nexa` (PR #46).
No OPEN-question decision, public registry, or Phase 12 work was started.

## 1. Executive Summary

Phase 11A–11G produced the normative contracts, ADRs, six new workspace crates,
CLI/API integrations, tests, and the required documentation. The post-fix 11H
re-audit reproduced the required test baselines exactly:

| Toolchain / scope | Passed | Failed | Suites |
|---|---:|---:|---:|
| Rust 1.97.0, workspace `--lib --tests` | 1,228 | 0 | 123 |
| Rust 1.100.1, required `nexa*` scope including doctests | 1,232 | 0 | 156 |
| Rust 1.100.1, full workspace including vendored doctests | 1,298 | 0 | 159 |

There is no fresh baseline-count mismatch. The Rust 1.100.1 reconciliation is
123 non-doc suites/1,228 passed + 33 `nexa*` doctest suites/4 passed =
156 suites/1,232 passed; adding three vendored doctest suites/66 passed gives
159 suites/1,298 passed. Rust 1.97.0 was run with `--lib --tests` because its
provisioned wheel set has no `rustdoc`.

The seven functional acceptance criteria have observed implementation and test
evidence within the explicitly bounded scope described in §4. The original
`BLOCKED` verdict was caused by the Rust 1.100.1 OQ-1 CI jobs failing
`Clippy -D warnings` at `compiler/nexa-build/src/manifest.rs:1565` with
`clippy::needless_bool`, which skipped their test, doctest, and CLI-smoke steps.
That blocker is resolved by focused commit
`c34305126c217156320b5514c991344d0867e8aa`: the boolean-literal `if` is replaced
by the equivalent boolean expression without a semantic change. Post-fix local
tests and scoped fmt pass, and both observed CI runs for that commit are green,
including Rust 1.100.1 Clippy, tests, doctests, and CLI smoke.

**Primary verdict: `PASSED_WITH_DOCUMENTED_LIMITATIONS`.** All seven mandatory
Phase 11 criteria have evidence. The remaining OPEN questions, deferred
capabilities, and Core/plugin limitations are explicit, bounded, assigned, and
do not block Phase 11's authorized scope; they remain downstream release gates.
No claim is made that Nexa is better than Flutter or Kotlin, no public Nexa
registry exists, and no Wasmtime/WASI 0.3 execution is claimed.

## 2. Phase Status

PASSED_WITH_DOCUMENTED_LIMITATIONS

Contract §15 basis:

- All seven mandatory Phase 11 acceptance criteria have observed implementation
  and test evidence within their explicitly bounded scope (§4).
- The former mandatory CI blocker is resolved at fix commit
  `c34305126c217156320b5514c991344d0867e8aa`: post-fix tests, scoped fmt, local
  Rust 1.97.0 Clippy, and both observed CI runs are green. Rust 1.100.1 CI
  Clippy, tests, doctests, and CLI smoke all passed.
- The remaining limitations are explicit, bounded, assigned, and non-blocking to
  Phase 11's authorized acceptance scope. They restrict unsupported claims and
  remain downstream Phase 12/release gates; they are not silently resolved.
- `PASSED` is not selected because documented limitations remain.
  `INCOMPLETE` and `BLOCKED` are not selected because no mandatory Phase 11
  acceptance blocker remains after the observed green fix-head CI. Historical
  report-count and documentation/lockfile hygiene findings remain follow-up
  items, not fresh test failures.
- The original closure report is `c3be097`; the focused lint fix is
  `c34305126c217156320b5514c991344d0867e8aa`. This re-audit report is a separate
  documentation commit; its post-push CI is observed separately and is not
  pre-claimed here.

### Status gates

| Gate | Observed result | Closure effect |
|---|---|---|
| Post-fix Rust 1.97.0 tests | PASS: 1,228/0 across 123 suites | Evidence present |
| Post-fix Rust 1.100.1 tests | PASS: 1,232/0 across 156 `nexa*` suites; 1,298/0 across 159 full suites | Evidence present |
| Scoped fmt over 33 packages | PASS after the fix | Evidence present |
| Rust 1.97.0 affected-crate and full-workspace Clippy | PASS with `-D warnings` | Evidence present |
| Rust 1.100.1 local Clippy | Not provisioned in the local wheel set | CI is the observed authority |
| Rust 1.100.1 CI Clippy | PASS at `c343051` in runs `51791965508` and `51791971199` | Former blocker resolved |
| Rust 1.100.1 CI tests/doctests/CLI smoke | PASS in both fix-head runs | Evidence present |
| Optional-plugin CLI | PASS: 2/2 on Rust 1.100.1 post-fix; prior Rust 1.97.0 run was also 2/2 | Evidence present with dates/heads distinguished |
| PR/CI at fix head `c343051` | PR #46 OPEN/MERGEABLE; push and pull-request runs SUCCESS | Green fix-head evidence; Android manual job skipped |

## 3. Repository Baseline

- **Starting commit:** `cddf8ddcfef09e1f68c91a85055a8a229219c23f` (11G docs/report head).
- **Branch:** `arena/74fa198f-nexa`; PR #46 was OPEN and MERGEABLE at the final
  pre-commit observation. Branch base: `2e24431ef39651d2f42c7e2aa51943c7cecf9c02` of `main`.
- **Initial working tree status:** the 11H audit began clean at `cddf8dd` after
  earlier checkout drift was recovered safely. The earlier local `2e24431`/dirty
  state was not allowed to overwrite remote work: the branch was fetched, all
  1,196 remote tracked files were byte-compared, and a mixed reset aligned HEAD
  to `cddf8dd`. No `--hard`, force-push, or history rewrite was used; unrelated
  files were not deleted.
- **Environment:** Arena sandbox, x86_64 Linux, UTC; outbound access was limited
  to the permitted GitHub/PyPI hosts. Tests used offline/locked Cargo commands
  and temporary target directories under `/tmp`.
- **Toolchain 1.97.0:** `rustc 1.97.0 (2d8144b78 2026-07-07)`,
  `cargo 1.97.0 (c980f4866 2026-06-30)`, `rustfmt 1.9.0-stable`,
  `clippy 0.1.97`; `rustdoc` is absent. Installed at
  `/tmp/arena-rust-197/prefix/bin`.
- **Toolchain 1.100.1:** `rustc 1.100.1 (20ddd0171 2026-11-25)`,
  `cargo 1.100.1 (3acc79c0c 2026-11-05)`, `rustdoc 1.100.1`; the provisioned
  wheel set has no `rustfmt` or Clippy. Installed at
  `/tmp/rust-100-inst/rust/bin`.
- **Audit boundaries:** frozen `compiler/nexa-parser`, `compiler/nexa-sema`, and
  `compiler/nexa-hir` were unchanged; `runtime/nexa-runtime-core/Cargo.toml` and
  `adapters/wasm-plugin-host/adapter.toml` were unchanged. The adapter remains
  `verification = "designed"`.
- **Commit record:** the original closure report is `c3be097`; the authorized
  one-file lint fix is `c34305126c217156320b5514c991344d0867e8aa`. This re-audit
  is a separate documentation commit. Its post-push CI is observed separately
  and is not pre-claimed here.

## 4. Objectives and Acceptance Criteria

### Seven Phase 11 acceptance criteria

| # | Requirement | Result | Evidence | Status |
|---|---|---|---|---|
| 1 | Agent operations use structured, versioned interfaces | `nexa agent serve` uses stdio JSON-RPC 2.0 and versioned `nexa.*/v1` envelopes with deterministic JSON, budgets, redaction, and read-only defaults; write methods are separately gated | `compiler/nexa-agent/src/{protocol,server,workspace,write_ops}.rs`; `docs/tooling/AGENT_API.md`; ADR-0041; `protocol_security` 4/4, `agent_e2e_stdio` 4/4, `write_ops_and_gates` 5/5, `agent_write_e2e_stdio` 2/2 | **MET (observed, bounded v1 scope)** |
| 2 | Semantic edits preserve source and are tested | Localized edits use a lossless trivia index, byte patches, pre-image checks, comment conservation, UTF-8 boundaries, Compact/Pro handling, and atomic transactions | `compiler/nexa-edit`; ADR-0042; `localized_editing` 10/10 and `semantic_editing_and_gates` 7/7; write/rollback tests | **MET (observed; OQ-EDT-01 whole-file formatter remains OPEN)** |
| 3 | Syntax repair is reversible and audited | Deterministic Stage A T1 repairs are opt-in; snapshots, `nexa.nacr.audit/v1`, inverse operations, and byte-exact rollback exist; default repair remains off | `compiler/nexa-recovery`; ADR-0043; `stage_a_b_recovery` 4/4, `stage_c_d_isolation` 4/4, `tx_audit_rollback` 4/4, `nacr_cli_e2e` 11/11 | **MET (observed safe subset)** |
| 4 | Uncertain semantic changes require approval | T2 changes require explicit approval; T3 and ADR-0034 Core fences fail closed; pre-image mismatch prevents clobbering user edits | `write_ops_and_gates` 5/5, `tx_audit_rollback` 4/4, `agent_write_e2e_stdio` 2/2; ADR-0009/0034/0042 | **MET (observed; retained Core gates remain)** |
| 5 | Partial builds cannot be released as complete | Four-state build contract separates `COMPLETE`, `DEGRADED`, `PREVIEW_ONLY`, and `FAILED`; production CAS writes require `COMPLETE`; `nexa build --allow-partial` is refused | `compiler/nexa-build/src/recovery_state.rs`; `stage_c_d_isolation` 4/4; `nacr_cli_e2e` 11/11; `nacr_preview_isolation` 1/1 | **MET (observed)** |
| 6 | Package integrity and trust boundaries are documented | Lockfile v2, clean-room resolver, digests, archive/tar defenses, SPDX/audit/query, compatibility/migration, and local registry trust protocol are documented and tested | `docs/tooling/{PACKAGE_MANAGER,REGISTRY_SECURITY}.md`; ADR-0044; `pubgrub_and_registry` 5/5, `registry_conformance` 4/4, `audit_and_query` 3/3, `compat_and_migrate` 6/6 | **MET for local/file/loopback scope; no public registry** |
| 7 | Plugin capabilities are permissioned and tested | Deny-by-default broker, path/secret controls, resource limits, trust/digest pinning, audit, revocation, and optional CLI are implemented; pure-Rust Core Wasm reference sandbox tests exercise the broker | `compiler/nexa-plugin`; ADR-0046; `broker_and_sandbox_security` 6/6, `manifest_security` 6/6, `trust_audit_revocation_security` 4/4; plugin CLI 2/2 in the initial Rust 1.97.0 and post-fix Rust 1.100.1 runs | **MET for implemented offline/reference scope; WASI 0.3 execution is unavailable and deferred** |

The criterion-7 limitation is explicit: `WasmtimeWasi03Engine` must fail closed
with `E0846 PLG_ENGINE_UNAVAILABLE`, `wasmtime_runtime_available: false`, and
`wasi03_component_execution: false`. The reference Core Wasm sandbox is not
represented as a Wasmtime/WASI 0.3 production engine.

### Mandatory 11H gate

The original audit found a failed mandatory CI gate at `cddf8dd`. The authorized
focused fix at `c34305126c217156320b5514c991344d0867e8aa` resolved it: all three
fresh test baselines match exactly, scoped fmt and Rust 1.97.0 Clippy pass, and
both observed CI runs at the fix head are green, including Rust 1.100.1 Clippy,
tests, doctests, and CLI smoke. The phase is therefore
`PASSED_WITH_DOCUMENTED_LIMITATIONS`, not plain `PASSED`; the retained Core,
plugin, tooling, UI, documentation, and lockfile limitations below remain in
force and still gate their dependent downstream work.

## 5. Work Completed

### 11H audit and authorized re-audit work

- Provisioned and verified both Rust toolchains; ran the full fresh test,
  scoped-format, Clippy, optional-plugin, dependency-tree, frozen-file, CI, and
  documentation audits.
- Reconciled every fresh test-suite total and separated fresh observations from
  historical 11A–11G report claims.
- Audited all six ADRs, required output documents, milestone reports, commit
  ranges, before/after tests, frozen paths, optional dependencies, and security
  boundaries.
- Added the initial 21-section closure report and an 11H entry to
  `docs/release/KNOWN_LIMITATIONS.md`. The initial audit changed no source.
- Under separate explicit authorization, applied only the `needless_bool` fix
  at `compiler/nexa-build/src/manifest.rs:1565` in `c343051`, reran the scoped
  checks and both toolchain test baselines, and observed green push and PR CI.
  This re-audit updates the report and limitations without resolving any OQ or
  starting Phase 12.

### Milestone, commit, report, and ADR matrix

| Milestone | Commits | Report | Historical claim | 11H audit assessment |
|---|---|---|---|---|
| 11A design | `1b50488`, `7e36267`, `0404e5b` | `reports/PHASE_11_11A_DESIGN_REPORT.md` | Design-only `PASSED` | Normative docs and ADR-0041–0046 exist; historical design-only claim is not reused as implementation proof |
| 11B agent read-only | `9f223d4`, `59d6e45`, `b09ba14`, `2df6ef5`, `6c59246` | `reports/PHASE_11_11B_REPORT.md` | COMPLETE & VERIFIED | Implementation and tests present; fresh final aggregate includes its suites |
| 11C NACR | `5114815`, `b248a3c`, `7e75a4a`, `85956be`, `2928774` | `reports/PHASE_11_11C_REPORT.md` | COMPLETE | Safe recovery subset and tests present; limitations remain open |
| 11D semantic editing | `770e8b1`, `c1116d9`, `6ae45da`, `9dcc173` | `reports/PHASE_11_11D_REPORT.md` | Completion report present | Edit/gate/rollback tests present; whole-file formatter and Core debt remain bounded |
| 11E packages/W8 | `66fde0f`, `5671f7a`, `417f0c0`, `24ca95e` | `reports/PHASE_11_11E_REPORT.md` | Completion/acceptance claims | Implementation present; **final full-workspace row lacks exact counts**, so no historical final count is inferred |
| 11F LSP/debug/profiler | `6de7e98`, `1f45f08`, `61ae28d`, `1aabe7f`, `1b62d08` | `reports/PHASE_11_11F_REPORT.md` | COMPLETE | Implementation/tests present; report records `1,178/112` at `24ca95e` and later `1,205/117` at its final head; these are historical, not fresh 11H observations |
| 11G plugin/W6 | `7923b0f`, `a404e73`, `5514ae3`, `3680c7a`, `cddf8dd` | `reports/PHASE_11_11G_REPORT.md` | COMPLETE | Implementation and fresh baseline confirmed; the historical `cddf8dd` CI failure was subsequently resolved at `c343051` |
| 11H closure | `c3be097` (initial report), `c343051` (focused fix), this re-audit (documentation) | `reports/PHASE_11_REPORT.md` | Initial audit: BLOCKED | **PASSED_WITH_DOCUMENTED_LIMITATIONS** after the fix and observed green fix-head CI; documented follow-up remains |

### Historical before→after evidence (not substituted for fresh runs)

| Milestone | Rust 1.97.0 before→after | Rust 1.100.1 before→after | Audit note |
|---|---|---|---|
| 11B | 1,067/87 → 1,097/94 | 1,135/117 → 1,165/125 | Historical report values |
| 11C | 1,097/94 → 1,124/100 | 1,165/125 → 1,192/132 | Historical report values |
| 11D | 1,124/100 → 1,148/105 | 1,192/132 → 1,216/138 | Historical report values |
| 11E | 1,148/105 baseline; final full-workspace count absent | 1,216/138 baseline; final full-workspace count absent | Exact final delta cannot be evidenced from the report; no number invented |
| 11F | `24ca95e`: 1,178/112; final report: 1,205/117 | Scoped 80 + 2 doctests; final report gives 1,209/149 and 1,275/152 including vendors | Historical ledger discrepancy retained for owner reconciliation |
| 11G | 1,205/117 → 1,228/123 | 1,209/149 → 1,232/156; 1,275/152 → 1,298/159 | Fresh 11H run matches the final 11G values with delta 0 |

## 6. Architecture and Design Decisions

No ADR was revised or newly authorized by the initial 11H audit or the subsequent narrowly authorized lint-fix re-audit.

| ADR | Decision audited | 11H result |
|---|---|---|
| ADR-0041 | Versioned stdio Agent API, bounded queries, redaction, read-only defaults | Present and tested; no warm socket or unauthenticated TCP added |
| ADR-0042 | Lossless semantic editing, minimal patches, approval tiers, Core write gates | Present and tested; frozen parser/sema/HIR untouched; OQ-EDT-01/02 remain open |
| ADR-0043 | NACR stages A–E, closed build states, isolated partial artifacts, reversible audit | Present and tested; default `--repair=off`; no partial production release |
| ADR-0044 | Package lockfile v2 and registry trust model; no public service | Present; local `file://` and ephemeral `127.0.0.1:0` mocks only; OQ-PKG-02 and OQ-REG-01/02 remain open |
| ADR-0045 | Staged LSP and honest debug/profiler capabilities | L1/L2/L3 and D1/P1 present; D2 DAP and P2 heap/UI profilers remain deferred with `E0847` |
| ADR-0046 | Optional plugin sandbox, capability broker, limits, trust, audit, revocation | Present in the offline/reference scope; Wasmtime/WASI 0.3 is not vendored and fails closed; OQ-PLG-02 remains open |

Inherited ADR-0009 and ADR-0034 remain operative: T2 approval, T3 hard blocks,
and Core ownership fences (`E0920`, `E0601`, `E0603`, non-Copy `State`, partial
moves, and unsafe/FFI shapes) were not weakened. No freeze-lift ADR was created.

## 7. Repository Changes

### 11H closure and re-audit changes

- **Files created:** `reports/PHASE_11_REPORT.md` (initial closure report).
- **Files modified:** `compiler/nexa-build/src/manifest.rs` (only the authorized
  lint fix in `c343051`), `docs/release/KNOWN_LIMITATIONS.md`, and this re-audit
  report.
- **Files deleted:** none.
- **Modules added/removed:** none in 11H.
- **Dependencies added/removed in 11H:** none.

### Cumulative Phase 11 changes audited (11A–11G)

- Added workspace crates `nexa-agent`, `nexa-recovery`, `nexa-edit`, `nexa-pkg`,
  `nexa-lsp`, and `nexa-plugin`, with their tests and CLI/API integrations.
- Modified `compiler/nexa`, `compiler/nexa-build`, `compiler/nexa-adapter`,
  `compiler/nexa-codegen-c`, `compiler/nexa-codegen`, and
  `tools/nexa-preview/src/studio.rs` within the documented milestone allowlists.
- Added the normative documents, ADR-0041–0046, review records, and 11A–11G
  reports listed above. The narrow `.gitignore` addition ignores `.nexa/partial/`
  for isolated partial-build metadata; it does not make partial artifacts
  production-eligible.
- Dependency comparison against `2e24431` found exactly six added local
  workspace package names (`nexa-agent`, `nexa-edit`, `nexa-lsp`, `nexa-pkg`,
  `nexa-plugin`, `nexa-recovery`) and **no changed or removed existing package
  name/version/source triple**. No Wasmtime entry exists in `Cargo.lock`.
- `Cargo.lock` also has format churn: the base `version = 4` line is absent and
  dependency names are qualified with versions. No external package version or
  source changed, but this is recorded as a lockfile hygiene issue rather than
  silently normalized during the audit.
- Frozen-path diff checks are empty for `compiler/nexa-parser`,
  `compiler/nexa-sema`, and `compiler/nexa-hir`; the runtime-core manifest and
  wasm-plugin-host adapter manifest also have zero diff. No unauthorized
  widening was found in those paths.

## 8. Build and Execution Results

All commands below were run from `/home/user/Nexa` unless noted. `--offline
--locked` was used for the Cargo test/Clippy gates. The initial audit logs were
retained under `/tmp` (`phase11-197-tests.log`,
`phase11-100-tests-rerun.log`, `phase11-197-clippy.log`,
`phase11-197-fmt.log`, and plugin CLI logs). Post-fix re-audit logs are
`/tmp/phase11-fix-clippy-build-197.log`,
`/tmp/phase11-fix-clippy-workspace-197.log`, `/tmp/phase11-fix-tests-197.log`,
`/tmp/phase11-fix-tests-100.log`, `/tmp/phase11-fix-fmt-all-scoped.log`, and
`/tmp/phase11-fix-plugin-cli-100.log`. Unless a row explicitly describes an
initial/historical observation, the results below are post-fix at `c343051`.

| Command / check | Observed result |
|---|---|
| Rust 1.97.0: `cargo test --offline --locked --workspace --lib --tests --no-fail-fast` | Exit 0; **1,228 passed / 0 failed / 0 ignored across 123 suites** |
| Rust 1.100.1: `cargo test --offline --locked --workspace --no-fail-fast` | Exit 0 on rerun; **1,298 passed / 0 failed / 0 ignored across 159 suites** |
| Rust 1.100.1 log reconciliation for `nexa*` | **1,232 passed / 0 failed across 156 suites**, including 33 `nexa*` doctest suites/4 passed |
| Post-fix Rust 1.97.0 affected-crate Clippy: `cargo clippy --offline --locked -p nexa-build --all-targets -- -D warnings` | Exit 0 |
| Post-fix Rust 1.97.0: `cargo clippy --offline --locked --workspace --all-targets -- -D warnings` | Exit 0 |
| Post-fix Rust 1.97.0: `cargo clippy --offline --locked -p nexa --features plugins --all-targets -- -D warnings` | Exit 0 |
| Post-fix Rust 1.97.0 scoped `cargo fmt -p <crate> -- --check` over the 33 non-frozen, non-vendored workspace packages | Exit 0; no diff |
| Initial Rust 1.97.0 and post-fix Rust 1.100.1: `cargo test --offline --locked -p nexa --features plugins --test plugin_cli` | **2 passed / 0 failed**; initial 1.97.0 and post-fix 1.100.1 runs both passed |
| Initial dependency-tree inspection for runtime-core, `nexa-build`, and default `nexa` | No `nexa-plugin` or Wasmtime dependency in the normal/minimal trees; optional feature only |
| Relative Markdown link checks | Initial audit: 244 files, 0 broken; re-audit: 245 files, 0 broken |
| Initial `git diff --check 2e24431..HEAD` | Reported existing whitespace/blank-line findings in `Cargo.lock`, `KNOWN_LIMITATIONS.md`, `COMPATIBILITY_STRATEGY.md`, and 11C/11D/11E reports; recorded as hygiene debt, not hidden |

The first Rust 1.100.1 full test attempt exited 101 with `No space left on
device` while two large target directories existed. Generated target directories
were removed; the successful rerun used `CARGO_INCREMENTAL=0`, a single
`/tmp/nexa-target-100` target directory, and the documented system-linker flags.
No source file was changed for that environment recovery.

## 9. Test Results

### Totals and categories

| Category | Observed result | Exact failures / limitation |
|---|---|---|
| Unit | Included in the 123 non-doc suites/1,228 passed on Rust 1.97.0 and the corresponding Rust 1.100.1 scope | 0 failed |
| Integration | Included in the same totals; key agent/edit/recovery/package/LSP/plugin suites listed below | 0 failed |
| End-to-end | Agent stdio CLI, NACR CLI, package CLI, plugin CLI, LSP CLI, debug/profile CLI, Studio L3 CLI | 0 failed in the fresh workspace runs; optional plugin feature suite 2/2 in the initial 1.97.0 and post-fix 1.100.1 runs |
| Regression | Full workspace before/after runs and all frozen-path/dependency checks | Fresh delta 0 against the required baselines; historical report gaps are in §5/§13 |
| Fuzz/property | **Not applicable** — no new fuzz/property harness was added or executed in the initial audit or authorized lint-fix re-audit | No fuzz claim is made |
| Platform | x86_64 Linux host only for fresh local runs; CI interop passed | Android manual workflow was skipped; no fresh Windows/macOS/Android verification claim |
| Security | Plugin broker/manifest/trust/revocation/audit suites and local registry conformance | 0 failed; no Wasmtime/WASI 0.3 execution or public-registry test claim |
| Performance | **Not applicable** — no new benchmark was run; see §11 | No performance number invented |

### Key fresh suites

| Suite | Passed / failed |
|---|---:|
| `agent_cli` | 2 / 0 |
| `agent_e2e_stdio` | 4 / 0 |
| `agent_write_e2e_stdio` | 2 / 0 |
| `write_ops_and_gates` | 5 / 0 |
| `localized_editing` | 10 / 0 |
| `semantic_editing_and_gates` | 7 / 0 |
| `stage_a_b_recovery` | 4 / 0 |
| `stage_c_d_isolation` | 4 / 0 |
| `tx_audit_rollback` | 4 / 0 |
| `nacr_cli_e2e` | 11 / 0 |
| `nacr_preview_isolation` | 1 / 0 |
| `pubgrub_and_registry` | 5 / 0 |
| `registry_conformance` | 4 / 0 |
| `lsp_protocol` | 5 / 0 |
| `debug_profile_cli` | 8 / 0 |
| `broker_and_sandbox_security` | 6 / 0 |
| `manifest_security` | 6 / 0 |
| `trust_audit_revocation_security` | 4 / 0 |
| `plugin_cli` (default) | 1 / 0 |
| `plugin_cli` (`--features plugins`) | 2 / 0 in the initial Rust 1.97.0 run and the post-fix Rust 1.100.1 run |

### Doctest and suite reconciliation

Rust 1.100.1 produced 159 `test result` suites in the full log: 123 non-doc
suites plus 36 doctest suites. Of the doctest suites, 33 are `nexa*` suites with
4 passed tests and three are vendored suites (`tinyvec`, `unicode_ident`, and
`unicode_normalization`) with 66 passed tests. Thus:

- required `nexa*` scope: 123 + 33 = **156 suites**, 1,228 + 4 = **1,232 passed**;
- full workspace: 156 + 3 = **159 suites**, 1,232 + 66 = **1,298 passed**.

Rust 1.97.0 has no rustdoc, so its 123-suite `--lib --tests` result is not
misreported as a doctest run. No fresh count mismatch requires a per-suite delta;
the delta against the required values is exactly zero.

## 10. GitHub Actions and CI

Workflow: **Nexa CI** (`.github/workflows/ci.yml`). Results below were observed
through `gh pr view`, `gh pr checks`, `gh run list`, `gh run view`, and the
GitHub API; they are observed runs, not merely claims in committed reports.

### Current fix-head ledger at `c34305126c217156320b5514c991344d0867e8aa`

| Trigger / run | Run result | OQ-1 Rust 1.100.1 job | Other required jobs | Android manual job |
|---|---|---|---|---|
| `push` run `51791965508` | **SUCCESS** | `160115167569` **SUCCESS** | Docs `160115167578`, MSRV/fmt/Clippy/tests `160115167110`, interop `160115167608`: all **SUCCESS** | `160115169940` **SKIPPED** |
| `pull_request` run `51791971199` | **SUCCESS** | `160115185379` **SUCCESS** | Docs `160115185093`, MSRV/fmt/Clippy/tests `160115185329`, interop `160115185506`: all **SUCCESS** | `160115186919` **SKIPPED** |

Both runs have `headSha = c34305126c217156320b5514c991344d0867e8aa`. The OQ-1
jobs passed provisioning, workspace build, scoped fmt, Clippy with `-D warnings`,
tests including doctests, the pinned-toolchain doctest step, and the
Phase 06 package CLI smoke flow. PR #46 remained OPEN/MERGEABLE at that head.
Android was intentionally skipped by the manual/opt-in workflow condition; no
Android execution claim is made.

**Current CI conclusion:** the former Rust 1.100.1 Clippy blocker is resolved at
`c343051`; both observed fix-head runs are green. This is distinct from the
later documentation re-audit commit, whose post-push CI is observed separately.

### Historical initial-report ledger at `c3be097` (retained for audit history)

| Trigger / run | Run result | OQ-1 Rust 1.100.1 job | Evidence |
|---|---|---|---|
| `pull_request` run `51790232624` | **FAILURE** | `160109645182` **FAILURE** | `clippy::needless_bool` at `manifest.rs:1565`; later test/doctest/CLI steps skipped |
| `push` run `51790228651` | **FAILURE** | `160109632912` **FAILURE** | Same lint blocker; later test/doctest/CLI steps skipped |

Both runs were at `c3be097ebb95371d40fb8e36fd6573a39a903f7d`; Docs, MSRV, and
interop jobs passed, while Android remained manually skipped. These failures
are historical and are superseded by the green `c343051` runs above.

### Historical pre-fix ledger at `cddf8dd` (retained for audit history)

The two runs below were the original audit blocker evidence. They are retained
to show why the narrow fix was necessary; they are not the current head status.

| Trigger / run | Job | Status | Evidence / reason |
|---|---|---|---|
| `pull_request` run `51781157904` | Docs, Links & Phase 1-2 Spikes `160080688007` | SUCCESS | Completed |
| `pull_request` run `51781157904` | MSRV floor (1.97.0) `160080687606` | SUCCESS | fmt, Clippy, unit+integration passed |
| `pull_request` run `51781157904` | Interop example (C, Python, Node) `160080688082` | SUCCESS | Completed |
| `pull_request` run `51781157904` | OQ-1 Rust Toolchain Provisioning Gate (1.100.1) `160080687858` | **FAILURE** | Clippy step failed; later steps skipped |
| `pull_request` run `51781157904` | OQ-3 Android NDK r30 Experiment 9A `160080689237` | SKIPPED | Workflow condition is manual `workflow_dispatch` |
| `push` run `51781153909` | Docs, Links & Phase 1-2 Spikes `160080676238` | SUCCESS | Completed |
| `push` run `51781153909` | MSRV floor (1.97.0) `160080675877` | SUCCESS | fmt, Clippy, unit+integration passed |
| `push` run `51781153909` | Interop example (C, Python, Node) `160080676229` | SUCCESS | Completed |
| `push` run `51781153909` | OQ-1 Rust Toolchain Provisioning Gate (1.100.1) `160080676195` | **FAILURE** | Same Clippy blocker |
| `push` run `51781153909` | OQ-3 Android NDK r30 Experiment 9A `160080677356` | SKIPPED | Manual/opt-in condition |

Both OQ-1 jobs successfully completed provisioning, workspace build, and scoped
fmt, then failed step 7, `Clippy -D warnings (1.100.1)`. Steps `Tests incl.
doc-tests (1.100.1)`, `Doc-tests (pinned toolchain has rustdoc)`, and `Verify
Phase 06 package CLI smoke flow` were skipped. The annotation identifies:

```text
compiler/nexa-build/src/manifest.rs:1565:5
error: this `if` guard returns a bool literal and is followed by another
help: you can reduce it to: `first.is_ascii_digit() && s.contains('.') &&
  !s.contains('/') && !s.contains('\\\\')`
= note: `-D clippy::needless-bool` implied by `-D warnings`
```

The hunk is attributed to 11E commit `66fde0fb`. A Node.js 20 deprecation
annotation for `actions/checkout@v4` is non-fatal and is not the failure cause.
Failed-log CLI retrieval returned `EOF`; the successful commit-level check-run
and annotation endpoints supplied the diagnostic above.

**Historical CI conclusion at `cddf8dd`:** not green. PR #46 was
OPEN/MERGEABLE at that head, but mergeable Git state is not a test/CI pass. The
failed runs led to the separately authorized focused fix and the current green
ledger above; the original `c3be097` report commit's own CI was not used to
claim the fix-head result.

## 11. Performance Results

**Not applicable** — 11H was an audit/closure and lint-fix re-audit milestone and
did not execute a new performance benchmark. The environment was x86_64 Linux, but there is no new
workload, raw timing series, or comparative baseline to report. The Stage P1
`nexa profile --build` and `nexa profile cpu` tests verify telemetry and honest
`E0847` behavior; they are not a performance certification. No hardware,
throughput, or comparative Flutter/Kotlin claim is invented.

## 12. Security Findings

No new source vulnerability was fixed or silently introduced by 11H. The audit
confirmed the following boundaries and residual risks. Severity is an audit
prioritization for handoff, not a claim of a new CVE.

| Finding / risk | Severity | Impact | Disposition and remaining risk |
|---|---|---|---|
| Host capability-broker bugs (`PLUGIN_SECURITY.md §3.2` risk 1) | High | Path escape, secret disclosure, or host-memory corruption if the broker is defective | Deny-by-default permissions, canonical path checks, redaction, and negative tests mitigate; broker bugs remain possible |
| Compiler/build output poisoning (risk 2) | High | A permitted extension can emit malicious generated source or link directives | Build-graph tracking, SHA-256 audit, permission/digest review mitigate; semantic review remains necessary |
| Supply-chain compromise of a plugin (risk 3) | High | A validly signed malicious/hijacked Wasm binary can exfiltrate granted data or backdoor output | Digest pinning, trust tiers, signatures, and revocation mitigate; a compromised publisher key remains a risk |
| Side channels/resource amplification (risk 4) | Medium | Host-call amplification, cache timing, or denial of service within configured ceilings | Memory/fuel/wall/host-call/output/diagnostic limits mitigate; limits do not eliminate every side channel |
| Underlying Wasmtime/host-OS vulnerabilities (risk 5) | High for any future engine | Kernel/JIT/runtime defects below the user-space boundary | Wasmtime is not vendored and execution fails closed; no production Wasmtime claim; future engine needs review |
| Confused deputy through Agent/LSP (risk 6) | High | A compromised IDE/plugin could induce an unauthorized patch or secret read | Plugins cannot directly apply patches; ADR-0009/0034 gates, approval, and redaction remain mandatory |

Additional boundaries:

- `OQ-PLG-02` remains OPEN: Linux Landlock/seccomp-bpf/non-root secondary
  sandboxing is not implemented.
- No public Nexa registry was created, deployed, contacted, or authorized.
  Conformance uses only `file://` mirrors and ephemeral `127.0.0.1:0` loopback
  mocks; `0.0.0.0` is not used.
- `compiler/nexa-plugin` and `compiler/nexa-pkg` retain `#![forbid(unsafe_code)]`,
  `#![deny(missing_docs)]`, and zero external crates.io dependencies.
- Default `nexa plugin ...` fails closed with `E0846
  PLG_PLUGIN_FEATURE_DISABLED`, exit 1; plugin support is optional.

## 13. Issues Found and Root Causes

| Issue | Severity / impact | Root cause and evidence | Disposition / next action |
|---|---|---|---|
| Rust 1.100.1 CI Clippy failure | **Resolved blocker (historical)** | `clippy::needless_bool` at `nexa-build/src/manifest.rs:1565`; bool-literal `if` followed by `false`; attributed to `66fde0fb`; the initial Rust 1.97.0 local Clippy pass did not clear the 1.100.1 CI result | Fixed only in `c343051` by the equivalent boolean expression; post-fix tests/fmt/local Clippy and green runs `51791965508`/`51791971199` are recorded in §10. Existing workspace/CI gates cover the hunk; no new test or feature change was added |
| 11E final report lacks exact final full-workspace counts | Medium reporting/release-evidence gap | Final verification row says only `0 failures`; no exact final totals | Do not infer counts. Owner: Phase 11 reporting. Next: attach an observed log and exact per-suite reconciliation |
| 11F historical count ledger is inconsistent/ambiguous | Medium reporting gap | `24ca95e` baseline is recorded as 1,178/112 while the later final report records 1,205/117; 11E does not supply the missing final row | Preserve as historical discrepancy, not a fresh test failure. Owner: reporting/toolchain. Next: reconcile with original logs |
| Cargo lockfile format churn | Medium reproducibility/hygiene risk | Phase 11 lockfile diff removes base `version = 4` and qualifies dependency names with versions; no existing package name/version/source changed | Not normalized in 11H. Owner: toolchain/lockfile. Next: authorize a deterministic normalization and verify with both Cargo versions and `--locked` |
| Stale implementation-status banners | Medium documentation consistency risk | `docs/compiler/RECOVERY_ENGINE.md` still says no NACR engine is implemented; `docs/specification/COMPATIBILITY_STRATEGY.md` still says no migration/compat CLI is implemented; `REGISTRY_SECURITY.md` title retains “Design-Only” despite later implementation | Required documents have substantive content, but their banners are not fully synchronized. Owner: docs. Next: reconcile in a separately authorized documentation pass; no feature claim is inferred from the stale text |
| OQ status/wording conflicts | Medium governance risk | `OQ-UI-16` is OPEN in the Phase 11 plan but described as resolved in an older limitation note; `OQ-PKG-01` and `OQ-PLG-01` have review records while older tables still label them OPEN; 11A and current Agent API tables differ in wording for `OQ-AGT-02/03` | No status was adjudicated by 11H. Owner: respective specification owners. Next: reconcile the authoritative registers and record an explicit decision |
| Initial 1.100.1 test disk exhaustion | Environment-only, resolved | Two large target directories exhausted the filesystem | Generated targets removed and successful rerun recorded in §8; no source fix |
| Diff whitespace/hygiene findings | Low | `git diff --check` reports trailing whitespace/blank lines in existing Phase 11 files and lockfile | Not a test failure; owner: docs/lockfile. Next: scoped cleanup only if separately authorized; never `cargo fmt --all` |

## 14. Issues Fixed

### Authorized source/CI fix

- Commit `c34305126c217156320b5514c991344d0867e8aa` changed only
  `compiler/nexa-build/src/manifest.rs` in `looks_like_semver_req`: the
  boolean-literal `if`/`return true`/`false` tail was replaced by the equivalent
  boolean expression. The diff is one insertion and four deletions, with no
  semantic change.
- Post-fix scoped fmt, Rust 1.97.0 affected-crate and workspace Clippy, Rust
  1.97.0 tests, and Rust 1.100.1 tests/doctests passed. The optional-plugin CLI
  passed 2/2 on Rust 1.100.1. Push run `51791965508` and pull-request run
  `51791971199` both completed **SUCCESS** at `c343051`, including Rust
  1.100.1 Clippy, tests, doctests, and CLI smoke.
- The fix did not address Core debt, documentation drift, lockfile churn, OPEN
  OQs, deferred capabilities, or any frozen parser/sema/HIR path. No Phase 12
  work was started.

Environment recovery was completed without changing tracked source:

- Checkout drift was aligned with a fetch and mixed reset after byte comparison;
  no hard reset, force-push, or history rewrite occurred.
- The first 1.100.1 test run's disk exhaustion was resolved by removing generated
  target directories and rerunning with one target directory, `CARGO_INCREMENTAL=0`,
  and the documented linker flags. The rerun passed 1,298/0 across 159 suites.

These environment recoveries are separate from the authorized lint fix above;
neither is a claim of broader source remediation.

## 15. Unresolved and Deferred Issues

### Major unresolved items and release gates

The former Rust 1.100.1 CI/Clippy blocker is **resolved** at `c343051` by the
focused fix and the observed green runs `51791965508`/`51791971199`; it is not
listed as an unresolved item below. Every other row preserves the description,
severity, impact, why it remains unresolved, workaround, owner/next action, and
its downstream Phase 12/release boundary.

| Item | Severity | Impact / why unresolved | Workaround, owner / next action, and downstream gate |
|---|---|---|---|
| Retained Core ownership debt | High | Semantic/agent writes can expose double-free/leak/ownership paths; P0.1/P0.2/P0.3/P1.1 and related fences are not universally closed | Keep `AGT_CORE_WRITE_GATED`, T3, E0920/E0601/E0603 and related refusals. **Core owner:** separate ADR/allowlist, sanitizer and exact-drop evidence. **Phase 12: yes before expanding writes/release** |
| Wasmtime/WASI 0.3 unavailable | High capability limitation | No audited Component execution; adapter remains `designed`; offline builds cannot vendor it | Fail closed with `E0846`, false runtime/execution flags; use only the labeled Core Wasm reference sandbox. **Plugin/runtime owner:** dedicated packaging/MSRV/license ADR before execution. **Release gate for WASI claim: yes** |
| `OQ-PLG-02` secondary OS sandbox | High security hardening | Landlock/seccomp-bpf/non-root layering is absent | Capability broker and linear-memory isolation are the current boundary. **Security owner:** Phase 12 design/test. **Phase 12 hardening gate: yes** |
| Stage D2 DAP and Stage P2 heap/UI profilers | Medium deferred capability | No native Nexa DAP/variable inspection or heap/UI profiler; unsupported modes must not be advertised | `E0847` and honest false flags. **LSP/runtime owners:** Phase 12 LLVM/DWARF and profiler design. **Phase 12 feature gate: yes** |
| Whole-file comment-preserving `nexa fmt` (`OQ-EDT-01`) | Medium | Whole-file AST formatting still drops comments; localized editing is safe but not a whole-file formatter fix | Use `nexa-edit::format_affected_region`; do not invoke whole-file formatter on commented files. **Format owner:** separate implementation/freeze decision. **Phase 12: yes for formatting claims** |
| Ownership-aware extraction (`OQ-EDT-02`) | High for affected edits | Multi-return borrow origins and ownership-sensitive extraction remain gated | Fail closed with `AGT_CORE_WRITE_GATED`. **Core/edit owners:** after Core debt closure. **Phase 12: yes for those operations** |
| Local-only package/registry trust (`OQ-PKG-02`, `OQ-REG-01/02`) | Medium | Optional-dependency lock policy, trust-root governance, and namespace policy are undecided; no public registry exists | Use local `file://`/loopback fixtures only. **Package/registry owners:** explicit authorization and design before any service. **Public release gate: yes** |
| Compatibility grammar/sema scope (`OQ-CMP-01/02`) | Medium | Deprecated scanning is outside frozen sema; exact SemVer grammar is not unified | Read-only/package-level checks and bounded T1 migrations only. **Compat/Core owners:** freeze-lift or grammar ADR. **Phase 12: yes for broader compatibility claims** |
| LSP warm index/DAP (`OQ-LSP-01/02`) | Medium | Stateless L1 is available; warm incremental index and native DAP are not delivered | Use bounded stdio LSP; D2 returns `E0847`. **LSP/backend owners:** benchmark/backend ADR. **Phase 12: yes for those capabilities** |
| Inherited UI/preview limitations | High for UI fidelity | No native host pixel renderer; vector/TUI/text previews only; keyed-list E0913, TextField semantics sync, pending Nexa future, `Handler::new_async`, transitions/nav/anim gaps, SVG-only screenshots, read-only Studio prototype remain | Preserve `KNOWN_LIMITATIONS.md`; no native-pixel/PNG/full-preview claim. **UI/preview owners:** separate authorized workstreams. **Phase 12 UI/release gate: yes** |
| Documentation and lockfile drift | Medium release hygiene | Stale banners, conflicting OQ status wording, missing 11E counts, lockfile format churn, and whitespace findings | Use this report as the audit record; do not silently rewrite history. **Docs/toolchain owners:** reconcile with observed evidence. **Release documentation gate: yes** |

### Preserved OPEN-question register

This is a preservation register, not a new adjudication. Phase 11 did not close
these questions. Where an older source says resolved but the Phase 11 plan or a
later report says OPEN, the conflict is listed in §13 rather than silently
resolved.

| Family / IDs | Preserved meaning and current boundary | Owner / next action |
|---|---|---|
| `OQ-UI-16`, `OQ-UI-21`, `OQ-UI-22`, `OQ-UI-23` (and inherited `OQ-UI-20`) | Erased-closure native ABI, `ui::run` contract, inspector transport/authorization, arbitrary fixture encoding/per-instance selectors, and first-class async-state syntax remain unresolved for the Phase 11 boundary | UI language/Core/Studio owners; reconcile source status, then decide through the appropriate frozen-stage ADR. These block native UI/inspector claims, not independent read-only agent work |
| Inherited `UI_LANGUAGE.md §12` source-open rows: `OQ-UI-1`, `OQ-UI-2`, `OQ-UI-3`, `OQ-UI-4`, `OQ-UI-5`, `OQ-UI-6`, `OQ-UI-8`, `OQ-UI-9`, `OQ-UI-12`, `OQ-UI-13`, `OQ-UI-14`, `OQ-UI-16`, `OQ-UI-17` | The source register's OPEN items are preserved for owner review; later documents may resolve individual rows, so no new status is inferred | UI language owner; reconcile the register and record any resolution explicitly |
| `OQ-PRV-01`, `OQ-PRV-02`, `OQ-PRV-03`, `OQ-PRV-04` | Screenshot provenance/raster policy, preview state mutation, hot reload, and native-preview default grants remain OPEN | Preview/security owners; decide with approval/audit and capability design before mutation/native grants |
| `OQ-LAY-03`, `OQ-LAY-04`, `OQ-LAY-06`, `OQ-LAY-07`, `OQ-LAY-08`, `OQ-LAY-10`, `OQ-LAY-11`, `OQ-LAY-12`, `OQ-LAY-13`, `OQ-LAY-14` | Layout spacer/flex, scrolling, text metrics, intrinsic sizes/touch targets, responsive layout, invalid values/diagnostics, component roots, and stable identity remain open per `LAYOUT_ENGINE.md`; the Phase 11 plan preserves `OQ-LAY-*` | Layout owner; resolve in the layout increment with frozen-stage approval where required |
| `OQ-RND-04`, `OQ-RND-05`, `OQ-RND-07`, `OQ-RND-10` | Native leaf set, TextField value synchronization, scroll-offset ownership, and image asset resolution remain open; later resolved RND rows are not reclassified | Renderer/UI owners; resolve with 9B/9G/9E work and verification |
| `OQ-TXT-03`, `OQ-TXT-04`, `OQ-TXT-05` (the preserved `OQ-TXT-*` family) | Emoji/CJK bundling, NFC normalization, and language-sensitive shaping remain open; TXT-01/02 have separate recorded resolutions | Typography/i18n owners; decide font stack, normalization, and language input with size/parity evidence |
| `OQ-GFX-01`, `OQ-GFX-02`, `OQ-GFX-03`, `OQ-GFX-04` (with `OQ-GFX-02` and `OQ-GFX-03` explicitly preserved by Phase 11) | Source styling, custom themes, image assets, and advanced display-list primitives remain deferred/open | Graphics/assets owners; require validated formats and frozen-stage approval before implementation |
| `OQ-NAV-01`, `OQ-NAV-02`, `OQ-NAV-03`, `OQ-NAV-04`, `OQ-NAV-05`, `OQ-NAV-06` | Root back behavior, route API syntax, covered-route tasks, focus restoration, transition input, and stack/memory limits remain open | Navigation/UI owners; resolve with 9F/9G and host policy |
| `OQ-ANI-01`, `OQ-ANI-02`, `OQ-ANI-03`, `OQ-ANI-04` | Easing rounding, interrupted transitions, display-list transform/opacity commands, and reduced-motion behavior remain open | Animation/UI owners; resolve with 9D/9E/9F and cross-host tests |
| `OQ-A11Y-03`, `OQ-A11Y-04`, `OQ-A11Y-05` (with `OQ-A11Y-05` explicitly preserved) | Focus restoration, locale formatting, and device-verified accessibility behavior remain open; A11Y-01/02 are recorded as not-MVP-4 decisions, not silently reopened | QA/UI/i18n owners; run TalkBack/device/API evidence and localization design |
| `OQ-AGT-01`, `OQ-AGT-02`, `OQ-AGT-03` | Warm private socket/query sharing, stable symbol identity, and unsaved-buffer/transaction pre-image interaction remain open; current `AGENT_API.md` wording differs from the 11A table for `OQ-AGT-02` and `OQ-AGT-03` | Agent/LSP owners; benchmark and reconcile the register before protocol changes |
| `OQ-REC-01`, `OQ-REC-02` | Transaction snapshot retention/GC/tracking and intra-package partial `SemanticModel` isolation remain open | Recovery/Core owners; define policy or a read-only facade/freeze-lift ADR; do not edit frozen sema silently |
| `OQ-EDT-01`, `OQ-EDT-02` | Whole-file comment preservation and ownership-aware extraction remain open | Format/Core owners; separate implementation and freeze decisions |
| `OQ-LSP-01`, `OQ-LSP-02` | Warm incremental query index and native DAP timing remain open | LSP/backend owners; benchmark and Phase 12 backend review |
| `OQ-PKG-01`, `OQ-PKG-02` | `OQ-PKG-02` optional-dependency locking remains OPEN. `OQ-PKG-01` has a formal clean-room license review record, but older normative tables still label it OPEN; no status is silently chosen here | Package/license owners; reconcile the record/status and decide universal versus active-closure locking |
| `OQ-REG-01`, `OQ-REG-02` | Public-registry trust-root governance and namespace policy remain OPEN; no public service is authorized | Registry/ecosystem owners; separate explicit authorization before any service |
| `OQ-CMP-01`, `OQ-CMP-02` | Frozen-sema deprecated lint scope and exact SemVer range grammar remain OPEN | Compatibility/Core owners; freeze-lift or grammar ADR |
| `OQ-PLG-01`, `OQ-PLG-02` | The `OQ-PLG-01` feasibility/packaging review exists, but Wasmtime execution is still unavailable and older tables retain the question; `OQ-PLG-02` OS sandboxing remains OPEN | Plugin/security owners; dedicated engine packaging/MSRV/license ADR and secondary-sandbox design |
| `OQ-ALLOC-01` | Heap allocation profiling is deferred; `nexa profile heap` returns `E0847`, exit 1; this ID also lacks an authoritative register entry. Medium deferred capability; Phase 12 feature gate for heap profiling remains | Runtime profiler owner; reconcile the authoritative register entry, then design an opt-in allocation hook and verification before advertising heap profiling |

For compact cross-reference, the preserved UI set is `OQ-UI-16/21/22/23` and
the preview set is `OQ-PRV-01..04`; the full IDs above are authoritative for
this audit.

### Inherited limitations that remain in force

- `docs/release/KNOWN_LIMITATIONS.md` Phase 09/10/10.5 limitations are retained,
  including the Core-debt gates, preview subset/E0913 restrictions, TextField
  semantics, async/pending-future boundaries, UI navigation/animation limits,
  SVG-only output, and Studio's read-only prototype boundary.
- `docs/compiler/CORE_DEBT_PLAN.md` remains a design/ordering inventory, not
  blanket implementation authorization. Completed bounded 10.5 items do not imply
  universal ownership, reassignment, clone, async, or State support.
- All six plugin residual risks in `docs/tooling/PLUGIN_SECURITY.md` §3.2 are
  preserved in §12, including the distinction between broker bugs, output
  poisoning, supply-chain compromise, side channels, underlying OS/Wasmtime
  bugs, and confused-deputy escalation.
- Default `nexa build` remains `--repair=off`; partial builds never release or
  poison production CAS. No public registry, unsupported DAP/profiler, or
  Wasmtime/WASI 0.3 capability is advertised.

## 16. Incomplete or Experimental Features

| Feature / claim | Audit classification | Honest boundary |
|---|---|---|
| Agent API v1 | Implemented; limitations remain | Stdio/read-only default and gated writes exist; warm socket, stable-id policy, and buffer synchronization remain open |
| Semantic editing | Implemented for bounded localized operations | Whole-file `nexa fmt` comment preservation is deferred; ownership-sensitive extraction is gated |
| NACR Stages A–E | Implemented safe subset | Intra-package partial semantic models and transaction GC policy remain deferred/open |
| Package manager and lockfile v2 | Implemented for local/offline use | No public registry/remote publishing; optional dependency lock policy remains open |
| Registry protocol | Implemented as local design/conformance harness | No public registry service or trust root is operated; `OQ-REG-01/02` remain open |
| Compatibility and migration | Implemented with bounded T1 scope | Heuristic T2 is advisory; T3/Core fences are blocked; grammar/sema questions remain open |
| LSP/Studio L3 | Implemented staged stdio/read-only surfaces | Warm index remains open; browser mutation and cross-process inspector transport are not delivered |
| Debug map/status and build/CPU profiling | Implemented honest D1/P1 surfaces | D2 DAP and P2 heap/UI profilers are deferred with `E0847`; no native variable/heap/UI inspection claim |
| Plugin security host | Implemented offline/reference scope | Wasmtime/WASI 0.3 execution is unavailable and fails closed; adapter verification remains `designed`; OS secondary sandboxing is open |
| Native UI renderer/full preview | **Blocked/deferred inherited scope** | No native host pixel renderer or PNG screenshot claim; vector/TUI/text and documented subset limitations remain |
| Android/platform verification | Not freshly verified in 11H | Manual Android CI was skipped; prior platform reports are not substituted for a fresh run |
| Required documentation | Present with substantive content; documentation drift remains | Stale status banners and conflicting OQ wording are listed in §13/§15 and must be reconciled before release documentation sign-off |

## 17. Technical Debt

The Rust 1.100.1 CI/Clippy blocker is no longer debt: it was fixed only in
`c343051` and verified by the observed green runs in §10. Priority order for the
next authorized work, without starting it here:

1. **P0 — Core soundness debt:** resolve ADR-0034 P0.1/P0.2/P0.3 and path/move
   cleanup with cross-stage allowlists, ASan/UBSan/LSan, exact-drop checks, and
   explicit frozen-stage approval. Retain all current fences until evidence exists.
2. **P1 — Release evidence hygiene:** reconcile 11E/11F counts, stale docs, OQ
   status conflicts (including the missing authoritative `OQ-ALLOC-01` register
   entry), and Cargo lockfile format with observed logs; do not invent counts or
   rewrite history.
3. **P1 — Plugin execution and sandbox hardening:** a dedicated Wasmtime/WASI
   packaging/MSRV/license decision and `OQ-PLG-02` secondary-sandbox design;
   preserve fail-closed behavior until then.
4. **P2 — Deferred tooling/UI capabilities:** D2 DAP, P2 heap/UI profilers, warm
   LSP index, whole-file lossless formatting, native pixel rendering, and the
   inherited preview/navigation/animation limitations.

No debt is hidden by the fresh green test totals; those totals do not prove
Core soundness, platform coverage, or production readiness.

## 18. Compatibility Matrix

| Surface | Verified/observed state | Limitation |
|---|---|---|
| Post-fix Rust 1.97.0 / x86_64 Linux | Tests 1,228/0/123; scoped fmt and affected/workspace Clippy pass | No rustdoc in local wheel; no Android claim |
| Post-fix Rust 1.100.1 / x86_64 Linux | Tests 1,232/0/156 `nexa*` and 1,298/0/159 full; rustdoc available | Local wheel lacks rustfmt/Clippy; Rust 1.100.1 Clippy/fmt are observed in CI instead |
| GitHub Nexa CI at fix head `c343051` | Runs `51791965508` and `51791971199` SUCCESS; Docs, MSRV, interop, and OQ-1 Rust 1.100.1 passed; PR OPEN/MERGEABLE | Android manual jobs skipped; historical failures at `c3be097`/`cddf8dd` are retained in §10 |
| Compact/Pro language surfaces | Edit tests cover parity and source preservation | Whole-file formatting and some ownership-sensitive operations remain deferred |
| `c-abi` / `x86_64-unknown-linux-gnu` | Documented `verified` tier in the compatibility registry | This is not a fresh all-platform certification |
| `python-embedded` | `experimental` | Not reported as verified-compatible |
| `android-jni`, `flutter`, `kotlin-jvm`, `react-native`, `wasm-plugin-host` | `designed` | Never reported as verified-compatible; wasm host lacks WASI 0.3 execution |
| Non-host target triples | Experimental/planned according to the compatibility documents | No fresh Windows/macOS/Android verification; Android manual CI skipped |
| Core Wasm 1.0 reference sandbox | Pure-Rust reference broker tests pass | Not a substitute for Wasmtime/WASI 0.3 Component execution |
| WASI 0.3 / `wasm32-wasip2` | **Unavailable / fail closed** | `wasmtime_runtime_available: false`; `wasi03_component_execution: false` |
| Flutter/Kotlin comparison | **Not evaluated** | No “better than” claim is supported or made |

## 19. Reproduction Instructions

### Toolchain provisioning

The successful 11H provisioning used the PyPI recipes documented in
`docs/tooling/SANDBOX_RUST_SETUP.md` (with the repository's scoped-fmt rule
taking precedence over that older document's example):

```bash
# Rust 1.97.0 (the installed package set included arena-rust-toolchain[all]==1.97.0
# and its data1/data2/data3 wheels plus zstandard).
python3 -m pip install --target /tmp/arena-rust-197/py \
  'arena-rust-toolchain[all]==1.97.0' zstandard
# Combine the wheel payloads, zstd-decompress, and tar-extract as described in
# SANDBOX_RUST_SETUP.md §1; binaries were verified at:
export PATH=/tmp/arena-rust-197/prefix/bin:$PATH
export CARGO_HOME=/tmp/cargo-home-197
export CARGO_TARGET_DIR=/tmp/nexa-target-197
rustc --version && cargo --version && rustfmt --version && cargo clippy --version

# Rust 1.100.1 (rustc-bin, rustc-bin-driver, rustc-bin-llvm == 1.100.1).
python3 -m pip install --target /tmp/rust-100-inst/rust \
  rustc-bin==1.100.1 rustc-bin-driver==1.100.1 rustc-bin-llvm==1.100.1
export PYTHONPATH=/tmp/rust-100-inst/rust
export PATH=/tmp/rust-100-inst/rust/bin:$PATH
export CARGO_HOME=/tmp/cargo-home-100
export CARGO_TARGET_DIR=/tmp/nexa-target-100
export CARGO_INCREMENTAL=0
export RUSTFLAGS='-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd'
export RUSTDOCFLAGS='-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd'
rustc --version && cargo --version && rustdoc --version
```

Do not run `cargo fmt --all`. The 1.100.1 wheel set used for local tests has no
rustfmt/Clippy; use Rust 1.97.0 for local scoped fmt/Clippy and observe the
Rust 1.100.1 Clippy result in CI rather than claiming it locally.

### Build, test, and audit commands

```bash
cd /home/user/Nexa
git status --short --branch
git rev-parse HEAD origin/arena/74fa198f-nexa

# Rust 1.97.0 (with the exports above).
cargo test --offline --locked --workspace --lib --tests --no-fail-fast
cargo clippy --offline --locked -p nexa-build --all-targets -- -D warnings
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo clippy --offline --locked -p nexa --features plugins --all-targets -- -D warnings
cargo test --offline --locked -p nexa --features plugins --test plugin_cli

# Scoped formatting (33 non-frozen, non-vendored packages; never --all).
cargo fmt -p nexa -p nexa-adapter -p nexa-agent -p nexa-ast -p nexa-async \
  -p nexa-bench -p nexa-build -p nexa-cbind -p nexa-codegen -p nexa-codegen-c \
  -p nexa-db -p nexa-diag -p nexa-edit -p nexa-ffi -p nexa-format -p nexa-http \
  -p nexa-lexer -p nexa-lsp -p nexa-mir -p nexa-net -p nexa-nidl -p nexa-pkg \
  -p nexa-platform -p nexa-plugin -p nexa-preview -p nexa-recovery \
  -p nexa-runtime-core -p nexa-server -p nexa-source -p nexa-tls -p nexa-token \
  -p nexa-ui -p nexa-ui-android -- --check

# Rust 1.100.1 (with the exports above).
cargo test --offline --locked --workspace --no-fail-fast
cargo test --offline --locked -p nexa --features plugins --test plugin_cli

# Frozen/boundary and dependency checks.
git diff --quiet 2e24431..HEAD -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir
git diff --quiet 2e24431..HEAD -- runtime/nexa-runtime-core/Cargo.toml adapters/wasm-plugin-host/adapter.toml
cargo tree --offline -p nexa-runtime-core
cargo tree --offline -p nexa-build
cargo tree --offline -p nexa
! grep -i wasmtime Cargo.lock

# Observed CI/PR evidence.
gh pr view 46 --json number,state,mergeable,headRefOid,statusCheckRollup,url
gh pr checks 46
gh run list --branch arena/74fa198f-nexa --limit 12
gh run view 51791965508 --json databaseId,status,conclusion,headSha,event,url
gh run view 51791971199 --json databaseId,status,conclusion,headSha,event,url
```

For the current fix-head results, inspect runs `51791965508` and `51791971199`.
For the historical exact CI diagnostic, inspect commit check-run annotations for
jobs `160080687858` and `160080676195` (and the initial-report jobs in §10);
failed-log retrieval through the CLI returned `EOF` in this sandbox. No public
registry or non-loopback test server is needed for these commands.

## 20. Next Phase Handoff

- **Required inputs:** this report; `reports/PHASE_11_11A_DESIGN_REPORT.md`
  through `reports/PHASE_11_11G_REPORT.md`; `docs/architecture/PHASE_11_PLAN.md`;
  `docs/NEXA_MASTER_PROMPTS.md` Part V/§15; ADR-0041–0046; the normative tooling,
  recovery, compatibility, plugin, and limitation documents listed in §5/§7.
- **Completed prerequisites:** normative schemas/ADRs; read-only Agent API;
  bounded NACR; localized editing and approval gates; local package/lockfile/
  registry trust tooling; staged LSP/debug/profiler surfaces; optional plugin
  broker/reference sandbox; frozen-front-end and minimal-dependency boundaries;
  the focused lint fix and green fix-head Rust 1.97.0/1.100.1 CI evidence.
- **Missing prerequisites for dependent downstream work:** exact 11E final
  counts and 11F ledger reconciliation; Core ownership closure; Wasmtime/WASI
  packaging decision; D2/P2 capabilities; native renderer and inherited
  UI/preview work; documentation/OQ/lockfile reconciliation. The former CI
  blocker is not missing.
- **Risks:** green fix-head CI does not prove Core soundness, production
  readiness, or platform coverage. Core debts remain safety-relevant; plugin
  sandboxing is not a complete security boundary; local registry tests do not
  authorize a public service; fresh host tests and skipped Android jobs do not
  prove Android or other platform support.
- **Recommended first tasks (not started here):**
  1. Reconcile report counts, stale documentation, OQ status conflicts (including
     the missing authoritative `OQ-ALLOC-01` register entry), and lockfile
     normalization with observed evidence.
  2. Schedule Core ownership/sanitizer work before expanding semantic/agent
     writes, followed by the explicitly deferred plugin/DAP/profiler/UI tracks.
  3. Only after the applicable gates are independently proven safe may Phase 12
     begin; independent work must respect the dependency graph and this report's
     boundaries.
- **Files the next agent must read:** `reports/PHASE_11_REPORT.md`,
  `docs/release/KNOWN_LIMITATIONS.md`, `docs/compiler/CORE_DEBT_PLAN.md`,
  `docs/decisions/ADR-0034-core-ownership-debt-before-semantic-editing.md`,
  `docs/tooling/PLUGIN_SECURITY.md`, `docs/release/WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`,
  `docs/tooling/REGISTRY_SECURITY.md`, and the 11E/11F/11G reports.
- **Phase 12 status:** **not started**. Phase 11 is
  `PASSED_WITH_DOCUMENTED_LIMITATIONS`; this is not a production-release or
  blanket Phase 12 authorization. No public registry, production partial build,
  unsupported debugger/profiler, or Wasmtime/WASI 0.3 capability is authorized
  by this handoff.

## 21. Final Honest Assessment

**What actually works:** the audited Phase 11 implementation contains structured
versioned Agent APIs, tested source-preserving edits, reversible/audited syntax
recovery, approval and Core gates, isolated partial-build states, local package
integrity/trust tooling, staged LSP/debug/profiler surfaces, and permissioned
plugin security/reference-sandbox capabilities. Post-fix Rust 1.97.0 and Rust
1.100.1 test runs match the required counts exactly, with zero failures. The
focused lint fix at `c343051` is green in observed push run `51791965508` and
pull-request run `51791971199`, including Rust 1.100.1 Clippy, tests, doctests,
and CLI smoke. Phase 11's verdict is
`PASSED_WITH_DOCUMENTED_LIMITATIONS`.

**What does not work or is not claimed:** Wasmtime/WASI 0.3 execution is
unavailable and fails closed; no public registry exists; Core ownership debt
and its safety gates remain; D2 DAP and P2 heap/UI profilers are deferred;
whole-file comment-preserving formatting, native DAP/variable inspection, native
host pixel rendering, PNG screenshots, and several inherited UI/preview
capabilities are not delivered. Android was not freshly verified. Historical
report gaps, stale documentation banners, conflicting OQ statuses, the missing
authoritative `OQ-ALLOC-01` register entry, and lockfile format churn remain
explicit follow-up items.

**Comparative-claim statement:** no “better than Flutter/Kotlin” claim is made;
there is no evidence in this audit supporting such a claim.

**What must happen next:** the Rust 1.100.1 CI blocker is resolved; reconcile
the documented evidence/hygiene issues, preserve all OPEN questions and safety
gates, and satisfy the applicable Phase 12 release gates before advancing.
This re-audit is a separate documentation commit whose post-push CI must be
observed rather than pre-claimed. No Phase 12 work was started.
