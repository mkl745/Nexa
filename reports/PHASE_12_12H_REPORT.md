# Phase 12H Report — Release Readiness Matrix, Final Release Decision and Phase 12 Closure

> **Document status:** Phase 12H execution record (2026-12-26), built
> incrementally — one section per step commit (Hard Gate rule 7).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.7 (12H scope), §6
> (unverifiable here), §7 (release-readiness decision criteria) — normative.
> **Brief:** Phase 12H session brief (Master Prompt Phase 12 Workstreams
> 10–12 + acceptance criteria), including the release-owner **PD-3 sign-off
> (2026-12-26)** executed in this session.
> **Decisions:** `docs/release/PHASE_12_DECISIONS.md` — PD-1 … PD-14, with the
> **PD-3 addendum (12H)** recorded in this session's first commit.
> **Phase 12 overall status after this phase:** assigned in §1 and in the
> closure report `reports/PHASE_12_REPORT.md`.
> **12H primary status:** assigned in §1 at completion.

## 1. Status

**Phase 12H is in progress** as this report is built section-by-section; this
section is finalised at the closing commit. The final verdict is recorded in
`reports/PHASE_12_REPORT.md` §2 and in the Phase 12 closure summary here.

## 2. Preconditions: checkout drift, toolchains, baselines

### 2.1 Checkout drift (found and recovered safely)

The session opened on branch `arena/7debe82d-nexa` with `HEAD` at the base
commit `15229c3` and the entire 12B–12G work present only as **uncommitted
working-tree modifications and untracked files** — the branch pointer had
regressed to the base. Recovery, without force-push, rewrite, or any history
change:

