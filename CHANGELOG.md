# Changelog

All notable project-level changes are recorded here. The project is
pre-release (0.1.0); per-phase engineering records live in `reports/`.

## v0.1.0-rc.1 (source-only RC)

Formalized 2026-12-27. RC statement: `docs/release/RC_0_1_0_RC1.md`
(declared head, evidence summary, verbatim non-claims, source-build and
CI reproduction steps). This project has **no published release, tag
artifact, signed binary or registry entry**; the RC is a source snapshot.
Phase 9–12 milestone summary (with non-claims preserved):

- **Phase 09 — UI runtime & engine** (2026-12): native Canvas renderer
  (CI-emulator only — no physical-device claim, PD-9), Compact/Pro UI,
  state/ownership-gated UI model (E0920 fences), preview TUI/SVG/Web
  (preview-grade, not production UI). [non-claim: no native pixel-fidelity
  claim; `OQ-UI-*` remain OPEN per
  `docs/release/KNOWN_LIMITATIONS.md`]
- **Phase 10 — backend platform & runtime** (2026-12-17…19): async
  (thread-per-connection, ADR-0018/0019), HTTP/1.1 (`nxr-server`, bounded),
  SQLite (`nexa-db`), TLS via system OpenSSL 3 only (no vendored crypto),
  `nexa-lib` host toolchain. [non-claim: no load/chaos evidence; no
  HW-SRV-* performance claim]
- **Phase 11 — agent/package/LSP ecosystem** (2026-12-21…24): agent serve
  (read-only default, write-gated, ADR-0009 redaction), package manager
  (local/offline only, digest-first extraction, no public registry),
  LSP L1/L2 (stateless stdio), Studio (headless, read-only boundary),
  NACR recovery stages A–E, `OQ-PKG-02` resolved by PD-13.
  [non-claim: OQ-AGT-01/02/03, OQ-REG-01/02, OQ-EDT-02 remain OPEN]
- **Phase 12 — release readiness** (2026-12-25…27): claim audit vs
  behavior, security register (zero Critical; both Highs Fixed; PD-3
  signed), release machinery (SHA-pinned workflows, SBOM, checksums,
  reproducibility gate 12C-verified), honest benchmarks on substitute
  profile `SB-2C4G` (2 of 17 provisional targets met), onboarding set,
  Phase 12 closed `PASSED_WITH_DOCUMENTED_LIMITATIONS`
  (`reports/PHASE_12_REPORT.md`).
  [non-claim: independent rebuild (R3) not met; no `HW-*` target met;
  A-12G-07 Android emulator input-timing flake open; no Flutter/Kotlin
  comparative claim (Master Prompt §25, Stage 7)]

_Explicit non-claims applicable to all milestones above:_ Core ownership
debts P0.1/P0.2/P0.3/P1.1 and E0920 fences remain explicit non-claims
(PD-2); iOS/Desktop/Web renderers unimplemented; Wasmtime/WASI 0.3
execution fail-closed (`E0846`, PD-4); LLVM/Cranelift backends post-RC
(PD-5); no macOS/Windows/device verification (PD-9); F-12D-04 stays
Medium with armed PD-14 escalation triggers; deny.toml "unmaintained"
ignores expire 2027-12-25; W11-G1..G4 owner-pending.

## [Unreleased]

### Added

- Release docs finalized for Phase 12H (WS12): `docs/release/RELEASE_READINESS.md`
  (13-area matrix + criteria 1–11, all met with cited evidence),
  `SECURITY_REVIEW.md` (PD-3 register lifted from 12B/12D; zero Critical,
  both Highs Fixed), `PERFORMANCE_REPORT.md` (12F measurements carried
  forward; two of seventeen provisional targets met, no HW-* claim), and
  finalized `SUPPORTED_FEATURES.md` / `KNOWN_LIMITATIONS.md` /
  `COMPATIBILITY_MATRIX.md` / `REPRODUCIBLE_BUILDS.md`.
