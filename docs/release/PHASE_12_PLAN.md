# Phase 12 Plan — Hardening, Security, Performance, Compatibility, and Release Gates

> **Document status:** Phase 12A planning only (2026-12-25). Normative plan for opening Phase 12 under `docs/NEXA_MASTER_PROMPTS.md` Phase 12 (Workstreams 1–12 and acceptance criteria) and Contract Part I §2, §3, §11, §12, §14, §15 and Part VI.
> **Report:** `reports/PHASE_12_12A_PLAN_REPORT.md`.
> **Scope of this document:** sub-milestones 12B–12H, their gates, dependencies, external resources, honest unverifiability, and release-readiness decision criteria. It does **not** start any sub-milestone, run any Phase 12 audit, resolve any OPEN question, change any ADR, or authorize any release.
> **Release claim:** **none.** No release candidate exists. Phase 12 is `INCOMPLETE` (planning only).

---

## 0. How to read this plan

- **Status vocabulary** is Contract §3 / §15: *Implemented*, *Partially implemented*, *Prototype*, *Mocked*, *Planned*, *Unsupported*, *Blocked*; phase statuses `PASSED`, `PASSED_WITH_DOCUMENTED_LIMITATIONS`, `INCOMPLETE`, `BLOCKED`.
- **Gate classes** used for every open item in this plan:

| Class | Meaning | May a release candidate (RC) ship with it open? |
|---|---|---|
| **RC-BLOCKER** | Unsafe, silently wrong, or unverifiable behavior that the RC would otherwise expose or claim. | **No.** Closed with evidence, or the claim/surface that depends on it is removed from the RC by an explicit owner decision (§5.3). |
| **RC-REMEDIATE** | A Phase 12 deliverable or evidence item that must exist before any RC is declared. | **No**, but it does not by itself imply a product defect. |
| **RC-LIMITATION** | A documented, bounded, fail-closed boundary. | **Yes**, only if: (a) the capability is excluded from the RC's supported-claims matrix; (b) the fail-closed behavior is tested; (c) an owner and next action are recorded; (d) it appears in `docs/release/KNOWN_LIMITATIONS.md`. |
| **UNVERIFIABLE-HERE** | Cannot be observed in this sandbox (§6). | Depends on the claim: any claim that depends on it is RC-BLOCKER until verified elsewhere or removed. |

- **Ownership:** the release owner (Contract §1 role) makes accept/remove decisions. This plan *proposes* classes; it does not adjudicate them. Items marked **PD-n** (§8) need an explicit owner decision.

---

## 1. Verified baseline entering Phase 12

Verified in the 12A session (commands and raw logs are in the report §8/§9):

