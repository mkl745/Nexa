# PubGrub Upstream Crate License & Offline Compatibility Review (`OQ-PKG-01`)

- **Review Date:** 2026-12-25 (UTC)
- **Governing Decisions & Contracts:** `ADR-0015` (§1), `ADR-0017`, `ADR-0044` (§3 & Revisit Criteria), `docs/tooling/PACKAGE_MANAGER.md` (§3.2, §14 `OQ-PKG-01`), `docs/architecture/PHASE_11_PLAN.md` (`11E-pkg`).
- **Reviewer / Authority:** Phase 11E Implementation Audit (Nexa repository policy `MIT OR Apache-2.0`).
- **Outcome:** **REJECTED external `pubgrub` / `version-ranges` crates (MPL-2.0 copyleft + unvendored transitive dependency graph); APPROVED clean-room CDCL PubGrub solver in `compiler/nexa-pkg` (`MIT OR Apache-2.0`, zero external dependencies).**

---

## 1. Primary-Source Evidence Inspected

Primary source metadata queried directly from GitHub API (`https://api.github.com/repos/pubgrub-rs/pubgrub`, verified 2026-12-25):

| Artifact | Observed Version | Declared License (SPDX) | Declared MSRV / Edition | Direct Transitive Dependencies |
| :--- | :--- | :--- | :--- | :--- |
| `pubgrub-rs/pubgrub` (`pubgrub`) | `0.4.0` | `MPL-2.0` (`Mozilla Public License 2.0`) | Rust `1.92`, Edition `2024` | `indexmap ^2.7.0`, `log ^0.4.27`, `priority-queue ^2.3.1`, `rustc-hash ^2.1.1`, `thiserror ^2.0`, `version-ranges ^0.1.4` |
| `pubgrub-rs/pubgrub/version-ranges` (`version-ranges`) | `0.1.4` | `MPL-2.0` (`Mozilla Public License 2.0`) | Edition `2021` | `smallvec ^1.14.0` (non-optional) |
| `pubgrub-rs/pubgrub` repository license file | `HEAD` | `MPL-2.0` (`spdx_id: MPL-2.0`) | — | File-level weak copyleft (§1.10, §3.2 of MPL-2.0) |

---

## 2. Policy Evaluation Against Nexa Constraints

1. **Repository License Policy (`ADR-0015`, `ADR-0044 §3`):**
   - Nexa's compiler and tooling crates are dual-licensed **`MIT OR Apache-2.0`** (`Cargo.toml` `[workspace.package] license = "MIT OR Apache-2.0"`).
   - Upstream `pubgrub 0.4.0` and `version-ranges 0.1.4` are strictly **`MPL-2.0`** (single-license weak file-level copyleft requiring any Modified Covered Software files to remain under MPL-2.0 with source-availability notices). Linking or vendoring MPL-2.0 crates into Nexa's core package manager introduces a copyleft boundary distinct from Nexa's permissive `MIT OR Apache-2.0` core policy.
2. **Transitive Dependency & Supply-Chain Surface (`ADR-0017`, `ADR-0044 §3`):**
   - Pulling `pubgrub 0.4.0` introduces **7 direct external crates** (`version-ranges`, `smallvec`, `indexmap`, `log`, `priority-queue`, `rustc-hash`, `thiserror`) plus their transitive closures (`hashbrown`, `equivalent`, etc.).
   - Nexa's compiler workspace intentionally maintains **zero unvendored crates.io dependencies** outside the Phase 09 text-shaper closure (`vendor/text-shaper`) and unicode primitives (`vendor/unicode-ident`, `vendor/unicode-normalization`).
   - Adding unvendored crates cannot be built cleanly in Nexa's air-gapped dual-toolchain (`1.97.0` / `1.100.1`) sandbox without vendoring and dual-toolchain auditing of the entire 7+ crate closure.
3. **Normative Explicit Authorization for Clean-Room Solver (`ADR-0044 §3`, `PACKAGE_MANAGER.md §3.2`):**
   - `ADR-0044 §3` explicitly decides: *"If MPL-2.0 transitive obligations are unacceptable, Nexa implements a clean-room CDCL PubGrub solver in `compiler/nexa-pkg`."*
   - `ADR-0044 Revisit Criteria` explicitly directs: *"`OQ-PKG-01` license review completes → record outcome (approved `pubgrub` crate or clean-room solver) in ADR addendum."*

---

## 3. Formal Decision & Boundary

1. **Decision (`OQ-PKG-01` implementation gate CLEARED):** Do **NOT** add upstream `pubgrub`, `version-ranges`, or any external crates.io package to root `Cargo.toml` or `vendor/`. Implement a **clean-room, zero-`unsafe`, zero-external-dependency CDCL PubGrub SemVer solver** in `compiler/nexa-pkg` (`MIT OR Apache-2.0`) following the published PubGrub algorithm specification (Natalie Weizenbaum, Dart `pub` PubGrub specification; incompatibility-driven unit propagation, conflict resolution, backjumping, and derivation-tree conflict explanations) without copying MPL-2.0 source code.
2. **Question status (updated 2026-12-26, Phase 12D):** `OQ-PKG-02`
   (universal vs active-closure optional dependency lockfile policy) was
   **RESOLVED by PD-13** — `nexa.lock` locks all optional dependencies
   unconditionally (Cargo model), invariant across feature selection
   (`docs/release/PHASE_12_DECISIONS.md`). This document's original text
   recorded it as OPEN at review time; the review itself is unchanged. No
   public registry service is created or authorized.

---

## 4. Verification

- Zero external crates added to `Cargo.toml` or `vendor/`.
- `compiler/nexa-pkg/Cargo.toml` contains only path dependencies on Nexa workspace crates (`nexa-build`, `nexa-codegen`, `nexa-diag`, `nexa-source`, `nexa-lexer`, `nexa-parser`, `nexa-sema`, `nexa-edit`, `nexa-recovery`) and `#![forbid(unsafe_code)]`.
- Verified on both Rust `1.97.0` and Rust `1.100.1` toolchains under `ADR-0017`.
