# Phase 12B Report — PD Decisions, Release Blockers, Release Machinery Setup

> **Document status:** Phase 12B execution record (2026-12-25), built
> incrementally — one section per step commit (Hard Gate rule 5).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.1 (12B scope), §8 (PD register),
> §11 (handoff). **Decisions:** `docs/release/PHASE_12_DECISIONS.md`.
> **Phase 12 overall status:** `INCOMPLETE` (12C–12H not started).
> **12B primary status:** assigned in §1 at completion (single status per
> Contract §15); sections below accumulate evidence.

## 1. Status (finalized at completion)

_(assigned in the closing commit)_

## 2. Baseline verification

_(commands and counts recorded in this section at completion)_

## 3. PD decisions recorded

All twelve plan decisions PD-1…PD-12 are recorded in
`docs/release/PHASE_12_DECISIONS.md` (first, docs-only commit of this
session), each with rationale and revisit criteria. Summary:

| ID | Decision | Authority |
|---|---|---|
| PD-1 | Source-only RC scope (Language Core, Backend-0 C11, nxr-core/server/mobile emulator-verified, HTTP/SQLite/async, C ABI, CLI, LSP L1+L2, agent serve read+write, NACR, package manager, Studio headless, TUI/SVG/screenshot/Web viewers; iOS/desktop/web native renderers, public registry, Wasmtime/WASI, LLVM/Cranelift, physical-device Android out) | owner-approved |
| PD-2 | “Ownership/borrowing checked safe-subset” claim; P0.1/P0.2/P0.3/P1.1 + E0920 gates explicit non-claims | owner-approved |
| PD-3 | Security-disposition standard — **BLOCKED-PD-3**, interim stricter principle recorded | needs owner sign-off before 12H |
| PD-4 | Wasmtime out of RC (MSRV 1.98 > 1.97 floor); reference sandbox + E0846 retained | owner-approved |
| PD-5 | LLVM not in Phase 12; Backend-0 (C11) is RC backend; ROADMAP corrected | owner-approved |
| PD-6 | CI/release machinery authorized as definitions + hardening; publication/signing not authorized | owner-approved |
| PD-7 | Cargo.lock normalization authorized, workspace-only, zero package change | owner-approved |
| PD-8 | No ADR renumbering; 11E final count unrecoverable, 11F delta explained as recorded | principle-applied |
| PD-9 | Devices/macOS/Windows runners unavailable — **BLOCKED-PD-9**, claims removed | factual |
| PD-10 | `nexa fmt` loss = High/RC-BLOCKER; 12B fix fail-closed; OQ-EDT-01 stays OPEN | owner-approved |
| PD-11 | No freeze-lift in 12B; 12E-2 stays blocked | owner constraint |
| PD-12 | Labelled `SB-2C4G` substitute profile for reproducibility-only benchmarks | principle-applied |

The session brief’s PD-3/PD-4/PD-5 map to plan PD-4, PD-5(LLVM), and
PD-6+PD-7+PD-10 respectively (mapping table in the decisions record).

## 4. Sandbox recipe fix

`docs/tooling/SANDBOX_RUST_SETUP.md` (§2 setup block, §2 notes, §3 CI-parity
snippet, §5 gotchas table) now requires exporting the linker override via
**both** `RUSTFLAGS` and `RUSTDOCFLAGS` for the 1.100.1 PyPI toolchain.
Root cause (observed in 12A, plan §1): rustdoc doctest compilations do not
inherit `RUSTFLAGS`; without `RUSTDOCFLAGS` doctests fail at link time with
`the self-contained linker was requested, but it wasn't found` while normal
builds pass. This closes plan item R-6 (sandbox recipe) in 12B.

## 5. `nexa fmt` comment-deletion fix (PD-10 / B-2)

**Reproduction (baseline binary, pre-fix):** input with leading `//`,
trailing `//`, and `///` doc comments → `nexa fmt sample.nx` exited **0**
and deleted all three comments (12A observation confirmed byte-for-byte).
**Root cause:** `compiler/nexa-format::format_program` prints from the
surface-neutral AST, which carries no trivia — comments never enter the
AST — and `cmd_fmt` (`compiler/nexa/src/main.rs`) never inspected the
source text before printing/writing. `format_program` has exactly one
production caller (`cmd_fmt`); LSP/agent formatting already avoids it
(ADR-0042, `nexa-edit::format_affected_region`).

