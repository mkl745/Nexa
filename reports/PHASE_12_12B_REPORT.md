# Phase 12B Report — PD Decisions, Release Blockers, Release Machinery Setup

> **Document status:** Phase 12B execution record (2026-12-25), built
> incrementally — one section per step commit (Hard Gate rule 5).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.1 (12B scope), §8 (PD register),
> §11 (handoff). **Decisions:** `docs/release/PHASE_12_DECISIONS.md`.
> **Phase 12 overall status:** `INCOMPLETE` (12C–12H not started).
> **12B primary status:** assigned in §1 at completion (single status per
> Contract §15); sections below accumulate evidence.

## 1. Status

**12B primary status: `PASSED_WITH_DOCUMENTED_LIMITATIONS`.**
**Phase 12 overall: `INCOMPLETE`** (12C–12H not started; no RC declared).

12B gates (plan §5.1/§10): claim matrix complete (C-01…C-22) ✓;
defects root-caused with dispositions (B-2 fixed fail-closed, §5) ✓;
reconciliation items closed or recorded unrecoverable (§7) ✓; sandbox
recipe fixed (§4) ✓; release machinery defined and CI-green (§6) ✓;
baseline counts reproduced exactly (§2) ✓; frozen-crate diff empty ✓;
Docs CI green ✓. Documented limitations preventing a plain `PASSED`:
`BLOCKED-PD-3` (security-disposition standard needs owner sign-off
before 12H), `BLOCKED-PD-9` (no devices/non-Linux runners), `OQ-EDT-01`
still OPEN (CLI fail-closed mitigation only), and one observed flaky
CI studio test (§9). None of these block 12B’s own gate; all are carried
to their owning milestones in §11.

## 2. Baseline verification

Toolchains provisioned from PyPI wheels per
`docs/tooling/SANDBOX_RUST_SETUP.md` §1/§2 (1.97.0 `rustc 1.97.0
(2d8144b78 2026-07-07)`; 1.100.1 `rustc 1.100.1 (20ddd0171 2026-11-25)`),
at start commit `21871cc` (+ docs-only decisions commit, no code):

| Command | Observed | Phase 11 expected | Verdict |
|---|---|---|---|
| 1.97.0 `cargo test --workspace --lib --tests --offline --locked` | **1,228 passed / 0 failed / 123 suites** | 1,228/0/123 | exact match |
| 1.100.1 `cargo test --workspace --offline --locked` (with `RUSTFLAGS` **and** `RUSTDOCFLAGS` linker override) | **1,298 passed / 0 failed / 159 suites** | 1,298/0/159 | exact match |
| 1.100.1 `nexa*` subset (Phase 11 method: full − 3 vendored doctest suites; = 1,228 non-doc + 4 nexa doctest passes / 33 doctest suites) | **1,232/0/156** by the same arithmetic (70 doctest passes total − 66 vendored) | 1,232/0/156 | reconciled |

Frozen check: `git diff 21871cc HEAD -- compiler/nexa-parser
compiler/nexa-sema compiler/nexa-hir` is **empty** at completion.
Sandbox: 2 vCPU / ~3.9 GiB (label `SB-2C4G`, PD-12); separate
`CARGO_TARGET_DIR`s per toolchain, `CARGO_INCREMENTAL=0`; disk pressure
managed by per-toolchain targets (no repo artifacts).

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

| Suite | Before (12B start) | After (12B head, local sandbox) | Delta explanation |
|---|---|---|---|
| 1.97.0 `--lib --tests` | 1,228/0/123 | **1,234/0/123** | +6 fmt regression tests in existing `cli_tests` suite |
| 1.100.1 full workspace | 1,298/0/159 | **1,304/0/159** | same +6; suites unchanged |
| `cargo test -p nexa --test cli_tests fmt_` | 3 passed / **3 failed** (pre-fix binary: refusal tests got exit 0) | **6 passed / 0 failed** | fail-before/pass-after per Contract §2 |
| Scoped fmt/clippy (`-p nexa`, 1.97.0) | clean at base | clean (`--check`, `-D warnings`) | new code formatted/linted |
| SBOM script (local) | n/a (new) | 53 components, byte-identical rerun | deterministic |
| Docs link check (local replication of `ci.yml` logic) | 0 broken claimed at base | 0 broken / 253 md files | new docs linked clean |

Branch CI at final head `b5ba75c`: **Nexa CI run 51813104854 SUCCESS**
(all jobs incl. Docs, MSRV 1.97.0, OQ-1 1.100.1, Interop) and **Release
Gates run 51813104908 SUCCESS** (supply-chain, SBOM+checksums,
reproducibility hash-compare, sanitizers). Intermediate reds, retained
for honesty: Release Gates supply-chain failed twice on `deny.toml`
schema (invalid `[sources] default`, then 0.22 field renames) before
green — fixes in `5adcc8a`/`b5ba75c`; Nexa CI MSRV job failed once at
`5adcc8a` on flaky `studio_l3_serve_enforces_localhost_token_csp_and_token_secrecy`
(`unwrap()` on `None`, localhost server test) — same tree green at
`b5ba75c` and in both local full runs; no code changed between those
heads except `deny.toml`. Flake watch carried to 12C/12D (§11).

