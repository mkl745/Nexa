# ADR-0013: Rust Toolchain Provisioning & Pinning (OQ-1)

- **Status:** Accepted (Provisioning Policy Decided; Runtime Installation Pending in Sandbox)
- **Refined by:** [ADR-0017](ADR-0017-toolchain-policy.md) — the pin stays
  authoritative; `rust-version = "1.97"` is the MSRV floor and CI runs both.
- **Date:** 2026-12-16
- **Resolves:** OQ-1 (Phase 03 Gate — design & pinning complete; binary execution gate **NOT YET CLEARED** in current Arena sandbox)

## Context

`ADR-0001` selected **Rust (Edition 2024)** as the target compiler and toolchain implementation language, with C23 retained strictly as a contingency fallback. We must establish deterministic, pinned Rust provisioning for local development and CI **without** activating the C23 bootstrap fallback.

**Environment Fact (verified 2026-12-16):**
- Live GitHub API (`curl https://api.github.com/repos/rust-lang/rust/releases/latest`) confirmed latest stable release **`1.100.1`** (published `2026-11-27T19:31:41Z`, fixes an `Iterator` inference regression from `1.100.0`).
- `rust-lang/rust` GitHub release carries `assets_count: 0` (official binary tarballs are served from `static.rust-lang.org`, not GitHub release assets).
- Inside this sandbox: `rustc`, `cargo`, `rustup`, `docker`, and `podman` are **not installed**; `static.rust-lang.org` and `ghcr.io` are **unreachable/blocked** by the outbound network allowlist.

## Decision

1. **Do NOT activate the C23 bootstrap fallback.** Keep it documented in `ADR-0001` strictly as an inactive emergency contingency.
2. **Pin Rust `1.100.1` via committed `rust-toolchain.toml`:**
   - `channel = "1.100.1"` (exact patch pin — deterministic across laptops & CI; upgrades are reviewed PRs!)
   - `profile = "minimal"`
   - `components = ["rustfmt", "clippy"]`
   - `targets = ["x86_64-unknown-linux-gnu"]`
   - *(Note: per `rustup` override rules, `rust-toolchain.toml` is authoritative unless overridden by `RUSTUP_TOOLCHAIN` or `+toolchain` CLI flags.)*
3. **Dev Container Provisioning (`Dockerfile.dev`):**
   - Base image: `rust:1.100.1-slim-bookworm` (with `build-essential`, `gcc`, `binutils`, `git`, `python3`, `jq`, `curl`).
   - **Digest rule:** Before merging production CI enforcement, resolve the immutable `@sha256:...` manifest digest via `docker buildx imagetools inspect rust:1.100.1-slim-bookworm` and commit it in `Dockerfile.dev`. **Never fabricate a digest.**
4. **CI Integration (`.github/workflows/ci.yml`):**
   - Job `rust-toolchain-gate` installs exact `1.100.1` (`rustfmt`, `clippy`), asserts `rustc --version | grep -q "1.100.1"`, and runs `cargo fmt --check`, `cargo clippy -D warnings`, and `cargo test --workspace` once Phase 03 creates `Cargo.toml`.
   - Offline/air-gapped alternative: mirror official `rustc-1.100.1-x86_64-unknown-linux-gnu.tar.xz`, `cargo-1.100.1-...`, `rust-std-1.100.1-...` tarballs into an internal artifact store verified by SHA-256 checksums.
5. **Recommended Upgrade Cadence:** Follow Rust's 6-week train selectively (stay on pinned `1.100.1` until next patch/minor needed; add `rust-version = "1.100"` in workspace `Cargo.toml` MSRV once Phase 03 begins).

## Alternatives Considered

| Option | Verdict | Reason |
|---|---|---|
| **Pinned `rust-toolchain.toml` + `Dockerfile.dev` + CI (Selected)** | **Accepted** | Reproducible builds, reviewed upgrades, zero hidden drift, works on GitHub Actions & local Docker |
| **Floating `channel = "stable"`** | Rejected | New 6-week releases break builds non-deterministically across machines |
| **Activate C23 bootstrap fallback** | Rejected (per OQ-1) | Loses Rust sum types/safety/Cranelift/Salsa native crates; kept inactive as contingency only |
| **Build `rustc` from GitHub source tarball** | Rejected | Impossible without a stage-0 bootstrap `rustc` binary |
| **Commit `rustc` binaries into Git** | Rejected | Exceeds repo size limits and creates massive supply-chain/maintenance burden |

## Evidence & Gate Status

- **Verified Commands (2026-12-16):**
  - `curl -sS https://api.github.com/repos/rust-lang/rust/releases/latest | jq '{tag_name, published_at, name, assets_count: (.assets | length)}'` → `1.100.1`, `2026-11-27T19:31:41Z`, `assets_count: 0`.
  - `curl -sI https://static.rust-lang.org/dist/channel-rust-stable.toml` → `blocked/unreachable`.
  - `curl -sI https://ghcr.io/v2/` → `blocked/unreachable`.
  - `command -v rustup rustc cargo docker podman` → all `not found`.
- **Files Created:** `rust-toolchain.toml`, `Dockerfile.dev`, `.github/workflows/ci.yml`.
- **Affected Phases:** Phase 03 (`nexa-syntax` Cargo workspace start) and all subsequent Rust phases (04–12).
- **Gate Cleared?** **NO (Policy & Config Complete; Binary Verification Pending).** The OQ-1 gate clears as soon as CI job `rust-toolchain-gate` or a rebuilt dev container outputs `rustc 1.100.1` + `cargo 1.100.1` in a recorded log.