| Item | Observed |
|---|---|
| Branch / base | `arena/a02de3bf-nexa` at `de983124feb589372aeb9ccb92313c415a31bbbf` (`main`, merge of PR #46). Working tree clean. |
| PR #46 | **MERGED** into `main`. Its Phase 11 fix commits `c343051…`, `c3be097…`, `cddf8dd…` are ancestors of HEAD (history was fetched with `git fetch --unshallow`; the clone was shallow). |
| `main` CI at base | Nexa CI push run `51797953069` (headSha `de983124`) **SUCCESS**: Docs/Links/Spikes, MSRV 1.97.0 fmt/Clippy/tests, OQ-1 Rust 1.100.1 gate, Interop — all success. OQ-3 Android Experiment 9A **skipped** (manual). |
| Android emulator CI | `Android 9G Integration` push run `51644164709` at `2e24431` **SUCCESS** (API 26/30/31/35 x86_64 emulator jobs and APK build). This is emulator evidence at an older head, not a physical device and not the base commit. |
| Rust 1.97.0 workspace baseline | `cargo test --workspace --lib --tests --offline --locked` → **1,228 passed / 0 failed / 123 suites**. Matches Phase 11 exactly. |
| Rust 1.100.1 full workspace baseline | `cargo test --workspace --offline --locked` → **1,298 passed / 0 failed / 159 suites** (123 non-doc + 36 doctest). `nexa*` doctest subset: 33 suites / 4 passed → **156 suites / 1,232 passed**. Matches Phase 11 exactly. |
| Baseline anomaly (explained, not a code mismatch) | The first 1.100.1 attempt failed one doctest (`runtime/nexa-async/src/lib.rs` line 54) with `the self-contained linker was requested, but it wasn't found`. Cause: the sandbox linker override was set in `RUSTFLAGS` only, and rustdoc's doctest compiles need `RUSTDOCFLAGS` too. With `RUSTDOCFLAGS` set, the counts above match exactly. This environment note is missing from `docs/tooling/SANDBOX_RUST_SETUP.md` (→ 12B). |
| Frozen front-end | `compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir`: **no diff** since `2e24431`. Unchanged in 12A. |
| `Cargo.lock` | 53 `[[package]]` entries, **0** `source =` lines (no registry-sourced crates). Format churn vs base: base header `version = 4` is absent at HEAD (Phase 11 finding, still open → 12C). |
| Toolchain provisioning | Rust 1.97.0 (`rustc 1.97.0 (2d8144b78 2026-07-07)`) and 1.100.1 (`rustc 1.100.1 (20ddd0171 2026-11-25)`, rustdoc present) provisioned from PyPI wheels per `docs/tooling/SANDBOX_RUST_SETUP.md`. Neither is installed in the repo. |
| Sandbox capacity | 2 vCPU, ~3.9 GiB RAM, Linux 6.1 x86_64, no `/dev/kvm`, 21 GB disk. A full 1.97.0 test build reached ~8.7 GB of `/tmp` artifacts and exhausted the disk once (environment-only; cleared by removing scratch build dirs outside the repo). |

### 1.1 Preconditions that were **not** present as the prompts assumed

| Assumed by the Phase 12A brief | Actual state | Handling |
|---|---|---|
| `reports/PHASE_10_5_REPORT.md` exists (Core Debt Resolution closure) | **Missing.** Closure evidence is distributed across `reports/PHASE_10_5{B,C,D,E,F,G,H,J}_REPORT.md`, `docs/compiler/CORE_DEBT_PLAN.md` §2/§8, and `docs/release/KNOWN_LIMITATIONS.md`. | Not fabricated. Cited by the actual files. Reference cleanup → 12B. |
| `docs/release/SUPPORTED_FEATURES.md` and `docs/release/COMPATIBILITY_MATRIX.md` exist "if exists" | **Missing.** | Required outputs of 12G/12H (Master Phase 12). |
| Master Phase 12 required outputs | Only `docs/release/KNOWN_LIMITATIONS.md` exists. **Missing:** `RELEASE_READINESS.md`, `SUPPORTED_FEATURES.md`, `SECURITY_REVIEW.md`, `PERFORMANCE_REPORT.md`, `COMPATIBILITY_MATRIX.md`, `REPRODUCIBLE_BUILDS.md`, `reports/PHASE_12_REPORT.md`. | RC-REMEDIATE (12G/12H). |
| Release-gate workflows (Master W11) | `.github/workflows/` has `ci.yml` and `android-9g.yml` only. No release workflow, no `cargo audit`/`cargo deny`, no SBOM, no checksum, no sanitizer job, no fuzz job, no reproducibility job. | RC-REMEDIATE (12C). |

---

## 2. Current verified state against the twelve Phase 12 workstreams

Status: **Implemented** = real code exists and tests cover its stated scope; **Partial** = some behavior verified, gaps listed; **Not started** = no Phase 12 evidence.

| WS | Workstream (Master Phase 12) | Current state (Phase 11 + 12A verification) | Status |
|---|---|---|---|
| 1 | Feature and claim audit | Phase 11 §16 classifies major features. No Phase 12 per-feature classification. **Verified claim-vs-behavior defect:** `nexa fmt <file>` exits 0 with no warning and **deletes all comments** (reproduced in 12A on a 5-line sample; the file is a `/tmp` scratch copy, not a repo file). Phase 11 records the same behavior as OQ-EDT-01 at "Medium". | Partial; defect open |
| 2 | Full test strategy | Unit/integration/CLI/e2e suites green at baseline (§1). Not run in Phase 11 or 12A: fuzz, sanitizer matrix, cross-platform, mobile device, security tools, performance. | Partial |
| 3 | Compiler correctness | Frozen front end unchanged. Core ownership debts (P0.1 enum match, P0.2 owned event, P0.3 one-shot closure, P1.1 partial moves) remain fenced; ADR-0034/0035/0036/0037 are accepted for narrow slices only. Determinism (NFR-COR-03) not re-verified. | Partial |
| 4 | Runtime and backend reliability | Runtime/HTTP/TLS/DB crates exist with unit/integration tests. No load, chaos, or leak-soak evidence in Phase 11. | Partial / not started |
| 5 | UI and mobile quality | Emulator-only Android CI at older head; no physical device; native pixel renderer absent (Phase 10 U1). Preview is TUI/SVG only. | Partial; mostly unverifiable here |
| 6 | Security audit | Phase 11 §12 lists six plugin/residual risks with dispositions. No Phase 12 security review. 87 textual `unsafe {` occurrences and 1 `unsafe fn` in `compiler/`, `runtime/`, `backend/`, `tools/` `.rs` files (grep count, not audited); 18 library crates with `src/lib.rs` lack `#![forbid(unsafe_code)]`. Workflow hygiene: `ci.yml` declares `permissions: contents: read`; `android-9g.yml` declares no `permissions:`; `dtolnay/rust-toolchain@master` is an unpinned mutable ref. `nexa-tls` links system OpenSSL 3 and `nexa-db` links system SQLite (build-script output). | Not started (Phase 12 review); findings present |
| 7 | Performance audit | Phase 05 baseline (`benchmarks/results/phase05_baseline.json`, 2026-12-16, commit `32685b4`, Xeon, c11 backend). Phase 10.5j UI runtime (host-only). No Phase 12 run. | Partial (old data) |
| 8 | Low-resource device verification | No physical device. Master W8 forbids substituting desktop results. | Unverifiable here |
| 9 | Reproducible builds and artifacts | No release artifacts, no checksums, no SBOM, no signing workflow, no independent rebuild. `nexa doctor` reports `SOURCE_DATE_EPOCH` default 0. `Cargo.lock` format churn (Phase 11). | Not started |
| 10 | Documentation and onboarding | Substantial design/spec docs; `docs/guides/` has only `GETTING_STARTED.md`. Stale status banners and OQ-wording conflicts documented in Phase 11 §13. | Partial |
| 11 | GitHub Actions release gates | CI green at base (§1). Missing gates listed in §1.1. No release-protection config inspected (not verifiable from the sandbox). | Partial |
| 12 | Final release decision | No readiness matrix exists. Phase 11 verdict `PASSED_WITH_DOCUMENTED_LIMITATIONS` is for Phase 11 only and explicitly **not** a release or Phase 12 authorization. | Not started |

---

## 3. Phase 12 acceptance criteria mapped to evidence

These are the Master Phase 12 acceptance criteria, Contract §15 and the Global Definition of Done, restated as checkable items. "Met" means observed evidence exists at the base commit; anything else is not met.

| # | Criterion (source) | Current result | Status | Gate class if unmet |
|---|---|---|---|---|
| A1 | All release claims match verified behavior (Master P12 AC-1) | Claim audit not done; `nexa fmt` comment loss contradicts a naive reading of "format". | **Not met** | RC-BLOCKER (until fixed or claim removed) |
| A2 | No unresolved critical/high issue concealed (AC-2) | Phase 11 discloses its High items openly. `nexa fmt` is recorded only as Medium (OQ-EDT-01) despite silent exit-0 data loss → severity needs reclassification (PD-10). | **Partial** | RC-BLOCKER |
| A3 | Required tests pass or are documented blockers (AC-3) | Baseline suites pass (§1). Fuzz, sanitizer matrix, security scans, platform, performance, device suites: **not run**. | **Partial** | RC-REMEDIATE / UNVERIFIABLE-HERE |
| A4 | Security findings have owners and dispositions (AC-4) | Six Phase 11 risks have dispositions. No Phase 12 findings register. `SECURITY_REVIEW.md` absent. | **Partial** | RC-BLOCKER (no P0/P1 without disposition) |
| A5 | Performance data reproducible (AC-5) | Old and host-only data only; no Phase 12 reproducible run. | **Partial** | RC-LIMITATION if no performance claim is made; RC-BLOCKER if one is |
| A6 | Supported platforms and languages listed accurately (AC-6) | CLI `nexa targets` and `nexa adapter list` agree with Phase 11 §18. `COMPATIBILITY_MATRIX.md` absent. Android evidence is emulator-only and older. | **Partial** | RC-REMEDIATE |
| A7 | Release artifacts traceable and checksummed (AC-7) | No artifacts, checksums, SBOM, or provenance. | **Not met** | RC-BLOCKER if any artifact is published; RC-REMEDIATE otherwise |
| A8 | Release decision is evidence-based (AC-8) | No readiness matrix. | **Not met** | RC-REMEDIATE |
| C1 | Contract §2: every discovered defect has a regression test and recorded root cause | `nexa fmt` comment loss not yet root-caused or tested (12A only reproduced it). | **Not met** | RC-BLOCKER until resolved |
| C2 | Contract §11: unsafe and FFI bounded, explicit, documented | Partially documented (Phase 11 §12, ADR-0046 for plugin). Full unsafe inventory not produced. | **Partial** | RC-REMEDIATE |
| C3 | Contract §12: every benchmark report has the full methodology header | Phase 05 and 10.5j outputs carry headers; no Phase 12 report. | **Partial** | RC-REMEDIATE |
| C4 | Contract §15: exactly one primary phase status per report | Applies to each sub-milestone report. | **Met for 12A** (see report) | — |
| R1 | ROADMAP Phase 12 exit: all security P0/P1 findings closed | No Phase 12 P0/P1 list exists. Conflicts with A4 wording (PD-3). | **Not met** | RC-BLOCKER (pending PD-3) |
| R2 | ROADMAP Phase 12 exit: perf benchmarks on recorded hardware profiles | Not run. | **Not met** | RC-REMEDIATE |
| R3 | ROADMAP Phase 12 exit: reproducible independent rebuild verified | Not attempted. Needs a second independent host (UNVERIFIABLE-HERE). | **Not met / unverifiable** | RC-BLOCKER if artifacts are published |
| F1 | Frozen parser/sema/HIR unchanged unless separately approved (ADR-0034, Phase 11 plan §1.2) | No diff since `2e24431`. | **Met** | — |
| F2 | CI green at the planned head | Green at base `de983124` (Nexa CI run `51797953069`). | **Met at base** | — |
| G1 | Global DoD: "a passing build alone is not readiness" | Restated; not satisfied by green tests. | **Not met** (by definition, until §5 is satisfied) | — |

---

## 4. Sub-milestone graph

```text
12A (this plan, docs-only)
  └─► 12B  Claim audit, documentation & evidence reconciliation (docs/tests only)
        ├─► 12C  Build, reproducibility, supply-chain & CI release gates
        │      ├─► 12D  Security audit & fuzzing (uses 12C tooling)
        │      └─► 12F  Performance & low-resource measurement (uses 12C reproducibility)
        ├─► 12E  Compiler/runtime correctness & Core-debt verification
        │         (12E-1 evidence: no frozen edits | 12E-2 fixes: BLOCKED until freeze-lift approval)
        └─► 12G  Platform, UI/mobile & compatibility verification (needs external resources, §6)
                     │
  12D + 12E + 12F + 12G ──► 12H  Release documentation, reproducibility evidence & final RC decision
```

- **12D, 12E, 12F** can run in parallel after 12C provides CI/tooling; 12E-2 is serialized behind an explicit freeze-lift decision.
- **12G** depends on external devices/runners (§6); it may finish as `BLOCKED` for individual platforms without blocking 12H, which must then record those platforms as UNVERIFIABLE and drop their claims.
- **12H** is the only sub-milestone allowed to state an RC decision; it cannot start a release action (§7).

---

## 5. Sub-milestone definitions

Each sub-milestone lists: scope, what must be verified, existing tests/scripts/CI that apply, external resources, what is unverifiable in this environment, and gates. "Existing" means present in the repository at the base commit.

### 5.1 12B — Claim audit, documentation and evidence reconciliation

**Scope (no product behavior change):**

1. **Workstream 1 claim matrix.** Classify every advertised feature from `README.md`, `nexa --help` (`compiler/nexa`), `nexa targets`, `nexa adapter list`, `docs/release/KNOWN_LIMITATIONS.md`, and `docs/tooling/*.md` into the seven Contract §3 categories. Each row: claim text, source location, observed command, observed result, category, correction needed.
2. **Reproduce claim-vs-behavior defects.** Known starting item: `nexa fmt` silently removes comments (12A reproduction: input with a leading `//` comment and an inner `//` comment; `nexa fmt sample.nx` exit 0; both comments removed). Root-cause it, classify it (PD-10), and record whether `docs/tooling/SEMANTIC_EDITING.md` / `docs/compiler/*` promises preservation.
3. **Verify `nexa doctor` statements** that are claims: "Primary verified host target … ASan+UBSan tested" and "reproducible builds default to 0". Each must cite evidence or be reworded.
4. **Documentation reconciliation** (Phase 11 §13/§15 items): stale banners in `docs/compiler/RECOVERY_ENGINE.md`, `docs/specification/COMPATIBILITY_STRATEGY.md`, and the `REGISTRY_SECURITY.md` title; OQ status conflicts for `OQ-UI-16`, `OQ-PKG-01`, `OQ-PLG-01`, `OQ-AGT-02/03`; missing authoritative register entry for `OQ-ALLOC-01`; **two files numbered ADR-0035** (`ADR-0035-core-owned-event-transfer.md`, `ADR-0035-native-pixel-renderer-workstream.md`) — renumbering is a decision (PD-8), not a silent edit.
5. **Missing closure report:** `reports/PHASE_10_5_REPORT.md` does not exist (its absence is already noted in `reports/PHASE_11_11A_DESIGN_REPORT.md`). Future documents must cite the real closure evidence (`PHASE_10_5{B..J}_REPORT.md`, `CORE_DEBT_PLAN.md` §8, `KNOWN_LIMITATIONS.md`). Do not create a fabricated closure report.
6. **Sandbox recipe fix:** add the `RUSTDOCFLAGS` requirement to `docs/tooling/SANDBOX_RUST_SETUP.md` §2 (observed in 12A).
7. **Count reconciliation:** 11E final counts and the 11F ledger (`24ca95e` 1,178/112 vs 1,205/117). Search for original logs; if none exist, record them as **unrecoverable historical gaps**. Do not infer counts.
8. **Hygiene:** `git diff --check` findings in Phase 11 files — scoped cleanup only (never `cargo fmt --all`), and only in files already touched by 12B.

**Verify:** Docs job in `ci.yml` (relative-link and required-doc check, `poc/*.py`); baseline counts from §1 unchanged; `git diff --stat -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` empty; no source edits under `compiler/`, `runtime/`, or `backend/` (12B changes docs, reports, and the sandbox recipe only).

**External resources:** none.
**Unverifiable here:** none material (doc-only).
**Gates:** claim matrix covers every advertised feature in the listed sources; each defect has root cause and disposition; all reconciliation items closed or explicitly recorded as unrecoverable; counts reproduced; frozen diff empty; CI Docs job green on the 12B head.
**Blocks:** 12C–12H (claims must be known before gates are designed).

### 5.2 12C — Build, reproducibility, supply-chain and CI release gates

**Scope:**

1. **Reproducible build check.** Build `nexa` twice from a clean target with identical `SOURCE_DATE_EPOCH`, `--locked`, and path-remapping flags; compare SHA-256 of the binary. Check NFR-COR-03 outputs (AST/HIR/MIR/C/NIDL byte-identical) on the existing `examples/`. Record the prefix-map/absolute-path behavior. Same-host repeat is **not** independent rebuild (R3).
2. **Lockfile normalization** (requires PD-7 authorization): restore a deterministic `Cargo.lock` format, verify under both toolchains with `--locked`, and show that no package name/version/source changed (the base lock was `version = 4`; HEAD has none).
3. **CI gates to add** (each with a pinned, reviewable definition; no secrets in repository files or logs):
   - `cargo audit` / `cargo deny` (advisories, licenses, sources) on the lockfile — CI-only unless the advisory database is reachable (UNVERIFIABLE-HERE).
   - SBOM generation (e.g., `cargo cyclonedx` or `syft`) — CI-only (UNVERIFIABLE-HERE).
   - Checksum manifest (`sha256sum`) for every produced artifact.
   - Sanitizer job: ASan/UBSan/LSan on the C-backend generated-program tests (see 12E) — gcc 12 is present in the sandbox, clang is not.
   - Least privilege: add `permissions:` to `android-9g.yml` (currently none); pin third-party actions to commit SHAs (`dtolnay/rust-toolchain@master` is mutable).
   - Release workflow **design only** (SLSA provenance/Sigstore keyless signing via GitHub OIDC). No signing key, no publish. Creation of an enabled release workflow needs PD-6 authorization.
4. **MSRV/toolchain decision** for any future Wasmtime packaging: latest Wasmtime release requires Rust 1.98.0 > Nexa floor 1.97 (`docs/release/WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`). This is an ADR decision (PD-4), not a 12C edit.

**Verify:** `cargo build --locked` under both toolchains; two-build hash equality; `cargo test` counts unchanged after lockfile normalization; new CI jobs run green on the 12C head (push and PR); `permissions:` present in every workflow; no third-party action referenced by mutable tag.
**Existing:** `ci.yml` jobs (Docs, OQ-1 1.100.1, MSRV 1.97.0, Interop, Android manual); `./examples/interop/c_caller/run.sh`; `nexa audit --deps/--unsafe/--licenses/--permissions` (existing CLI subcommands — coverage to be measured, not assumed).
**External resources:** GitHub-hosted runners (Ubuntu) for new jobs; advisory DB access; SBOM tool installation (crates.io is blocked in the sandbox, so tooling may be installed only through CI).
**Unverifiable here:** `cargo-audit`, `cargo-deny`, `cargo-cyclonedx`, `syft`, `cosign` are not installed and cannot be installed from crates.io; keyless signing requires CI OIDC; independent-host rebuild; macOS/Windows release artifacts.
**Gates:** repro hash match on two builds; lockfile normalized and verified; required CI jobs green; SBOM and checksum produced for the CI artifact; no mutable action refs; no secrets committed.
**Blocks:** 12H release artifacts.

### 5.3 12D — Security audit and fuzzing

**Scope (Master W6; SECURITY_MODEL §5):**

1. **Unsafe inventory.** Enumerate every `unsafe` block, `unsafe fn`, `extern "C"` boundary, and `#![forbid(unsafe_code)]` status per crate (the 12A grep gives counts only: 87 `unsafe {` textual occurrences, 1 `unsafe fn`, 28 `.rs` files with `extern "C"`, 18 lib crates without `forbid`). Classify each block as justified/bounded/unbounded with a reviewer note.
2. **Boundary review:** FFI (`compiler/nexa-ffi`, `compiler/nexa-cbind`, `runtime/nexa-ui-android` JNI bridge), HTTP/net/TLS (`runtime/nexa-http`, `nexa-net`, `nexa-tls` — OpenSSL 3 is linked from system, not vendored; certificate verification defaults must be checked), DB (`nexa-db`, SQLite linked from system), package resolution and archive/tar defenses (`compiler/nexa-pkg`, `docs/tooling/REGISTRY_SECURITY.md`), plugin broker (`compiler/nexa-plugin`, `docs/tooling/PLUGIN_SECURITY.md` §3.2 six risks), agent redaction and write gates (`compiler/nexa-agent`, ADR-0009), secrets handling (expect none; verify), deserialization (JSON/TOML/NIDL), vendored code (`vendor/text-shaper`, `vendor/tinyvec`, `vendor/unicode-*`: licenses and unsafe use).
3. **Fuzzing (ROADMAP Phase 12: lexer, parser, TOML, NIDL, JSON, HTTP).** No fuzz harness exists in the repository. Options: a deterministic in-tree mutation harness runnable on stable 1.97.0/1.100.1 (no new crates.io dependency), or a nightly `cargo-fuzz` job in CI (nightly is not provisioned here). Record iteration counts, corpus, crashes, and minimized reproducers; each crash becomes a regression test (Contract §2).
4. **Findings register** (`docs/release/SECURITY_REVIEW.md`, created in 12H from this register): id, component, severity, impact, disposition (fixed / accepted-with-owner / deferred / out-of-scope), owner, regression evidence. Includes the Phase 11 six risks, `OQ-PLG-02` (no OS secondary sandbox), `OQ-PRV-04` (native-preview grants: confirm not granted by default), and the 12A `nexa fmt` comment-loss finding (routed to 12E/12B with severity recorded).
5. **Workflow security:** `permissions:` least privilege, SHA-pinned actions, no `pull_request_target` misuse, artifact handling (`actions/upload-artifact` contents).

**Verify:** inventory complete for every crate in `Cargo.toml`; each `unsafe` item has a disposition; fuzz harness executed with recorded counts; every crash has a regression test; secret scan over the repository (no credentials committed).
**Existing:** plugin suites `broker_and_sandbox_security` 6/6, `manifest_security` 6/6, `trust_audit_revocation_security` 4/4; `protocol_security` 4/4; `registry_conformance` 4/4; `audit_and_query` 3/3; `nexa audit` CLI.
**External resources:** nightly toolchain or CI runner for `cargo-fuzz` (optional); human security reviewer for independent review (not available here).
**Unverifiable here:** independent external security review; ASan/UBSan at scale without clang; Wasmtime/WASI execution (unavailable — see §6); OS secondary sandbox (Landlock/seccomp, `OQ-PLG-02`) behavior; any formal certification (**none may be claimed**, Master W6).
**Gates:** no unowned finding; no open Critical; every High has a fix with regression test, or an accepted disposition signed by the named owner under PD-3; fuzz results recorded; no certification claim.
**Blocks:** 12H security section; any RC.

### 5.4 12E — Compiler and runtime correctness; Core-debt verification

**12E-1 (evidence only; no frozen-stage edits):**

1. Build the evidence matrix from `docs/compiler/CORE_DEBT_PLAN.md` §5 for P0.1, P0.2, P0.3, P1.1, P1.2/10.5f, P2 (`.clone()` 10.5g), P2 (`State::update` 10.5h). For each item record: currently fenced? closed-with-evidence? reproduced-open?
2. Run the existing sanitizer-instrumented C-backend tests (`compiler/nexa-codegen-c` and the UI test harnesses listed in `KNOWN_LIMITATIONS.md`). Record which tests disable LeakSanitizer (process-lifetime UI arenas) — this is a stated limitation and must be listed exactly, not generalized.
3. Compiler correctness (W3): parser/type/ownership diagnostics negative tests, IR/MIR verifier, codegen determinism, debug information (`nexa debug` D1), incremental cache invalidation (`nexa build` cache), diagnostics format (NFR-MNT-03).
4. Runtime reliability (W4): shutdown, cancellation, timeouts, network failure, DB failure, error propagation, load/leak soak (short bounded runs), graceful degradation. Deadlock detection is not generally available; state that explicitly.

**12E-2 (fixes; BLOCKED until an explicit freeze-lift or ADR authorization per ADR-0034 and `CORE_DEBT_PLAN.md` step 0):** P0.1 enum match, P1.1 partial moves, and any sema/HIR/MIR change. Each fix: regression test, exact-drop counters, ASan/UBSan/LSan evidence, and the full test baseline.

**Verify:** matrix complete; each existing fence still produces its documented diagnostic; leak-soak results recorded with duration and iteration count.
**Existing:** the Phase 09/10/10.5/11 test suites listed in `KNOWN_LIMITATIONS.md` and the generated-C sanitizer tests; `nexa-codegen-c`; `nexa-mir` verifier; `nexa-build` cache tests.
**External resources:** clang/LLVM sanitizers (if gcc sanitizers are insufficient); valgrind (not present).
**Unverifiable here:** clang-based sanitizer matrix (clang absent — gcc 12 sanitizers untested in 12A); valgrind; Windows/macOS sanitizer runs; thread-sanitizer coverage; any claim of universal ownership soundness (none exists).
**Gates:** every Core item classified with evidence; no fence removed without evidence; any unfixed item remains RC-BLOCKER for safe-subset memory-safety claims unless PD-2 removes that claim.
**Blocks:** 12H; any memory-safety claim.

### 5.5 12F — Performance and low-resource measurement

**Scope (Master W7, W8; Contract §12; `docs/specification/PERFORMANCE_TARGETS.md`):**

1. **Re-run existing harnesses** on a recorded hardware profile: `benchmarks/run_phase05_baseline.py` (≥5 warm-up, ≥30 measured), `benchmarks/run_phase06_benchmarks.py`, and `benchmarks/run_phase10_5j.py --repetitions 30 --warmup 5 --iterations 100`. Include the Contract §12 header (hardware/OS, toolchain versions, build profile, workload, method, tool, raw results, baseline, limitations).
2. **Dimensions:** compiler executable size; peak compiler RSS (`os.wait4`); cold and incremental compile times; cache hit rate; runtime startup; interop overhead; UI runtime (host-only); preview generation; HTTP throughput (the Phase 8 `wrk`-style harness is referenced in `PERFORMANCE_TARGETS.md` but is not located in the repository — verify before claiming).
3. **Hardware label.** The sandbox (2 vCPU, ~3.9 GiB RAM, no KVM) is **not** `HW-DEV-STD` (8+ cores, 16–32 GiB). Report it under its own profile label. Do not present it as `HW-DEV-STD` or `HW-DEV-LOW`.
4. **Targets:** `PERFORMANCE_TARGETS.md` numbers are provisional. Each target is marked met, not met, or unmeasured. Do not declare a target met without measurement.
5. **Low-resource (W8):** HW-MOB-LOW requires a physical 3–4 GiB Android device (`PERFORMANCE_TARGETS.md` §2). Not available here. Document as outstanding; do not substitute desktop measurements.
6. **Comparisons:** none unless a fair, documented protocol is defined. Phase 11 made no Flutter/Kotlin claim; keep that.

**Verify:** each benchmark JSON has a complete header; rerun reproduces medians within a documented tolerance (tolerance to be proposed in 12F, not invented now); no comparative claim.
**Existing:** the three harnesses above; `benchmarks/tests` (`python3 -m unittest discover -s benchmarks/tests -v`); `cargo test --offline --locked -p nexa-ui --test phase10_5j_perf_contract`.
**External resources:** a quiet, dedicated runner for repeatable timing (CI runners are shared); optional `HW-DEV-STD`-class machine; physical HW-MOB-LOW device.
**Unverifiable here:** HW-DEV-STD and HW-MOB-LOW measurements; device startup, APK on device, frame jank on device; macOS/Windows benchmarks; reproducibility across hardware.
**Gates:** reproducible command + raw results for every reported number; hardware labels accurate; unmeasured targets explicitly unmeasured; low-resource outcome recorded as outstanding unless a device run exists.
**Blocks:** any performance claim in 12H.

### 5.6 12G — Platform, UI/mobile and compatibility verification

**Scope (Master W5, W10 Android/interop parts; Phase 11 §18 compatibility):**

1. **Platform matrix (from `nexa targets`):** `x86_64-unknown-linux-gnu` = verified (only fresh-verified host); `aarch64-unknown-linux-gnu` = experimental; `x86_64-pc-windows-gnu`/`-msvc`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, `aarch64-linux-android` = planned. Each row must cite a run ID at the RC head or remain labelled as-is.
2. **Android:** re-run the `android-9g.yml` emulator matrix (API 26/30/31/35 x86_64) at the 12G head (push or manual dispatch, requires PD-6); verify the APK build artifact. Physical-device behavior (TalkBack, RTL, Canvas on device, memory/startup on device) remains UNVERIFIABLE-HERE.
3. **Interop:** `ci.yml` Interop job (C, Python, Node) and `examples/interop/c_caller/run.sh`; adapter tiers from `nexa adapter list` (`c-abi` verified; `python-embedded` experimental; `android-jni`, `flutter`, `kotlin-jvm`, `react-native`, `wasm-plugin-host` designed).
4. **UI capability inventory (W5 "document unsupported platform APIs and UI behavior"):** list every UI limitation from `KNOWN_LIMITATIONS.md` (Phase 09/10/10.5 sections) with its owner and the preview-only restriction.
5. **Text/i18n:** RTL and complex scripts (NFR-I18N-01) — `OQ-TXT-03/04/05` open; verify only what the vendored shaper path actually does, on desktop.

**Verify:** matrix rows match `nexa targets` and `nexa adapter list`; every "verified" row has a run ID; `COMPATIBILITY_MATRIX.md` and `SUPPORTED_FEATURES.md` produced in 12H from this evidence.
**Existing:** `ci.yml` Interop/MSRV/OQ-1 jobs; `android-9g.yml` (API 26/30/31/35 emulator jobs; APK build; API 30 "shaped text unsupported" check); `docs/interop/LANGUAGE_SUPPORT_MATRIX.md`; `nexa adapter validate --verify`.
**External resources:** Android emulator runner (KVM-backed hosts are not present in this sandbox; use CI); physical Android device(s) for device claims; macOS runner for Apple targets; Windows runner for Windows targets; iOS device/simulator (none available).
**Unverifiable here:** physical devices, emulator execution here (no KVM), macOS/Windows/iOS, TalkBack, on-device RTL/CJK rendering, OQ-A11Y-05 device verification, NFR-LAY-01 cross-host layout parity (requires iOS and Android hosts).
**Gates:** each platform row labelled verified/experimental/designed/planned with evidence; no platform promoted without a run; unsupported UI APIs documented; `OQ-*` UI families remain LIMITATION unless an owner resolves them through their own process.
**Blocks:** platform/UI claims in 12H.

### 5.7 12H — Release documentation, reproducibility evidence and final RC decision

**Scope (Master W9 outputs, W10, W12):**

1. **Required outputs** (Master "Required outputs"): `docs/release/RELEASE_READINESS.md`, `docs/release/SUPPORTED_FEATURES.md`, `docs/release/KNOWN_LIMITATIONS.md` (updated), `docs/release/SECURITY_REVIEW.md`, `docs/release/PERFORMANCE_REPORT.md`, `docs/release/COMPATIBILITY_MATRIX.md`, `docs/release/REPRODUCIBLE_BUILDS.md`, updated `README.md`, `CHANGELOG.md`, installation guide, `reports/PHASE_12_REPORT.md`.
2. **Onboarding (W10):** installation guide; quick start; language tutorial; Compact/Pro comparison; compiler architecture; runtime documentation; backend tutorial; Android tutorial; interop guide; package management; troubleshooting; FAQ; migration/versioning guide; contribution guide (`CONTRIBUTING.md` exists); security policy (`SECURITY.md` exists). Current `docs/guides/` has only `GETTING_STARTED.md`. Every example is either tested by CI or labelled illustrative.
3. **Release decision** using §7 criteria; produce the Phase 12 status and the RC decision with explicit remaining blockers.
4. **Release artifacts (only if RC is declared and authorized):** checksums, SBOM, provenance, release notes. **No publication is performed by this plan.**

**Verify:** all required outputs exist; every document claim traces to a report section or run ID; examples tested or labelled; checksums match for any artifact; the readiness matrix covers Language, Compiler, Supported targets, Runtime profiles, Interoperability, Backend, UI/mobile, Preview, Studio, Agent API, Package ecosystem, Security, Documentation (Master W12) with Status / Evidence / Limitations / Known issues / Support level / Next action.
**Existing:** `docs/release/KNOWN_LIMITATIONS.md` (952 lines); `CHANGELOG.md`; `README.md`; `CONTRIBUTING.md`; `SECURITY.md`; `LICENSE`.
**External resources:** human release owner (decision and any publication authority).
**Unverifiable here:** third-party reproduction; signing with production identity; actual publication (out of scope for Phase 12 unless separately authorized by the user).
**Gates:** §7 criteria; no unsupported claim in README/CHANGELOG; decision recorded as RC-ready, RC-with-limitations, or NOT READY, with each blocking item named.
**Blocks:** any release action.

---

## 6. External resources and what is unverifiable here

| # | Resource | Needed by | Available in this sandbox? | If unavailable |
|---|---|---|---|---|
| E1 | Physical low-end Android device (HW-MOB-LOW, 3–4 GiB) | 12F, 12G | **No** | Outstanding; no low-resource claim (RC-LIMITATION only if no such claim) |
| E2 | Physical mid/high Android device | 12G | **No** | Device-behavior claims blocked; emulator-only label |
| E3 | Android emulator with KVM | 12G | **No** (`/dev/kvm` absent) | CI emulator runners only (`android-9g.yml`) |
| E4 | macOS runner (Apple targets) | 12C, 12G | **No** | Apple targets remain `planned` |
| E5 | Windows runner | 12C, 12G | **No** | Windows targets remain `planned` |
| E6 | iOS device/simulator | 12G | **No** | iOS parity (NFR-LAY-01) unverified |
| E7 | Wasmtime / WASI 0.3 engine | 12D (and any WASI claim) | **No**: crates.io blocked; latest release MSRV 1.98.0 > floor 1.97 | `E0846` fail-closed stays; no WASI execution claim (RC-LIMITATION) |
| E8 | LLVM 22/23 SDK (ROADMAP Phase 12 LLVM backend) | Only if PD-5 includes it | **No** (no `clang`/`llvm` in sandbox) | Out of Master Phase 12 scope unless PD-5 says otherwise |
| E9 | clang/LLVM sanitizers | 12C, 12E | **Partial**: gcc 12 present, clang absent; ASan/UBSan via gcc **not yet exercised** | Use CI runner; otherwise UNVERIFIABLE |
| E10 | valgrind | 12E (optional) | **No** | Optional; not required |
| E11 | Fuzz tooling (`cargo-fuzz` on nightly) | 12D | **No** nightly; no crates.io | In-tree stable harness or CI-only job |
| E12 | `cargo-audit` / `cargo-deny` / SBOM tools / `cosign` | 12C | **No** (not installed; crates.io blocked) | CI-only; or document as not run |
| E13 | Advisory DB access (RustSec) | 12C/12D | **Unknown**; only `github.com`, `codeload.github.com`, `api.github.com`, `registry.npmjs.org`, `pypi.org`, `files.pythonhosted.org` are reachable; not verified for advisory DB | Verify in 12C before relying on it |
| E14 | Sigstore/OIDC keyless signing identity | 12C/12H | **No** (CI-only) | Design only; no signed artifact |
| E15 | Second independent host for reproducible rebuild | 12C/12H (R3) | **No** | R3 remains not met; no independence claim |
| E16 | Dedicated timing runner for benchmarks | 12F | **No** (2 shared vCPU, ~3.9 GiB) | Label profile; no HW-DEV-STD claim |
| E17 | Public Nexa package registry | Out of scope | **Not authorized** | Only `file://` and ephemeral loopback fixtures (Phase 11) |
| E18 | Independent human security review | 12D/12H | **No** | No external-review claim; no certification claim |
| E19 | Registry/mirror fixtures | 12C/12D | **Yes**: `file://` and loopback in `compiler/nexa-pkg` tests | Sufficient for conformance; not for public-service claims |

### 6.1 Impossible or unverifiable in this environment (must be marked honestly)

- Any physical-device behavior (Android, low-resource, iOS): unverifiable.
- Any Windows, macOS, or iOS build/run: unverifiable here; `planned` in the target table.
- Wasmtime/WASI 0.3 Component execution: unavailable; must fail closed (`E0846`) and must not be claimed.
- Independent rebuild, third-party security review, signed release provenance, public publication: unverifiable here and out of the sandbox's scope.
- Sanitizer and fuzz results under clang at scale, valgrind, and nightly fuzzers: not available here unless CI provides them.
- Desktop numbers cannot be reported as phone or `HW-DEV-STD` results (Master W8; Contract §12).

---

## 7. Release-readiness decision criteria

### 7.1 Criteria that must be satisfied for any release candidate

An RC may be declared only when **all** of the following hold at one head, with evidence recorded in `RELEASE_READINESS.md`:

1. **Claims match behavior** (A1, C1): the RC claim matrix is generated from the 12B claim audit; every defect in it has a regression test or its claim is removed.
2. **No concealed severe issue** (A2): every Critical/High finding is in the security register or the Core/limitation register with an explicit disposition.
3. **Baseline tests green** at the RC head on Rust 1.97.0 (`--lib --tests`: no failures) and Rust 1.100.1 (`cargo test --workspace --offline --locked`: no failures, including doctests), with counts reported exactly. Any count change must be explained per suite.
4. **Required test categories run or explicitly blocked** (A3): unit, integration, e2e, conformance, negative, regression, fuzz (or documented blocker), platform (per claimed platform), interop, mobile (per claimed platform), backend, preview, security.
5. **Security register complete** (A4, R1): every finding has owner and disposition; no P0/P1 without an accepted disposition (wording per PD-3).
6. **Artifacts traceable** (A7, R3): checksums, SBOM, source revision, and build inputs recorded for any published artifact. If no artifact is published, state that explicitly.
7. **Reproducibility** (§5.2): two-build hash match at minimum; independent rebuild status stated honestly.
8. **Performance claims** (A5, R2): only those with reproducible evidence and hardware labels.
9. **Platform/language claims** (A6): match the compatibility matrix row-for-row.
10. **Documentation** (Master W10, W12): required outputs present; no unsupported claim in README/CHANGELOG/guides.
11. **Frozen front end and Core fences intact** (F1, §5.4): unless a separately approved change exists.

### 7.2 Current status of each criterion

| Criterion | Status now | Notes |
|---|---|---|
| 1 Claims match | **Not met** | Claim audit not run; `nexa fmt` defect |
| 2 No concealed severe issue | **Partial** | Disclosed High items; `nexa fmt` severity under-classified |
| 3 Baseline green | **Met at base** | 1.97.0: 1,228/0/123; 1.100.1: 1,298/0/159 (nexa* 156/1,232) |
| 4 Required categories | **Not met** | Fuzz, sanitizers, security, perf, platform not run |
| 5 Security register | **Not met** | No Phase 12 register |
| 6 Artifacts traceable | **Not met** | No artifacts/SBOM/checksums |
| 7 Reproducibility | **Not met** | Not attempted; independent rebuild unverifiable here |
| 8 Performance claims | **Not met** (no claim should be made yet) | Old data only |
| 9 Platform/language claims | **Partial** | Registry consistent; matrix file missing |
| 10 Documentation | **Partial** | Required outputs missing; banners stale |
| 11 Frozen front end | **Met** | No diff |

### 7.3 Proposed classification of current documented items for an RC

Each row is a **proposal** for the release owner (PD-1 to PD-12, §8). "Scope exclusion" means the capability is removed from the RC's supported claims and remains fail-closed.

**A. RC-BLOCKER (no RC while open unless the dependent claim is removed by PD decision):**

| ID | Item | Why it blocks | Clears when |
|---|---|---|---|
| B-1 | Core ownership/memory-safety debt: P0.1 non-Copy enum match double-free and owned wildcard/partial leaks; P0.2 owned event leak on successful closure dispatch; P0.3 one-shot UI closure environment cleanup; P1.1 partial-move drop state (CORE_DEBT_PLAN §2) | NFR-COR-04 (safe subset free of double-free, verified with ASan/UBSan in CI) and Contract §11 cannot be claimed while these remain; ADR-0034 accepted for P0.1 only; ADR-0035/36/37 are narrow | Closed with sanitizer and exact-drop evidence per item (12E-2 after freeze-lift), **or** PD-2 removes any safe-subset memory-safety claim and the fences remain documented |
| B-2 | `nexa fmt <file>` silently deletes comments, exit 0 (reproduced 12A; OQ-EDT-01) | Silent destructive behavior in a user-facing command; contradicts "correct claims" (W1) and "no silent work-around" (Contract §2) | Fail-closed (refuse or warn and exit non-zero for commented input) or comment-preserving path, with regression test; PD-10 classifies severity and approach |
| B-3 | Security register without Phase 12 review (`SECURITY_REVIEW.md`); no owner/disposition for each P0/P1-class item | Master AC-4 and ROADMAP Phase 12 exit | 12D register complete (PD-3 wording) |
| B-4 | Release artifact traceability (checksums, SBOM, reproducibility evidence) — **only if an artifact is published** | Master AC-7; ROADMAP Phase 12 exit (reproducible rebuild) | 12C + 12H evidence; if no artifact, state "source-only" and checksum the source tag only (PD-1) |
| B-5 | Any claim of verified Android/low-resource/iOS behavior | UNVERIFIABLE-HERE (E1–E6) | Physical device or runner evidence, or claim removed (PD-9) |
| B-6 | Any WASI/Wasmtime "sandboxed plugin execution" claim | Only the Core Wasm reference sandbox is implemented; `wasmtime_runtime_available: false` | Engine packaging ADR + MSRV decision (PD-4) **or** claim removed; RC wording must say "reference sandbox, WASI unavailable" |
| B-7 | Any public-registry or public-ecosystem claim | No public registry exists; `OQ-REG-01/02` open; not authorized | Separate explicit authorization (out of Phase 12), **or** claim removed |
| B-8 | Any native UI pixel-fidelity claim (MVP 4 golden pixels) | Native pixel renderer absent (Phase 10 U1); preview is TUI/SVG | Renderer workstream (out of Phase 12) **or** claim removed |

**B. RC-REMEDIATE (Phase 12 deliverables; must exist before any RC):**

| ID | Item | Owner sub-milestone |
|---|---|---|
| R-1 | Feature/claim audit matrix (W1) | 12B |
| R-2 | Required docs: `RELEASE_READINESS.md`, `SUPPORTED_FEATURES.md`, `SECURITY_REVIEW.md`, `PERFORMANCE_REPORT.md`, `COMPATIBILITY_MATRIX.md`, `REPRODUCIBLE_BUILDS.md`, `reports/PHASE_12_REPORT.md` | 12H |
| R-3 | Documentation drift: stale banners (`RECOVERY_ENGINE.md`, `COMPATIBILITY_STRATEGY.md`, `REGISTRY_SECURITY.md`), OQ status conflicts (`OQ-UI-16`, `OQ-PKG-01`, `OQ-PLG-01`, `OQ-AGT-02/03`), missing `OQ-ALLOC-01` register entry, duplicate ADR-0035 number, and the absent `reports/PHASE_10_5_REPORT.md` (record the gap; do not fabricate) | 12B |
| R-4 | Historical count gaps: 11E final counts; 11F ledger `1,178/112` vs `1,205/117` — reconcile against logs or record as unrecoverable | 12B |
| R-5 | `Cargo.lock` format churn (base `version = 4` removed) — deterministic normalization and verification under both toolchains | 12C (PD-7) |
| R-6 | Sandbox recipe: `RUSTDOCFLAGS` for doctests with linker override | 12B |
| R-7 | CI gates missing: audit/deny, SBOM, checksums, sanitizer job, fuzz job, repro job, release workflow design; `android-9g.yml` `permissions:`; SHA-pinned actions | 12C (PD-6) |
| R-8 | Unsafe/FFI inventory and review; 18 lib crates without `forbid(unsafe_code)` need documented justification or attribute review | 12D |
| R-9 | Fuzz harness for lexer/parser/TOML/NIDL/JSON/HTTP with recorded runs | 12D |
| R-10 | Benchmarks with full Contract §12 headers on recorded profiles; target status per `PERFORMANCE_TARGETS.md` | 12F |
| R-11 | Platform evidence refresh at RC head for any claimed platform (Android emulator matrix re-run; Interop) | 12G |
| R-12 | Onboarding set (W10): installation, tutorials, Compact/Pro comparison, backend/Android/interop/package/troubleshooting/FAQ/migration docs; examples tested or labelled illustrative | 12H |
| R-13 | `OQ-PLG-01` status reconciliation (feasibility decision recorded in `WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md` §3; older tables say OPEN) | 12B |
| R-14 | `OQ-PKG-01` status reconciliation (clean-room license review record exists; older normative tables say OPEN) | 12B |

**C. RC-LIMITATION (acceptable in an RC only under §7.3 conditions: scope exclusion, fail-closed test, owner, KNOWN_LIMITATIONS entry):**

| ID | Item | Current boundary | Conditions specific to this item |
|---|---|---|---|
| L-1 | Wasmtime/WASI 0.3 execution unavailable | `E0846`, false `wasmtime_runtime_available` / `wasi03_component_execution` | No WASI claim; keep fail-closed test |
| L-2 | `OQ-PLG-02` OS secondary sandbox (Landlock/seccomp/non-root) absent | Broker and linear memory are the boundary | Plugin feature must remain non-default and labelled reference-only (else B-6/R-8 escalates; PD-4) |
| L-3 | Stage D2 DAP and P2 heap/UI profilers | `E0847`, honest false flags | Not advertised as functional |
| L-4 | `OQ-ALLOC-01` heap profiling | `nexa profile heap` → `E0847` | Register entry must be reconciled (R-3) |
| L-5 | Whole-file formatter comment preservation beyond B-2 | Localized editing via `nexa-edit::format_affected_region` | Formatting claims limited to localized editing after B-2 |
| L-6 | `OQ-EDT-02` ownership-aware extraction | Fails closed `AGT_CORE_WRITE_GATED` | Not advertised |
| L-7 | `OQ-LSP-01` warm index, `OQ-LSP-02` native DAP timing | Stateless L1 stdio LSP; D2 `E0847` | Not advertised as warm/incremental |
| L-8 | `OQ-AGT-01/02/03` warm socket, stable symbol identity, buffer/pre-image interaction | Agent API v1 bounded, read-only default, gated writes | v1 scope stated; no stable-identity claim |
| L-9 | `OQ-REC-01/02` snapshot retention/GC; intra-package partial `SemanticModel` isolation | Bounded NACR Stages A–E | Storage growth must be measured in 12F (may escalate to R-class) |
| L-10 | `OQ-PKG-02` optional-dependency lock policy | Local/offline package manager | Local-only claim |
| L-11 | `OQ-REG-01/02` trust-root and namespace policy | Local `file://`/loopback only | Covered by B-7 |
| L-12 | `OQ-CMP-01/02` deprecated lint scope; SemVer grammar | Read-only checks and bounded T1 migrations | Compatibility claims limited accordingly |
| L-13 | UI/preview family: `OQ-UI-1,2,3,4,5,6,8,9,12,13,14,16,17`, `OQ-UI-20/21/22/23`, `OQ-PRV-01/02/03/04`, `OQ-LAY-03,04,06,07,08,10,11,12,13,14`, `OQ-RND-04,05,07,10`, `OQ-TXT-03/04/05`, `OQ-GFX-01..04`, `OQ-NAV-01..06`, `OQ-ANI-01..04`, `OQ-A11Y-03/04/05` | Each preserved as OPEN per Phase 11 §15 | Limitation only while UI claims stay within preview/TUI/SVG and `KNOWN_LIMITATIONS.md`; `OQ-A11Y-05`, `OQ-TXT-*`, and NFR-LAY-01 parity require device/iOS evidence before any accessibility, RTL/CJK, or cross-host parity claim (UNVERIFIABLE-HERE) |
| L-14 | U1 native host pixel renderer absent | Preview only | Scope exclusion; B-8 if any native fidelity claim |
| L-15 | U2 `E0913/E0915` keyed-list `for` lowering gap (frozen seam) | Explicit diagnostics | Documented; unfreeze requires separate decision |
| L-16 | `OQ-PRV-04` native-preview default grants | Not granted by default (to be confirmed in 12D) | Confirm before RC |
| L-17 | Remaining Core limitations in `KNOWN_LIMITATIONS.md`: pending Nexa-level futures, `Handler::new_async`, node-holding `take` shapes, E0412-in-codegen, `State::get_clone` OPEN-CLONE-1 (A3 field-wise limitation), State enum and interior-mutability E0920 gates, `State::get` Copy-only, arena process-lifetime (no leak claim) | Fail-closed or documented shape limits | Documented; none may be described as universal support |
| L-18 | No Phase 12 performance claims | — | Only if no performance claim is published (else A5/R2) |

**D. UNVERIFIABLE-HERE items with their default classification** (see §6): physical Android/low-resource/iOS (B-5 if claimed); macOS/Windows (`planned` in matrix); independent rebuild (B-4 if artifacts); external security review (no claim); signing (no claim).

---

## 8. Planning decisions required (PD) — owner decisions, not made here

| ID | Decision | Affects | Default if no decision |
|---|---|---|---|
| PD-1 | RC scope: compiler/CLI only, or also UI/mobile, plugins, agent write API, packages, interop adapters? And: is the RC source-only or does it publish binaries? | B-4, B-5, B-6, B-8, L-*, §7 | Source-only, compiler/CLI + read-only agent API; all UI/mobile/plugin/registry capabilities excluded from claims |
| PD-2 | Is "memory-safe safe subset" (NFR-COR-04) a claim the RC may make? | B-1 | **Not claimed**; B-1 still RC-BLOCKER for any safety wording |
| PD-3 | Security disposition standard: Master wording "owners and dispositions" vs ROADMAP wording "all security P0/P1 findings closed" | B-3, §7 item 5 | Owner-signed disposition for each P0/P1 with no silent acceptance; ROADMAP "closed" required for any Critical |
| PD-4 | Wasmtime/WASI: keep out of RC (L-1) or open an engine-packaging ADR that accepts an MSRV above 1.97 (Wasmtime current requires 1.98) and a license/vendoring review | B-6, L-1, L-2, E7 | Keep out of RC; no toolchain floor change |
| PD-5 | Phase 12 scope: ROADMAP Phase 12 lists an LLVM release backend (`nexa-codegen-llvm`, LTO, PGO, DWARF, cross-targets) and an SLSA/Sigstore pipeline; Master Phase 12 does not. Include, defer, or treat as out of scope? | §5 scope, E8 | Out of Phase 12 scope; recorded as a ROADMAP divergence |
| PD-6 | Authorization for CI work: new jobs (12C), `permissions:` and SHA pinning, a release workflow definition (not enabled), and manual dispatch of the Android workflow at the RC head | 12C, 12G | Not authorized until the user says so |
| PD-7 | Authorization to normalize `Cargo.lock` (R-5) | 12C | Not authorized |
| PD-8 | Renumbering of the duplicate ADR-0035 files; and whether historical count gaps (11E/11F) may be recorded as unrecoverable | 12B | Not renumbered; gaps recorded as unrecoverable unless logs are found |
| PD-9 | Availability of physical devices (HW-MOB-LOW; a mid-range Android), macOS and Windows runners | 12F, 12G, B-5 | Not available; claims removed |
| PD-10 | `nexa fmt` comment loss: severity (High vs Medium) and remediation approach (fail-closed refusal vs comment-preserving formatting). Formatter design sits in `compiler/nexa-format`, not in the frozen set, but touches ADR-0042 scope | B-2, L-5 | Treated as RC-BLOCKER pending fix |
| PD-11 | Authorization for any Core-debt fix that touches frozen `nexa-sema`/`nexa-hir`/MIR (ADR-0034 step 0 freeze-lift) | 12E-2, B-1 | Not authorized; B-1 remains open |
| PD-12 | Whether a documented substitute hardware profile (e.g., this sandbox labelled "SB-2C4G") is acceptable for a reproducibility-only benchmark set, while HW-DEV-STD and HW-MOB-LOW stay unmeasured | 12F, A5 | Accepted only as labelled; no HW-DEV-STD claim |

---

## 9. Preserved register: OPEN questions, deferred capabilities, Core debts, documented limitations

Phase 12A does **not** resolve, close, or re-status any item. Sources: `reports/PHASE_11_REPORT.md` §15–§17, `reports/PHASE_10_REPORT.md` §15, `docs/compiler/CORE_DEBT_PLAN.md`, `docs/release/KNOWN_LIMITATIONS.md`, and the ADR statuses observed in 12A. The "Sub-milestone" column gives where the next action belongs; "Class" uses §7.3.

### 9.1 OPEN questions (preserved as listed in Phase 11 §15)

| IDs | Preserved meaning (short) | Owner (per Phase 11) | Class | Sub-milestone | Next action |
|---|---|---|---|---|---|
| OQ-UI-16, OQ-UI-21, OQ-UI-22, OQ-UI-23, OQ-UI-20 | Erased-closure ABI; `ui::run` contract; inspector transport/authorization; fixture encoding; async-state syntax | UI language / Core / Studio | L-13 (B-8 if native claims) | 12B (status reconcile); 12G | Decide via frozen-stage ADR owners; reconcile `OQ-UI-16` status |
| OQ-UI-1, 2, 3, 4, 5, 6, 8, 9, 12, 13, 14, 17 (UI_LANGUAGE §12 source-open rows) | Source-register OPEN items | UI language owner | L-13 | 12B (register reconcile) | Reconcile register; record explicit resolutions only |
| OQ-PRV-01 (U6) | PNG/raster screenshot format and provenance | Preview | L-13 | — | Re-evaluate with sanctioned rasterizer decision |
| OQ-PRV-02 (U7) | State-mutation triggers in preview | Studio/agent | L-13 | 12D (review) | Keep unmutated; decide with OQ-UI-22 |
| OQ-PRV-03 | Hot-reload semantics | Preview | L-13 | — | Full re-evaluation remains the behavior |
| OQ-PRV-04 (U8) | Native-preview harness capability grants | Preview/security | L-16 | 12D | Confirm no default grant |
| OQ-LAY-03, 04, 06, 07, 08, 10, 11, 12, 13, 14 | Layout spacer/flex, scrolling, text metrics, intrinsic sizes, responsive layout, invalid values, component roots, stable identity | Layout owner | L-13 | 12G (parity unverifiable) | Layout increment with frozen-stage approval where needed |
| OQ-RND-04, 05, 07, 10 | Native leaf set, TextField value sync, scroll offset ownership, image asset resolution | Renderer/UI | L-13 | — | Renderer workstream |
| OQ-TXT-03, 04, 05 | Emoji/CJK bundling, NFC normalization, language-sensitive shaping | Typography/i18n | L-13 (B-8/parity if claimed) | 12G | Device/desktop evidence before any RTL/CJK claim |
| OQ-GFX-01, 02, 03, 04 | Source styling, custom themes, image assets, display-list primitives | Graphics | L-13 | — | Frozen-stage approval before implementation |
| OQ-NAV-01..06 | Root back, route API syntax, covered-route tasks, focus restoration, transition input, stack limits | Navigation/UI | L-13 | 12G | Resolve in UI workstream |
| OQ-ANI-01..04 | Easing rounding, interrupted transitions, transform/opacity commands, reduced motion | Animation/UI | L-13 | 12G | Resolve with cross-host tests |
| OQ-A11Y-03, 04, 05 | Focus restoration, locale formatting, device-verified accessibility | QA/UI/i18n | L-13 + UNVERIFIABLE-HERE (E2, E6) | 12G | Device evidence before any accessibility claim |
| OQ-AGT-01, 02, 03 | Warm private socket; stable symbol identity; unsaved-buffer/pre-image interaction (02/03 wording differs from `AGENT_API.md`) | Agent/LSP | L-8 | 12B (wording reconcile) | Benchmark; reconcile register before protocol change |
| OQ-REC-01, 02 | Transaction snapshot retention/GC; intra-package partial `SemanticModel` | Recovery/Core | L-9 | 12F (storage) | Define retention policy or read-only facade |
| OQ-EDT-01 | Whole-file comment-preserving `nexa fmt` | Format | **B-2** | 12B (root cause), 12E/12C (fix) | Fail-closed or preserving fix with regression test (PD-10) |
| OQ-EDT-02 | Ownership-aware extraction | Core/edit | L-6 | — | After Core debt closure |
| OQ-LSP-01, 02 | Warm incremental index; native DAP timing | LSP/backend | L-7 | — | Benchmark/backend ADR |
| OQ-PKG-01 | PubGrub clean-room license review: review record exists (APPROVED clean-room solver; external `pubgrub` rejected); older tables still say OPEN | Package/license | R-14 | 12B | Reconcile status (no status chosen here) |
| OQ-PKG-02 | Optional-dependency locking (universal vs active-closure) | Package | L-10 | 12C (decision) | PD-level decision |
| OQ-REG-01, 02 | Public-registry trust-root governance; namespace policy | Registry | L-11 / B-7 | — | Separate authorization |
| OQ-CMP-01, 02 | Frozen-sema deprecated lint scope; exact SemVer grammar | Compat/Core | L-12 | — | Freeze-lift or grammar ADR |
| OQ-PLG-01 | Wasmtime packaging: formal decision recorded (`WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md` §3: do not vendor; optional feature); older tables keep it OPEN | Plugin | R-13 + B-6 | 12B (reconcile), 12C (MSRV ADR, PD-4) | Reconcile; ADR for engine packaging if PD-4 says so |
| OQ-PLG-02 | OS secondary sandbox (Landlock, seccomp-bpf, non-root) | Security | L-2 (R-8 if plugins claimed) | 12D | Secondary-sandbox design and test |
| OQ-ALLOC-01 | Heap allocation profiling (`nexa profile heap` → E0847); **no authoritative register entry** | Runtime profiler | L-4 + R-3 | 12B | Create/reconcile register entry (no status invented) |

### 9.2 Deferred capabilities (no OQ ID, or ID-linked above)

| Capability | Current honest boundary | Class | Sub-milestone |
|---|---|---|---|
| Wasmtime/WASI 0.3 Component execution | `E0846`, `wasmtime_runtime_available: false` | L-1 / B-6 | 12C/12D |
| Stage D2 DAP; P2 heap/UI profilers | `E0847`; no inspection claim | L-3 | 12G/12H |
| Native host pixel renderer (U1) | Preview only (TUI/SVG/text) | L-14 / B-8 | Out of Phase 12 unless PD-1 includes UI |
| Public Nexa registry | None; local/loopback only | L-11 / B-7 | Not authorized |
| Android physical-device verification | Emulator CI only, older head | B-5 if claimed | 12G |
| Low-resource device profile | None | B-5 if claimed; otherwise outstanding | 12F |
| Keyed-list `for` E0913/E0915 (U2) | Explicit diagnostics; frozen seam | L-15 | Needs freeze decision |
| Native-preview default grants (`OQ-PRV-04`) | Not granted by default (to confirm) | L-16 | 12D |

### 9.3 Core debts (CORE_DEBT_PLAN §2, ADR statuses observed in 12A)

| Debt | Status observed in 12A | Class | Sub-milestone |
|---|---|---|---|
| P0.1 non-Copy enum match double-free; owned wildcard/partial leaks | ADR-0034 accepted "for P0.1 only"; Phase 11 says not universally closed; fences retained | **B-1** | 12E-1 evidence; 12E-2 (PD-11) |
| P0.2 owned event temporary leak on successful dispatch | ADR-0035 (`Accepted for P0.2 only`); Phase 11 says not universally closed | **B-1** | 12E |
| P0.3 one-shot UI closure environments | ADR-0036 accepted for P0.3 only; LSan disabled in process-lifetime harnesses | **B-1** | 12E |
| P1.1 partial-move drop state | ADR-0037 accepted for 10.5e only | **B-1** | 12E-2 |
| P1.2 / 10.5f owned reassignment through `MutRef`/static fields | ADR-0038 accepted for 10.5f only; unsupported paths fail closed | L-17 | 12E |
| P2 ordinary `.clone()` (10.5g) | ADR-0039 accepted for 10.5g only; ADR-allowlisted generated-C shapes | L-17 | 12E |
| P2 non-Copy `State::update` (10.5h) | ADR-0040 accepted for 10.5h only | L-17 | 12E |
| Pending Nexa-level futures; `Handler::new_async`; node-holding `take`; E0412 in codegen | Documented gates in `KNOWN_LIMITATIONS.md` and Phase 9 reports | L-17 | 12E |
| Interior-mutability and recursive-enum State gates | Retained E0920 gates | L-17 | 12E |

### 9.4 Documented limitations (KNOWN_LIMITATIONS.md section register)

Every section of `docs/release/KNOWN_LIMITATIONS.md` (952 lines) is preserved. Classification and owning sub-milestone:

| Section (heading) | Class | Sub-milestone |
|---|---|---|
| Re-render schedule execution (9B.3c-2) | L-13 / L-17 | 12E (runtime) |
| State `get_clone` (9B.1f-impl-b) | L-17 | 12E |
| State non-Copy set/replace/with (9B.1e-impl-b) | L-17 | 12E |
| Non-Copy `State::update` (10.5h / 9B.1g) | L-17 | 12E |
| Instance task scopes and `ui::spawn` (9B.5) | L-17 | 12E |
| Async fn lowering and `ui::spawn` emission (9B.5b) | L-17 | 12E |
| Async state end-to-end and `State<T>` read fix (9B.6b) | L-17 | 12E |
| Core enum match ownership (P0.1, ADR-0034) | **B-1** | 12E |
| Reactive composition: composed children (9B.6a) | L-17 | 12E |
| Phase 09 9E text pipeline, graphics primitives, accessibility | L-13 | 12G |
| CI fmt gate scope (Hygiene Fix 2) | R-7 (scoped fmt only) | 12C |
| Phase 09 closure — Android verification limitations (2026-12-19/20) | B-5 if claimed | 12G |
| Phase 10 10B preview evaluator (TUI) | L-14 | 12G |
| Phase 10 10C SVG preview pipeline | L-14 | 12G |
| Phase 10 10D screenshot command (SVG-only; PNG exits 2) | L-13 (OQ-PRV-01) | 12G |
| Phase 11B read-only Agent API | L-8 | 12B/12D |
| Phase 11C NACR Recovery Stages A–E | L-9 | 12F/12E |
| Phase 11D Semantic Editing & Write-Gated Agent API | L-6, **B-2** (fmt) | 12B/12E |
| Phase 11E Package Manager | L-10, R-5 | 12C |
| Phase 11E Compatibility & Migration | L-12 | 12B |
| Phase 11G Plugin Security & Local Registry Conformance | L-1, L-2, B-6, B-7 | 12C/12D |
| Phase 11H closure audit and re-audit | R-3, R-4 | 12B |

---

## 10. Sub-milestone gate summary

| Sub-milestone | Primary deliverable | Key gate | Depends on | External resources | Can finish as `BLOCKED` by |
|---|---|---|---|---|---|
| **12A** (this) | `PHASE_12_PLAN.md`, `PHASE_12_12A_PLAN_REPORT.md` | Two docs committed; baseline matched; no implementation | Phase 11 closure | none | — |
| **12B** | Claim matrix; doc reconciliation; `nexa fmt` root cause | Claim matrix complete; counts and frozen diff unchanged; Docs CI green | 12A | none | `nexa fmt` severity/approach undecided (PD-10) |
| **12C** | Repro build; lockfile normalization; CI gates; release workflow design | Two-build hash match; new CI jobs green; checksums/SBOM for CI artifact | 12B; PD-6, PD-7 | GitHub runners; advisory DB (unverified) | PD-6/PD-7 not authorized |
| **12D** | Unsafe/FFI inventory; boundary review; fuzz harness; findings register | No unowned finding; fuzz run recorded; crash → regression test | 12C | nightly/CI fuzz (optional); human reviewer (external, unverifiable) | Any open Critical without disposition |
| **12E-1** | Core-debt evidence matrix; sanitizer evidence; runtime reliability | Each debt classified with evidence | 12B; 12C sanitizer job | clang/LLVM sanitizers (CI) | Sanitizer infrastructure unavailable |
| **12E-2** | Core fixes (P0.1, P1.1, P0.2/P0.3 as applicable) | Regression and sanitizer evidence per fix; baseline intact | 12E-1; **PD-11 freeze-lift** | sanitizers | Freeze-lift not granted → remains BLOCKED (B-1) |
| **12F** | Reproducible benchmarks; storage/RAM measures; low-resource outcome | Full headers; reproduce command; no unmeasured target claimed | 12C | dedicated timing runner; device (E1) | Device unavailable → low-resource outstanding (not a block for the rest) |
| **12G** | Platform/UI/compat evidence; compat matrix input | Each row evidenced or labelled | 12B, 12C; PD-6, PD-9 | Android emulator in CI; devices; macOS/Windows runners | Per-platform: `planned` labels remain |
| **12H** | Release docs, security/perf/compat docs, RC decision, `PHASE_12_REPORT.md` | §7.1 criteria all met, or NOT READY with named blockers | 12D, 12E, 12F, 12G | release owner | Any unmet B-class item |

---

## 11. Handoff to 12B (what 12B may and may not do)

**May:** documentation, claim audit, report and register reconciliation, sandbox recipe correction, and reproduction of defects with commands recorded (without fixing source). Scoped `git diff --check` cleanup in files 12B already touches.

**May not:** change `compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir`; resolve any OQ in §9; change ADR status of any ADR; fix `nexa fmt` (root cause only, fix requires PD-10); fabricate missing counts or missing closure reports; run `cargo fmt --all`; publish or tag a release; create a public registry; add secrets.

**Required first actions for 12B:**

1. Re-verify the §1 baseline at 12B's start commit (1.97.0 and 1.100.1, with `RUSTDOCFLAGS` set for 1.100.1).
2. Build the claim matrix from the sources in §5.1.
3. Reproduce `nexa fmt` comment loss on a repo fixture under `tests/` or a temp directory; record root cause and PD-10 recommendation.
4. Reconcile the §5.1 item 4–7 documentation list.
5. Confirm the frozen-crate diff is empty.

**Files 12B must read:** `reports/PHASE_11_REPORT.md` (§§13, 15–17, 20), `reports/PHASE_12_12A_PLAN_REPORT.md`, this plan, `docs/release/KNOWN_LIMITATIONS.md`, `docs/tooling/SANDBOX_RUST_SETUP.md`, `docs/tooling/SEMANTIC_EDITING.md`, `docs/compiler/CORE_DEBT_PLAN.md`, `docs/decisions/ADR-0034`, `ADR-0042`.

---

## 12. What this plan does not claim

- It does not claim Nexa is production-ready, secure, memory-safe, performant, fully cross-platform, or release-ready.
- It does not claim a comparison with Flutter, Kotlin, or any other framework.
- It does not claim any Wasmtime/WASI execution, public registry, physical-device behavior, or independent verification.
- It does not invent any benchmark number, test count, or hardware profile beyond the observed baseline in §1.
