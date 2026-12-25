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

---

## 3. Step 2 — Clean-Room CDCL PubGrub Solver, `nexa-index/v1` Local Mirror, Hardened `.nxpkg`, Lockfile v2, `fetch`/`update`/`vendor`

### Implemented
- **`nexa-index/v1` Local `file://` Mirror Client & Shared Trust Primitives (`compiler/nexa-pkg/src/registry.rs`):**
  - Implemented normative wire schemas verbatim from `REGISTRY_SECURITY.md §11`: `nexa.registry.config/v1`, `nexa.registry.root/v1`, `nexa.registry.entry/v1` (Cargo-sharded JSONL `1/`, `2/`, `3/<c>/`, `<c1c2>/<c3c4>/`), `nexa.registry.advisory/v1`, and `nexa.registry.advisory_feed/v1`.
  - Implemented shared pure-Rust cryptographic primitives over `nexa_codegen::sha256::Sha256` (`sha256_bytes`, `sha256_prefixed`, constant-time `constant_time_eq`, RFC 2104 `hmac_sha256`, `verify_sha256_bytes` -> `E0837`, `verify_detached_signature` -> `E0840`) designed for direct reuse by `11G` local conformance and `nexa-plugin` trust pinning without duplicated crypto.
  - Enforced rollback (`sequence < last_seen` -> `E0840`), freeze/expiry (`now_epoch > expires_epoch` -> `E0840`), index tree & advisory feed SHA-256 verification (`E0840`), and fail-closed rejection of remote registry URLs under `--offline`/`--frozen` (`E0835`) and non-local URLs (`E0848`).
- **Hardened `.nxpkg` Archive Pack/Unpack & Content-Addressed Cache (`compiler/nexa-pkg/src/archive.rs`):**
  - Pure-Rust deterministic POSIX ustar tar packer (sorted paths, `mtime=0`, `uid=0`, `gid=0`, zero code execution) and isolated staging + atomic commit to `pkg-cache/sha256/<hh>/<digest>/`.
  - Mandatory constant-time SHA-256 verification against BOTH index metadata and pinned `nexa.lock` checksum BEFORE unpacking (`E0837`).
  - Strict `E0838` defenses rejecting tar-slip (`..`), absolute paths, Windows drive prefixes, escaping symlinks/hardlinks (and symlinks in `.nxpkg` v1), special files (devices/FIFOs/sockets), decompression bombs (`64 MiB` compressed / `256 MiB` uncompressed / `10,000` files / depth `32`), and honest RFC 8878 zstd raw/RLE decoding (with fail-closed `E0838` for FSE/Huffman blocks without unsafe C FFI).
- **Clean-Room CDCL PubGrub Solver (`compiler/nexa-pkg/src/pubgrub.rs`):**
  - Pure-Rust incompatibility-driven CDCL SemVer solver (`OQ-PKG-01`, zero external crates) with full structured derivation trees (`DerivationNode`, human-readable tree + JSON) on `E0834`.
  - Supports `LatestCompatible` and `--minimal-versions`, `min-publish-age` duration (`s|m|h|d`) + `--allow-recent`, yanked policies (`E0839`), prerelease opt-in, `[patch]` overrides (visibly recorded in `patched_from`), finite `cfg(...)` conditional deps, `E0833` identity conflicts, `E0120` dependency cycles, and `W0844` deprecation warnings.
- **Lockfile v2, `fetch`, `update`, and Air-Gapped `vendor` (`lockfile_v2.rs`, `vendor.rs`):**
  - `nexa.lock` v2 (`version = 2`) canonical serialization & round-trip compatibility with v1 reader preserved; `--locked`/`--frozen` drift enforcement (`E0816`) and `--offline` (`E0835`).
  - `fetch_project` verifies & extracts `.nxpkg` archives into `pkg-cache/sha256/<hh>/<digest>/` with zero code execution and writes `nexa.lock` v2 atomically.
  - `update_project` supports single-package or full update, `--dry-run` (version + permission diffs without modifying `nexa.lock`), `--minimal-versions`, `--allow-recent`, `--deny-yanked`.
  - `vendor_project` materializes a self-contained air-gapped `nexa-index/v1` mirror (`config.json`, `index-root.json`, `index/**`, `archives/sha256/**`, `advisories/advisories.json`, `vendor-manifest.json`) with zero code execution.

