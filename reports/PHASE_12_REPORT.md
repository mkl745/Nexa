# Nexa Phase 12 Report — Release Readiness, Final Release Decision and Phase Closure

> **Phase verdict: PASSED_WITH_DOCUMENTED_LIMITATIONS.**
> **Release decision (the only release action this phase authorizes): the
> source-only Release Candidate criteria are met at the 12H finalization
> head, within the scope of PD-1 … PD-14. The owner may declare a
> source-only RC at that head. No release action was taken or is authorized
> by this report: no tag, no publication, no signing, no workflow
> enablement, no registry entry, no release artifact.**
> **Phase 12 is CLOSED by this report. Phase 13 has not been started and
> is not started here.**

## 1. Executive Summary

Phase 12 (Release Readiness) ran as twelve workstreams (12A–12H) across
three maintainer-gated checkpoints and one signed owner decision (PD-3).
It audited every claim the project makes against verified behavior, moved
the security posture from "no register" to a signed, zero-Critical,
two-High-both-Fixed register, built the missing release machinery
(SHA-pinned workflows, SBOM, checksums, reproducibility gate, sanitizer
job, supply-chain job, platform/adapter matrices with CI run ids), measured
the performance honestly on a labelled substitute profile (exactly two of
seventeen provisional targets are met; nothing else is claimed), fixed the
two defects it surfaced as RC-blockers (never by weakening tests), and
delivered the documentation a source-only RC needs — onboarding guides,
release docs, and a final readiness matrix where every row is evidence-tied.

**Verdict (evidence, not aspiration):** All eleven `PHASE_12_PLAN.md` §7.1
criteria hold with evidence recorded in this report and in
`docs/release/RELEASE_READINESS.md`; all eight §7.3-A RC-blockers are
cleared by owner decisions PD-1…PD-5, PD-9, PD-10 and PD-14, never by
silence; the standing residuals are all RC-limitation class (documented,
owned, fail-closed or scope-excluded, each with an owner/next action) — none
of them blocks a **source-only** RC declaration under PD-1.

**Nothing is released.** The RC is a source-only candidate at a recorded
commit on branch `arena/7debe82d-nexa`. What exists for it: the source tree,
the CI-observed evidence bundles (SHA256SUMS, build-info.txt, deterministic
CycloneDX SBOM) produced on every push as CI artifacts, and this record.
What does not exist: a published artifact, a tag, a signed binary, a public
registry package, a provenance attestation, a second-host rebuild, any
device/macOS/Windows/iOS/WASI evidence, and any claim of certification.
Creating any of those is an owner action outside Phase 12 and is not
implied by this verdict.

## 2. Phase Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS.**

Documented limitations that survive this closure (all registered, owned,
with expiry/next action in `docs/release/KNOWN_LIMITATIONS.md`,
`SECURITY_REVIEW.md`, `PERFORMANCE_REPORT.md` and the 12D/12F/12G/12H
sub-reports): A-12G-07 Android API-35 emulator input-job flake; F-12D-04
parser nesting abort (Medium; PD-14; escalation triggers armed); F-12D-03
(16 crates without `forbid(unsafe_code)`, zero sites today); F-12D-06
(`nexa-tls`/`nexa-db` unfuzzed at scale); W11-G1..G7 (benchmark trend,
standing secret-scan, named conformance gate, branch protection 403,
ubuntu-only CI, `workflow_dispatch` observation, A-12G-07); H-3 (no
10k-LOC workload), H-4 (no incremental speed-up observed), H-5 (no
wrk-style external harness); R3 (independent rebuild unverifiable);
DENY.md unmaintained-ignores (expiry 2027-12-25); `OQ-EDT-01` (whole-file
comment preservation; refusal path only). None is an RC-blocker under
PD-1…PD-14 as recorded in `RELEASE_READINESS.md` §3.

## 3. Repository Baseline

- **Starting commit:** `15229c3` (Phase 12 branch point; branched from
  `main` @ `15229c38d3ce5d92ba54fc4c66881ee801135687`)
- **Final head for this report:** the `12H-4` documentation commit on
  `arena/7debe82d-nexa` (pushed; the report-writing commit in which this
  file lands). Phase 12's code/evidence heads before it:
  `5196…`-era heads summarized in §10 — the canonical ledger is
  `reports/PHASE_12_12G_REPORT.md` §8.3 and `reports/PHASE_12_12H_REPORT.md`
  §2/§5.
