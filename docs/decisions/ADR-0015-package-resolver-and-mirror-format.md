# ADR-0015: Package Resolver (PubGrub) & Sparse Registry Mirror Format (OQ-4)

- **Status:** Accepted (Design Gate Cleared; Implementation Scheduled for Phase 11)
- **Date:** 2026-12-16
- **Resolves:** OQ-4 (Phase 11 Gate — architectural decision cleared)

## Context

Phase 11 introduces remote packages and reproducible mirrors beyond MVP 1's local path dependencies. We must choose:
1. A **SemVer dependency resolution algorithm** (**PubGrub** vs. Go's **MVS**).
2. A **simple, static-hostable, tamper-evident mirror format** supporting online HTTPS, corporate proxies, offline CI caches, and air-gapped USB mirrors.

## Decision

### 1. Package Resolver: **PubGrub** (CDCL SAT-Based Version Solver)
Adopt **PubGrub** (originally designed by Natalie Weizenbaum for Dart `pub`; used in Python `uv`, Poetry, Hex, Bundler, SwiftPM, and Rust's `pubgrub` crate — designated successor direction for Cargo solving) **with two Nexa enhancements**:
- **Default mode (`latest-compatible`):** Picks newest non-yanked compatible SemVer release satisfying all upper + lower constraints, locked deterministically in `nexa.lock` (SHA-256 digests).
- **Supply-chain cooldown (`min-publish-age`, default configurable e.g. `72h` or `7d` in CI/enterprise policy, opt-in):** Mirrors Cargo 1.100+'s `min-publish-age` defense against freshly hijacked upstream releases.
- **Verification mode (`--minimal-versions`):** Leverages PubGrub's pluggable `choose_version` prioritization to test library lower-bound declarations (captures MVS's key CI hygiene benefit **without** giving up upper bounds or conflict explanations!).

### 2. Mirror Format: **`nexa-index/v1` (Content-Addressed Sparse HTTP Index)**
Modeled on Cargo's sparse registry protocol (`sparse+https://...`) plus TUF-lite root integrity protection — works on **any static HTTP server, S3/GCS bucket, CDN, or local `file://` directory** with zero database server:

```text
<mirror-root>/
├── config.json                        # API/dl URL templates, auth-required flag, index version
├── index-root.json                    # Signed root metadata (timestamp, expires, key rotation, index Merkle/SHA-256 list)
├── index-root.sigstore.json           # Optional Sigstore / cosign bundle for offline verification
├── index/
│   ├── 1/<pkg>                        # 1-char package name
│   ├── 2/<pkg>                        # 2-char package name
│   ├── 3/<c>/<pkg>                    # 3-char package name
│   └── <c1c2>/<c3c4>/<pkg>            # 4+ chars (Cargo-compatible prefix sharding, lowercase ASCII `[a-z0-9_-]`)
│       # JSONL: one immutable line per published version (name, vers, deps[], features, sha256, yanked, min_nexa, published_at, permissions[])
└── archives/
    └── sha256/<hh>/<full-sha256>.nxpkg   # Immutable zstd-compressed deterministic tar archive
        └── <full-sha256>.sigstore.json   # Optional keyless SLSA provenance bundle
```

**Mirror Security & Operations Rules:**
1. **Immutability:** Once published, `<sha256>.nxpkg` bytes NEVER mutate; `yanked: true` appends a status update (does not delete already-locked versions, preserving reproducible builds!).
2. **No Code Execution:** Mirror sync (`nexa mirror sync`) and client install execute zero scripts.
3. **Rollback/Freeze Protection:** Clients reject `index-root.json` with `version < cached_version` or expired `expires` timestamp when signed root verification is enabled.
4. **Canonical Lockfile Storage:** `nexa.lock` records canonical package name, version, `registry_url` (or `source_alias` for corporate mirrors via `[source.mirror]` replacement), `sha256`, and optional `provenance_digest`.
5. **Single Protocol:** Sparse HTTP/file ONLY — **no legacy Git monolithic index** (avoids multi-GB `crates.io-index` clone overhead).
6. **Cache Header Discipline:** `index/` files served with short `ETag`/`Cache-Control` (supports conditional `304 Not Modified`); `archives/sha256/**` served `immutable, max-age=31536000`.

## Alternatives Considered

| Option | Verdict | Rationale |
|---|---|---|
| **PubGrub (Selected)** | **Accepted** | Supports upper + lower SemVer bounds, pre-release/yanked filtering, pluggable `--minimal-versions` mode, and **human-readable derivation-tree conflict explanations** (huge UX win for developers & AI agents!) |
| **MVS — Minimal Version Selection (Go)** | **Rejected** | Assumes strict import compatibility (no upper version bounds, no incompatibility exclusions!). Real-world FFI/native ecosystems (`SQLite`, `NDK`, `OpenSSL`, pre-1.0 Nexa libs) DO have breaking incompatibilities; MVS also leaves users manually bumping bugfixes instead of resolving patched releases automatically, and cannot express conditional feature/platform conflicts cleanly |
| **Greedy Backtracking Resolver** | Rejected | Exponential worst-case stalls + opaque failure messages |
| **Monolithic Git Registry Index** | Rejected | Slow full clones, large disk footprint, poor fit for mobile/low-end `HW-DEV-LOW` hosts |
| **Dynamic Server-Only Registry API** | Rejected | Breaks static S3/CDN/air-gapped `file://` mirroring |

## Consequences

- **Positive:** Crystal-clear conflict errors (`PubGrubError::NoSolution` derivation tree feeds JSON diagnostics directly for agents!); static zero-DB mirrors; seamless offline/air-gapped enterprise use; supply-chain cooldown + signed root rollback defense.
- **Negative:** PubGrub solver implementation is more complex than MVS (~1,000–2,000 LOC or adopt MIT/MPL-2.0 `pubgrub` crate — note **MPL-2.0 license review** before vendoring/linking in Phase 11!). Requires lockfile discipline (`--locked` in CI) since default resolution selects newest compatible versions.

## Evidence & Gate Status

- **Primary Sources Verified (2026-12-16):**
  - `pubgrub` design & derivation-tree docs: <https://github.com/pubgrub-rs/pubgrub>, <https://pubgrub-rs.github.io/pubgrub/pubgrub/solver/index.html>
  - Cargo sparse registry index spec (`config.json`, `sparse+`): <https://doc.rust-lang.org/cargo/reference/registry-index.html>
  - Cargo `min-publish-age` config reference: <https://doc.rust-lang.org/cargo/reference/config.html>
  - Go MVS principles (Russ Cox): <https://research.swtch.com/vgo-mvs>, <https://research.swtch.com/vgo-principles>
- **Affected Phases:** Phase 11 (`nexa-resolve-pkg` & local mirror tooling). Does **NOT** block Phases 02–10.
- **Gate Cleared?** **DESIGN GATE CLEARED (Architectural Decision Finalized).** *(Implementation & solver fuzzing remain scheduled for Phase 11 — not yet built.)*