**Approach decision (PD-10):** `format_affected_region` does **not** apply
as a whole-file formatter — it is a trivia-preserving region-whitespace
normalizer (preserves the token stream exactly), so it cannot canonicalize
AST printing or convert surfaces; routing whole-file `fmt` through it
would silently change the command contract. Per the brief’s fallback,
`cmd_fmt` is now **fail-closed**: after a clean parse it counts comments
via lexer token-leading trivia (`count_source_comments`, literals
excluded by construction) and, if any exist, prints
`nexa: refusing to format … would delete N comment(s) … (OQ-EDT-01)` and
exits 1 **in all modes** (in-place, `--check`, `--stdout`), leaving the
file byte-identical. Comment-free files format exactly as before. The
internal printer is unchanged; the only production caller is guarded.

**Regression tests** (`compiler/nexa/tests/cli_tests.rs`, +6): refusal
in-place (byte-identical after), refusal `--stdout` (empty stdout),
refusal `--check`, refusal for block/nested/doc comments, comment-free
formatting still canonicalizes, and `//`/`/* */` inside string literals
still format (no false positive). **Fail-before:** the three refusal
tests failed on the pre-fix binary (exit 0); **pass-after:** 6/6.
Manual repro post-fix: exit 1, file unchanged, plain file formats.
Scoped `cargo fmt -p nexa --check` and `cargo clippy -p nexa --all-targets
-D warnings` clean (Rust 1.97.0). `OQ-EDT-01` remains **OPEN** (mitigated
at the CLI boundary, not resolved — no frozen crate touched:
`nexa-format` is not frozen, but no change to it was needed either).

## 6. Release machinery setup (PD-6 / PD-7)

Scope boundary honoured: machinery **definitions** are set up in 12B;
12C execution evidence (independent rebuild, full gate history) is not
started, and nothing publishes or signs (PD-1/PD-6).

- **New workflow `.github/workflows/release-gates.yml`** (push/PR/dispatch,
  `permissions: contents: read`, all actions SHA-pinned): `supply-chain`
  (`cargo audit` + `cargo deny check advisories licenses sources bans`;
  cargo-deny pinned 0.22.3, cargo-audit latest-compatible with version
  logged — exact audit pin is a 12C item), `sbom-and-checksums` (release
  build → CycloneDX SBOM + `SHA256SUMS` + `build-info.txt`, CI artifact
  only), `reproducibility` (two clean `--release --locked` builds,
  `SOURCE_DATE_EPOCH=0` + path remapping, SHA-256 compare; same-host
  repeat explicitly **not** an independent rebuild), `sanitizers`
  (`nexa-codegen-c` suites with `ASAN_OPTIONS=detect_leaks=1`; in-tree
  LSan opt-outs remain as documented in 12E inventory).
- **`deny.toml`**: registry/git sources denied (lockfile has 53 pkgs /
  0 sources, verified), license allow-list MIT/Apache-2.0/Zlib/
  Unicode-DFS-2016/Unicode-3.0 from `cargo metadata`, `clarify` entries
  for vendored `MIT/Apache-2.0` expressions.
- **SBOM script `.github/scripts/sbom_from_metadata.py`**: deterministic
  CycloneDX from `cargo metadata --locked --offline`; verified locally
  (53 components, byte-identical rerun).
- **Hardening**: `android-9g.yml` gains `permissions: contents: read`;
  all five mutable `dtolnay/rust-toolchain@master` uses pinned to SHA
  `d915a31…`. Remaining `actions/*@v4` major tags inventoried for 12C
  (not claimed pinned).
- **Cargo.lock (PD-7)**: scratch regeneration under **both** 1.97.0 and
  1.100.1 is byte-identical to the committed lock (0-line diff, package
  set unchanged) → already deterministic; **no churn committed**.
  `--locked` baselines on both toolchains (§2) are the guard.
- **Docs**: `docs/release/REPRODUCIBLE_BUILDS.md` records the protocol,
  traceability bundle, normalization outcome, sanitizer scope, and the
  **design-only** future release workflow (OIDC provenance job split;
  enabling it needs fresh authorization).
