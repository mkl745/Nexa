# Phase 11E (`11E-pkg`) Implementation & Verification Report

- **Branch:** `arena/74fa198f-nexa` (PR #46 `OPEN`)
- **Base Commit:** `9dcc173dd8a696f34b057b414ee3fd47317feb03` (`origin/arena/74fa198f-nexa`, exact Phase 11D completion)
- **Date:** 2026-12-25 (UTC)
- **Normative Scope:** `docs/architecture/PHASE_11_PLAN.md` (`11E-pkg`: W5 Package Manager + W8 Compatibility & Migration), `reports/PHASE_11_11A_DESIGN_REPORT.md`, `docs/tooling/PACKAGE_MANAGER.md`, `docs/tooling/REGISTRY_SECURITY.md`, `docs/specification/COMPATIBILITY_STRATEGY.md`, `ADR-0009`, `ADR-0015`, `ADR-0034`, `ADR-0042`, `ADR-0043`, `ADR-0044`.

---

## 1. Pre-Conditions & Verified Baseline (at `9dcc173dd8a696f34b057b414ee3fd47317feb03`)

- **Git / Arena Checkout Recovery:** Verified all `1,134` tracked files in `origin/arena/74fa198f-nexa` (`9dcc173`) matched disk byte-for-byte; executed safe non-destructive `git reset --mixed origin/arena/74fa198f-nexa` (zero force-push, zero history rewrite). Working tree clean and aligned to `9dcc173dd8a696f34b057b414ee3fd47317feb03` (PR #46 `OPEN`).
- **Dual Rust Toolchains Provisioned via PyPI Wheels:**
  - Rust `1.97.0` (`/tmp/arena-rust-installed/prefix/prefix/bin`): assembled from `arena-rust-toolchain==1.97.0` + `data1..data3`.
  - Rust `1.100.1` (`/tmp/rust100-pkgs/rust/bin`, `-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd`): assembled from `rustc-bin==1.100.1` + `rustc-bin-driver==1.100.1` + `rustc-bin-llvm==1.100.1` (`manylinux_2_17_x86_64`).

| Toolchain | Command | Baseline Result | Matches `PHASE_11_11D_REPORT.md`? |
| :--- | :--- | :--- | :--- |
| Rust `1.97.0` | `cargo test --workspace --lib --tests` | `1,148 passed / 0 failed across 105 suites` (`clippy -D warnings: 0`, `scoped fmt: 0`) | Exact match |
| Rust `1.100.1` | `cargo test --workspace` | `1,216 passed / 0 failed across 138 suites` (`68` doctests across `33` doc-test suites) | Exact match |

### Frozen-Crate Policy & ADR Allowlist

- **Frozen crates (`compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir`):** **ZERO modifications** across Phase 11E. Per `COMPATIBILITY_STRATEGY.md §7` (`OQ-CMP-01`), deprecation scanning and migration use manifest/tooling + `nexa-edit` read-only scanning without lifting any front-end freeze.
- **Non-Operation Boundary (`ADR-0044 §5`):** No public Nexa registry service is created, deployed, or authorized. All registry/mirror conformance runs strictly against local `file://` mirror fixtures.

---

## 2. Step 1 — `OQ-PKG-01` License Review, Manifest/Lockfile v2 Extensions & `compiler/nexa-pkg` Foundation

### Implemented
- **`OQ-PKG-01` Formal License Review Gate (completed BEFORE solver implementation):**
  - Inspected primary source metadata of `pubgrub-rs/pubgrub` (`pubgrub 0.4.0` and `version-ranges 0.1.4`) via `https://api.github.com/repos/pubgrub-rs/pubgrub`: confirmed `MPL-2.0` license and 7 direct external crates (`version-ranges`, `smallvec`, `indexmap`, `log`, `priority-queue`, `rustc-hash`, `thiserror`).
  - Recorded formal review and rejection of external MPL-2.0 crates in `docs/release/PUBGRUB_LICENSE_REVIEW_OQ_PKG_01.md` and applied dated Phase 11E Addendum to `docs/decisions/ADR-0044-package-lockfile-v2-and-registry-trust-model.md`. Approved clean-room CDCL PubGrub solver in `compiler/nexa-pkg` (`MIT OR Apache-2.0`, zero external dependencies). `OQ-PKG-02`, `OQ-REG-01`, and `OQ-REG-02` remain explicitly **OPEN**.
- **Additive Phase 11E Extensions to `compiler/nexa-build`:**
  - `codes.rs`: Added normative codes `E0833`–`E0843`, `W0844`, `W0801`–`W0803`, `I0801`, and `E0848` without altering any existing code constant.
  - `manifest.rs`: Additive `schema = 1` support, `[package]` metadata (`license-file`, `description`, `repository`, `authors`, `nexa`), dependency `version` / `default-features` / `package` / `rev` (enforcing 40-hex `rev` on git deps -> `E0836`), `[target.'cfg(...)'.dependencies]` (`E0841` on malformed key), `[registries]`, `[patch]`, `[permissions]` (`net`/`fs`/`env`), `[security]` (`advisory-policy`, `min-publish-age`, `allow-licenses`, `deny-licenses`), `[lints]` (`deprecated = warn|deny`), reserved package name & 64-char length enforcement (`E0805`), and cyclic feature rejection (`E0815`). Preserved 100% of Phase 06 manifest parsing and tests.
  - `lockfile.rs`: Added `LOCKFILE_VERSION_V2 = 2`, `MAX_LOCKFILE_VERSION = 2`, `nexa_version`, `registry_url`, `checksum`, `features`, `provenance_sigstore_sha256`, `version >= 3` rejection (`E0817`), and atomic `write_lockfile_atomic`. Preserved 100% byte-compatible Phase 06 `version = 1` parsing and serialization.
- **New Workspace Crate `compiler/nexa-pkg` (`#![forbid(unsafe_code)]`, zero external crates.io dependencies):**
  - `semver.rs`: Strict SemVer 2.0.0 parser/precedence + unified Cargo-style SemVer 2.0 range engine (`>=`, `<=`, `>`, `<`, `^`, `~`, `=`, `*`, comma conjunctions, partial bounds, prerelease opt-in rules per `PACKAGE_MANAGER.md §3.3`, `W0802` upper-bound proximity check; locks the unified grammar table for `OQ-CMP-02` per `COMPATIBILITY_STRATEGY.md §7`).
  - `spdx.rs`: SPDX 2.x license expression parser/validator (`AND`, `OR`, `WITH`, `LicenseRef-*` -> `E0842`) and boolean allowlist/denylist evaluator.
  - `cfg.rs`: Finite `cfg(...)` predicate parser & evaluator (`target_os`, `target_arch`, `target_env`, `target_abi`, `feature`, `all`, `any`, `not`; unknown keys/syntax -> `E0841`).
  - `features.rs`: Additive union feature resolver supporting `default`, `dep:foo`, strong `dep/feat`, weak `dep?/feat`, implicit optional-dep features, and cycle detection (`E0815`).
  - `git.rs`: Immutable 40-hex `rev` git dependency validator (`E0836`).

### Step 1 Verification
- Rust `1.97.0`: `cargo test -p nexa-build -p nexa-pkg --lib --tests`: **48 passed / 0 failed** (`nexa-build` `38/38` unchanged; `nexa-pkg` `6/6` unit + `4/4` integration `semver_spdx_cfg.rs`); `clippy -p nexa-build -p nexa-pkg --all-targets -- -D warnings`: **0 warnings, 0 errors**; `cargo fmt -p nexa-build -p nexa-pkg -- --check`: **clean**.
- Rust `1.100.1`: `cargo test -p nexa-build -p nexa-pkg`: **48 passed + 2 doctests / 0 failed** (`Doc-tests nexa_pkg`: `2 passed`).
- Frozen-crate audit: `git diff --stat 9dcc173 -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` empty.
