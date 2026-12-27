# Release Readiness — Phase 12H (13 areas; input to the release decision)

> **Document status:** Created for Phase 12H (2026-12-26), the last workstream
> of Phase 12. This matrix aggregates the Phase 12 evidence into the 13
> readiness areas required by the Master Prompt and the per-criterion table
> required by `PHASE_12_PLAN.md` §7.1. **Final verdict lives in
> `reports/PHASE_12_REPORT.md` (the only release decision this phase
> authorizes); this document is its evidence input and may not override it.**
> **Methodology:** every "met" cell cites an artifact and, where a runtime
> effect is claimed, an observable CI run id or an executed command. "Met at
> earlier 12H head" means the evidence is at a code-identical commit — the
> 12H commits reviewed are documentation/release-doc only (see §2 note).
> **Anti-claims:** this document makes no device claim, no
> `HW-DEV-STD`/`HW-DEV-LOW` performance claim, no cross-host
> reproducibility claim, no signed/published artifact claim, no certification
> claim, and no claim about any branch other than `arena/7debe82d-nexa`.

## 1. The 13 areas

### 1.1 Language

| Check | State | Evidence |
|---|---|---|
| Compact + Pro, one semantic model (PD-2 safe-subset wording) | **Ready** | Baselines green (§1.3); frozen `nexa-parser`/`nexa-sema`/`nexa-hir` untouched (`git diff 15229c3..HEAD -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` empty); PD-2 records the four protected fences (P0.1/P0.2/P0.3/P1.1) + `E0920` gates as explicit non-claims |
| Parser never hangs/panics on malformed input except the documented F-12D-04 Medium (frozen; PD-11) | **Ready (bounded)** | Fuzz runs 4× recorded (12D §7: 3.6M cases default→fix→re-run 0 crashes); F-12D-04 abort documented (`KNOWN_LIMITATIONS.md`); escalation triggers in PD-14 |
| Whole-file `nexa fmt` on commented input | **Ready (fail-closed)** | PD-10 fix: refusal, exit ≠ 0, file untouched; re-verified 12H §4.2 |

### 1.2 Compiler

| Check | State | Evidence |
|---|---|---|
| Backend-0 (C11) only; LLVM/Cranelift out of scope (PD-5) | **Ready** | `docs/specification/BACKEND.md`; 12F compiled and executed C11 end-to-end |
| Deterministic emission (Backend-0) | **Ready** | `compiler/nexa/tests/determinism_tests.rs` (same input → same bytes) |
| Compile perf (debug hello 364.7 ms incl. `cc`) | **Ready-with-label** | 12F §2; profile `SB-2C4G` labelled; not a target |
| Ownership/borrowing safe-subset checking | **Ready (PD-2 wording)** | `SECURITY_MODEL.md` §7; fences documented, never claimed global |

### 1.3 Supported targets

| Row (`nexa targets`) | Tier at head | Claim allowed? |
|---|---|---|
| `x86_64-unknown-linux-gnu` | **verified** (CI MSRV job; reproducibility job; local both toolchains) | yes |
| `aarch64-unknown-linux-gnu` | experimental | no ("experimental" only) |
| `x86_64-pc-windows-*` (gnu/msvc) | planned | **no** |
| `x86_64-apple-darwin`, `aarch64-apple-darwin` | planned | **no** (PD-9) |
| `aarch64-linux-android` | planned | **no** — emulator green ≠ verified target (12G §5.2) |

Machine check: `tools/release/platform_matrix.py --check` (CI `Docs` job)
matches `COMPATIBILITY_MATRIX.md` to the binary; green in CI at the 12G head
(`51968390960`) and locally in 12H.

### 1.4 Runtime profiles

- `nxr-core` (executable), `nxr-server`/`nexa-http`+`nexa-db`+`nexa-async` (bounded thread-per-connection, ADR-0018/0019), `nxr-mobile` (Android Canvas, emulator-only, PD-9). No profile is claimed for `nxr-studio` mutation transport (not delivered) or WASI components (unavailable). Interface-expansion gates (phase boundaries) remain closed; no Phase 13 work is claimed or implied.