- **Sandbox honesty**: `cargo-audit`/`cargo-deny`/`cosign` cannot be
  installed or run here (crates.io blocked, plan E12) — their evidence
  is the branch CI run of `release-gates.yml`, watched after push.
- **CI iteration (follow-up fix commit):** first `release-gates.yml` run
  (push of `5eb84cf`) — reproducibility/SBOM/sanitizers **success**,
  supply-chain **failure** (log storage unreadable, F-02 pattern).
  Root-cause candidates checked locally: advisory DB cloned from
  GitHub — the only advisories touching vendored crates are
  informational *unmaintained* notices (`RUSTSEC-2026-0206` rustybuzz,
  `RUSTSEC-2026-0192` ttf-parser; no patched/vulnerable versions; our
  pins rustybuzz 0.20.1 / ttf-parser 0.25.1; smallvec advisories all
  predate 1.13.2). Disposition: accepted informational findings for the
  vendored text stack (pinned, offline; alternatives harfrust/skrifa) —
  recorded here for the 12D register, gate stays `warn`-level honest.
  Defect found: invalid `default` key under `[sources]` in `deny.toml`
  (removed) plus unannotated steps; steps split with `::error` tails
  per repo precedent and re-run.

## 7. Release documents + documentation reconciliation

**Created (Master-required release docs, 12B per PD-1):**
`docs/release/SUPPORTED_FEATURES.md` (PD-1 source-only scope encoded;
feature table with evidence pointers and explicit non-supported list),
`docs/release/COMPATIBILITY_MATRIX.md` (7 `nexa targets` rows verbatim,
7 adapter rows verbatim, toolchain/interop matrices, PD-12 profile
labels, honest gaps), `docs/release/CLAIM_MATRIX.md` (W1 audit: 22 claim
rows C-01…C-22 with source/observed/category/correction).
`REPRODUCIBLE_BUILDS.md` was created with the machinery step (§6).
Remaining Master outputs (`RELEASE_READINESS.md`, `SECURITY_REVIEW.md`,
`PERFORMANCE_REPORT.md`, `PHASE_12_REPORT.md`) stay 12H work — not
fabricated early.

**Claim-audit verdicts (detail in CLAIM_MATRIX):** doctor target note =
dated Phase-05 claim (evidence cited; reword queued 12H); doctor
`SOURCE_DATE_EPOCH` note = implemented/scoped; no unqualified
memory-safe/production-ready claim found anywhere; quantitative perf
claims absent (provisional targets only).

**Reconciliation applied (docs-only, additive dated notes; no OQ
resolved, no ADR status changed):** README status/ADR range corrected
(stale “Phase 10 not started”); ROADMAP Phase 12 row + diagram corrected
to PD-5 (LLVM post-RC, C11 RC backend); `RECOVERY_ENGINE.md` and
`COMPATIBILITY_STRATEGY.md` §6 banners superseded (“not implemented” →
implemented in 11C/11E); `REGISTRY_SECURITY.md` title de-“Design-Only”-ed;
`LANGUAGE_SPEC.md` §2.5 + `CLI.md` fmt entries qualified by PD-10;
`SECURITY_MODEL.md` §7 added (PD-2 claim scope); `KNOWN_LIMITATIONS.md`
gained PD-10 addendum, the authoritative **`OQ-ALLOC-01` register entry**,
two-level `OQ-UI-16` note, PD-1/2/4/5 boundaries, and the missing
`PHASE_10_5_REPORT.md` + count-gap record; pointer notes on `OQ-PKG-01`
(`PACKAGE_MANAGER.md`), `OQ-PLG-01` (`PLUGIN_SECURITY.md`), and
`OQ-AGT-02/03` wording divergence (`AGENT_API.md`). Duplicate ADR-0035
handled per PD-8 (full-filename citation rule; no renumbering).
Count reconciliation: no 11E/11F logs exist in the repo (search
recorded); 11E exact final total = unrecoverable gap, 11F delta stands
as recorded internally explained. Scoped `git diff --check` clean on
all touched files; Docs relative-link check replicated locally:
253 md files, 0 broken links.

## 8. Tests before → after

_(pending)_

## 9. Commits

_(pending)_

## 10. Gates, limits, preserved OPEN questions

_(pending)_

## 11. Handoff to 12C

_(pending)_
