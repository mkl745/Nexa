# Nexa Phase 12 Report (12A) — Phase 12 Planning & Release-Gate Design

Planning-only report for sub-milestone **12A** of Phase 12 (Hardening, Security, Performance, Compatibility, and Release), in the 21-section Part V structure of `docs/NEXA_MASTER_PROMPTS.md`. Deliverable plan: `docs/release/PHASE_12_PLAN.md`. No implementation, no audit execution, no OPEN-question resolution, no ADR change, no frozen-crate change, no release claim, and **12B has not been started**.

## 1. Executive Summary

Phase 12 is opened as a planning phase only. The plan splits it into sub-milestones **12B–12H** (12B claim audit and documentation reconciliation; 12C build, reproducibility, and CI release gates; 12D security audit and fuzzing; 12E compiler/runtime correctness and Core-debt verification with fixes gated behind a freeze-lift; 12F performance and low-resource measurement; 12G platform/UI/compatibility verification; 12H release documentation and the final RC decision). For each, the plan defines scope, verification, applicable existing tests/scripts/CI, external resources, honest unverifiability, and gates.

The baseline entering Phase 12 reproduces the Phase 11 report exactly:

| Toolchain / scope | Passed | Failed | Suites | Result |
|---|---:|---:|---:|---|
| Rust 1.97.0, `cargo test --workspace --lib --tests --offline --locked` | 1,228 | 0 | 123 | matches |
| Rust 1.100.1, `cargo test --workspace --offline --locked` (full, incl. doctests) | 1,298 | 0 | 159 | matches |
| Rust 1.100.1, `nexa*` subset (33 doctest suites / 4 tests added to 123 non-doc) | 1,232 | 0 | 156 | matches |

Key findings that shape the plan:

1. **Reproduced user-facing defect:** `nexa fmt <file>` exits 0 with no warning and removes all comments from the file (12A reproduction on a scratch copy in `/tmp`). Phase 11 recorded this only as Medium (OQ-EDT-01). The plan classifies it as an RC-BLOCKER pending owner decision PD-10.
2. **Core memory-safety debt (P0.1, P0.2, P0.3, P1.1)** remains fenced, not universally closed. Any safe-subset memory-safety claim is blocked (B-1, PD-2).
3. **Release machinery is absent:** no release workflow, no checksums, no SBOM, no `cargo audit`/`deny`, no sanitizer/fuzz/reproducibility CI, and six Master-required release documents do not exist.
4. **Physical-device, Windows/macOS/iOS, Wasmtime/WASI, and independent-rebuild evidence cannot be produced in this sandbox** and are marked UNVERIFIABLE-HERE with conditions.
5. **Two named preconditions did not exist as described:** `reports/PHASE_10_5_REPORT.md` is missing (closure evidence is distributed across the 10.5 sub-reports and `CORE_DEBT_PLAN.md`), and `SUPPORTED_FEATURES.md`/`COMPATIBILITY_MATRIX.md` are missing. Neither was fabricated.

No release is claimed. The Phase 12 release decision cannot be made until the sub-milestones in the plan complete.

## 2. Phase Status

**12A (this report): `PASSED_WITH_DOCUMENTED_LIMITATIONS`**

Contract §15 basis:
- Required deliverables are produced and committed (`docs/release/PHASE_12_PLAN.md`, `reports/PHASE_12_12A_PLAN_REPORT.md`).
- Baseline counts match the Phase 11 report exactly on both toolchains, so `BLOCKED` on an unexplained mismatch does not apply. One early 1.100.1 run failed a doctest; the cause was a sandbox linker flag not reaching rustdoc (the fix is `RUSTDOCFLAGS`). That was environment setup, not a repository defect, and the counts reproduced exactly after the fix.
- Limitations are explicit and bounded: no Phase 12 audit, no sanitizer/fuzz/security/performance/platform run, and several required outputs are absent (§4, §15).
- `PASSED` is not selected because the planning deliverables carry documented limitations (UNVERIFIABLE-HERE items and PD decisions needing owners).

**Phase 12 overall: `INCOMPLETE`** — planning opened; no Phase 12 workstream is complete; no release candidate exists.

## 3. Repository Baseline