### 1.5 Interoperability

| Boundary | Status | Evidence |
|---|---|---|
| C ABI (SysV x86_64) via NIDL | **Verified** | adapter `verification = "verified"`; CI `Interop example (C, Python, Node)` green at every 12H head (MSRV run `52072276680`; prior 12G heads `51969485011`/`51969492082`/`51968395836`); local `examples/interop/mathkit/run.sh --check` → ALL INTEROP CHECKS PASSED (re-run 12H); `c_caller/run.sh` → `add=42`, `scale=6,-8`, `checksum=2282810` |
| Python (ctypes over C ABI) | **Experimental** | mathkit Python leg green; adapter `verification = "experimental"`; no support claim |
| Node (example addon) | **Example-grade** | mathkit Node leg green in CI Interop job; no support claim |
| Rust host toolchains | **1.97.0 (MSRV) / 1.100.1 (pinned)** | §1.12; 12H re-verified 1,248/0/128 and 1,318/0/164 |
| JNI / Flutter / Kotlin / React Native / WASM plugin host | **Designed only** | `adapters/*/adapter.toml` = `designed`; no invocation, no claim |

### 1.6 Backend

Backend-0 is the sole backend; it is covered by the sanitizer gate
(ASan/UBSan on generated C, LSan as enumerated in `SANITIZER_EVIDENCE.md`;
CI `Sanitizers` job green at the 12G head and at the current 12H head —
Release Gates run `52072276677`, sanitizers job `161009605684`, **pass**,
observed 2026-12-26). No native-pixel, Cranelift or WASM backend exists;
none is claimed.

### 1.7 UI / mobile

- Android: CI-emulator only; `Android 9G Integration` workflow green 5/6 observations at `dcb8123` (failure A-12G-07, harness race, required fix recorded) and **6/6 at the final 12G heads** (`ece6d21` run `51968395913`; `9f875aa` run `51969492078`). 12H pushes re-ran the matrix (run `52072276753` — build jobs pass; API-35 job pending at time of writing, **not claimed green**).
- No physical device exists in this environment (PD-9); no frame/startup/battery claim.
- UI host-side numbers (12F §5.2) are headless host measurements, labelled as such; no device claim is implied.

### 1.8 Preview

TUI / SVG / screenshot / Web viewer delivered as **preview**
(`tools/nexa-preview`; Phase 10 reports; 12F smoke 11.09 ms). Screenshot is
SVG-only; PNG exits 2 (`OQ-PRV-01` OPEN). Preview is **not** a product
runtime claim; no pixels-committed native renderer is claimed (U1 remains).

### 1.9 Studio

Headless Studio delivered as a read-only boundary prototype; no browser
mutation transport, no inspector server; `studio_l3_cli.rs` tests green in
the 12H baseline. No editor-experience claim is made (supports the
"Studio (experimental)" line in README).

### 1.10 Agent API

`nexa-agent` serve: read-only by default; write methods require
`--allow-writes`; ADR-0009 redaction; pre-image/rollback semantics
documented; `OQ-AGT-01/02/03`, `OQ-EDT-02` remain **OPEN** (preserved
verbatim). The Agent API v1 surface is bounded and tested (`agent_e2e_stdio`,
`format_affected_region` round-trip). No claim of stable symbol identity or
warm server transport.

### 1.11 Package ecosystem

Local/offline only: `compiler/nexa-pkg`, `[sources]` denies all
registry/git sources (12C), resolver is clean-room PubGrub, digest-first
extraction with traversal/bomb defenses (12D §6.3); `registry_conformance`
4/4, `manifest_security` 6/6, `trust_audit_revocation_security` 4/4;
`OQ-PKG-02` resolved by PD-13 (universal optional-dep locking). **No public
registry, no package publication claim** (PD-1); `OQ-REG-01/02` remain
OPEN; Android `nexa plugin list` fails closed `E0846` in default builds.

