# ADR-0044: Package Lockfile v2, Registry Protocol Trust Model, and Design-Only Registry Boundary

- **Status:** Accepted (Phase 11A design; Phase 11E `OQ-PKG-01` License Review Addendum Applied 2026-12-25)
- **Date:** 2026-12-24 (Addendum: 2026-12-25)
- **Related:** ADR-0006 (runtime profiles), ADR-0010 (zero code execution on fetch/build), ADR-0015 (PubGrub resolver & `nexa-index/v1` mirror), ADR-0017 (dual-toolchain policy), ADR-0046 (plugin security)
- **Supersedes:** nothing. **Extends:** ADR-0015 for Phase 11 Workstreams 5 & 6 (`docs/tooling/PACKAGE_MANAGER.md`, `docs/tooling/REGISTRY_SECURITY.md`).

## Context

`ADR-0015` already chose the PubGrub CDCL resolver and static sparse content-addressed `nexa-index/v1` mirror format. However, `ADR-0015` left open concrete operational questions needed to open Phase 11E/11G: evolving the existing `nexa.lock` `version = 1` schema (`compiler/nexa-build/src/lockfile.rs`) to carry full registry digests, resolved features, and optional provenance hashes; enforcing the PubGrub MPL-2.0 license review gate before adding external crates; formalizing ownership/immutability/signatures/yank/advisory/abuse policies in a registry trust model; and maintaining the explicit Master Prompt Phase 11 prohibition against creating or operating a public registry without authorization.

## Decision

1. **Extend `ADR-0015` — `nexa.lock` v2 with backward-compatible v1 reader:** `nexa.lock` `version = 2` records canonical `source`, `registry_url`, mandatory `sha256:` archive checksum for non-path packages, sorted resolved `features`, sorted `dependencies`, and optional `provenance_sigstore_sha256`. Existing `version = 1` path-only lockfiles continue to parse and build identically; `--locked` rejects any drift (`E0816`), and `--frozen` implies `--locked --offline`.
2. **Zero code execution & hardened `.nxpkg` extraction:** Package fetch/unpack executes zero code (`ADR-0010`). `.nxpkg` archives (zstd tar) are verified by SHA-256 against both index and lockfile before extraction and strictly reject tar-slip (`..`), absolute paths, escaping symlinks, special files, and decompression bombs (`E0837`/`E0838`).
3. **Mandatory PubGrub license review gate before implementation (`OQ-PKG-01`):** Per `ADR-0015` and `ADR-0017`, no external `pubgrub` crate may be added to `Cargo.toml` or `vendor/` until its exact crate + transitive dependency licenses and dual-toolchain (`1.97.0` / `1.100.1`) compatibility are reviewed and documented. If MPL-2.0 transitive obligations are unacceptable, Nexa implements a clean-room CDCL PubGrub solver in `compiler/nexa-pkg`.
4. **Design-only registry trust model (`REGISTRY_SECURITY.md`):** Codifies package identity, scoped ownership with transfer cooldown, MFA/OIDC publishing authorization, immutable versions (`409 Conflict` on overwrite), mandatory SHA-256 + signed `index-root.json` rollback/freeze protection + optional Sigstore archive attestations, reversible yank vs advisory deprecation, OSV-compatible `nexa.registry.advisory/v1` vulnerability feed, end-to-end verified mirrors, and zero-execution abuse/malware quarantine.
5. **Strict non-operation boundary:** No public registry service is created, deployed, or authorized. Phase 11E/11G conformance tests run exclusively against local `file://` mirror fixtures and ephemeral loopback mock test harnesses.

## Alternatives Considered

- **Adopt a monolithic Git index and unrestricted install-time build scripts (legacy npm model):** Rejected — already rejected in `ADR-0010` and `ADR-0015` due to supply-chain RCE and offline/mirror fragility.
- **Operate an experimental public registry during Phase 11:** Explicitly rejected and forbidden by Master Prompt Phase 11 Workstream 6 (*"Do not publish packages or create public services without authorization"*).
- **Break backward compatibility with `nexa.lock` v1:** Rejected — would break existing Phase 06 projects and 1,067 baseline tests unnecessarily.

## Consequences

- **Positive:** Clean evolution from Phase 06 path-only builds to offline-first, content-addressed, supply-chain-hardened package management; clear trust and immutability contracts before any public service is ever built; strict license hygiene.
- **Negative:** Requires completing `OQ-PKG-01` license review before writing resolver code; `OQ-PKG-02` (universal vs active-closure optional dep locking) and `OQ-REG-01`/`OQ-REG-02` remain explicitly OPEN.

## Revisit Criteria

- `OQ-PKG-01` license review completes → record outcome (approved `pubgrub` crate or clean-room solver) in ADR addendum.
- Explicit post-Phase 11 authorization to launch a public or organizational Nexa registry → resolve `OQ-REG-01` (trust root) and `OQ-REG-02` (namespaces) via dedicated ADRs.

## Phase 11E Addendum (2026-12-25): `OQ-PKG-01` License Review Outcome

Per `ADR-0015`, `ADR-0017`, and §3 above, a formal license and transitive-dependency review of the upstream Rust `pubgrub` crate (`pubgrub 0.4.0` and `version-ranges 0.1.4`, `https://api.github.com/repos/pubgrub-rs/pubgrub`) was completed and recorded in `docs/release/PUBGRUB_LICENSE_REVIEW_OQ_PKG_01.md`:

- **Findings:** Upstream `pubgrub 0.4.0` and `version-ranges 0.1.4` are licensed under `MPL-2.0` (Mozilla Public License 2.0) and pull in 7 direct external crates (`version-ranges`, `smallvec`, `indexmap`, `log`, `priority-queue`, `rustc-hash`, `thiserror`) plus their transitive closures, conflicting with Nexa's permissive `MIT OR Apache-2.0` core license policy and zero-unvendored-crates offline dual-toolchain policy.
- **Decision:** External `pubgrub` / `version-ranges` crates are **NOT** added to `Cargo.toml` or `vendor/`. Phase 11E implements a clean-room, zero-`unsafe`, zero-external-dependency CDCL PubGrub solver in `compiler/nexa-pkg` (`MIT OR Apache-2.0`) with derivation-tree conflict explanations, `--minimal-versions`, `min-publish-age` cooldown, yanked rejection, and prerelease opt-in.
- **Preserved OPEN Questions & Non-Operation Boundary:** `OQ-PKG-02`, `OQ-REG-01`, and `OQ-REG-02` remain explicitly **OPEN**. No public registry service is created, deployed, or authorized.

## Phase 12D Addendum (2026-12-26): `OQ-PKG-02` Resolution

`OQ-PKG-02` (universal vs active-closure optional-dependency locking) is
**RESOLVED** by owner decision **PD-13** (`docs/release/PHASE_12_DECISIONS.md`):
`nexa.lock` v2 locks **all** optional dependencies unconditionally — the
Cargo model — and is therefore invariant across feature selection. Feature
activation remains a build-time concern; target-specific `cfg(...)` gating is
unchanged.

This addendum records the resolution only. The ADR's own status is
**unchanged**; `OQ-REG-01` and `OQ-REG-02` remain explicitly OPEN, and no
public registry service is created, deployed, or authorized. The
"Consequences" line above that lists `OQ-PKG-02` as OPEN describes the
2026-12 state at acceptance time and is superseded by this addendum.