- **Starting commit:** `de983124feb589372aeb9ccb92313c415a31bbbf` (`main`, merge of PR #46 `mkl745/arena/74fa198f-nexa`).
- **Branch:** `arena/a02de3bf-nexa` (status `active`; base as stated in the branch note).
- **PR #46 state:** `MERGED` into `main` (verified with `gh pr view 46`; headRefOid recorded there was `374efe4…`). Phase 11 fix commits `c34305126c217156320b5514c991344d0867e8aa`, `c3be097…`, and `cddf8ddcfef09e1f68c91a85055a8a229219c23f` are ancestors of HEAD. `2e24431ef39651d2f42c7e2aa51943c7cecf9c02` is also an ancestor.
- **Clone state:** the clone was shallow (1 commit). `git fetch --unshallow origin` was run to make history verifiable. This changed `.git` metadata only; the working tree was not altered.
- **Initial working tree status:** clean (`git status --porcelain` empty). No unrelated dirty files existed, so none needed preserving.
- **Drift check:** no drift from the branch note; HEAD equals the base commit. Frozen crates `compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir` have no diff since `2e24431`.
- **Environment:** Arena sandbox, Debian 12 (bookworm), Linux 6.1.158+ x86_64; 2 vCPU; ~3.9 GiB RAM; no `/dev/kvm`; ~21 GB disk; outbound access limited to `github.com`, `codeload.github.com`, `api.github.com`, `registry.npmjs.org`, `pypi.org`, `files.pythonhosted.org`. crates.io is not reachable.
- **Toolchain 1.97.0:** `rustc 1.97.0 (2d8144b78 2026-07-07)`, `cargo 1.97.0 (c980f4866 2026-06-30)`, `rustfmt 1.9.0-stable`, `clippy 0.1.97`. Provisioned from `arena-rust-toolchain[all]==1.97.0` wheels at `/tmp/arena-rust-installed/prefix/bin`. No `rustdoc`.
- **Toolchain 1.100.1:** `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1 (3acc79c0c 2026-11-05)`, `rustdoc 1.100.1 (20ddd0171 2026-11-25)`. Provisioned from `rustc-bin{,-driver,-llvm}==1.100.1` at `/tmp/rust100/rust/bin`. No `rustfmt`/`clippy` in this wheel set.
- **CI at base:** Nexa CI push run `51797953069` (headSha `de983124`): SUCCESS. Jobs: Docs/Links/Spikes SUCCESS, MSRV 1.97.0 SUCCESS, OQ-1 Rust 1.100.1 SUCCESS, Interop SUCCESS, OQ-3 Android Experiment 9A SKIPPED (manual).

## 4. Objectives and Acceptance Criteria

Objectives come from the 12A brief. The Master Phase 12 criteria are assessed in `docs/release/PHASE_12_PLAN.md` §3.

| # | Requirement | Result | Evidence | Status |
|---|---|---|---|---|
| 1 | Read the Phase 12 spec (Master Phase 12, all 12 workstreams + acceptance criteria) | Done | `docs/NEXA_MASTER_PROMPTS.md` lines ~2375–2640 | Met |
| 2 | Read Contract §2, §3, §11, §12, §14, §15; Part VI DoD | Done | `docs/NEXA_MASTER_PROMPTS.md` Part I §§2,3,11,12,14,15; Part VI | Met |
| 3 | Read `reports/PHASE_11_REPORT.md` and 11A–11H reports | `PHASE_11_REPORT.md` read in full (§§1–21). The individual 11A–11G sub-reports were **not** opened in 12A; they are deferred to 12B's claim audit | Plan §§1, 9 | Partial (sub-reports deferred) |
| 4 | Read `PHASE_10_5_REPORT.md` | **Not present.** Closure evidence read from `PHASE_10_5{B..J}_REPORT.md`, `CORE_DEBT_PLAN.md`, `KNOWN_LIMITATIONS.md` | Plan §1.1 | Gap recorded (R-3) |
| 5 | Read `PHASE_10_REPORT.md`, `PHASE_09_REPORT.md`, `PROJECT_AUDIT.md`, `HYGIENE_FIX*_REPORT.md` | `PHASE_10_REPORT.md` §15 (Core debt U1–U10) and its closure note read. `PHASE_09_REPORT.md`, `PROJECT_AUDIT.md`, `HYGIENE_FIX_REPORT.md`, `HYGIENE_FIX_2_REPORT.md` **not** opened in 12A (deferred to 12B) | Plan §§1, 9 | Partial (deferred to 12B) |
| 6 | Read `docs/release/KNOWN_LIMITATIONS.md`, SUPPORTED_FEATURES, COMPATIBILITY_MATRIX | KNOWN_LIMITATIONS: section headings enumerated and its opening and Phase 11 sections read; each heading is registered and classified in plan §9.4. SUPPORTED_FEATURES and COMPATIBILITY_MATRIX are **absent** | Plan §1.1, §9.4 | Partial (full body re-read deferred to 12B) / gap recorded (R-2) |
| 7 | Read ROADMAP, MVP_DEFINITIONS, NFR, SECURITY_MODEL, PERFORMANCE_TARGETS | ROADMAP Phase 12 row and Phase 11/12 notes, NFR requirement IDs, SECURITY_MODEL §5, PERFORMANCE_TARGETS §§2–4 read. `MVP_DEFINITIONS.md` **not** opened in 12A | Plan §§2, 3, 5 | Partial (MVP_DEFINITIONS deferred to 12B) |
| 8 | Read docs/decisions (all ADRs) | Status lines of ADR-0013, 0017, 0028, 0034–0040, 0042, 0045, 0046 read; ADR index (`docs/decisions/README.md`) present. Other ADR bodies **not** re-read in 12A | Plan §1, §9 | Partial — full ADR re-read deferred to 12B/12D; no ADR changed |
| 9 | Read `.github/workflows/*` | Structure read (jobs, triggers, permissions, action refs) in `ci.yml` and `android-9g.yml` via targeted inspection | Plan §1.1, §2 WS 6/11 | Met |
| 10 | Provision Rust 1.97.0 (PyPI, Section 0) | Done | §8 commands | Met |
| 11 | Provision 1.100.1 doctest path if fetchable | Done (wheels fetched; rustdoc present) | §8 | Met |
| 12 | Verify baselines: 1.97.0 1,228/0/123; 1.100.1 1,232/0/156 nexa* and 1,298/0/159 full | 1.97.0 matches; 1.100.1 full matches; nexa* subset derived exactly from the same log (33 `nexa*` doctest suites, 4 tests) | §9 | Met |
| 13 | Mismatch → exact per-suite delta; unexplained → BLOCKED | No unexplained mismatch. Initial 1.100.1 run: one doctest failed with a self-contained-linker error (env: `RUSTDOCFLAGS` missing); rerun matches exactly | §8, §13 | Met |
| 14 | Check Arena checkout / PR #46 state; recover if drift | PR #46 MERGED; no drift; tree clean; history made verifiable via unshallow | §3 | Met |
| 15 | Plan doc for sub-milestones 12B–12H with gates, dependencies, resources, unverifiable items, release criteria | Done | `docs/release/PHASE_12_PLAN.md` §§4–7, 10 | Met |
| 16 | Release-readiness criteria: met / unmet / unverifiable | Done | Plan §§3, 7.2, 7.3 | Met |
| 17 | Preserve OPEN OQs, deferred capabilities, Core debts, limitations with owner/next action and class | Done | Plan §9 (every Phase 11 §15 OQ row + Phase 10 U1–U10 + CORE_DEBT_PLAN P0–P2 + KNOWN_LIMITATIONS headings) | Met |
| 18 | Do not implement, start 12B, resolve OQ, or change frozen parser/sema/HIR | No source changes; no OQ resolved; frozen diff empty | §7, §8 | Met |
| 19 | HARD GATE: commit plan doc + report | Committed (§14) | §14 | Met (see §14 for commit hash and push result) |
| 20 | Stop after report; do not start 12B | Stopped | §20 | Met |

## 5. Work Completed

1. Verified the repository state: branch, HEAD, PR #46 state, ancestry of Phase 11 fix commits, clean tree, frozen-crate diff.
2. Made history verifiable with `git fetch --unshallow origin` (metadata only).
3. Provisioned Rust 1.97.0 (PyPI `arena-rust-toolchain` wheels, manual reassembly and zstd extraction per `SANDBOX_RUST_SETUP.md` §1) and Rust 1.100.1 (`rustc-bin*` wheels per §2).
4. Ran the Rust 1.97.0 baseline: `cargo test --workspace --lib --tests --offline --locked` → 1,228 passed / 0 failed / 123 suites, exit 0.
5. Ran the Rust 1.100.1 baseline. The first run stopped at a doctest with a self-contained linker error caused by `RUSTFLAGS`-only linker override; I reran with `RUSTDOCFLAGS` set. Result: 1,298 passed / 0 failed / 159 suites (123 non-doc + 36 doctest), exit 0; `nexa*` subset 1,232 / 0 / 156.
6. Ran a disk-recovery step during the baseline: the first 1.100.1 attempt exhausted the 21 GB disk (1.97.0 build artifacts ~8.7 GB). I deleted only my own scratch directories under `/tmp` (`nexa-target-197`, `nexa-target-100` partial build, wheel downloads, combined archive). No repository files were touched.
7. Reproduced the `nexa fmt` comment-loss behavior on a scratch file under `/tmp/fmtcheck` (input and output recorded in §8). Source not modified.
8. Checked CLI truth sources (`nexa targets`, `nexa doctor`, `nexa adapter list`) against Phase 11 §18.
9. Gathered structural facts for the plan: `Cargo.lock` (53 packages, 0 `source =` lines; base `version = 4` absent at HEAD), `forbid(unsafe_code)` coverage (18 library crates with `src/lib.rs` lack it), textual `unsafe` counts, workflow `permissions`/action pinning, sandbox hardware, and existing benchmark headers.
10. Wrote `docs/release/PHASE_12_PLAN.md` (sub-milestones 12B–12H; gates; external resources; unverifiable register; release criteria; PD decisions; preserved OQ/limitation register; handoff rules).
11. Wrote this report.

## 6. Architecture and Design Decisions

No ADR was created, changed, or re-statused. Decisions proposed in the plan (for owner acceptance, not adopted by this report):

- **Gate-class vocabulary** for Phase 12 open items: RC-BLOCKER, RC-REMEDIATE, RC-LIMITATION, UNVERIFIABLE-HERE (plan §0).
- **Sub-milestone decomposition** 12B–12H with 12E split into evidence (12E-1, no frozen edits) and fixes (12E-2, gated behind PD-11 freeze-lift) (plan §4–§5).
- **RC acceptance rule:** a documented limitation may ship only with scope exclusion, fail-closed test, owner, and KNOWN_LIMITATIONS entry (plan §7.3).
- **Proposed classification** of B-1 to B-8 (blockers), R-1 to R-14 (remediation), L-1 to L-18 (limitations) (plan §7.3).
- **Scope of Phase 12** vs ROADMAP: the ROADMAP's Phase 12 row includes an LLVM release backend, continuous fuzzing, and SLSA/Sigstore; the Master Phase 12 prompt does not list LLVM. This is a divergence to be decided (PD-5), not resolved here.
- **Wasmtime packaging:** the latest Wasmtime release requires Rust 1.98.0, above the Nexa floor of 1.97 (ADR-0017 MSRV floor). Any change requires an ADR (PD-4); none is proposed as adopted.

## 7. Repository Changes

- **Files created:**
  - `docs/release/PHASE_12_PLAN.md`
  - `reports/PHASE_12_12A_PLAN_REPORT.md`
- **Files modified:** none (tracked). `.git` metadata changed by `git fetch --unshallow` (history only).
- **Files deleted:** none in the repository. Sandbox scratch directories under `/tmp` were deleted to recover disk space (not repository content).
- **Modules added:** none.
- **Dependencies added/removed:** none. `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, and `vendor/` are unchanged.
- **Frozen crates:** `compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir` unchanged.

## 8. Build and Execution Results

Commands and observed results (environment variables abbreviated where noted):

```bash
# Toolchain 1.97.0 (PyPI wheels; manual reassembly + zstd extraction, SANDBOX_RUST_SETUP.md §1)
python3 -m pip download -d /tmp/rust-dl "arena-rust-toolchain[all]==1.97.0"
# … extract data1..3, concatenate parts, zstd-untar to /tmp/arena-rust-installed
export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH CARGO_HOME=/tmp/cargo-home
rustc --version      # rustc 1.97.0 (2d8144b78 2026-07-07)
cargo --version      # cargo 1.97.0 (c980f4866 2026-06-30)
rustfmt --version    # rustfmt 1.9.0-stable (2d8144b788 2026-07-07)
cargo clippy --version  # clippy 0.1.97 (2d8144b788 2026-07-07)

# Toolchain 1.100.1 (CI-parity doctest path)
python3 -m pip download --no-deps -d /tmp/rust-dl100 "rustc-bin==1.100.1" "rustc-bin-driver==1.100.1" "rustc-bin-llvm==1.100.1"
python3 -m pip install -q --no-deps --target /tmp/rust100 /tmp/rust-dl100/rustc_bin-1.100.1-*.whl /tmp/rust-dl100/rustc_bin_driver-1.100.1-*.whl /tmp/rust-dl100/rustc_bin_llvm-1.100.1-*.whl
export PATH=/tmp/rust100/rust/bin:$PATH CARGO_HOME=/tmp/cargo-home100
export RUSTFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"
export RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"   # required for doctests
rustc --version      # rustc 1.100.1 (20ddd0171 2026-11-25)
rustdoc --version    # rustdoc 1.100.1 (20ddd0171 2026-11-25)

# Baseline 1.97.0
CARGO_TARGET_DIR=/tmp/nexa-target-197 cargo test --workspace --lib --tests --offline --locked
#   → exit 0; 123 test-result suites; passed 1228; failed 0

# Baseline 1.100.1 (first attempt, RUSTFLAGS only)
CARGO_TARGET_DIR=/tmp/nexa-target-100 cargo test --workspace --offline --locked
#   → exit 101; doctest runtime/nexa-async/src/lib.rs (line 54) FAILED:
#     "the self-contained linker was requested, but it wasn't found"
#   (environment: RUSTDOCFLAGS not set; the first attempt also hit "No space left on device")

# Baseline 1.100.1 (rerun with RUSTDOCFLAGS)
CARGO_TARGET_DIR=/tmp/nexa-target-100 cargo test --workspace --offline --locked
#   → exit 0; 159 test-result suites; passed 1298; failed 0
#   → nexa* doctest suites: 33; passed 4; → nexa* scope 156 suites / 1232 passed

# Frozen crate diff (since 2e24431)
git diff --stat 2e24431 HEAD -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir   # empty

# Defect reproduction (scratch copy; repository untouched)
cd /tmp/fmtcheck && printf '// keep this comment\nfn main() {\n    // inner note\n    let x = 1;\n}\n' > sample.nx
/tmp/nexa-target-100/debug/nexa fmt sample.nx ; echo exit=$?      # exit=0, no warning
cat sample.nx                                                       # "fn main() {\n    let x = 1;\n}"

# CLI truth sources
/tmp/nexa-target-100/debug/nexa targets                     # x86_64-unknown-linux-gnu verified; aarch64-unknown-linux-gnu experimental; windows-gnu/msvc, apple-darwin x2, aarch64-linux-android planned
/tmp/nexa-target-100/debug/nexa doctor                      # "doctor: all checks passed"
/tmp/nexa-target-100/debug/nexa adapter list adapters       # 7 manifests; c-abi verified; python-embedded experimental; others designed
```

Not run in 12A: `cargo fmt --check`, `cargo clippy`, the Docs job, `python3 -m unittest discover -s benchmarks/tests`, benchmark harnesses, fuzzing, sanitizers, security tools, Android workflows. These are assigned to later sub-milestones (plan §5).

## 9. Test Results

| Category | Result | Exact failures / limitation |
|---|---|---|
| Unit | Included in 1.97.0 `--lib` and 1.100.1 non-doc suites: 1,228 passed | 0 failed |
| Integration | Included in the same totals | 0 failed |
| End-to-end | Not separately run in 12A (CLI spot-checks only: `nexa targets`, `doctor`, `adapter list`, `fmt`) | Full e2e is part of the baseline totals |
| Doctest | 1.100.1 full: 36 doctest suites = 33 `nexa*` suites (4 tests passed) + 3 vendored suites (66 tests passed, per Phase 11 §9) | 0 failed after `RUSTDOCFLAGS` fix |
| Regression | Baseline reproduced exactly (Phase 11 §9 counts) | 0 delta |
| Fuzz/property | **Not applicable** in 12A (not run) | No fuzz claim |
| Platform | Linux x86_64 only (sandbox) | No Windows/macOS/Android device run |
| Security | Not run in 12A | Findings listed in §12 |
| Performance | **Not applicable** in 12A | No new benchmark |

Note on doctest counts: the 1.100.1 log has 36 doctest suites: 33 `nexa*` suites with 4 passing tests in total, plus 3 vendored suites (`tinyvec`, `unicode_ident`, `unicode_normalization`) with 66 passing tests reported in Phase 11 §9 (this run's totals reconcile to 1,298 overall, as in Phase 11). The suite-level reconciliation: 123 + 33 = 156 suites / 1,228 + 4 = 1,232 passed (`nexa*` scope); 156 + 3 = 159 suites / 1,232 + 66 = 1,298 passed (full).

## 10. GitHub Actions and CI

- **Workflows:** `Nexa CI` (`.github/workflows/ci.yml`; triggers: push to `main` and `arena/**`, pull_request, plus manual job for OQ-3); `Android 9G Integration` (`.github/workflows/android-9g.yml`; push on `main` and `arena/**` with path filters, pull_request with path filters, `workflow_dispatch`).
- **Base commit CI:** Nexa CI push run `51797953069` at `de983124` — SUCCESS (jobs in §3).
- **Android 9G at `2e24431`:** push run `51644164709` — SUCCESS for APK build and API 26/30/31/35 x86_64 emulator jobs. Emulator evidence at an older head; no physical device.
- **12A commit CI:** not pre-claimed in this report. The post-push run is observed separately and reported in the session summary (Phase 11 used the same convention).
- **Skipped jobs:** OQ-3 Experiment 9A (`workflow_dispatch` only).
- **Gaps identified (not changed in 12A):** no release workflow; no `cargo audit`/`cargo deny`; no SBOM; no checksums; no sanitizer, fuzz, or reproducibility jobs; `android-9g.yml` has no `permissions:`; `dtolnay/rust-toolchain@master` is an unpinned mutable reference.

## 11. Performance Results

**Not applicable** for 12A — no benchmark was executed. Existing data (not re-measured): `benchmarks/results/phase05_baseline.json` (2026-12-16, git SHA `32685b4`, rustc 1.97.0, cc 12.2.0, Intel Xeon, x86_64, c11 backend); `benchmarks/results/phase10_5j_ui_runtime.json` (host-only UI runtime). Hardware of this sandbox (2 vCPU, ~3.9 GiB RAM, no KVM) is **not** `HW-DEV-STD`, `HW-DEV-LOW`, or `HW-MOB-LOW`; it must not be presented as any of them. Performance targets in `PERFORMANCE_TARGETS.md` remain provisional and unmeasured for Phase 12.

## 12. Security Findings

No new vulnerability was exploited or fixed in 12A. Observations recorded for 12D and 12B:

| Finding | Severity (proposed) | Impact | Disposition / remaining risk |
|---|---|---|---|
| `nexa fmt <file>` silently removes all comments, exit 0 | **High** proposed (Phase 11 had Medium as OQ-EDT-01); PD-10 | Silent loss of user source comments; no warning; can hide intent in reviewed code | Plan B-2: RC-BLOCKER until fail-closed or preserving fix with regression test; root cause in 12B |
| 87 textual `unsafe {` occurrences and 1 `unsafe fn` in `compiler/`, `runtime/`, `backend/`, `tools/` `.rs` files (grep count; not audited) | Unknown until inventoried | Memory-safety boundary | 12D inventory |
| 18 library crates lack `#![forbid(unsafe_code)]` (e.g., `nexa-ffi`, `nexa-db`, `nexa-tls`, `nexa-platform`, `nexa-ui`, `nexa-ui-android`, `nexa-preview`) | Medium (review item) | Unsafe use not structurally prevented in those crates | 12D: justify or attribute |
| `nexa-tls` links system OpenSSL 3; `nexa-db` links system SQLite | Medium supply-chain item | Build outcome depends on host libraries; not vendored; reproducibility | 12C/12D |
| `dtolnay/rust-toolchain@master` mutable action ref; `android-9g.yml` has no `permissions:` | Medium CI hygiene | Supply-chain drift; least privilege not explicit | 12C |
| Plugin residual risks (Phase 11 §12: broker bugs, output poisoning, supply-chain compromise, side channels, underlying Wasmtime/OS bugs, confused deputy) | High (Phase 11) | As per Phase 11 | Carried into 12D register; no closure claimed |
| `OQ-PLG-02` OS secondary sandbox absent | High hardening | Broker and linear memory are the only boundary | 12D design; L-2 |
| `nexa doctor` statement "ASan+UBSan tested" for x86_64 | Unverified claim | Could overstate sanitizer coverage | 12B verification |

No secrets were observed in the reviewed workflow files or planning inputs; a full secret scan belongs to 12D.

## 13. Issues Found and Root Causes

| Issue | Severity / impact | Root cause and evidence | Disposition / next action |
|---|---|---|---|
| `nexa fmt` deletes comments silently (exit 0) | High proposed; user-visible data loss | Whole-file AST formatter drops comments (Phase 11 OQ-EDT-01); CLI does not refuse or warn for commented input (observed) | Plan B-2; root cause and fix approach to 12B/12E with PD-10 |
| 1.100.1 doctest failure in `runtime/nexa-async` (`self-contained linker`) | Environment only | Linker override set via `RUSTFLAGS` only; rustdoc test compiles need `RUSTDOCFLAGS` | Documented in plan §1 and §8; fix the sandbox recipe in 12B (R-6). Not a repository defect |
| First 1.100.1 run and 1.97.0 build exhausted disk | Environment only | Two large target directories (1.97.0 ~8.7 GB) on a 21 GB disk | Scratch removed; no repository change |
| `reports/PHASE_10_5_REPORT.md` missing (named in the 12A brief; absence already noted in `PHASE_11_11A_DESIGN_REPORT.md`) | Documentation gap | Closure evidence split across 10.5 sub-reports | R-3 (12B): cite real evidence; no fabricated report |
| `docs/release/SUPPORTED_FEATURES.md` and `COMPATIBILITY_MATRIX.md` missing | Documentation gap (required by Master Phase 12) | Not produced in Phase 11 | R-2 (12G/12H) |
| Six Master-required release docs missing (`RELEASE_READINESS`, `SECURITY_REVIEW`, `PERFORMANCE_REPORT`, `REPRODUCIBLE_BUILDS`, plus the two above) | RC-REMEDIATE | Phase 12 not yet started | 12H |
| Two files numbered ADR-0035 (`core-owned-event-transfer`, `native-pixel-renderer-workstream`) | Governance hygiene | Duplicate number | R-3 (12B); renumbering needs PD-8 |
| `Cargo.lock` format churn: base `version = 4` removed; 242 insertions / 139 deletions in the lock diff vs `2e24431` | Reproducibility hygiene | Phase 11 lock regeneration (confirmed by `git show 2e24431:Cargo.lock` vs HEAD) | R-5 (12C, PD-7) |
| Phase 11 count gaps (11E final counts; 11F ledger `1,178/112` vs `1,205/117`) | Historical reporting gap | Logs not retained in repository | R-4 (12B): search for logs; else record as unrecoverable |
| Stale status banners and OQ wording conflicts (Phase 11 §13) | Documentation drift | Multiple documents not reconciled | R-3 (12B) |
| `OQ-ALLOC-01` missing authoritative register entry | Governance | Not added in Phase 11 | R-3 (12B); no status invented |

## 14. Issues Fixed

None. 12A is planning-only and the brief forbids implementation. The doctest environment problem was fixed only in the sandbox command environment, not in repository files. The `nexa fmt` defect is reproduced and recorded, not fixed.

Commit record (HARD GATE): the planning commit adds exactly the two files above on branch `arena/a02de3bf-nexa`, titled `docs(phase-12): 12A planning — release-gate design and sub-milestone plan`. The commit hash, push result, and post-push CI status are reported in the session summary, because a report cannot record the hash of the commit that contains it.

## 15. Unresolved and Deferred Issues

All items are recorded in full in `docs/release/PHASE_12_PLAN.md` §§7.3, 9. Summary of Phase 12 gating items:

| Item | Severity | Impact | Why unresolved | Workaround | Owner / component | Next action | Blocks next phase? |
|---|---|---|---|---|---|---|---|
| B-1 Core ownership/memory-safety debt (P0.1, P0.2, P0.3, P1.1) | High | Safe-subset memory-safety claim blocked | Freeze-lift and sanitizer evidence needed (ADR-0034) | Fences retained | Compiler Core | 12E-1 evidence; 12E-2 with PD-11 | No for 12B; yes for any memory-safety claim |
| B-2 `nexa fmt` comment loss | High (proposed) | Silent data loss | Formatter scope (OQ-EDT-01) | Use localized editing; avoid whole-file fmt on commented files | Format / CLI | 12B root cause; PD-10 | No for 12B; yes for RC |
| B-3 Security register and owners | High | No Phase 12 findings register | Phase 12 not yet executed | None | Security | 12D | Yes for RC |
| B-4 Artifact traceability | High (if artifacts) | No checksum/SBOM/repro evidence | No release workflow | Source-only label (PD-1) | Release | 12C/12H | Yes if artifacts |
| B-5 Device/platform claims | High (if claimed) | UNVERIFIABLE-HERE | No devices/runners | Claim removal | UI/mobile | 12G with PD-9 | Yes if claimed |
| B-6 WASI/Wasmtime claims | High (if claimed) | Only reference sandbox exists | crates.io blocked; MSRV 1.98 > 1.97 | Fail-closed `E0846` | Plugin/runtime | PD-4 | Yes if claimed |
| B-7 Public registry claims | Medium (if claimed) | No public service; unauthorized | Not authorized | Local/loopback only | Registry | Separate authorization | Yes if claimed |
| B-8 Native pixel-fidelity claims | High (if claimed) | No native renderer | Renderer workstream absent | Preview only | UI | Out of Phase 12 unless PD-1 | Yes if claimed |
| Phase-level unverifiable items (plan §6) | Various | Cannot be observed here | Sandbox limits | Labels/outstanding | Release | 12C–12G on proper runners | Depends on claims |

Phase 11 OPEN OQs, deferred capabilities, and limitations are preserved without status change in plan §9 (every ID from Phase 11 §15 and Phase 10 §15 U1–U10).

## 16. Incomplete or Experimental Features

Carried into Phase 12 unchanged (classification per Contract §3, from Phase 11 §16 and 12A checks):

| Feature / claim | Classification | Boundary |
|---|---|---|
| Agent API v1 | Implemented with limitations | Read-only default; gated writes; OQ-AGT-01..03 |
| Semantic editing | Implemented for bounded localized operations | Whole-file `nexa fmt` comment loss (B-2); ownership-sensitive extraction gated |
| NACR Stages A–E | Implemented (safe subset) | Snapshot GC and partial models open (OQ-REC) |
| Package manager, lockfile v2 | Implemented (local/offline) | No public registry; lock policy open |
| Registry protocol | Implemented as local conformance harness | No public service |
| Compatibility/migration | Implemented with bounded T1 scope | OQ-CMP-01/02 |
| LSP / Studio L3 | Implemented staged | Warm index open; read-only |
| Debug/profile | D1 and P1 implemented | D2 DAP and P2 heap/UI profilers deferred (`E0847`) |
| Plugin security host | Implemented offline/reference scope | WASI 0.3 execution unavailable (`E0846`); OS sandbox open |
| Native UI renderer / full preview | Blocked / deferred inherited scope | Preview TUI/SVG only |
| Android verification | Emulator CI only (older head) | No device; no fresh claim at base |
| Wasmtime/WASI 0.3 | Unsupported in this build | Fails closed |
| Public release artifacts, signing, SBOM | Planned | Not present |

## 17. Technical Debt

Prioritized (highest first); none is hidden:

1. **P0 — Core soundness debt** (B-1): P0.1, P0.2, P0.3, P1.1 under ADR-0034/0035/0036/0037 narrow acceptances; freeze-lift required (PD-11).
2. **P0 — `nexa fmt` comment loss** (B-2): silent data loss; fix or fail closed; regression test (PD-10).
3. **P1 — Release evidence hygiene** (R-3, R-4, R-5, R-6): doc drift, OQ status conflicts, missing `OQ-ALLOC-01` register entry, duplicate ADR-0035, count gaps, lockfile churn, sandbox recipe.
4. **P1 — CI and supply chain** (R-7): audit/deny, SBOM, checksum, sanitizer/fuzz/repro jobs, permissions, SHA-pinned actions, release workflow design.
5. **P1 — Security register and unsafe inventory** (R-8, R-9): 18 crates without `forbid`, textual unsafe counts, fuzz harness, plugin residual risks, OQ-PLG-02.
6. **P1 — Plugin engine decision** (PD-4, OQ-PLG-01 status): Wasmtime MSRV 1.98 vs floor 1.97.
7. **P2 — Measurement** (R-10): no Phase 12 benchmarks; provisional targets; no HW-DEV-STD/HW-MOB-LOW data.
8. **P2 — Documentation/onboarding** (R-12): six required release docs; tutorials and guides; examples tested or labelled.
9. **P2 — Deferred capabilities** (L-3, L-7, L-14): D2 DAP, P2 profilers, warm LSP index, native pixel renderer.

## 18. Compatibility Matrix

Verified-by-observation in 12A (CLI truth sources; not a certification):

| Surface | Observed state | Limitation |
|---|---|---|
| Rust 1.97.0 / x86_64 Linux | 1,228 / 0 / 123 suites (`--lib --tests`) | No rustdoc in this wheel |
| Rust 1.100.1 / x86_64 Linux | 1,298 / 0 / 159 full; 1,232 / 0 / 156 `nexa*` | rustfmt/clippy not in wheel; CI is authority for those |
| Target `x86_64-unknown-linux-gnu` | verified (`nexa targets`) | Only fresh-verified host |
| Target `aarch64-unknown-linux-gnu` | experimental | Not verified here |
| Targets `x86_64-pc-windows-gnu`, `x86_64-pc-windows-msvc`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, `aarch64-linux-android` | planned | No runs |
| Adapter `c-abi` | verified (`nexa adapter list`) | Limited to documented ABI |
| Adapter `python-embedded` | experimental | — |
| Adapters `android-jni`, `flutter`, `kotlin-jvm`, `react-native`, `wasm-plugin-host` | designed | Not verified-compatible |
| Android emulator CI (API 26/30/31/35 x86_64) | green at `2e24431` (run `51644164709`) | Emulator only; older head |
| Wasmtime / WASI 0.3 | unavailable; fails closed | — |
| Languages (Compact / Pro) | Surface parity covered by edit/tests | Whole-file fmt (B-2) |

## 19. Reproduction Instructions

```bash
# 0. Repository state
cd /home/user/Nexa
git fetch --unshallow origin            # only if the clone is shallow
git rev-parse HEAD                      # expect de983124feb589372aeb9ccb92313c415a31bbbf (base)
git status --porcelain                  # expect empty before work starts

# 1. Toolchain 1.97.0 (see §8 for the full extraction steps)
export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH CARGO_HOME=/tmp/cargo-home
export CARGO_TARGET_DIR=/tmp/nexa-target-197
cargo test --workspace --lib --tests --offline --locked   # expect 1,228 passed / 0 failed / 123 suites

# 2. Toolchain 1.100.1 (doctest path)
export PATH=/tmp/rust100/rust/bin:$PATH CARGO_HOME=/tmp/cargo-home100
export CARGO_TARGET_DIR=/tmp/nexa-target-100
export RUSTFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"
export RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"
cargo test --workspace --offline --locked                 # expect 1,298 passed / 0 failed / 159 suites

# 3. Frozen-crate guard
git diff --stat 2e24431 HEAD -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir   # empty

# 4. Defect reproduction (fmt)
cargo build --offline --locked -p nexa
printf '// keep\nfn main() {\n    // inner\n    let x = 1;\n}\n' > /tmp/s.nx
./target/debug/nexa fmt /tmp/s.nx; echo $?   # observed: exit 0, comments removed

# 5. CLI truth sources
./target/debug/nexa targets
./target/debug/nexa adapter list adapters
./target/debug/nexa doctor
```

Disk: each toolchain's full test target can exceed 8 GB; keep at least 20 GB free or clean between runs.

## 20. Next Phase Handoff

- **Required inputs:** `docs/release/PHASE_12_PLAN.md`; this report; `reports/PHASE_11_REPORT.md` (§§13, 15–17, 20); `docs/NEXA_MASTER_PROMPTS.md` Phase 12 and Part V/§15; `docs/specification/ROADMAP.md` Phase 12 row; `docs/release/KNOWN_LIMITATIONS.md`; `docs/compiler/CORE_DEBT_PLAN.md`; ADR-0034 through ADR-0040, ADR-0042, ADR-0046.
- **Completed prerequisites:** Phase 11 `PASSED_WITH_DOCUMENTED_LIMITATIONS` (merged); baseline counts reproduced on both toolchains; frozen crates unchanged; plan and report.
- **Missing prerequisites:** owner decisions PD-1 through PD-12 (plan §8) — PD-1 (scope) and PD-6/PD-7 (authorizations) are needed before 12C; PD-10 needed before 12B can close the `nexa fmt` item; PD-11 needed before 12E-2; PD-9 needed before 12G device claims. Physical devices, macOS/Windows runners, Wasmtime, clang sanitizers, and external review are not available here (plan §6).
- **Risks:** a green CI does not prove Core soundness, platform coverage, or release readiness; the `nexa fmt` data-loss defect is user-visible and currently mis-classified as Medium; Core debts remain safety-relevant; `Cargo.lock` churn affects reproducibility claims; the sandbox has limited CPU/disk and cannot run sanitizers or fuzzers at scale.
- **Recommended first tasks for 12B:**
  1. Re-verify the §1 baseline at the 12B head (both toolchains; set `RUSTDOCFLAGS` for 1.100.1).
  2. Build the Workstream 1 claim matrix from the sources in plan §5.1.
  3. Root-cause the `nexa fmt` comment loss with a regression fixture under `tests/`; do not fix without PD-10.
  4. Apply the documentation reconciliation items (plan §5.1 items 4–7) without changing ADR status or OQ status.
  5. Confirm the frozen-crate diff remains empty.
- **Files the next agent must read:** `docs/release/PHASE_12_PLAN.md` (§§0, 1, 5.1, 7, 8, 9, 11), `reports/PHASE_12_12A_PLAN_REPORT.md`, `reports/PHASE_11_REPORT.md`, `docs/release/KNOWN_LIMITATIONS.md`, `docs/tooling/SANDBOX_RUST_SETUP.md`, `docs/tooling/SEMANTIC_EDITING.md`, `docs/decisions/ADR-0034-core-ownership-debt-before-semantic-editing.md`, `docs/decisions/ADR-0042-semantic-editing-and-source-preservation.md`.
- **Next phase unblocked?** 12B is unblocked (documentation/claim-audit work). No Phase 12 sub-milestone after 12B is unblocked until its PD dependencies are decided. Phase 12 as a whole is `INCOMPLETE`.

## 21. Final Honest Assessment

**What actually works (verified at base `de983124`):** the repository builds and its test suites pass with exactly the counts Phase 11 reported on both Rust 1.97.0 and Rust 1.100.1; the CLI reports the same target and adapter tiers Phase 11 documented; the frozen front end is unchanged; main CI is green for its non-manual jobs.

**What does not work or is not claimed:** `nexa fmt` silently deletes comments; Core ownership debt remains fenced and not universally closed; no release machinery (checksums, SBOM, audit, sanitizer/fuzz/reproducibility jobs, release workflow) exists; six required release documents do not exist; no Phase 12 security review, performance run, or platform run has been performed; no physical device, macOS/Windows/iOS, Wasmtime/WASI execution, public registry, or independent rebuild is available in this environment.

**What must happen next:** the owner decides PD-1 through PD-12; 12B corrects the claim surface and root-causes `nexa fmt`; 12C adds the release gates and lockfile normalization once authorized; 12D–12G produce the evidence the plan requires, with unverifiable items labelled honestly; 12H states a release decision that is either RC-ready with named limitations or NOT READY with named blockers. This 12A report does not authorize a release, a public registry, signing, or publication.