- Phase 12 closed by `reports/PHASE_12_REPORT.md`
  (`PASSED_WITH_DOCUMENTED_LIMITATIONS`): the evidence supports a
  **source-only release candidate within PD-1's scope** — no release, tag,
  publication, signing or registry entry exists or is implied. Phase 12G/H
  observed CI ledgers live in `reports/PHASE_12_12G_REPORT.md` §8.3 and
  `reports/PHASE_12_12H_REPORT.md`.
- Phase 12H (W10): `docs/guides/INSTALLATION.md`,
  `QUICK_START.md`, `LANGUAGE_TUTORIAL.md`, `COMPACT_VS_PRO.md`,
  `BACKEND_TUTORIAL.md`, `ANDROID_TUTORIAL.md`, `INTEROP_GUIDE.md`,
  `PACKAGE_MANAGEMENT.md`, `TROUBLESHOOTING.md`, `FAQ.md`, `MIGRATION.md`.
  Every command shown was executed at the Phase 12H head where possible;
  the remainder is labelled illustrative in the documents themselves.
- Root project documentation required by the Master Prompt contract §14:
  `README.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `SECURITY.md`, `LICENSE`,
  `docs/testing/`, `docs/guides/` (hygiene F-08).
- CI validity fixes: valid job id in `.github/workflows/ci.yml` (F-01),
  `vendor/` exclusion in the docs link check (F-05), Android cross-check
  targeting the active toolchain with failure diagnostics (F-02).
- `vendor/text-shaper/libm/Cargo.toml` workspace members pruned to the
  vendored tree (F-03, vendor patch 7).
- Clippy `-D warnings` cleanup across non-frozen crates (F-04).

### License decision (2026-12-19)

The repository's `Cargo.toml` has declared `license = "MIT OR Apache-2.0"`
since the initial workspace was created (Phase 03+); the contract §14 requires
the decision to be documented and the texts to exist. This entry records the
decision explicitly: **Nexa is dual-licensed under the MIT license and the
Apache License, Version 2.0, at the recipient's option.** Rationale: the
permissive dual form is the ecosystem norm for language/toolchain
infrastructure (it keeps both MIT-only and Apache-patent-notice consumers
comfortable) and it matches the metadata already shipped in every crate
manifest. Both full texts are materialized in `LICENSE`.

## Phase 01–09 (2026-12-16 … 2026-12-19)

Per-phase detail lives in `reports/PHASE_01_REPORT.md` …
`reports/PHASE_09_REPORT.md` (plus the Phase 9 sub-reports and
`reports/PHASE_09_CONSOLIDATED.md`). In summary:

- **01–02** — research, master architecture, formal language specification,
  ADR-0001…0015, product/MVP/roadmap/security/performance specs.
- **03–04** — lexer, parser, AST, formatter; semantic analysis, type system,
  MVP ownership checking (both Compact and Pro surfaces).
- **05** — HIR, MIR, optimization pipeline, native compilation via strict
  C11 backend.
- **06** — project manifest, package/build system, `nexa` CLI (new/check/
  build/run/test/fmt/doctor/targets, reproducible-build support).
- **07** — C ABI interop, NIDL contracts and generators, framework adapter
  engine (one verified adapter: c-abi).
- **08** — runtime core, async executor, TCP/UDP, TLS, HTTP server/client,
  SQLite adapter, platform profiles, `nexa-server` sample service
  (ADR-0016/0017/0018/0019 record the implementation deviations).
- **09** — pure-Rust UI engine: UI language (Compact+Pro), reactive state,
  integer layout engine, scene/display-list rendering, bundled HarfBuzz-class
  text pipeline, themes/a11y semantics, navigation and animation, Android
  project scaffold and CI workflow, headless mobile MVP and perf benchmarks
  (ADR-0020…0029). Closed `INCOMPLETE`: the verified-Android criterion is
  unmet (OQ-3).