### 1.12 Security

- `docs/release/SECURITY_REVIEW.md` (12H): zero Critical; both Highs (F-12D-05 lexer panic; PD-10 `nexa fmt` silent comment deletion) **Fixed**; no Critical/High accepted residual risk; no `Owner-approved PD-3-R<N>` line required; PD-3 audit closes plan §7.1 criterion 5.
- Boundaries verified in 12D/12E (TLS = system OpenSSL only, no `Default`, `Tls12` fatal floor, no plaintext fallback; archives digest-first; broker non-default reference-only; agent writes gated; deserialization bounded).
- Unsafe/FFI inventory gate-enforced in CI; 16 unlint-gated crates recorded (F-12D-03); two unsafe-heavy crates unfuzzed at scale (F-12D-06) — both recorded, neither blocking PD-1/PD-3.
- 12C content scan: 1,213 files, 5 synthetic fixtures, no real secrets; workflows pinned (39/39 SHA refs), least-privilege, zero `secrets.*` (12H §5.2).
- Standing gaps recorded W11-G2 (no secret-scan CI job): post-RC, not blocking.

### 1.13 Documentation

- Guides: 12 of 12 (INSTALLATION, QUICK_START, LANGUAGE_TUTORIAL, COMPACT_VS_PRO, BACKEND_TUTORIAL, ANDROID_TUTORIAL, INTEROP_GUIDE, PACKAGE_MANAGEMENT, TROUBLESHOOTING, FAQ, MIGRATION + pre-existing GETTING_STARTED); onboarding links in README/CHANGELOG (12H-D-02/03/04).
- Release docs present: RELEASE_READINESS (this file), SUPPORTED_FEATURES, KNOWN_LIMITATIONS, COMPATIBILITY_MATRIX, REPRODUCIBLE_BUILDS, SECURITY_REVIEW, PERFORMANCE_REPORT.
- Link gate: **275 markdown files scanned, 0 broken relative links** (12H re-run 2026-12-26).
- Every “supported” row cites evidence; illustrative steps are labelled; no guide makes a device/macOS/Windows/iOS/WASI/public-registry/signed-binary claim.

## 2. Per-criterion status vs `PHASE_12_PLAN.md` §7.1 (at the 12H finalization head)

| # | Criterion | Status | Evidence |
|---|---|---|---|
| 1 | Claims match behavior | **Met** | 12B claim audit (R-1) + regression tests; 12H defect fixes (12H-D-01..04); release docs regenerated from sources |
| 2 | No concealed severe issue | **Met** | `SECURITY_REVIEW.md` §2–§3 (zero Critical; Highs Fixed; PD-3 sign-off committed `0cf98da`) |
| 3 | Baseline green at RC head | **Met** (docs-only descendant of verified head `ce3dc72`; any post-12H commit must re-verify) | 1.97.0: **1,248 passed / 0 failed / 128 targets** (`--lib --tests`); 1.100.1: **1,318 passed / 0 failed / 164 targets** (incl. doctests) — both re-verified in 12H |
| 4 | Required test categories run or blocked | **Met** | unit/integration/e2e (green, both toolchains); conformance (4/4, 4/4, 6/6); negative/regression (12D F-12D-05 regression; fmt fail-closed); fuzz = in-tree deterministic harness, 4 recorded runs, 0 crashes post-fix, nightly/cargo-fuzz = documented blocker (12D §7); platform = Linux CI (claimed) + Android **emulator-only** (limited claim); interop = mathkit + CI Interop job; backend sanitizers = green; preview = smoke measured; security = 12D/12E suites |
| 5 | Security register complete (PD-3) | **Met** | `SECURITY_REVIEW.md` §6 audit table; every finding owned + dispositioned + expiry/next-action |
| 6 | Artifacts traceable | **Met (explicit source-only)** | `REPRODUCIBLE_BUILDS.md` §10: nothing published, nothing signed, no release exists; CI bundle evidence (SHA256SUMS, build-info.txt, deterministic SBOM) applies to CI artifacts only |
| 7 | Reproducibility (two-build min) | **Met at stated scope** | 12C §2.1 + 12H re-check: lock regenerated byte-identical under both toolchains; two-clean-build hash match green in CI (Release Gates 12G heads; 12H head job `161009606042` **pending at time of writing — not yet claimed**); independent rebuild **NOT met, unverifiable here** (E15), never claimed |
| 8 | Performance claims | **Met** | `PERFORMANCE_REPORT.md` §2/§5: only measured numbers cited, all with `SB-2C4G`/profile labels; no target declared met from substitute profile (PD-12); H-3/H-4/H-5 open and unreworded |
| 9 | Platform/language claims | **Met** | `COMPATIBILITY_MATRIX.md` row-for-row; nothing promoted without fresh run evidence; emulator ≠ verified target |
| 10 | Documentation | **Met** | §1.13; 275/275 link-clean; guides labelled executable vs illustrative |
| 11 | Frozen front end + Core fences intact | **Met** | `git diff 15229c3..HEAD -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` = empty; PD-11 NOT lifted (PD-9 unchanged); Core fences P0.1/P0.2/P0.3/P1.1 + E0920 unchanged |