## 9. Commits

Branch `arena/fbbedc64-nexa` from `21871cc` (each step = change + report
section, pushed without force/history rewrite):

| Commit | Step |
|---|---|
| `3e8851e` | PD-1…PD-12 decisions (docs-only, first) + report skeleton |
| `c5ff4b4` | Sandbox `RUSTDOCFLAGS` recipe fix (§4) |
| `26fc600` | `nexa fmt` fail-closed fix + 6 tests (§5) |
| `5eb84cf` | Release machinery definitions + hardening (§6) |
| `8b281bd` | Release docs (SUPPORTED/COMPATIBILITY/CLAIM) + reconciliation (§7) |
| `5adcc8a` | Supply-chain CI fix: deny.toml key + annotated steps (§6) |
| `b5ba75c` | deny.toml → cargo-deny 0.22 schema (§6) |
| _(closing)_ | This report finalization (§§1–2, 8–11) |

Total diff vs `21871cc`: 26 files, +1,358/−20 (plus closing commit);
frozen crates zero-diff; no new external crates.io dependencies
(`Cargo.lock` untouched — verified byte-identical regeneration, §6).

## 10. Gates, limits, preserved OPEN questions

**Gate outcomes.** 12B gate: **met** (see §1). Plan §7.1 RC criteria
status after 12B: #1 claims-match **advanced** (audit done; B-2 fixed;
remaining corrections routed 12H), #3 baseline-green **met at 12B head**
(§8), #11 frozen intact **met**; #2/#4/#5/#6/#7/#8/#9/#10 remain for
12C–12H (machinery now defined/green, evidence sign-off pending);
**no RC readiness is claimed**.

**Preserved OPEN questions (none resolved, closed, or re-statused):**
every family in plan §9.1 — `OQ-UI-*` (incl. two-level `OQ-UI-16`),
`OQ-PRV-01..04`, `OQ-LAY/RND/TXT/GFX/NAV/ANI/A11Y` families,
`OQ-AGT-01..03`, `OQ-REC-01..02`, `OQ-EDT-01` (OPEN, CLI-mitigated) /
`OQ-EDT-02`, `OQ-LSP-01/02`, `OQ-PKG-01` (review complete, register OPEN)
`/ OQ-PKG-02`, `OQ-REG-01/02`, `OQ-CMP-01/02`, `OQ-PLG-01` (decision
recorded, register OPEN) `/ OQ-PLG-02`, and `OQ-ALLOC-01` (register
entry now created in `KNOWN_LIMITATIONS.md`, still OPEN/deferred).
Core debts B-1 (P0.1/P0.2/P0.3/P1.1) unchanged — PD-2 scopes the claim,
PD-11 keeps 12E-2 blocked. Informational findings added to the record:
`RUSTSEC-2026-0206`/`RUSTSEC-2026-0192` (unmaintained vendored crates,
ignored in deny.toml with expiry 2027-12-25, §6).

**Limits of this session.** Sandbox-unverifiable items were verified only
where CI-on-branch could observe them (release gates, docs, fmt);
independent rebuild, physical devices, macOS/Windows/iOS, signing, and
advisory-DB freshness beyond the observed runs remain unverified and
unclaimed (plan §6). `cargo-audit` version is unpinned (logged in CI);
remaining `actions/*@v4` tags unpinned (inventoried §6).

## 11. Handoff to 12C

12C may now execute (no 12C work was started here):

1. **Reproducibility evidence at the RC head** — machinery is green;
   add the independent-rebuild honesty check (R3 stays open without a
   second builder) and NFR-COR-03 output-identity records.
2. **Pin the remainder**: exact `cargo-audit` version; SHA-pin remaining
   `actions/*@v4` tags in `ci.yml`/`android-9g.yml`; re-verify
   `Cargo.lock` determinism (already byte-identical, §6 — re-run, don’t
   churn).
3. **Register seeds for 12D**: two unmaintained-vendored-crate ignores
   (deny.toml, expiry 2027-12-25); flaky `studio_l3_serve_…` localhost
   test (failed once at `5adcc8a`, green elsewhere) — track recurrence.
4. **Decisions needed**: **BLOCKED-PD-3** owner sign-off (disposition
   standard) before 12H; **BLOCKED-PD-9** device/runner provisioning if
   any platform claim beyond Linux-host/emulator is wanted.
5. **Unchanged boundaries**: frozen parser/sema/HIR, PD-11 freeze-lift
   for 12E-2, PD-1 source-only (no publish/signing enablement), all OPEN
   OQs above. Next milestone gate remains plan §10 (12C two-build hash +
   green jobs — definitions already satisfy the “jobs exist” half).