- **Branch:** `arena/7debe82d-nexa` (`pr_open` → PR #49)
- **Working tree at Phase 12 start:** clean except pre-existing user
  changes which were preserved (see sub-reports)
- **Environment:** Debian 12 (kernel 6.1.158+), 2 vCPU, ~3.9 GiB RAM, ~20
  GiB disk, no KVM; `SB-2C4G` substitute performance profile (PD-12) —
  never `HW-DEV-LOW`/`HW-DEV-STD`/`HW-MOB-LOW`
- **Toolchains:** Rust **1.97.0** (MSRV floor, sandbox at
  `/tmp/arena-rust-installed`) and **1.100.1** (pinned via
  `rust-toolchain.toml`, rebuilt from component archives with
  `RUSTDOCFLAGS` linker override; see `docs/tooling/SANDBOX_RUST_SETUP.md`)
- **Scope of this closure:** branch `arena/7debe82d-nexa` only; `main` is
  untouched; nothing was tagged, published or released.

## 4. Objectives and Acceptance Criteria

### 4.1 Master-Prompt Phase 12 acceptance criteria

| # | Requirement (Master Prompt) | Result | Evidence | Status |
|---|---|---|---|---|
| AC-1 | All release claims match verified behavior | Audit run (12B: claims vs code/tests); every found defect fixed with a regression test or the claim removed; residual claims re-verified in 12H (docs, link gate, executable quick-start path) | `reports/PHASE_12_12B_REPORT.md`; `CLAIM_MATRIX.md`; 12H §4/§5 | **Met** |
| AC-2 | No unresolved Critical/High issue concealed | Zero Critical ever found; two Highs (F-12D-05 lexer panic; PD-10/`OQ-EDT-01` `nexa fmt` comment loss) both **Fixed** with regression tests; PD-3 signed; `SECURITY_REVIEW.md` §2–§6 | `reports/PHASE_12_12D_REPORT.md`; `docs/release/SECURITY_REVIEW.md`; `0cf98da` | **Met** |
| AC-3 | Required tests pass or documented blockers | 1,248/0/128 (1.97.0) and 1,318/0/164 (1.100.1) re-verified in 12H; sanitizer, interop, conformance, fuzz (in-tree, recorded) categories run; cargo-fuzz/nightly = documented blocker; device legs = PD-9 blocked, claims limited | §9 below; 12D §7; 12E; 12H §2 | **Met** |
| AC-4 | Security findings have owners and dispositions | 100 % of findings carry owner/disposition/next-action/expiry; SECURITY_REVIEW.md §2–§6 | `docs/release/SECURITY_REVIEW.md` | **Met** |
| AC-5 | Performance data is reproducible | Same-host two-build hash match (12C) + LEX/RSS tolerance verified over 80 metrics (`compare_phase12f_runs.py`); headers carry `git_sha`/`toolchain`/profile; rerun verified | 12F §6; `REPRODUCIBLE_BUILDS.md` §10 | **Met** (same-host; independent rebuild not claimed) |
| AC-6 | Supported platforms/languages listed accurately | `COMPATIBILITY_MATRIX.md` row-for-row with `nexa targets`/adapter manifests; nothing promoted without observed runs (12G f890e1b, gate `tools/release/platform_matrix.py --check` in CI) | `docs/release/COMPATIBILITY_MATRIX.md` | **Met** |
| AC-7 | Release artifacts traceable and checksummed | No artifact is published; CI artifacts (SHA256SUMS, SOURCE-DATE-EPOCH build-info, deterministic CycloneDX SBOM, retention 30 d) are produced and bound to the revision on every push | `REPRODUCIBLE_BUILDS.md` §2/§10 | **Met** (explicitly source-only) |
| AC-8 | Release decision is evidence-based | Every decision recorded: PD-1..PD-14; each PD lists evidence; no unsupported/comparative claim anywhere; verdict in §1 above | `docs/release/PHASE_12_DECISIONS.md`; this report | **Met** |

### 4.2 Plan §7.1 criteria (per-criterion evidence in `RELEASE_READINESS.md` §2)

| # | Criterion | Status |
|---|---|---|
| 1 | Claims match behavior | Met (12B audit + 12H fixes) |
| 2 | No concealed severe issue | Met |
| 3 | Baseline green at RC head | Met (1,248/0/128; 1,318/0/164; docs-only descendants of verified head) |
| 4 | Categories run or blocked | Met (fuzz documented blocker; platform = claimed platforms only) |
| 5 | Security register complete (PD-3) | Met (`SECURITY_REVIEW.md` §6 audit) |
| 6 | Artifacts traceable | Met (source-only; explicit statement) |
| 7 | Reproducibility | Met at stated scope; independent rebuild not met/not claimed |
| 8 | Performance claims | Met (only labelled, measured numbers; §11) |
| 9 | Platform/language claims | Met (row-for-row matrix; nothing promoted) |
| 10 | Documentation | Met (275 md, 0 broken relative links) |
| 11 | Frozen front end + Core fences intact | Met (`git diff 15229c3..HEAD` empty for nexa-parser/sema/hir) |

### 4.3 Plan §7.3-A RC-blockers

B-1 cleared by PD-2 (unqualified memory-safety claim removed; fences
documented). B-2 cleared by PD-10 + 12B/12H fix. B-3 cleared by 12D+PD-3+12H
register. B-4 cleared by PD-1 (source-only). B-5 cleared by PD-9 + claim
removal. B-6 cleared by PD-4 + scope exclusion (fail-closed `E0846`).
B-7 cleared by PD-1 scope exclusion. B-8 cleared by scope exclusion
(preview only). Details: `RELEASE_READINESS.md` §3.

## 5. Work Completed

- **12A:** Precondition/evidence inventory; environment discrepancy audit; no release claim possible at start (report §2 of 12A/12B record).
- **12B:** Claim audit (R-1); 12B leftover register; onboarding of release doc skeletons; PD sign-off ledger opened; R-3/R-4 drift fixed (banners, ADR-0035 duplicate, OQ reconciliations, `OQ-ALLOC-01` register entry recorded).
- **12C:** Supply-chain machinery: SHA-pinning of 39/39 external action references with trailing tag comments; `cargo-deny 0.22.3`/`cargo-audit 0.23.0` exact pins; `.github/scripts/check_workflow_pinning.py` gate (24 pre-12C violations → 0); two-build hash equality evidence; Cargo.lock byte-identical regeneration under both toolchains (R-5 closed); SBOM/checksums already present in Release Gates.
- **12D:** PD-13 implementation (universal `nexa.lock` optional-dependency locking); unsafe/FFI inventory (70 blocks / 1 fn / 4 impls / 11 extern items / 36 crates; CI gate `unsafe_inventory.py --check`; 16 zero-site crates → F-12D-03); boundary review (TLS/archive/plugin/agent/deserialization/secrets/vendor/workflows); in-tree deterministic fuzz harness with recorded runs (F-12D-05 lexer panic found and fixed with regression corpus); deny.toml unmaintained-ignore review (expiry 2027-12-25).
- **12E:** Core-debt evidence matrix (CORE_DEBT_PLAN §5 — F-12D-04 stays Medium by PD-14); sanitizer evidence ledger (21 files, 159 tests, 23 ASAN_OPTIONS sites; suppressions enumerated); compiler-correctness W3 (two missing gates added); runtime reliability (bounded leak soak recorded); 12E-2 `BLOCKED-PD-11` not attempted; F-12D-04 escalation triggers armed.
- **12F:** Measured performance on `SB-2C4G` (§11); PD-14 trigger evaluated with a reproducible probe (not fired); 80/80 metrics within rerun tolerance; 2/17 provisional targets met (rows 1 and 11); H-2..H-5 handoffs opened.
- **12G:** Platform evidence with observed CI ledger (MSRV, Interop, Advisory green every head); Android emulator matrix (flake documented, A-12G-07); text/i18n verification by observation; machine-checked platform/adapter matrices with a CI gate; new V8/V10 gates green in CI; 12F handoff statuses recorded; 12H preconditions assessed (PD-3 signed).
- **12H (this workstream):** WS10 onboarding (12 guides; §4 of 12H report), WS11 release-gates audit (§5; gaps W11-G1..G7), WS12 release decision support: final docs (this set), `RELEASE_READINESS.md`, `SECURITY_REVIEW.md`, `PERFORMANCE_REPORT.md`, finalization of `SUPPORTED_FEATURES.md` / `KNOWN_LIMITATIONS.md` / `COMPATIBILITY_MATRIX.md` / `REPRODUCIBLE_BUILDS.md`, README/CHANGELOG final pass, documentation link gate (275/275 clean), this report.
- **PD-3 (signed 2026-12-26, committed `0cf98da`):** BLOCKED-PD-3 closed; security criterion decidable; the sign-off is recorded, never second-guessed; no Critical/High held as accepted residual risk; no `Owner-approved PD-3-R<N>` line was required or invented.

## 6. Architecture and Design Decisions

- **PD-1 (Phase 12B):** Release candidate is **source-only**. Consequence: no PD-6 publication, no signing, no registry work; criterion 6 satisfied by explicit statement.
- **PD-2:** Safe-subset memory-safety wording only (P0.1/P0.2/P0.3/P1.1 + E0920 fences are explicit non-claims). Unblocks criterion 1 without touching the frozen Core.
- **PD-3 (12H):** Security dispositions not auto-accepted; Critical/High accepted residual risk *requires* owner approval lines; none exist.
- **PD-4:** Wasmtime/WASI 0.3 unavailable; fail-closed `E0846`; plugin host remains reference-only, non-default. No engine claim.
- **PD-5:** Backend-0 (C11) is the sole RC backend; post-RC for LLVM/Cranelift.
- **PD-6 / PD-7:** Release machinery designed, not enabled; Cargo.lock normalization guarded by byte-identity verification (12C closed R-5 with zero churn).
- **PD-8 / PD-12:** Benchmarks on labelled substitute profile `SB-2C4G`; rerun tolerance proposals verified; no `HW-*` target declaration from substitute measurements.
- **PD-9:** No physical device, no macOS/Windows/iOS/WASI claim; PD-9 remains in force unrescinded. 12H added nothing contrary.
- **PD-10:** `nexa fmt` silent comment deletion reclassified to High/RC-BLOCKER and fixed fail-closed in 12B; `OQ-EDT-01` remains OPEN (feature, not defect, deferred).
- **PD-11:** Frozen front end (parser/sema/HIR) stays frozen; **not lifted by 12D/12E/12H**. F-12D-04 therefore cannot be fixed in Phase 12.
- **PD-13:** `OQ-PKG-02` resolved — universal optional-dependency locking (Cargo model); reduces resolution divergence, does not widen the package claim.
- **PD-14:** F-12D-04 stays **Medium**; escalation triggers enumerated (non-crafted reachability, silent acceptance, soundness impact, DoS on long-running surface). 12F's probe measured the abort and did not fire any trigger.
- **ADRs recorded this phase:** ADR-0009 (agent redaction, applied), ADR-0018/0019 (thread-per-connection), ADR-0020 (generation-checked handles), ADR-0034 (P0.1 scoped), ADR-0035/36/37 (narrow scopes, canonical), ADR-0039 (ordinary clone allowlist), ADR-0042 (localized format; whole-file refusal), ADR-0010 (incremental scope; H-4 finding feeds it). Duplicate ADR-0035 identifiers from Phase 11 were reconciled in 12B (R-3).

## 7. Repository Changes

- **Files created (Phase 12, all three workstream branches' cumulative set):** 85 files changed since base; insertions ≈ 16,524, deletions ≈ 125 (`git diff --stat 15229c3..HEAD`).
  - Release machinery/docs: `docs/release/{PHASE_12_PLAN,PHASE_12_DECISIONS,CLAIM_MATRIX,COMPATIBILITY_MATRIX,SUPPORTED_FEATURES,KNOWN_LIMITATIONS,REPRODUCIBLE_BUILDS,SANITIZER_EVIDENCE,UNSAFE_INVENTORY,UI_CAPABILITY_INVENTORY,SECURITY_REVIEW,PERFORMANCE_REPORT,RELEASE_READINESS}.md`, `docs/release/PHASE_12_12[B..H]_REPORT.md`, `docs/release/evidence/{platform_targets.txt,platform_adapters.txt,platform_evidence.json}`, `tools/{security,release,verify}/*` (inventory, gates, probe, matrix checker).
  - Guides: `docs/guides/{INSTALLATION,QUICK_START,LANGUAGE_TUTORIAL,COMPACT_VS_PRO,BACKEND_TUTORIAL,ANDROID_TUTORIAL,INTEROP_GUIDE,PACKAGE_MANAGEMENT,TROUBLESHOOTING,FAQ,MIGRATION}.md` (+ pre-existing `GETTING_STARTED.md`).
- **Files modified:** `deny.toml` (advisory ignores kept+expiry, reviewed), `PERFORMANCE_TARGETS.md` (12H-D-01 correction), `README.md`, `CHANGELOG.md`, `KNOWN_LIMITATIONS.md` (12E/12D/12H addenda), `REPRODUCIBLE_BUILDS.md`, `SUPPORTED_FEATURES.md`, `COMPATIBILITY_MATRIX.md`, 3 workflows (12C SHA-pinning), `reports/*` (per-phase), plus the Rust fixes: `compiler/nexa-lexer` boundary-safe slicing (F-12D-05) with regression test `multibyte_character_after_a_backslash_does_not_panic`, `compiler/nexa-format` fail-closed refusal (PD-10) with regression tests, `compiler/nexa-pkg` universal optional-dep locking (PD-13) with tests, `runtime/nexa-db`, `runtime/nexa-ui-android` (lint attribute), `compiler/nexa/tests/fuzz_mutation.rs` (harness + corpus), `compiler/nexa/tests/determinism_tests.rs` (NFR-COR-03 evidence), `.github/workflows/*.yml` (SHA pins + permissions), `.github/scripts/check_workflow_pinning.py` (+9 tests).
- **Files deleted:** none.
- **Dependencies added:** **zero** crates.io dependencies in Phase 12 (PD-7; every Tool install (cargo-deny/audit) lives only in CI).
- **Dependencies removed:** none.
- **Frozen crates modified in Phase 12:** `compiler/nexa-parser`, `nexa-sema`, `nexa-hir` — **none** (PD-11).

## 8. Build and Execution Results

Exact commands and observed results (all on the 12H finalization head unless
noted; full logs summarized per phase in the sub-reports):

```text
# Toolchain provisioning (12H)
prefix=/tmp/arena-rust-installed cargo install rust 1.97.0   → ok (prefix dir populated)
rustup toolchain/build 1.100.1 (rebuilt via component archives; RUSTDOCFLAGS for doctests)

# Baselines (re-verified 2026-12-26, Phase 12H §2.3)
cargo +1.97.0 test --workspace --lib --tests --offline --locked
  → 128 targets, 1248 passed, 0 failed
cargo +1.100.1 test --workspace --offline --locked
  → 164 targets, 1318 passed, 0 failed (incl. doctests)

# Nexa examples (1.97.0)
nexa new hello && nexa check hello -> ok; nexa build hello -> ok; nexa test hello -> ok
nexa run compact -> prints `Nexa`; nexa run pro -> prints `Nexa`
nexa run examples/01_hello.nx -> prints `Hello from native Nexa!`
nexa build --emit c examples/01_hello.nx -> hello_gen.c (4,439 lines), compiles with cc -std=c11
nexa fmt hello_with_comment.nx --check -> exit 1, file untouched (PD-10 fail-closed verified)
nexa doctor -> all checks pass
nexa targets -> 7 rows (1 x86_64-verified, 6 not claimed)
nexa plugin list -> E0846 fail-closed (default build)

# Interop (12H re-run 2026-12-26)
examples/interop/mathkit/run.sh --check  → ALL INTEROP CHECKS PASSED (exit 0)
examples/interop/c_caller/run.sh          → add=42, scale=6,-8, checksum=2282810 (exit 0)

# Android scaffold (12H)
gen_android_app example -> exit 0, 21 files (API 35, NDK r28+)

# Reproducibility (12C; CI re-verified on 12G/12H heads)
git archive → cargo generate-lockfile --offline under 1.97.0 and 1.100.1
  → byte-identical to committed Cargo.lock (0-line diff, both toolchains)
two clean --release --locked --offline builds → identical SHA-256 of target binary
  (CI 'Reproducibility' job green at ece6d21 / 9f875aa; pending at ce3dc72 at time of writing)

# Docs link gate (12H re-run 2026-12-26)
python3 (in-repo checker) → 275 markdown files, 0 broken relative links

# Perf (12F)
python3 benchmarks/compare_phase12f_runs.py → 80/80 metrics within rerun tolerance
```

## 9. Test Results

Totals (exact, at the 12H finalization head family; `docs/release/RELEASE_READINESS.md` §2 row 3):

| Category | Result |
|---|---|
| Unit (1.97.0, `--lib --tests`) | **1,248 passed / 0 failed** in 128 targets |
| Integration + doctests (1.100.1, `--workspace`) | **1,318 passed / 0 failed** in 164 targets |
| End-to-end | `agent_e2e_stdio`, `android_dispatch_e2e`, `ui_run_e2e`, Studio L3 CLI suite — all green in both totals |
| Conformance | `registry_conformance` 4/4; `trust_audit_revocation_security` 4/4; `manifest_security` 6/6 |
| Negative / regression | `multibyte_character_after_a_backslash_does_not_panic` (12D, fails pre-fix/passes post-fix); fmt fail-closed suite (12B); inventory gate self-test (12D); workflow-pin gate 9/9 (12C); unsafe-inventory gate (12D) |
| Fuzz/property | In-tree deterministic harness (12D §7): default 14,400 cases, 0 crashes; 5000 iters → 180,000 cases, 0 crashes; pre-fix 100k iters → 1 crash (F-12D-05); post-fix 3.6M cases, **0 crashes**. cargo-fuzz/nightly = documented blocker. |
| Platform | Linux x86_64 (claimed; CI matrix) + Android **emulator-only** (limited claim; 6/6 at final 12G heads; `dcb8123` 5/6 with A-12G-07). No device/macOS/Windows/iOS legs; PD-9. |
| Security | 12D suites + 12E sanitizer ledger (ASan/UBSan harnesses, generated C, 159 tests); `release-gates.yml` `Sanitizers` job green (12H head job `161009605684`, pass, observed 2026-12-26) |
| Performance | 12F harness suite; 20/20 harness tests green; benchmarks reruns §6 of 12F; results §11 below |

**No test was disabled, deleted or weakened in Phase 12.** Test-count
movements vs base are all *additions* (new regression/fuzz/inventory/gate
suites), itemized in §7 and the sub-reports.

## 10. GitHub Actions and CI

| Workflow | Trigger(s) | Role | Observed status |
|---|---|---|---|
| `ci.yml` (Nexa CI) | push/PR + `workflow_dispatch` (OQ-1/OQ-3 opt-in) | MSRV floor 1.97.0 (fmt/clippy `-D warnings`/tests); OQ-1 1.100.1 provisioning gate (fmt/clippy/tests/doctests); Interop (C/Python/Node); Docs, Links & Platform Matrix checker; Android OQ-3 manual leg | Green at every 12G head (`86d7426` `51966246878`/`51966253361`; `ece6d21` `51968390960`/`51968395836`; `9f875aa` `51969485011`/`51969492082`); 12H head observations below |
| `release-gates.yml` (Nexa Release Gates) | push/PR | Reproducibility (two clean builds hash compare); Sanitizers (generated-C ASan/UBSan/LSan); Supply chain (cargo audit + cargo deny pinned 0.23.0/0.22.3); SBOM + checksum manifest (CI artifact, not a release); Workflow supply-chain hygiene (SHA pins + least privilege, 9/9) | Green at 12G heads (`51968390962`, `51968395840`, `51969485027`, `51969492061`); 12H head `ce3dc72` (run `52072276677`): sanitizers **pass** `161009605684`, SBOM **pass** `161009606146`, hygiene **pass** `161009605970`, **reproducibility pending** `161009606042` (not claimed), **supply chain pending** `161009606076` (not claimed) |
| `android-9g.yml` (Android 9G Integration) | push/PR | Build Nexa UI API 35/NDK r28+; APK API 26/30/31/35 legs; `Canvas pixels + 9D input` emulator jobs (API 31, 35); 6,106,591–6,106,592 B debug APK | Green 6/6 at the final 12G heads (`ece6d21` `51968395913`; `9f875aa` `51969492078`); one observed red at `dcb8123` (`51967486188`, A-12G-07 harness race — not a product defect); 12H head `ce3dc72` (run `52072276753`): build legs **pass**, API 26/30/31/35 legs **pending at time of writing — not claimed** |

**Standing infrastructure notes (recorded, not fixed):** no standing
secret-scan job (W11-G2); no benchmark trend gate (W11-G1); no dedicated
named conformance job (W11-G3); branch protection on `main` unverifiable
from this token (`gh api` 403 / rulesets `[]`, W11-G4) — **no claim that
required checks protect `main` is made**; CI is ubuntu-only (W11-G5) — no
non-Linux leg exists and none is claimed. `gh workflow run`/re-run and
job-log download are 403 for this token; `OQ-3` (NDK r30 experiment) stays
`skipping` by design (manual/opt-in). The release-gates `workflow_dispatch`
path is unobserved in this session (W11-G6).

Artifacts (CI-only, not a release): SHA256SUMS, `build-info.txt` (source
revision + rustc/cargo versions + SOURCE_DATE_EPOCH), CycloneDX
`sbom.cdx.json` (53 components), all retention 30 days, produced by the
`SBOM + checksum manifest` job and pinned to the pushed revision.

## 11. Performance Results

Full record: `docs/release/PERFORMANCE_REPORT.md` (Phase 12F source of
truth; measured 2026-12-26 at `68df7f2`, profile **SB-2C4G**, 2 vCPU/3.9 GiB,
no KVM; ≥5 warm-ups + ≥30 measured iterations; medians/p95/p99/IQR; peak RSS
via `os.wait4`). Highlights:

- Compile/check: `nexa check` 01_hello **2.07 ms** (median); release compile 01_hello **983.7 ms** (incl. host `cc`); debug compile **364.7 ms** (in the `HW-DEV-LOW 100–500 ms` row's range, but on substitute profile — not declarable); C-emit only 3.80 ms; synthetic `nexa check` 1k/5k/10k lines ≈ 20/127/310 ms.
- Execution: release hello **1.04 ms**; fib30 O0/O1/O2 = 42.7/6.01/5.62 ms; interop mathkit binding **3.376 ns/call** (2M iters); HTTP loopback keep-alive **59,157 req/s** (p99 204 µs, 0 errors), new-connection **23,921 req/s** (p99 897 µs); UI host-only to first frame **4.51 ms** (`text_pipeline_init` 3.58 ms); steady-state frame pipeline **16.04 µs**; preview spawn **11.09 ms**; cache hit rate 9/10; no incremental speed-up observed (361.8 ms ≈ cold, H-4).
- Binary size: stripped `nexa` **14,750,480 B** (14.07 MiB, §4 row **met**); native stripped hello **51,480 B** (row **met**).
- Target-by-target (17 rows): **2 MET** (row 1 compiler CLI binary ≈14 MiB stripped; row 11 native hello binary ≈50 KiB stripped — both profile-independent). **9 UNMEASURED** (rows 2, 4, 6, 9, 10, 12, 13, 14, 15); the remainder measured-but-not-declarable on `SB-2C4G` per PD-12. Row 16's MVP keep-alive floor (≥15k req/s total) was exceeded (59.2k req/s) but the ≥50k req/s/vCPU target was **not** met (29.6k/vCPU), so row 16 is not declarable either way. No `HW-*` target is declared met anywhere.
- Rerun tolerance: 80/80 metrics within proposed bands (macro ±10 %, micro ±30 %, RSS ±5 %, HTTP ±30 % reporting-only); checker `benchmarks/compare_phase12f_runs.py`.

**Non-claims:** no `HW-DEV-LOW`/`HW-DEV-STD`/`HW-MOB-LOW` attainment; no device,
frame-time, startup or battery claim; no cross-hardware reproducibility claim;
no external (`wrk`-style) HTTP harness exists (H-5); the 10k-LOC incremental
row has no workload (H-3).

## 12. Security Findings

Full register: `docs/release/SECURITY_REVIEW.md` (PD-3 format, 12H). Index:

- **Critical: none (any phase).**
- **High — F-12D-05** (lexer panic on multi-byte char after `\`; availability/DoS via untrusted source): **Fixed** (boundary-safe slicing; regression test fails pre-fix/passes post-fix; corpus extended; found by the 12D fuzz harness at iteration 87,391/1.0M).
- **High — PD-10 / OQ-EDT-01** (`nexa fmt` silently deleted comments, exit 0): **Fixed** (fail-closed refusal for commented input; regression tests; re-verified 12H: exit 1, file untouched). The *feature* (comment-preserving whole-file formatter) remains absent by design — `OQ-EDT-01` OPEN, bounded by the refusal.
- **Medium — F-12D-04 / PD-14** (parser recursion depth; SIGABRT exit 134 at ≥128/≥512 nested levels): **Deferred, accepted by owner as Medium**; availability-only; no unsafety; frozen front end (PD-11); escalation triggers armed (see PD-14). A 600/2,000/5,000-deep probe in 12F **did not** fire any trigger.
- **Low/Info:** F-12D-01 (lints, fixed), F-12D-02 (fixed), F-12D-03 (16 crates lack crate-level lint — prospective only; CI gate compensates), F-12D-06 (tls/db unfuzzed), F-12D-07 (byte-boundary `prepare`; accepted, no change), F-12D-08 (deny.toml unmaintained ignores, expiry **2027-12-25**, reviewed), A-12G-07 (CI harness race; documented limitation), A-12G-06 (CLI column overflow), F-12C-1/2/3 (workflow refs — fixed; pin gate), F-12G-01/02 (claim accuracy — fixed).
- **No Critical/High is held as "Accepted residual risk"** — therefore **no** `Owner-approved PD-3-R<N>` line exists or is required by PD-3. None is fabricated.
- **Supply chain:** `cargo deny`/`cargo audit` pinned in CI; 53 packages, 0 sources; 5/12C-synthethic credential fixtures; no `secrets.*` in any workflow; 39/39 SHA-pinned references; top-level `contents: read` everywhere; no `pull_request_target`.
- **Boundaries:** TLS = system OpenSSL 3 only, `Tls12` floor fatal, no insecure path in production; NIDL/JSON deserialization bounded (MAX_DEPTH 64), strict-UTF-8, unknown-field/duplicate-key rejection; agent writes gated (`--allow-writes`) with ADR-0009 redaction; archives digest-first with traversal/bomb defenses; plugin broker non-default reference-only (`E0846`).
- **Residual risk (honest):** F-12D-06 (unfuzzed FFI crates), W11-G2 (no standing secret-scan job), 16 unlint-gated crates (F-12D-03), deny.toml ignores (expire 2027-12-25) — all recorded with owners and expiries; none accepted without the PD-3 vocabulary.

## 13. Issues Found and Root Causes

Phase 12 found (and dispositioned) the following significant issues:

1. **F-12D-05** — lexer panicked on `\` + multi-byte char (root cause: byte-index slicing at non-char boundary). Found by fuzzing (12D); not by inspection.
2. **PD-10/`OQ-EDT-01`** — whole-file formatter regenerated output dropping all comments with exit 0 (root cause: formatter lacked trivia preservation; the refusal is the fix).
3. **PD-13/`OQ-PKG-02`** — optional-dependency lock resolution differed by feature selection, tripping `--locked` drift (root cause: feature-conditional locking; fix: unconditional lock of all optionals, Cargo model).
4. **F-12D-04** — unbounded recursion in the frozen parser on crafted input (root cause: no depth counter; frozen — PD-11; not fixed).
5. **A-12G-07** — Android API-35 input job injected `Enter` before window focus (root cause: fixed `sleep 5`; correct fix specified in 12G §7.4; not applied in Phase 12 to avoid unreviewed change inside a release audit).
6. **A-12G-06** — `adapter list` version column overflow misaligned 2 of 7 rows (cosmetic; owner recorded).
7. **12H-D-01** — `PERFORMANCE_TARGETS.md` §2 labelled `HW-DEV-LOW` as "matches current sandbox … Yes" (root cause: stale Phase 08 wording pre-PD-12; corrected 2026-12-26).
8. **12H-D-02/03/04** — README/CHANGELOG/guides lacked the onboarding set and pointers (onboarding gap; fixed this workstream).
9. **W11-G1..G7** — audit gaps (benchmark trend, standing secret-scan, named conformance job, branch protection 403, ubuntu-only CI, unobserved dispatch, A-12G-07) — recorded, none blocking, all owner actions.
10. **deny.toml unmaintained ignores** (rustybuzz/ttf-parser; unmaintained class, no vulnerability, expiry 2027-12-25) — reviewed, kept with upgrade path.
11. **Wi-12F findings** — no incremental speed-up (H-4), no 10k-LOC workload (H-3), no external HTTP harness (H-5), `HW-DEV-LOW` mislabel (H-2, fixed).
12. **Historical drift (12B)** — stale banners (`RECOVERY_ENGINE.md`, `COMPATIBILITY_STRATEGY.md`, `REGISTRY_SECURITY.md`), duplicate ADR-0035 number, OQ status conflicts (`OQ-UI-16`, `OQ-PKG-01`, `OQ-PLG-01`, `OQ-AGT-02/03`), missing `OQ-ALLOC-01` register entry, `reports/PHASE_10_5_REPORT.md` absent — each recorded or corrected in 12B (R-3/R-4/R-13/R-14); the absent 10.5 report was **not fabricated**.

## 14. Issues Fixed

| Issue | Root cause | Fix | Regression test |
|---|---|---|---|
| F-12D-05 lexer panic | byte-index slicing after `\` | char-boundary-safe slicing | `multibyte_character_after_a_backslash_does_not_panic` (fails pre-fix) |
| PD-10/`OQ-EDT-01` fmt comment loss | no trivia preservation | fail-closed refusal for commented files, all modes, exit ≠ 0, file untouched | fmt fail-closed suite (12B); plus ADR-0042 localized path untouched |
| PD-13/`OQ-PKG-02` optional-dep lock drift | feature-conditional resolution | universal lock of all optional deps (Cargo model) | `registry_conformance` + locking tests (12D §4); PD-13 decision record |
| F-12D-01/02 unused/FFI lints | missing attribute/scope | `#[allow]` + scoped justification (12D) | inventory gate self-test (12D) |
| 12C supply-chain hygiene | 24 mutable action refs; unpinned cargo-audit | SHA-pinned 39/39 refs; audit pinned 0.23.0; gate added | `check_workflow_pinning.py` + 9 tests; CI job `workflow-hygiene` green |
| 12H-D-01 HW-DEV-LOW mislabel | stale profile label pre-PD-12 | corrected + dated note | PERFORMANCE_TARGETS.md diff (12H) |
| 12H-D-02/03/04 onboarding gaps | missing guides/quick-start/CHANGELOG entry | 11 guides + README map + CHANGELOG Unreleased | link gate 275/275; executed quick-start path in 12H |
| R-5 lockfile churn | toolchain formatting drift | **verified zero churn** via regeneration under both toolchains (byte-identical) | `--locked` suites green both toolchains |
| F-12C-1/2/3 | mutable refs / repo-content scan fixtures | pinning + documented fixture set | 12C report §3 |
| Android anomaly `42b68f0` | emulator input race | quarantined as A-12G-07; documented limitation | not fixed in 12D/12G/12H (PD-9; avoid unreviewed change) |

## 15. Unresolved and Deferred Issues

For each: description → severity → impact → why unresolved → workaround →
owner → next action → next-phase blocker?

1. **F-12D-04** — parser unbounded recursion → **Medium** → SIGABRT on crafted 128/512+-deep input → frozen front end (PD-11) → do not feed hostile source; use default stack sizes → post-RC Core workstream (needs PD-11 freeze-lift) → acceptance: diagnostic on over-limit inputs → **no**.
2. **A-12G-07** — Android API-35 emulator input-job race → **Low–Medium** → CI red on injected-key Enter → fixed-`sleep` harness; fix is specified (wait `NEXA_UI_OK` + `dumpsys` focus check; bounded retry; never relax `outcome=dispatched`) → CI owner/Android workstream → acceptance: 3 consecutive green input jobs → **no** (claim is emulator/limited).
3. **F-12D-03** — 16 crates without crate-level unsafe lint → **Low** → prospective unreviewed `unsafe` could enter unnoticed → 3 of the 16 are frozen (PD-11) → CI inventory gate fails on any unbaselined site → next cycle hygiene → **no**.
4. **F-12D-06** — tls/db `unsafe`-heavy code unfuzzed → **Info** → review-only assurance for FFI edges → no cargo-fuzz/nightly in this environment → ASan/UBSan harnesses + review → post-RC hardening → **no**.
5. **W11-G1..G4** — benchmark trend / secret-scan job / named conformance gate / branch protection → **Low/Info** → process hygiene, not product → recorded with dispositions → repo owner / CI owner → **no**.
6. **H-3** — no 10k-LOC workload → perf-row unmeasurable → largest in-tree source file is 134 lines; synthetic probe is context-only → do not cite the row → post-RC corpus authoring → **no**.
7. **H-4** — no incremental build speed-up → perf limitation → recompilation granularity design (ADR-0010 scope); not a regression → do not claim incremental gains → post-RC design → **no**.
8. **H-5** — no wrk-style external HTTP harness → HTTP rows are loopback-only → recorded → `nexa-bench` labelled in-tree → post-RC harness or reworded row → **no**.
9. **R3** — independent (second-host) rebuild → **Info** → R-criterion unmet → environment provides one host → same-host two-build equality + CI reproducibility job (when observed green) is all that exists → post-RC second host or owner decision → **no** (criterion 7 met at stated scope).
10. **DENY ignores** (rustybuzz/ttf-parser) → **Info** → unmaintained vendored stack in text shaping → no upstream fix exists; expiry forces re-review 2027-12-25 → per-id scoping; upgrade path recorded (harfrust/skrifa) → next dependency cycle → **no**.
11. **OQ-EDT-01** — whole-file comment preservation feature → **High (feature)** → silent data loss if removed loudly → refusal shipped instead → localized ADR-0042 path works today → ADR-0042 expansion → **no**.
12. **OQ-PKG-01/OQ-PLG-01/OQ-REG-01/02/OQ-AGT-01/02/03/OQ-EDT-02/OQ-REC-01/02/OQ-LSP-01/02/OQ-UI-*/OQ-RND-*/OQ-TXT-*/OQ-GFX-*/OQ-NAV-*/OQ-ANI-*/OQ-A11Y-*/OQ-LAY-*/OQ-CMP-*/OQ-ALLOC-01/OQ-PRV-01/02/03/04/OQ-UI-16** — all preserved **OPEN** per the standing protocol; none closed by inference in Phase 12; each bounds a specific claim (registry, plugin sandbox, formatting, agent stability, LSP warm index, UI/a11y matrix, heap profiler) → disposition tables in Phase 11/12 sub-reports carry the closure conditions. **None blocks a source-only RC.**

## 16. Incomplete or Experimental Features

- **Preview family** (TUI/SVG/Web viewer/screenshot) — preview-grade; screenshot SVG-only (PNG → exit 2, `OQ-PRV-01`).
- **Studio headless** — read-only boundary prototype; no browser mutation transport; `studio_l3_cli.rs` green but feature-incomplete.
- **Interop adapters beyond C-ABI** — `python-embedded` experimental; `android-jni`/`flutter`/`kotlin-jvm`/`react-native`/`wasm-plugin-host` **Designed** only. None may be advertised.
- **Android (`nxr-mobile`)** — Canvas pixel renderer CI-verified on **emulators only**; text shaping coverage is partial (missing-glyph APIs reported `unsupported`, records in `UI_CAPABILITY_INVENTORY.md`); native input dispatch on real devices unverified; `aarch64-linux-android` target row stays `planned`.
- **Agent API v1** — read-only default; writes behind `--allow-writes`; no warm socket; no stable symbol identity; no ownership-aware extraction (`OQ-EDIT-02` fails closed).
- **NACR recovery stages A–E** — bounded safe-subset; `OQ-REC-01/02` OPEN (snapshot retention/GC measurement is **not** done; storage growth unmeasured).
- **LSP L1/L2** — stateless stdio; no warm index; D2/DAP and profilers `E0847`.
- **Package manager** — local/offline only; no public registry (PD-1); `OQ-REG-01/02` OPEN; resolution fun/ffi semantics per PD-13.
- **Backends** — Backend-0 only; LLVM/Cranelift/WASM/WASI absent by design (PD-4/PD-5).
- **iOS/desktop/web native renderers** — not implemented; no claim.
- **Heap profiler / allocation stats** — `E0847`; not functional.

## 17. Technical Debt

Prioritized (P1 = schedule before any next release claim implying it; P2 = next cycles; P3 = hygiene):

- **P1 — A-12G-07 harness fix** (specified; 12G §7.4); blocks trust in the Android gate, not the RC.
- **P1 — F-12D-004/12E-2 Core debt closure** (P0.1/P0.2/P0.3/P1.1): language correctness work under a future freeze-lift; until closed the safe-subset wording stays fenced.
- **P2 — H-3 corpus authoring** (real 10k-LOC closure target); **H-4 incremental granularity** (ADR-0010); **H-5 external harness** (wrk-class) — all performance-claim blockers.
- **P2 — W11-G1/G2/G3** (trend gate, secret-scan job, named conformance job) — CI ergonomics/hygiene.
- **P2 — F-12D-03/06** (lint coverage; FFI fuzzing) — security hygiene.
- **P3 — deny.toml upgrade** (harfrust/skrifa) before 2027-12-25.
- **P3 — R3 second-host rebuild**; branch protection (W11-G4); ≥1 non-Linux CI leg or explicit repo-wide decision that none will exist.
- **P3 — Studio write path when designed**; **LSP warm index**; **NACR storage measurement**; **heap profiler** (`OQ-ALLOC-01`).
- **Engineering debt:** 1,416-line in-tree "largest program" scale vs aspirational 100k-LOC rows; host tool builds via `cc` in CLI tests (environment coupling); `Cargo.lock` v-format stays as committed (12C verified byte-stable).
- **Process debt carried honestly:** Phase 10.5 report absent (not fabricated); advisory DB reachability exists only in CI; branch protection unverifiable with this token.

## 18. Compatibility Matrix

Full matrix: `docs/release/COMPATIBILITY_MATRIX.md` (12G refresh, 12H
finalized). Reproduced summary:

| Surface | Verified at 12H head | Evidence |
|---|---|---|
| Rust 1.97.0 (MSRV) | ✅ green | CI MSRV job green at all observed 12H/12G heads (MSRV job `161009605414` pass, `52072276680`) |
| Rust 1.100.1 (pinned, `rust-toolchain.toml`) | ✅ green | OQ-1 gate green at 12G heads; 12H local run 1,318/0/164; CI leg pending at `ce3dc72` — not claimed there |
| `x86_64-unknown-linux-gnu` | ✅ verified target | CI + Release Gates + local |
| `aarch64-unknown-linux-gnu` | ⚪ experimental | descriptor only |
| Windows (gnu/msvc), macOS (x86_64/aarch64) | ⚪ planned | PD-9; no runners |
| `aarch64-linux-android` | ⚪ planned (❌ not claimed) | emulator green ≠ verified (12G §5.2) |
| Android emulator (Canvas, API 26–35) | ⚠️ emulator-only, evidence yes | 12G head runs 6/6 (including A-12G-07 incident at `dcb8123`); 12H head pending |
| C ABI interop | ✅ verified | CI Interop job + mathkit re-run (12H) |
| Python / Node | ⚠️ experimental / example-grade | mathkit legs green; no support claim |
| JNI/Flutter/Kotlin/RN/WASM-host | ❌ designed | adapter `designed`; never adjacent to "supported" |
| Wasmtime/WASI 0.3 | ❌ unsupported | `E0846`; PD-4 |
| Toolchains beyond Rust | n/a | none vendored |

## 19. Reproduction Instructions

Linux x86_64 (the only claimed host), from a clean clone of the branch:

```bash
# 1. Toolchains (offline-capable component archives; see docs/tooling/SANDBOX_RUST_SETUP.md)
export RUSTUP_HOME=/tmp/rustup CARGO_HOME=/tmp/cargo      # any writable prefix
rustup toolchain install 1.97.0     # MSRV floor
rustup toolchain install 1.100.1    # pinned (rust-toolchain.toml)

# 2. Baselines
cargo +1.97.0 test --workspace --lib --tests --offline --locked   # expect 1248 passed / 0 failed / 128 targets
cargo +1.100.1 test --workspace --offline --locked                # expect 1318 passed / 0 failed / 164 targets (doctests included)

# 3. Example end-to-end
cargo +1.97.0 run -p nexa --bin nexa -- new /tmp/hello
cargo +1.97.0 run -p nexa --bin nexa -- check /tmp/hello
cargo +1.97.0 run -p nexa --bin nexa -- build /tmp/hello
cargo +1.97.0 run -p nexa --bin nexa -- test /tmp/hello

# 4. Interop (C ABI) — requires cc and python3
examples/interop/mathkit/run.sh --check
examples/interop/c_caller/run.sh

# 5. Gates (as in CI)
python3 .github/scripts/check_workflow_pinning.py
python3 tools/security/unsafe_inventory.py --check
python3 tools/verify/sanitizer_evidence.py --check
python3 tools/release/platform_matrix.py --check

# 6. Benchmarks (optional; 12F record is the reference)
python3 benchmarks/compare_phase12f_runs.py
```

**Limits of reproduction:** same-host only for the numbers; emulator jobs
need KVM (or fall back to software accel, slower); advisory DB access
exists only for CI runners; macOS/Windows/devices are unreachable here
(PD-9) — do not attempt or claim them.

## 20. Next Phase Handoff

**Phase 12 is COMPLETE upon the owner's acceptance of this report. Phase 13
is NOT started here and may only begin under its own brief.** Required for
whoever picks up next:

- **Inputs:** this report; `docs/release/RELEASE_READINESS.md` (the verdict **input**; the verdict is in §1 of this report); `docs/release/{SECURITY_REVIEW,PERFORMANCE_REPORT,SUPPORTED_FEATURES,KNOWN_LIMITATIONS,COMPATIBILITY_MATRIX,REPRODUCIBLE_BUILDS}.md`; sub-reports 12A–12H in `reports/`; PR #49 (OPEN at time of writing).
- **A source-only RC declaration is an owner action:** choosing the exact commit, naming it (tag), writing the release notes from `CHANGELOG.md` Unreleased + this report, and publishing per PD-6's disabled-by-default design. **Nothing about Phase 12 authorizes that action.** The owner should also re-run `gh pr checks 49` (or the post-merge equivalent) at the exact head named for the RC; jobs that were pending at the writing of this report (reproducibility/supply-chain/Android at `ce3dc72`) must be observed green — or their status quoted honestly — before any external communication.
- **Completed prerequisites:** criteria 1–11 (§4.2); all RC-blockers (§4.3); security register signed (PD-3).
- **Missing prerequisites for anything beyond a source-only RC:** second-host rebuild observation (R3); Android physical-device evidence (PD-9); signing/provenance authorization (PD-6); public registry decision (OQ-REG-01/02); the four owner actions W11-G1..G4; closure of H-3/H-4/H-5 before any perf-claim update; PD-11 freeze-lift for 12E-2.
- **Risks:** A-12G-07 (CI reliability optics); F-12D-04 arming conditions (any trigger fires → BLOCKED-PD-3 for the next cycle); deny.toml expiry 2027-12-25 (forced re-review); branch protection unverified (W11-G4) — merges should land via PR with visible checks.
- **Recommended first tasks (next cycle only):** (1) observe/record final CI at the declared RC head; (2) fix A-12G-07 per the specified harness change; (3) scope 12E-2 freeze-lift ADR for Core debt; (4) author the H-3 corpus or reword the target row; (5) decide W11-G1..G4 with the repo owner; (6) execute deny.toml upgrade (harfrust/skrifa) before expiry.
- **Files the next agent must read:** this file; `PHASE_12_PLAN.md` §7; `PHASE_12_DECISIONS.md` (PD-1…PD-14); `SECURITY_REVIEW.md` §4/§8; `KNOWN_LIMITATIONS.md` (12H addendum); `12H_REPORT.md` §2/§5 (obs runs); `12G_REPORT.md` §7.4/§8.3; PR #49 checks.

## 21. Final Honest Assessment

**What actually works (verified by execution, not inspection):** building
from source on x86_64 Linux with Rust 1.97.0/1.100.1; `nexa` CLI lifecycle
(new/check/build/run/test/doctor/targets); Compact and Pro both printing
correctly; 01_hello end-to-end (4,439-line generated C → cc → binary);
interop through the C ABI with real checksums; the package manager's
local/offline resolution with digest-first extraction; the agent API's
read-only default and gated writes; the whole CI gate set on ubuntu
runners (fmt, clippy, both toolchains, sanitizers, reproducibility
(12C-verified), SBOM, pinning hygiene, interop, docs/matrix checkers);
the Android emulator matrix (API 26–35) with one documented flake;
same-host reproducibility of the build.

**What does not work / is not claimed:** iOS/macOS/Windows/physical devices
(no runners, PD-9); Wasmtime/WASI execution (`E0846` by design, PD-4);
LLVM/Cranelift (PD-5); public registry (neither exists nor is claimed);
incremental build acceleration (H-4 finding); a 10k-LOC incremental check row
(no workload — H-3); an wrk-class HTTP harness (H-5); any HW-DEV-* target
attainment (all measurements are `SB-2C4G`-labelled substitutes); heap
profiling and D2/DAP (`E0847`); whole-file comment-preserving formatting
(refusal shipped instead; `OQ-EDT-01`); a signed release or provenance
trail (nothing published, PD-1); second-host reproducibility (R3 open);
independent third-party security audit (E18; none exists — this review is
flushes from Phase 12 evidence, not certification).

**The maintainer question.** Is this tree releasable as a source-only
release candidate? On the evidence in this report and the referenced
ledgers: **yes — every §7.1 criterion is met; every RC-blocker is cleared
by an owner decision; the residual risk is known, named, owned, and fenced.**
Is this tree releasable as a signed binary, a public registry package, or a
device-verified Android product? **No — those do not exist, were never
authorized, and are not implied by this verdict.**

**What must happen next:** the owner reviews this report and PR #49,
re-confirms CI at the exact declared head, and either declares a source-only
RC (an owner action, performed nowhere in this repository) or holds the
merge pending named blockers. Whichever the owner decides, Phase 12
concludes here: the evidence is recorded, the non-claims are explicit, and
Phase 13 must not be started from this session.

## Addendum — CI observation at the closure head `64ab198` (2026-12-26)

At the time §10 and the `RELEASE_READINESS.md` headnote were written, three
jobs at `ce3dc72` were pending and were deliberately not claimed. The
closure commit `64ab198` itself was observed to a fully green matrix on
PR #49 (`gh pr checks 49`, exit 0, observed 2026-12-26T16:40Z, runs
`52073109800`, `52073109807`, `52073109796`): MSRV floor 1.97.0 pass, OQ-1
1.100.1 pass, Docs/Links pass, Interop pass, **Reproducibility pass**
(`161012237481`), **Supply chain pass** (`161012237552`), Sanitizers pass,
SBOM pass, workflow-hygiene pass, Android API 26/30/31/35 legs pass
(emulator; API 35 input job green this run), Android build legs pass.
OQ-3 remains **skipping** by design. This addendum updates the CI ledger
only; no measurement, test result or verdict changes.