1. `git fetch origin` → the remote branch existed and its tip was `217d9e9`
   (the 12G final head, matching the brief's recorded 12G history).
2. Content identity was verified **before** touching anything:
   `git add -A && git diff --cached origin/arena/7debe82d-nexa` → **0 lines of
   difference** — the working tree was byte-identical to the remote tip.
3. `git reset -q && git reset --hard origin/arena/7debe82d-nexa` → branch
   restored to `217d9e9`; `git status` clean; nothing was lost and no file on
   disk changed (content was already identical).

No unrelated dirty files existed (the tree was clean after alignment). Remote
reachable; plain `git push` used for all 12H commits.

### 2.2 Toolchains (plan §0 recipe)

Both toolchains re-provisioned from PyPI wheels this session (the sandbox
`/tmp` is not persisted across sessions): 1.97.0
(`rustc 1.97.0 (2d8144b78 2026-07-07)`, cargo 1.97.0, rustfmt 1.9.0-stable) and
1.100.1 with `RUSTFLAGS` **and** `RUSTDOCFLAGS` linker overrides per the 12B
recipe (`rustc 1.100.1 (20ddd0171 2026-11-25)`, includes rustdoc).

### 2.3 Baselines re-verified at the 12G head, before any 12H change

| Command | Expected (12G report §12.1) | Observed | Verdict |
|---|---|---|---|
| 1.97.0 `cargo test --offline --locked --lib --tests -j 4` | 1,248 passed / 0 failed / 128 targets | **1,248 / 0 / 128** | exact match |
| 1.100.1 `cargo test --workspace --offline --locked -j 2` (incl. doctests; `RUSTFLAGS`+`RUSTDOCFLAGS` override) | 1,318 passed / 0 failed / 164 targets | **1,318 / 0 / 164** | exact match |
| `python3 -m unittest discover -s benchmarks/tests` | 20 | **Ran 20 — OK** | match |
| `python3 -m unittest tools.security.test_nesting_depth_probe` | 9 | **9 — OK** | match |
| `python3 -m unittest tools.security.test_unsafe_inventory` | 17 | **17 — OK** | match |
| `python3 -m unittest tools.verify.test_sanitizer_evidence` | 9 | **9 — OK** | match |
| `python3 -m unittest tools.release.test_platform_matrix` | 18 | **18 — OK** | match |
| `python3 -m unittest tools.release.test_ui_inventory_check` | 11 | **11 — OK** | match |
| `python3 -m unittest tools.release.test_text_shape_probe` | 11 | **11 — OK** | match |
| `python3 .github/scripts/test_check_workflow_pinning.py` | 9 | **9 — OK** | match |

Disk: the 21 GB sandbox cannot hold two full builds; the 1.97.0 target dir
(8.9 GB) was removed after its count was recorded, then the 1.100.1 suite ran
green. No `.rs` file changes are part of this phase (docs and Python tooling
only), so the gate re-verified at the closing head stands on these runs.

## 3. PD-3 sign-off (precondition to the release decision)

**Executed as the first 12H act, as the session brief requires.** The release
owner signed the security-disposition standard; the signed record and its full
text live in `docs/release/PHASE_12_DECISIONS.md` — see the section
"PD-3 Addendum (Phase 12H, 2026-12-26): PD-3 signed" (verbatim standard,
consequences, authority line). The original `BLOCKED-PD-3` text is preserved,
annotated as superseded; the summary-table row and the section title were
annotated explicitly — no silent edit.

What this changes:

| Question | Before (12G §11) | After (12H) |
|---|---|---|
| Is plan §7.1 criterion 5 ("security register complete; every finding has owner and disposition") satisfiable? | Not by construction (`BLOCKED-PD-3`) | **Yes — decidable on evidence** (audit result in §Security review) |
| Is `BLOCKED-PD-3` still open? | Yes, carried | **No — closed by the owner's signature, 2026-12-26** |
| Does the signature auto-accept any Critical/High residual risk? | n/a | **No.** No Critical/High finding stands as "Accepted residual risk" in the current register, so no `Owner-approved PD-3-R<N>` line is required — and none is fabricated |

What it does not change: `BLOCKED-PD-9`, `BLOCKED-PD-11`, `12E-2` (still
blocked), `F-12D-04` (Medium, PD-14), `OQ-EDT-01` (OPEN), `OQ-TXT-03/04/05`
(OPEN). No release is declared by the sign-off itself; the release decision is
made on evidence in the closing sections of this report and in
`reports/PHASE_12_REPORT.md`.

*(Subsequent sections are appended in the order the steps are executed;
Hard Gate rule 7 — each step carries code/tests/docs plus its report section
in one commit.)*

## 4. WS10 — Documentation and onboarding verification (plan §5.7 item 2, R-12)

### 4.1 What was missing and what was created

`docs/guides/` contained only `GETTING_STARTED.md`. The W10 list in the
Master Prompt and plan §5.7 item 2 requires the set below; it now exists.
Every document carries a dated status header; every command block is either
**executed at the Phase 12H head** (marked inline) or explicitly
**illustrative** (Android steps 2–5; one install line; PATH install;
`cargo run -p nexa-server`).

| W10 requirement | Delivered at | Evidence / label |
|---|---|---|
| Installation guide | `docs/guides/INSTALLATION.md` | build steps executed (nexa binary built and run); PATH install marked illustrative |
| Quick start | `docs/guides/QUICK_START.md` | `nexa new → check → build → test` executed 2026-12-26 (observed output quoted); the three `nexa run` examples executed |
| Language tutorial | `docs/guides/LANGUAGE_TUTORIAL.md` | snippets taken from `examples/language/` and `valid_core.nx`; `errors.nx` executed (exit 0) |
| Compact/Pro comparison | `docs/guides/COMPACT_VS_PRO.md` | both hello files executed; normative ref `COMPACT_PRO_EQUIVALENCE.md` |
| Compiler architecture | `docs/architecture/COMPILER_ARCHITECTURE.md` (exists, Phase 01 baseline — retained; describes frozen design) | spot-checked; statements remain accurate (design doc, not behaviour claim) |
| Runtime documentation | `docs/runtime/RUNTIME_API.md`, `PROFILES.md`, `ASYNC_MODEL.md` (exist) | spot-checked; its limits section is current (pending futures unsupported) |
| Backend tutorial | `docs/guides/BACKEND_TUTORIAL.md` | `nexa build --emit c` executed (4,439-line C11 out); `nexa-server` sample documented with its non-executed commands marked as such |
| Android tutorial | `docs/guides/ANDROID_TUTORIAL.md` | generator step **executed** (`gen_android_app` → 21-file scaffold listed); cross-compile/APK/emulator marked CI-only; no device claim |
| Interop guide | `docs/guides/INTEROP_GUIDE.md` | `mathkit/run.sh --check` re-run at the 12H head: `ALL INTEROP CHECKS PASSED`; `c_caller/run.sh` re-run: `add=42, scale=6,-8, checksum=2282810` — identical to 12G |
| Package management | `docs/guides/PACKAGE_MANAGEMENT.md` | task-oriented; normative ref `docs/tooling/PACKAGE_MANAGER.md`; PD-13 (OQ-PKG-02 resolved) stated |
| Troubleshooting | `docs/guides/TROUBLESHOOTING.md` | fmt refusal **executed** (exit 1, untouched file); plugin `E0846` **executed**; `E0920` on no-main fixture **executed**; rest cited from 12D/12E/12F records |
| FAQ | `docs/guides/FAQ.md` | no executable claims; links verified by the docs link gate (273 md / 0 broken) |
| Migration/versioning guide | `docs/guides/MIGRATION.md` | aligns with `COMPATIBILITY_STRATEGY.md` §2; migrate CLI surface checked against `nexa --help` |
| Contribution guide | `CONTRIBUTING.md` (exists, retained) | — |
| Security policy | `SECURITY.md` (exists, retained) | — |

### 4.2 Examples: tested vs labelled illustrative (the W10 rule)

Executed 2026-12-26 at the 12H start commit (Rust 1.97.0 debug build;
commands quoted in the guides):

- `nexa new hello` → `check` → `build` → `test` → `run` — green; binary
  under `target/debug/x86_64-unknown-linux-gnu/hello`
- `nexa run examples/language/hello_compact.nx` / `hello_pro.nx` — both print `Nexa`
- `nexa run examples/native/01_hello.nx` — prints `Hello from native Nexa!`
- `examples/interop/mathkit/run.sh --check` — ALL INTEROP CHECKS PASSED
- `examples/interop/c_caller/run.sh` (`NEXA=…`) — `add=42`, `scale=6,-8`, `checksum=2282810`
- `nexa build … --emit c` — Backend-0 emission verified
- `nexa fmt` on a commented file — refusal, exit 1 (PD-10 behaviour)
- `nexa plugin list` (default features) — `E0846` fail-closed
- `nexa new` output tree + `nexa doctor` — all checks passed (gdb/perf absences reported as optional)
- `gen_android_app` example — 21-file Android scaffold generated and listed
- `nexa targets` / `nexa --help` — outputs quoted verbatim in the guides

Labelled illustrative (never executed here, marked in-document): PATH
install line in INSTALLATION.md; `cargo run -p nexa-server -- …` lines
(sample documented from source; tests run in CI); Android tutorial steps
2–5 (no SDK/NDK/KVM); `cargo run` commands that need a phone/emulator.

### 4.3 Documentation defects found and fixed in this step

| ID | Severity | Finding | Disposition |
|---|---|---|---|
| **12H-D-01** | Low (claim accuracy) | `docs/specification/PERFORMANCE_TARGETS.md` §2 marked `HW-DEV-LOW` as "matches current sandbox … **Yes**" — false under PD-12 (sandbox is `SB-2C4G`); the 12F/12G handoff H-2 | **Fixed** — row corrected; dated correction note added below the table; no other §2/§4 rows changed |
| **12H-D-02** | Info | README "Documentation map" omitted the new guides and said "ADR-0029" while the tree holds ADR-0046 | **Fixed** — map rewritten (guides, support-scope pointer, ADR range) |
| **12H-D-03** | Info | README quick-start pointed only at `GETTING_STARTED.md`; no installation guide existed | **Fixed** — quick start now points at QUICK_START/INSTALLATION; README Status paragraph intentionally deferred to the closing step (it must state the final verdict) |
| **12H-D-04** | Info | CHANGELOG had no record of the onboarding set | **Fixed** — `[Unreleased] Added` entry added (verdict-independent) |

### 4.4 Explicit non-claims

No guide claims physical-device Android, macOS, Windows, iOS, WASI
execution, a public registry, signed binaries, or cross-hardware
reproducibility. `docs/guides/ANDROID_TUTORIAL.md` and
`INSTALLATION.md` say "no publication" in terms. The Android compiler
target stays `planned`.

Docs gate re-run locally before this commit: **273 markdown files,
0 broken relative links** (the `ci.yml` link check logic, unmodified).

## 5. WS11 — GitHub Actions release gates verification (plan §5.7; Master W11)

**Constraint respected:** no workflow is enabled, renamed, or widened in this
step; nothing publishes, tags or signs (PD-6); `release-gates.yml` outputs
evidence "CI artifact, not a release" and says so in its own header. The
audit below is read-only.

### 5.1 Suggested release gates (Master W11) vs what actually exists

| WS11 gate (suggested) | Where it lives | Verdict |
|---|---|---|
| Formatting & lint | `ci.yml` `msrv-floor-1-97` (fmt scoped gate + `clippy -D warnings`, 1.97.0) and `ci.yml` `rust-toolchain-gate` (fmt scoped gate + clippy `-D warnings`, 1.100.1 + rustfmt/clippy components pinned) | **present** (two toolchains); fmt gate is scoped by policy (frozen crates + vendor excluded — policy record in `KNOWN_LIMITATIONS.md`) |
| Build & test matrix | `ci.yml` OQ-1 (1.100.1: build, test incl. doctests, package CLI smoke) + MSRV floor (1.97.0: tests); Interop job | **present, single OS** (ubuntu-latest); **no Windows/macOS/iOS legs** — PD-9 (runners absent); matrix is toolchain × gates, not OS |
| Compiler conformance | Conformance suites ride the workspace test gate (`compiler/nexa-pkg/tests/registry_conformance.rs`, 1.100.1 doctest gate, `docs/specification/CONFORMANCE_TESTS.md`); **no dedicated conformance job** | **partial** — covered by the test gate, not by a named gate; recorded as a gap (§5.3) |
| Integration tests | OQ-1 package CLI smoke flow (`new` → `check` → `build --locked` → `test` in a temp dir); `nexa-server` API tests run in the workspace gate | **present** |
| Security & dependency checks | `release-gates.yml` `supply-chain` (cargo audit 0.23.0 pinned + cargo deny 0.22.3 pinned; advisories/licenses/sources/bans) + `workflow-hygiene` (SHA-pin gate, 39 refs) + 12C secret-scan evidence (one-time, `REPRODUCIBLE_BUILDS.md` §8) + `unsafe_inventory.py --check` + `sanitizer_evidence.py --check` + nesting-depth probe corpus | **present**; the secret scan is **not** a standing job (§5.3) |
| Documentation checks | `ci.yml` `verify-specs-and-spikes`: relative-link check (**273 files → 0 broken, re-verified in 12H**), the 12G/12E gate suite (platform matrix, UI inventory, text probe, unsafe inventory, sanitizer evidence) | **present** |
| Reproducibility checks | `release-gates.yml` `reproducibility` — two clean builds on one runner, SHA-256 compare; observed green at the 12G head (ledger §8.3 of the 12G report; re-observed on this branch's pushes) | **present, same-host only** — explicitly not an independent rebuild (R3 unverifiable, E15) |
| Artifact checksums | `release-gates.yml` `sbom-and-checksums` — SHA256SUMS + build-info.txt (source revision, rustc/cargo, epoch) + deterministic CycloneDX SBOM (53 components, byte-identical rerun); uploaded as a CI artifact with 30-day retention | **present (CI artifact only)** — no release artifact exists; PD-1 source-only |
| Benchmark trend reporting | **absent** — benchmarks are manual harnesses (`benchmarks/run_*.py`); no CI job runs them, no trend is recorded anywhere | **missing** — recorded as a gap (§5.3) |
| Mobile / emulator verification | `android-9g.yml` — build (API 35+), APK assembly + artifact, API 26/30/31/35 emulator Canvas+input checks; observed 6/6 green at the 12G head | **present, emulator-only** — one observed flake (A-12G-07); no device claim (PD-9) |
| Sanitizers | `release-gates.yml` `sanitizers` — generated-C ASan/UBSan/LSan harnesses (`nexa-codegen-c`); 12E local ASan/UBSan leg recorded | **present** |
| Supply-chain hygiene gate | `workflow-hygiene` — SHA pins + `permissions:` on every workflow (self-verifying, runs its own tests first) | **present** |

### 5.2 Publishing surface audit (must not publish)

- No workflow step runs `gh release`, `softprops/action-gh-release`,
  `actions/create-release`, `twine`, `npm publish`, `cargo publish`.
- `upload-artifact` appears 5× (APK ×3, CI bundle ×1 in
  `release-gates.yml`, Gradle log ×1) — artifacts, not releases; 30-day
  retention.
- `permissions:` top-level `contents: read` in **all three** workflows
  (`android-9g.yml`, `ci.yml`, `release-gates.yml`).
- **`pull_request_target` never appears**; the only match is a comment in
  `release-gates.yml` explaining the gate. `grep -rn secrets\. .github/` →
  **no matches**.
- Actions references: **39 total, all full-length commit SHAs** (gate
  output above).
- `workflow_dispatch` exists on `release-gates.yml` and `android-9g.yml`
  (evidence jobs; 12G found the sandbox token cannot dispatch — HTTP 403,
  recorded A-12G-04 — and used the pull_request trigger instead; `release-gates.yml`
  dispatch additionally cannot be exercised here and remains unobserved).
- Root `ci.yml` branch triggers: `push` to `main`/`arena/**` + `pull_request`
  — release promotion to `main` is a merge decision by the owner; CI is a
  gate, not a promoter. **No branch protection evidence is obtainable from
  this token**: `gh api repos/mkl745/Nexa/branches/main/protection` →
  HTTP 403; the rulesets endpoint returns `[]` (observed 2026-12-26). Branch
  protection (required checks on `main`) is therefore **unverified-here**,
  recorded, and handed to the owner — it is a repository setting, not a
  workflow file.

### 5.3 Gaps found (recorded; none fixed here — see dispositions)

| # | Gap | Why it matters | Class | Disposition |
|---|---|---|---|---|
| W11-G1 | **Benchmark trend reporting absent** (no CI job, no stored history, no comparison gate) | Master W11 lists it; PERFORMANCE_TARGETS §3.6 wants >10% regression flagged | Gate-design gap | **Not fixed — deliberately.** A noisy shared-runner timing gate becomes a flaky gate (the A-12G-07 failure mode); trend reporting needs a quiet runner + storage decision. **Next action:** owner decision post-RC — define the runner + retention + band (or accept manual 12F-style runs as the standing practice). RC-blocking? **No** (12F manual evidence exists; no perf claim in the RC depends on a trend gate). |
| W11-G2 | **No standing secret-scan job** (12C ran a one-time content scan; CI never re-scans) | Master W11 "security and dependency checks" implies a standing gate; regressions would be silent | Gate gap | **Not fixed — deliberately** (adding a job in the closure phase without prior observation is unverifiable here in full; the pin gate + audit/deny + deny.toml cover the live dependency surface). **Next action:** add `python3 .github/scripts/secret_scan.py`-style step to `release-gates.yml` post-RC with owner sign-off. RC-blocking? **No** (one-time scan clean; no secrets anywhere; no publication would consume unvetted material). |
| W11-G3 | **No dedicated conformance job** (conformance rides the workspace test gate) | Master W11 lists "compiler conformance"; the suite exists and runs but is not a named gate | Labelling gap | **Not fixed.** Adding a red/green gate that reruns what already runs adds no signal; the workspace gate is the signal. **Next action:** if the owner wants the *name*, split the conformance suites into a named job (trivial post-RC). RC-blocking? **No.** |
| W11-G4 | **Branch protection on `main` unverifiable** (403/`[]`) | "Protects release branches" is unmet by construction if unset | Governance gap | **Not fixable from this token.** Owner must verify/enable required checks (CI + Release Gates) on `main` out-of-band. RC-blocking? **No for a source-only RC verdict** (the verdict rests on CI evidence at the head, not on the protection setting) — but **RC publication, if ever authorized, must not proceed until the owner confirms it**. |
| W11-G5 | **No Windows/macOS/iOS CI legs** | Cross-platform build evidence absent | Environmental | PD-9 — plan-endorsed; targets stay `planned` (12G matrix). RC-blocking? **No** (no claims made). |
| W11-G6 | `release-gates.yml` has `workflow_dispatch` and its run has never been observed | Dead trigger | Info | Recorded; harmless evidence job, no secrets. |
| W11-G7 | Android gate flakiness (A-12G-07) | A red gate on a green head is precisely what a *required* check should never be | Gate reliability | Carried from 12G; required change recorded (12G §7.4). **Next action:** the next cycle must fix the harness race (wait-for-`NEXA_UI_OK` + `dumpsys` focus check, bounded retry, never relax `outcome=dispatched`) or drop the job from required checks. RC-blocking? **No** — the Android claim is emulator-only and documented; the baseline/test evidence for the RC does not depend on the flaky job passing. |

**None of these is a release blocker; none is documented away either** — each
carries a next action, an owner and an RC-blocking?: no verdict with a
reason. The gate set for this RC is: Docs/Links gate, OQ-1 (1.100.1), MSRV
floor (1.97.0), Interop, Release Gates (hygiene, supply-chain, SBOM, repro,
sanitizers), Android 9G (emulator + APK). All observed green at heads
`9f875aa`/`ece6d21` (12G ledger) and re-observed on every 12H push (see §CI
ledger at the end of this report).

### 5.4 WS11 verdict

The pipeline **includes** formatting/lint, build+test matrix (2 toolchains),
conformance (via the test gate), integration tests, security/dependency
checks, documentation checks, reproducibility checks and artifact checksums.
**Benchmark trend reporting is absent; branch protection is unverifiable;
no non-Linux leg exists.** Publication is not wired anywhere and no token
we hold can wire it. Per Master W11, nothing was auto-published — correct
as scoped.

## 6. WS12 — Release readiness matrix, honest verdict, and Phase 12 closure

### 6.1 Deliverables produced (this step)

| File | Content |
|---|---|
| `docs/release/RELEASE_READINESS.md` | 13-area matrix + the 11 `PHASE_12_PLAN.md` §7.1 criteria (all **met with cited evidence** at the finalization head family) + §7.3-A RC-blocker ledger (all 8 cleared by owner decisions; zero un-cleared). Honesty headnote: reproducibility/supply-chain/Android jobs at `ce3dc72` were pending at writing and are **not claimed green**; the verdict does not rest on them (code-identical green evidence at 12G heads `ece6d21`/`9f875aa`). |
| `docs/release/SECURITY_REVIEW.md` | PD-3 lifted findings register. Zero Critical. Two Highs, both **Fixed** (F-12D-05 lexer panic — regression test fails pre-fix; PD-10/`OQ-EDT-01` `nexa fmt` silent comment loss — fail-closed refusal, re-verified in 12H: exit 1, file untouched). No Critical/High held as accepted residual risk → **no `Owner-approved PD-3-R<N>` line required; none invented**. Plan §7.1 criterion 5 audited **met** (§6 of that doc). Anti-claims section lists what this review is not (no external audit, no certification, no fuzzing of tls/db, PD-9 boundary). |
| `docs/release/PERFORMANCE_REPORT.md` | 12F measurements carried forward (`SB-2C4G`-labelled; ≥5 warm-ups + ≥30 iterations; medians/p95/p99/IQR; ASan out of scope for timing). §3 row-by-row for all 17 `PERFORMANCE_TARGETS.md` §4 rows: **2 MET** (row 1 compiler CLI ≈14 MiB stripped; row 11 native hello ≈50.3 KiB stripped — both profile-independent); **9 UNMEASURED** (rows 2, 4, 6, 9, 10, 12, 13, 14, 15); remainder measured-but-not-declarable per PD-12. §5 lists the exact claims the RC may and may not make. |
| `docs/release/COMPATIBILITY_MATRIX.md` | Refreshed row-for-row against `nexa targets` and adapter manifests; observed CI evidence added for every claimed row; nothing promoted. Emulator-green ≠ verified Android target (12G §5.2 restated). |
| `docs/release/SUPPORTED_FEATURES.md` | Status header now points at the Phase 12 closure decision and the readiness matrix; Android row cites the 12G-head runs and A-12G-07. |
| `docs/release/KNOWN_LIMITATIONS.md` | 12H addendum appended (A-12G-07; F-12D-03/06; deny.toml expiry 2027-12-25; §performance targets stay unmet-or-unmeasured; H-2 label correction pointer; W11-G1/G2/G3; R3; source-only RC boundary statement). |
| `docs/release/REPRODUCIBLE_BUILDS.md` | Status header now records the 12H finalization; new §10 states criterion 6 (nothing published; CI artifacts only) and criterion 7 (same-host two-build met at stated scope; R3 not met/unverifiable; both stated honestly). |
| `README.md` | Status section rewritten: Phase 12 closed by `reports/PHASE_12_REPORT.md` (`PASSED_WITH_DOCUMENTED_LIMITATIONS`); source-only RC within PD-1 scope is the evidence-based ceiling; **no release exists**. |
| `CHANGELOG.md` | `[Unreleased]` records the release-docs set and the Phase 12 closure (source-only, no publication). |
| `reports/PHASE_12_REPORT.md` | The 21-section phase report with the release decision (§1), per-criterion evidence (§4), CI ledger with pending jobs flagged not-claimed (§10), the full unresolved register (§15), and the final honest assessment (§21). |
| `reports/PHASE_12_12F_REPORT.md` | Appended a dated correction note: §5.3's "Three of the seventeen rows MET-eligible, eleven UNMEASURED" was a counting slip; the table shows 2 MET and 9 UNMEASURED; no figure changed. |
| `docs/release/PERFORMANCE_REPORT.md` §3 | Corresponding summary line corrected to "Two of seventeen … Nine UNMEASURED". |

### 6.2 Defects fixed in this step

| ID | Defect | Fix |
|---|---|---|
| 12H-D-05 | Two files said "Three of seventeen" provisional targets are MET/MET-eligible while the row table shows **two** (rows 1 and 11) and nine UNMEASURED; PHASE_12_REPORT.md §11 carried self-contradictory text including an 8-context fragment | Corrected both documents to 2 MET / 9 UNMEASURED; appended a dated correction note to `reports/PHASE_12_12F_REPORT.md` (historical report preserved; counting slip disclosed in place) |

### 6.3 Gates re-run in this step

| Gate | Result |
|---|---|
| Docs link gate | **275 markdown files scanned, 0 broken relative links** (was 273 in WS10; +2 new release docs) |
| Frozen crates (`nexa-parser`, `nexa-sema`, `nexa-hir`) diff vs base | **Empty** — PD-11 never lifted |
| 12H-only `.rs` changes | None (docs/reports only) |
| Baselines | Unchanged from 12H §2.3 (1,248/0/128; 1,318/0/164); no `.rs` change invalidates them |
| `gh pr checks 49` at `ce3dc72` (observed 2026-12-26 ~16:0xZ) | MSRV pass (`161009605414`); Docs pass (`161009605738`); Interop pass (`161009605698`); SBOM pass (`161009606146`); Sanitizers pass (`161009605684`); Workflow-hygiene pass (`161009605970`); Android build legs pass (`161009605773`/`161009606014`); **pending, not claimed:** Reproducibility (`161009606042`), Supply-chain (`161009606076`), OQ-1 1.100.1 (`161009605777`), Android API 26/30/31/35 (`161010681652/67/78/80`); OQ-3 **skipping** by design |

### 6.4 Release decision recorded in the report (verdict input complete)

`reports/PHASE_12_REPORT.md` §1 records: **PASSED_WITH_DOCUMENTED_LIMITATIONS;
the source-only RC criteria are met; no release action is taken, implied or
authorized.** Publishing, tagging, signing, provenance, registry publication
and enabling any release workflow are all explicitly owner actions outside
Phase 12 and were not performed (PD-1, PD-6).

### 6.5 Non-claims of this step

- Not a release, tag, publication, signature or provenance record.
- Not a certification, audit or warranty; the security register's evidentiary
  basis is Phase 12 in-tree evidence (E18 — no external reviewer exists).
- Not a device/Windows/macOS/iOS/WASI statement (PD-9 in force).
- Pending CI jobs at `ce3dc72` are not claimed green anywhere; the verdict
  rests on code-identical observed green at 12G heads plus this head's
  observed passes — no rounding-up.

### 6.6 Commits (12H)

| Hash | Subject |
|---|---|
| `0cf98da` | Phase 12H-1: PD-3 signed (addendum + report §1–3) |
| `3e8984b` | Phase 12H-2: WS10 onboarding (15 files) |
| `ce3dc72` | Phase 12H-3: WS11 gates audit |
| (this commit) | Phase 12H-4: WS12 — release decision record, final docs, Phase 12 closure report |

Phase 12 Status after this step: see `reports/PHASE_12_REPORT.md` §2.

## 7. CI observation at the Phase 12 closure head `64ab198` (appended 2026-12-26)

After the closure commit `64ab198` was pushed, the full check matrix on
PR #49 was observed to completion (runs `52073109800`, `52073109807`,
`52073109796`; `gh pr checks 49`, exit 0, observed 2026-12-26T16:40Z):

| Job | Run id / job | Result |
|---|---|---|
| Docs, Links & Phase 1-2 Spikes | `52073109800` / `161012237197` | **pass** (18 s) |
| Interop example (C, Python, Node) | `52073109800` / `161012237421` | **pass** (47 s) |
| MSRV floor (1.97.0) | `52073109800` / `161012237388` | **pass** (2m16 s) |
| OQ-1 Rust Toolchain Provisioning Gate (1.100.1) | `52073109800` / `161012237504` | **pass** (2m59 s) |
| Reproducibility (two clean builds, hash compare) | `52073109807` / `161012237481` | **pass** (2m26 s) |
| SBOM + checksum manifest | `52073109807` / `161012237543` | **pass** (1m15 s) |
| Sanitizers (generated-C ASan/UBSan/LSan) | `52073109807` / `161012237492` | **pass** (1m33 s) |
| Supply chain (cargo audit + cargo deny) | `52073109807` / `161012237552` | **pass** (5m8 s) |
| Workflow supply-chain hygiene | `52073109807` / `161012237261` | **pass** (6 s) |
| Build Nexa UI for Android (API 35+, NDK r28+) | `52073109796` / `161012237139` | **pass** (1m19 s) |
| Build debug APK (API 35) | `52073109796` / `161012236935` | **pass** (1m35 s) |
| API 26 reports shaped text unsupported | `52073109796` / `161012798568` | **pass** (1m34 s) |
| API 30 reports shaped text unsupported | `52073109796` / `161012798560` | **pass** (1m51 s) |
| API 31 Canvas pixels + 9D input | `52073109796` / `161012798557` | **pass** (1m45 s) |
| API 35 Canvas pixels + 9D input | `52073109796` / `161012798588` | **pass** (1m54 s) |
| OQ-3 Android NDK r30 Experiment 9A | `52073109800` / `161012239005` | **skipping** (manual/opt-in, by design) |

This supersedes the "pending — not claimed" notes written into §6.3 and the
`reports/PHASE_12_REPORT.md` §10/headnote at the time `ce3dc72` was the head:
the report-bearing head `64ab198` is **fully green** (OQ-3 skipping by
design). The addendum commit itself is docs-only; its own CI is observed
only as far as the log above extends — see the final report commit for the
closing observation.
