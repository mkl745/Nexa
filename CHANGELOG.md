# Changelog

All notable project-level changes are recorded here. The project is
pre-release (0.1.0); per-phase engineering records live in `reports/`.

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