### Step 2 Verification
- Rust `1.97.0`: `cargo test -p nexa-build -p nexa-pkg --lib --tests`: **53 passed / 0 failed** (`nexa-build` `38/38`, `nexa-pkg` `6/6` unit + `4/4` `semver_spdx_cfg` + `5/5` `pubgrub_and_registry` adversarial tests); `clippy -p nexa-build -p nexa-pkg --all-targets -- -D warnings`: **0 warnings, 0 errors**; `cargo fmt -p nexa-build -p nexa-pkg -- --check`: **clean**.
- Rust `1.100.1`: `cargo test -p nexa-build -p nexa-pkg`: **53 passed + 2 doctests / 0 failed**.
- Frozen-crate audit: `git diff --stat 9dcc173 -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` empty.

---

## 4. Step 3 — `nexa audit`, `nexa query`, CLI Subcommands (`fetch|update|vendor|audit|query`), and Normative Doc Updates

### Implemented
- **Supply-Chain, Unsafe/FFI, SPDX License, Permission & Plugin Audit (`compiler/nexa-pkg/src/audit.rs`):**
  - Implemented `run_audit` (`PACKAGE_MANAGER.md §11–§13`, `REGISTRY_SECURITY.md §8`) strictly read-only with zero code execution.
  - Supports `--deps` (provenance, `[patch]` overrides, pinned git SHAs, mirror signature status, `nexa.registry.advisory/v1` cross-check, `--deny-vulnerable` / `advisory-policy = "deny-vulnerable"` -> fail-closed `E0843`), `--unsafe` (read-only AST traversal over frozen `nexa-parser` detecting `unsafe` blocks, `extern` blocks, `#[link]` attributes, and `.nidl` declarations across root + local + unpacked cached registry packages), `--licenses` (SPDX 2.x validation `E0842` + `[security] allow-licenses`/`deny-licenses` policy `E0843`, standalone `nexa.audit.licenses/v1` JSON), `--permissions` (transitive `net`/`fs`/`env` capability union), and `--plugins` (honest local-only plugin discovery).
  - Emits deterministic `nexa.audit.report/v1` JSON and human-readable reports; exits `1` on policy violations.
- **Deterministic Introspection (`compiler/nexa-pkg/src/query.rs`):**
  - Implemented `query deps` (`nexa.query.deps/v1`), `query targets` (`nexa.query.targets/v1`), and `query symbols` (`nexa.query.symbols/v1`, read-only parse via frozen `nexa-parser` with workspace-root path containment rejecting `..` escape via `E0848`).
- **CLI Driver Wiring (`compiler/nexa/src/pkg_cli.rs`, `compiler/nexa/src/main.rs`, `compiler/nexa/Cargo.toml`):**
  - Added `nexa-pkg.workspace = true` and wired `nexa fetch`, `nexa update`, `nexa vendor`, `nexa audit`, and `nexa query <deps|targets|symbols>` into the `nexa` CLI driver and `--help`, preserving standard exit codes (`0` success, `1` resolution/policy error, `2` CLI usage error) and `--json` / `--diag-format=json`.
- **Documentation & Honest Boundaries:**
  - Updated `docs/tooling/PACKAGE_MANAGER.md`, `docs/tooling/CLI.md`, and `docs/release/KNOWN_LIMITATIONS.md` with honest Phase 11E status (explicitly preserving non-goals: no public registry service, pure-Rust ustar + raw/RLE zstd decoder, `OQ-PKG-02`/`OQ-REG-01/02` OPEN).

### Step 3 Verification
- Rust `1.97.0`: `cargo test -p nexa-build -p nexa-pkg --lib --tests`: **56 passed / 0 failed** (`nexa-build` `38/38`, `nexa-pkg` `6/6` unit + `4/4` `semver_spdx_cfg` + `5/5` `pubgrub_and_registry` + `3/3` `audit_and_query`); `cargo test -p nexa --test pkg_cli`: **1/1** end-to-end binary test PASS; `cargo clippy -p nexa-build -p nexa-pkg --all-targets -- -D warnings` & `cargo clippy -p nexa --bin nexa --test pkg_cli -- -D warnings`: **0 warnings, 0 errors**; `cargo fmt -p nexa-build -p nexa-pkg -p nexa -- --check`: **clean**.
- Rust `1.100.1`: `cargo test -p nexa-build -p nexa-pkg` (**56 passed + 2 doctests / 0 failed**) and `cargo test -p nexa --test pkg_cli` (**1/1 PASS**).
- Frozen-crate audit: `git diff --stat 9dcc173 -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` empty.