## 3. RC-blocker ledger (`PHASE_12_PLAN.md` §7.3-A)

| ID | Item | Cleared by |
|---|---|---|
| B-1 | Core ownership/memory-safety debt (P0.1…P1.1) | **PD-2** — unqualified claim removed; fences documented; ADR-0034 scoped exception for P0.1 only |
| B-2 | `nexa fmt` silent comment deletion | **PD-10 + 12B fix** — fail-closed refusal; regression tests; re-verified 12H |
| B-3 | Security register incomplete | **12D + PD-3 + 12H** — `SECURITY_REVIEW.md`; criterion 5 audited met |
| B-4 | Artifact traceability | **PD-1** — source-only; no artifact published; §2 criterion 6 |
| B-5 | Android/low-resource/iOS claims | **PD-9 + claims removed** — emulator-only wording everywhere; PD-9 NOT lifted |
| B-6 | WASI/Wasmtime sandbox claim | **PD-4 + PD-1 scope exclusion** — `E0846` fail-closed; no claim made |
| B-7 | Public registry claim | **PD-1 scope exclusion** — local/offline only; no claim made |
| B-8 | Native UI pixel-fidelity claim | **Scope exclusion** — preview only; no fidelity claim made |

**Zero un-cleared RC-blockers remain.** Every blocker was cleared by an
owner decision recorded in `docs/release/PHASE_12_DECISIONS.md` (PD-1/2/3/4/5/9/10),
never by weakening a test, removing a fence, or inventing evidence.

## 4. Outcome input

Given §2 and §3, the evidence supports the verdict drafted in
`reports/PHASE_12_REPORT.md` — **the source-only Release Candidate criteria
are met at the 12H finalization head, within PD-1's scope and the standing
limitations**. This matrix deliberately does **not** declare the verdict;
`reports/PHASE_12_REPORT.md` does, once, as the plan requires, and performs
no release action of any kind (no tag, no publication, no signing, no
release-gate enablement).

**Headnote (honesty, updated 2026-12-26 after observation):** the closure
head `64ab198` (which carries this document) was observed to a fully green
matrix on PR #49 (runs `52073109800`, `52073109807`, `52073109796`;
`gh pr checks 49` exit 0): MSRV pass, OQ-1 1.100.1 pass, Docs/Links pass,
Interop pass, Reproducibility pass (`161012237481`), Sanitizers pass, SBOM
pass, workflow-hygiene pass, Supply chain pass (`161012237552`), Android API
26/30/31/35 legs pass (emulator; the API 35 input job was green this run),
Android build legs pass; OQ-3 skipping by design. Before that observation,
the same commit's predecessor `ce3dc72` had three pending jobs which were
not claimed; this headnote now reflects observation, not prediction. Any
future commit must re-verify before citing these results.
